//! 从这台的 Friday 搬过来的另一半（`bring.list` / `bring.take`，参数都带 `data`、`assistant`：它的数据在哪、助手的数据在哪）：归这个工具管的
//! 定时任务、脚本工具、钩子、助手的设置、和助手聊过的、聊天工具、声纹。对话、模型、记忆这些是大脑搬的（edith 的 src/friday.rs），
//! 两个目录也是大脑在 `import.list` 里说的。两边存法一样，照着放就行；Friday 那边只读，不改。
//!
//! 会自己动手的（定时任务、聊天工具）搬过来先停着：Friday 还开着的话，一件事会做两遍、两边抢同一个机器人的消息。

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use friday_core::secret_store::Vault;
use friday_core::{engines, script_tools};
use serde_json::{Map, Value, json};
use sha2::Digest;

use crate::{assistant, channels, hooks, loops, plugins, scripts, voiceprint};

/// 找到的一样
struct One {
    kind: &'static str,
    /// 认得出是同一样的
    key: String,
    name: String,
    text: String,
    /// 会盖掉这边改过的：先不勾
    careful: bool,
    what: What,
}

enum What {
    Loop(Value),
    Script(PathBuf),
    /// 哪个事件、那一组
    Hook(String, Value),
    Settings(Map<String, Value>),
    Journal,
    Channel(Value, String),
    Voiceprint(Value),
}

impl One {
    fn new(kind: &'static str, key: &str, name: &str, text: String, what: What) -> One {
        One { kind, key: key.into(), name: name.into(), text, careful: false, what }
    }

    fn id(&self) -> String {
        let hash = sha2::Sha256::digest(format!("friday|{}|{}", self.kind, self.key));
        hash.iter().take(12).map(|byte| format!("{byte:02x}")).collect()
    }
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or("").trim()
}

/// 设置里改过的，给人看的叫法；没写的合成「别的几样」
const SETTINGS: [(&str, &str); 14] = [
    ("name", "名字"),
    ("brainEngineID", "用的模型"),
    ("textEngineID", "用的模型"),
    ("writerEngineID", "用的模型"),
    ("sessionEngineID", "用的模型"),
    ("pushRule", "什么时候推送"),
    ("quietStart", "免打扰"),
    ("quietEnd", "免打扰"),
    ("callPolicy", "什么时候打电话"),
    ("voice", "音色"),
    ("speechSpeed", "语速"),
    ("approveFromChannels", "在聊天工具里批准"),
    ("brainApproves", "它自己批准"),
    ("fullFromChannels", "从聊天工具开全权会话"),
];

struct Friday {
    data: PathBuf,
    assistant: PathBuf,
}

impl Friday {
    fn read(&self, name: &str) -> Value {
        crate::read_json_file(&self.data.join(name))
    }

    /// 它的模型编号 → 这边同一个（地址、名字都一样）的编号；这边没有的是空的
    fn engines(&self) -> HashMap<String, String> {
        let at = |engine: &Value| (text(engine, "baseURL").trim_end_matches('/').to_string(), text(engine, "model").to_string());
        let ours: HashMap<_, _> = crate::engines().iter().rev().map(|engine| (at(engine), text(engine, "id").to_string())).collect();
        engines::load(&self.data.join("engines.json"))
            .iter()
            .map(|engine| (engine.id.clone(), ours.get(&at(&json!(engine))).cloned().unwrap_or_default()))
            .collect()
    }

    /// 助手的设置里和这边不一样的。开关不带：两边都开着会抢同一个机器人
    fn settings(&self) -> Map<String, Value> {
        let theirs = crate::read_json_file(&self.assistant.join("settings.json"));
        let (ours, usual, engines) = (assistant::config(), assistant::defaults(), self.engines());
        let mut new = Map::new();
        for (key, value) in theirs.as_object().into_iter().flatten().filter(|(key, _)| *key != "enabled") {
            let value = match value.as_str() {
                Some(id) if key.ends_with("EngineID") => json!(engines.get(id).filter(|id| !id.is_empty())),
                // 那边克隆的、自己导的音色这边没有
                Some(voice) if key == "voice" && !voice.is_empty() && !crate::powers::has_voice(voice) => continue,
                _ => value.clone(),
            };
            let known = key.ends_with("EngineID") || usual.get(key).is_some();
            // Mac 版把 1.0 写成 1
            let same = value == ours[key] || value.as_f64().is_some_and(|value| Some(value) == ours[key].as_f64());
            if known && !value.is_null() && !same {
                new.insert(key.clone(), value);
            }
        }
        new
    }

    fn all(&self) -> Vec<One> {
        let mut all = Vec::new();
        // 定时任务：它自己的（检查更新这些）不算
        let ours = loops::ids();
        for task in self.read("loops.json")["tasks"].as_array().into_iter().flatten() {
            let id = text(task, "id");
            if text(task, "target") != "system"
                && !ours.contains(id)
                && let Some((name, when)) = loops::describe(task)
            {
                let whose = if text(task, "target") == "assistant" { " · 交给助手的" } else { "" };
                all.push(One::new("loop", id, &name, when + whose, What::Loop(task.clone())));
            }
        }
        // 没有这个目录时 load_all 会建一个：那边的不动
        let tools = Some(self.data.join("Tools")).filter(|dir| dir.is_dir());
        for tool in tools.map(|dir| script_tools::load_all(&dir)).unwrap_or_default() {
            let name = text(&tool["manifest"], "name");
            if !scripts::root().join(name).exists() {
                let about = text(&tool["manifest"], "description").to_string();
                all.push(One::new("script", name, name, about, What::Script(PathBuf::from(text(&tool, "directory")))));
            }
        }
        let ours = crate::read_json_file(&hooks::global_path());
        for (event, groups) in self.read("hooks.json")["hooks"].as_object().into_iter().flatten() {
            let had = ours["hooks"][event].as_array().cloned().unwrap_or_default();
            for group in groups.as_array().into_iter().flatten().filter(|group| !had.contains(group)) {
                let commands: Vec<&str> = group["hooks"].as_array().into_iter().flatten().map(|hook| text(hook, "command")).collect();
                let when = [event, text(group, "matcher")].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ");
                all.push(One::new(
                    "hook",
                    &format!("{event}|{group}"),
                    &commands.join("；"),
                    when,
                    What::Hook(event.clone(), group.clone()),
                ));
            }
        }
        let settings = self.settings();
        if !settings.is_empty() {
            let mut names: Vec<&str> = SETTINGS.iter().filter(|(key, _)| settings.contains_key(*key)).map(|(_, name)| *name).collect();
            names.dedup();
            let rest = settings.keys().filter(|key| !SETTINGS.iter().any(|(known, _)| known == key)).count();
            let rest = (rest > 0).then(|| format!("{}{rest} 样", if names.is_empty() { "" } else { "别的 " }));
            let names: Vec<String> = names.into_iter().map(str::to_string).chain(rest).collect();
            let (ours, usual) = (assistant::config(), assistant::defaults());
            let careful = settings.keys().any(|key| !ours[key].is_null() && ours[key] != usual[key]);
            all.push(One { careful, ..One::new("assistant", "settings", "助手的设置", names.join("、"), What::Settings(settings)) });
        }
        if let Some((count, first, last)) = assistant::theirs(&self.assistant) {
            let days = if first == last { first } else { format!("{first} – {last}") };
            all.push(One::new("journal", "journal", &format!("{count} 条"), days, What::Journal));
        }
        let vault = Vault::load(&self.data);
        let theirs = crate::read_json_file(&self.assistant.join("channels.json"));
        for channel in theirs["channels"].as_array().into_iter().flatten() {
            let token = vault.get(&channels::secret_of(channel)).unwrap_or("").trim().to_string();
            if !channels::has(channel, &token) {
                let title = channels::kind_title(text(channel, "kind"));
                let name = Some(text(channel, "name")).filter(|name| !name.is_empty()).unwrap_or(title);
                let owners = channel["owners"].as_array().map_or(0, Vec::len);
                let mut about = vec![title.to_string()];
                if owners > 0 {
                    about.push(format!("认得 {owners} 个主人"));
                }
                if token.is_empty() && text(channel, "kind") != "script" {
                    about.push("没找到它的 token，要重新填".into());
                }
                all.push(One::new("channel", text(channel, "id"), name, about.join(" · "), What::Channel(channel.clone(), token)));
            }
        }
        let print = self.read("voiceprint.json");
        if voiceprint::load().is_none()
            && let Some(enrolled) = voiceprint::parse(&print)
        {
            let day = text(&print, "at").get(..10).unwrap_or("").to_string();
            let where_ = if enrolled.here() { "" } else { "电话里登记的" };
            let about: Vec<&str> = [day.as_str(), where_].into_iter().filter(|part| !part.is_empty()).collect();
            all.push(One::new("voiceprint", "voiceprint", "你的声纹", about.join(" · "), What::Voiceprint(print)));
        }
        all
    }

    fn put(&self, what: &What) -> Result<(), String> {
        match what {
            What::Loop(task) => loops::adopt(task),
            What::Script(from) => {
                let to = scripts::root().join(from.file_name().ok_or("没有名字")?);
                // 先拷到旁边再换名：拷到一半的不会被当成工具
                let half = to.with_file_name(format!(".{}.half", to.file_name().unwrap().to_string_lossy()));
                let _ = std::fs::remove_dir_all(&half);
                plugins::copy_tree(from, &half)?;
                std::fs::rename(&half, &to).map_err(|error| error.to_string())
            }
            What::Hook(event, group) => hooks::adopt(event, group),
            What::Settings(settings) => {
                assistant::adopt(settings);
                Ok(())
            }
            What::Journal => assistant::adopt_journal(&self.assistant),
            What::Channel(channel, token) => {
                channels::adopt(channel, token);
                Ok(())
            }
            What::Voiceprint(print) => voiceprint::adopt(print),
        }
    }
}

pub fn request(method: &str, params: &Value) -> crate::Reply {
    let dir = |key: &str| Path::new(text(params, key)).to_path_buf();
    let friday = Friday { data: dir("data"), assistant: dir("assistant") };
    if !friday.data.is_absolute() || !friday.assistant.is_absolute() {
        return Err((-32602, "缺少参数 data、assistant（Friday 的数据在哪）".into()));
    }
    match method {
        "bring.list" => {
            let one = |one: One| {
                json!({ "id": one.id(), "from": "Friday", "kind": one.kind, "name": one.name, "text": one.text, "project": "", "file": "",
                    "careful": one.careful })
            };
            Ok(json!({ "items": friday.all().into_iter().map(one).collect::<Vec<_>>() }))
        }
        "bring.take" => {
            let wanted: HashSet<&str> = params["ids"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
            let (mut counts, mut failed) = (Map::new(), Vec::new());
            for one in friday.all().into_iter().filter(|one| wanted.contains(one.id().as_str())) {
                match friday.put(&one.what) {
                    Ok(()) => {
                        let count = counts.get(one.kind).and_then(Value::as_u64).unwrap_or(0);
                        counts.insert(one.kind.into(), json!(count + 1));
                    }
                    Err(error) => failed.push(format!("{}：{error}", one.name)),
                }
            }
            if counts.contains_key("script") {
                scripts::changed();
            }
            counts.insert("failed".into(), json!(failed));
            Ok(Value::Object(counts))
        }
        other => Err((-32601, format!("没有这个方法：{other}"))),
    }
}
