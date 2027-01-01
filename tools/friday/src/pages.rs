//! 订着的会话里客户端手里有哪些消息：只发变了的，长会话分批给（协议见 Friday 仓库 qt/docs/REMOTE.md §5「增量消息」「分批加载」）。
//!
//! 客户端在 hello 里说 `messagePatch` 才用；没说的照旧整条、整段发。另有这边加的 `deltas`：写着的字只发接在后面的
//! （块补丁里的 `append`）、会话列表只发变了的几段（`summaries` 带 `partial`）——手机上一条长回复从几 MB 降到几十 KB。
//!
//! 线慢、前面的还没发完时先欠着，发得动了补一份最新的：不然旧样子排成长队，越落越后。

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex};

use serde_json::{Map, Value, json};

use crate::{FLUSH, NOT_FOUND, ROOT, Reply, event, lower, outbox, upper};

#[derive(Default)]
struct Page {
    /// 消息 id → 发过去的版本和样子
    known: HashMap<String, (u64, Value)>,
    window: Option<Window>,
    /// 订阅、往上翻的回复还没写出去：这时发的事件会跑到回复前面，先欠着
    waiting: bool,
    owed: bool,
}

/// 只给了一段：当前路径上从 root 起往下的（连同分支），一共要过 count 条
struct Window {
    root: String,
    count: usize,
}

static PAGES: LazyLock<Mutex<HashMap<String, Page>>> = LazyLock::new(Mutex::default);
static PATCHES: AtomicBool = AtomicBool::new(false);
static DELTAS: AtomicBool = AtomicBool::new(false);
static VERSION: AtomicU64 = AtomicU64::new(0);
/// 上次发过去的会话列表：id → 那一条
static LISTED: LazyLock<Mutex<HashMap<String, Value>>> = LazyLock::new(Mutex::default);

fn newer() -> u64 {
    VERSION.fetch_add(1, Ordering::Relaxed) + 1
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or("")
}

/// 客户端握手：它会什么
pub fn greet(patches: bool, deltas: bool, summaries: &Value) {
    PATCHES.store(patches, Ordering::Relaxed);
    DELTAS.store(deltas, Ordering::Relaxed);
    PAGES.lock().unwrap().clear();
    *LISTED.lock().unwrap() = by_id(summaries);
}

pub fn closed(session: &str) {
    PAGES.lock().unwrap().remove(session);
}

// MARK: 会话列表

fn by_id(list: &Value) -> HashMap<String, Value> {
    list.as_array().into_iter().flatten().map(|item| (text(item, "id").to_string(), item.clone())).collect()
}

pub fn summaries(list: Value) {
    if !DELTAS.load(Ordering::Relaxed) {
        return event("summaries", json!({ "summaries": list }));
    }
    let mut listed = LISTED.lock().unwrap();
    let now = by_id(&list);
    let all = list.as_array().into_iter().flatten();
    let changed: Vec<&Value> = all.clone().filter(|item| listed.get(text(item, "id")) != Some(item)).collect();
    if changed.is_empty() && now.len() == listed.len() {
        return;
    }
    let ids: Vec<&str> = all.map(|item| text(item, "id")).collect();
    event("summaries", json!({ "partial": true, "summaries": changed, "ids": ids }));
    *listed = now;
}

// MARK: 哪些消息在手里

/// 当前路径：从根起一路选下去的
fn path(conversation: &Value) -> Vec<String> {
    let mut ids = Vec::new();
    let mut at = ROOT;
    while let Some(next) = conversation["selectedChildren"][at].as_str() {
        ids.push(next.to_string());
        at = next;
    }
    ids
}

fn place(path: &[String], count: usize) -> Option<Window> {
    (path.len() > count).then(|| Window { root: path[path.len() - count].clone(), count })
}

/// root 往下的全部（上一条排在下一条前面）；没分批就是全部
fn within(conversation: &Value, window: Option<&Window>) -> HashSet<String> {
    let mut kept = HashSet::new();
    for node in conversation["nodes"].as_array().into_iter().flatten() {
        let id = text(node, "id");
        if window.is_none_or(|window| window.root == id || kept.contains(text(node, "parentID"))) {
            kept.insert(id.to_string());
        }
    }
    kept
}

/// 消息除了块以外的。时间不算：存档里没有每条的，用的是会话最近一次的，又说一句全都跟着变
fn fields(message: &Value, timed: bool) -> Map<String, Value> {
    let mut fields = message.as_object().cloned().unwrap_or_default();
    fields.remove("blocks");
    if !timed {
        fields.remove("createdAt");
    }
    fields
}

fn same(before: &Value, after: &Value, timed: bool) -> bool {
    before["blocks"] == after["blocks"] && fields(before, timed) == fields(after, timed)
}

impl Page {
    /// 手里有的一条变了：只发差在哪
    fn patch(&mut self, session: &str, message: Value, timed: bool) {
        let id = text(&message, "id").to_string();
        let Some((base, before)) = self.known.get(&id) else { return };
        let mut patch = json!({});
        if fields(before, timed) != fields(&message, timed) {
            patch["fields"] = Value::Object(fields(&message, true));
        }
        let blocks = diff(&before["blocks"], &message["blocks"], DELTAS.load(Ordering::Relaxed));
        if !blocks.is_empty() {
            patch["blocks"] = Value::Object(blocks);
        }
        if patch.as_object().is_some_and(Map::is_empty) {
            return;
        }
        let version = newer();
        for (key, value) in
            [("conversationID", json!(upper(session))), ("messageID", json!(id)), ("base", json!(base)), ("version", json!(version))]
        {
            patch[key] = value;
        }
        event("message.patch", patch);
        self.known.insert(id, (version, message));
    }

    /// 手里有的几条变了的先一条条补
    fn patch_all(&mut self, session: &str, conversation: &Value) {
        let siblings = siblings(conversation);
        for node in conversation["nodes"].as_array().into_iter().flatten() {
            self.patch(session, node.clone(), siblings[text(node, "parentID")] > 1);
        }
    }

    /// 这几条里变了的（带上新版本、记下来），不在 kept 里的忘掉
    fn take(&mut self, conversation: &Value, kept: &HashSet<String>) -> (Vec<Value>, Map<String, Value>) {
        let nodes = conversation["nodes"].as_array().into_iter().flatten();
        let siblings = siblings(conversation);
        let (mut changed, mut versions) = (Vec::new(), Map::new());
        for node in nodes {
            let id = text(node, "id");
            // 有兄弟的时间也要对：客户端按它排先后
            let timed = siblings[text(node, "parentID")] > 1;
            if !kept.contains(id) || self.known.get(id).is_some_and(|(_, before)| same(before, node, timed)) {
                continue;
            }
            let version = newer();
            versions.insert(id.to_string(), json!(version));
            changed.push(node.clone());
            self.known.insert(id.to_string(), (version, node.clone()));
        }
        self.known.retain(|id, _| kept.contains(id));
        (changed, versions)
    }
}

/// 每条底下直接接着几条
fn siblings(conversation: &Value) -> HashMap<&str, usize> {
    let mut count = HashMap::new();
    for node in conversation["nodes"].as_array().into_iter().flatten() {
        *count.entry(text(node, "parentID")).or_default() += 1;
    }
    count
}

fn order(conversation: &Value, kept: &HashSet<String>) -> Vec<Value> {
    let ids = conversation["nodes"].as_array().into_iter().flatten().map(|node| &node["id"]);
    ids.filter(|id| id.as_str().is_some_and(|id| kept.contains(id))).cloned().collect()
}

// MARK: 客户端的请求

/// conversation.subscribe 的回复。limit：只要当前路径最后这么多条（0 是整段）
pub fn opened(session: &str, mut conversation: Value, runtime: Value, limit: usize) -> Value {
    if !PATCHES.load(Ordering::Relaxed) {
        return json!({ "conversation": conversation, "runtime": runtime });
    }
    let window = (limit > 0).then(|| place(&path(&conversation), limit)).flatten();
    let older = window.is_some();
    let kept = within(&conversation, window.as_ref());
    let mut page = Page { window, waiting: true, ..Default::default() };
    let (nodes, versions) = page.take(&conversation, &kept);
    conversation["nodes"] = json!(nodes);
    PAGES.lock().unwrap().insert(session.to_string(), page);
    let mut reply = json!({ "conversation": conversation, "runtime": runtime, "versions": versions });
    if limit > 0 {
        reply["hasOlder"] = json!(older);
    }
    reply
}

/// conversation.history：往上再给 limit 条
pub fn history(session: &str, conversation: &Value, limit: usize) -> Reply {
    let mut pages = PAGES.lock().unwrap();
    let none = json!({ "nodes": [], "hasOlder": false });
    let Some(page) = pages.get_mut(session) else { return Ok(none) };
    let Some(window) = &page.window else { return Ok(none) };
    let path = path(conversation);
    let Some(at) = path.iter().position(|id| *id == window.root) else {
        return Err((NOT_FOUND, "这段会话的分支变了，重新订阅".into()));
    };
    // 从手里最上面那条再往上数：打开之后新说的不占这次要的条数
    page.window = place(&path, path.len() - at + limit);
    let kept = within(conversation, page.window.as_ref());
    let (nodes, versions) = page.take(conversation, &kept);
    page.waiting = true;
    Ok(json!({ "nodes": nodes, "nodeIDs": order(conversation, &kept), "versions": versions, "hasOlder": page.window.is_some() }))
}

/// message.get：补丁对不上时来要整条
pub fn whole_message(session: &str, message: Value) -> Value {
    let mut pages = PAGES.lock().unwrap();
    let version = match pages.get_mut(session).and_then(|page| page.known.get_mut(text(&message, "id"))) {
        Some(known) => {
            if known.1 != message {
                *known = (newer(), message.clone());
            }
            known.0
        }
        None => 0,
    };
    json!({ "message": message, "version": version })
}

/// 回复写出去了：这期间欠着的补上
pub fn answered(method: &str, params: &Value) {
    if !matches!(method, "conversation.subscribe" | "conversation.history") {
        return;
    }
    if let Some(page) = PAGES.lock().unwrap().get_mut(&lower(text(params, "id"))) {
        page.waiting = false;
        if page.owed {
            FLUSH.set();
        }
    }
}

// MARK: 推

/// 欠着整段、现在能补的
pub fn owed() -> Vec<String> {
    PAGES.lock().unwrap().iter().filter(|(_, page)| page.owed && !page.waiting).map(|(id, _)| id.clone()).collect()
}

/// 整段变了
pub fn conversation(session: &str, mut conversation: Value) {
    let mut pages = PAGES.lock().unwrap();
    let Some(page) = pages.get_mut(session) else {
        return event("conversation", json!({ "conversation": conversation }));
    };
    if page.waiting || outbox::behind() {
        page.owed = true;
        return FLUSH.set();
    }
    page.owed = false;
    let path = path(&conversation);
    let moved = page.window.as_ref().filter(|window| !path.contains(&window.root)).map(|window| window.count);
    if let Some(count) = moved {
        // 那一段不在当前路径上了：按原来的条数重新划，整个换掉
        page.window = place(&path, count);
        page.known.clear();
    }
    page.patch_all(session, &conversation);
    let kept = within(&conversation, page.window.as_ref());
    let (nodes, versions) = page.take(&conversation, &kept);
    let ids = order(&conversation, &kept);
    conversation["nodes"] = json!(nodes);
    let mut params = json!({ "conversation": conversation, "versions": versions });
    if moved.is_some() {
        params["hasOlder"] = json!(page.window.is_some());
    } else {
        params["partial"] = json!(true);
        params["nodeIDs"] = json!(ids);
    }
    event("conversation", params);
}

/// 一条消息变了
pub fn message(session: &str, message: Value) {
    let mut pages = PAGES.lock().unwrap();
    let Some(page) = pages.get_mut(session) else {
        return event("message", json!({ "conversationID": upper(session), "message": message }));
    };
    if page.waiting {
        page.owed = true;
        return;
    }
    let id = text(&message, "id");
    if page.known.contains_key(id) {
        return page.patch(session, message, false);
    }
    // 新的一条接在它有的后面；上一条它没有，是还没翻到的
    if page.window.is_none() || page.known.contains_key(text(&message, "parentID")) {
        let version = newer();
        event("message", json!({ "conversationID": upper(session), "message": message, "version": version }));
        page.known.insert(id.to_string(), (version, message));
    }
}

// MARK: 块的补丁

/// 一层块前后差在哪：ids（多了、少了、换了顺序）、set（整块换）、tools（工具块只换字段、运行记录往下一层比）、append（字接在后面）
fn diff(before: &Value, after: &Value, append: bool) -> Map<String, Value> {
    let list = |value: &Value| value.as_array().cloned().unwrap_or_default();
    let (before, after) = (list(before), list(after));
    let old: HashMap<&str, &Value> = before.iter().map(|block| (text(block, "id"), block)).collect();
    let (mut set, mut tools, mut added) = (Vec::new(), Vec::new(), Vec::new());
    for block in &after {
        let id = text(block, "id");
        let Some(previous) = old.get(id) else {
            set.push(block.clone());
            continue;
        };
        if *previous == block {
            continue;
        }
        if append && let Some(more) = grown(previous, block) {
            added.push(json!({ "id": id, "text": more }));
            continue;
        }
        let (was, now) = (&previous["kind"]["tool"]["_0"], &block["kind"]["tool"]["_0"]);
        if !was["transcript"].is_array() || !now["transcript"].is_array() {
            set.push(block.clone());
            continue;
        }
        let bare = |tool: &Value| {
            let mut tool = tool.as_object().cloned().unwrap_or_default();
            tool.remove("transcript");
            tool
        };
        let mut change = json!({ "id": id });
        if bare(was) != bare(now) {
            change["tool"] = Value::Object(bare(now));
        }
        let transcript = diff(&was["transcript"], &now["transcript"], append);
        if !transcript.is_empty() {
            change["transcript"] = Value::Object(transcript);
        }
        tools.push(change);
    }
    let mut patch = Map::new();
    if !before.iter().map(|block| &block["id"]).eq(after.iter().map(|block| &block["id"])) {
        patch.insert("ids".into(), after.iter().map(|block| block["id"].clone()).collect());
    }
    for (key, list) in [("set", set), ("tools", tools), ("append", added)] {
        if !list.is_empty() {
            patch.insert(key.into(), json!(list));
        }
    }
    patch
}

/// 同一块字、思考只是往后写了：多出来的那截
fn grown<'a>(before: &Value, after: &'a Value) -> Option<&'a str> {
    ["text", "thinking"].iter().find_map(|kind| after["kind"][kind]["_0"].as_str()?.strip_prefix(before["kind"][kind]["_0"].as_str()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(id: &str, kind: &str, text: &str) -> Value {
        json!({ "id": id, "kind": { kind: { "_0": text } } })
    }

    fn tool(id: &str, status: &str, transcript: Value) -> Value {
        json!({ "id": id, "kind": { "tool": { "_0": { "id": id, "status": status, "transcript": transcript } } } })
    }

    #[test]
    fn only_the_difference_goes_out() {
        let before =
            json!([block("a", "text", "先看"), tool("t", "running", json!([block("x", "text", "一"), block("y", "thinking", "想")]))]);
        let after = json!([
            block("a", "text", "先看看"),
            tool("t", "running", json!([block("x", "text", "一"), block("y", "thinking", "想好了")])),
            block("b", "text", "好了")
        ]);
        let patch = Value::Object(diff(&before, &after, true));
        assert_eq!(
            patch,
            json!({
                "ids": ["a", "t", "b"],
                "set": [block("b", "text", "好了")],
                "append": [{ "id": "a", "text": "看" }],
                "tools": [{ "id": "t", "transcript": { "append": [{ "id": "y", "text": "好了" }] } }],
            })
        );
        // 不认 append 的客户端：整块换
        let patch = Value::Object(diff(&before, &after, false));
        assert_eq!(patch["set"], json!([block("a", "text", "先看看"), block("b", "text", "好了")]));
        assert!(patch.get("append").is_none());
        // 字改了（不是往后接）：整块换；只有状态变了：只带工具的字段
        let after = json!([block("a", "text", "再看"), tool("t", "succeeded", before[1]["kind"]["tool"]["_0"]["transcript"].clone())]);
        let patch = Value::Object(diff(&before, &after, true));
        assert_eq!(
            patch,
            json!({ "set": [block("a", "text", "再看")], "tools": [{ "id": "t", "tool": { "id": "t", "status": "succeeded" } }] })
        );
        assert!(diff(&after, &after, true).is_empty());
    }

    /// 一条直线、中间一处有两支：只给最后几条时，那几条分出去的也给
    #[test]
    fn a_window_keeps_what_hangs_below_it() {
        let node = |id: &str, parent: &str| json!({ "id": id, "parentID": parent, "blocks": [] });
        let conversation = json!({
            "nodes": [{ "id": "1", "blocks": [] }, node("2", "1"), node("2b", "1"), node("3", "2"), node("4", "3"), node("4b", "3")],
            "selectedChildren": { ROOT: "1", "1": "2", "2": "3", "3": "4" },
        });
        let path = path(&conversation);
        assert_eq!(path, ["1", "2", "3", "4"]);
        assert!(place(&path, 4).is_none());
        let window = place(&path, 2).unwrap();
        assert_eq!(window.root, "3");
        let kept = within(&conversation, Some(&window));
        assert_eq!(order(&conversation, &kept), ["3", "4", "4b"]);
        assert_eq!(within(&conversation, None).len(), 6);
    }
}
