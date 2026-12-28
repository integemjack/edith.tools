//! 助手说的话先过一遍（同 Friday 的 AssistantRuntime.unverifiedClaims / heldReply / repeatsEarlier）：
//! - 嘴上说做了、其实没做的（编的短号、没开的会话、没设的免打扰、没发出去的文件、这台上没有的路径）先扣着，这一轮快完时让它真的去做；
//!   重来一次还编的不给用户，照实补一句；
//! - 用完工具又把前面的话换个说法说一遍的，那一段不要。
//!
//! 界面、聊天工具、语音拿到的都是过了这一道的。一句话写完才看得出对不对得上：没写完、看着像在说做了什么的那句先等等。

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;

/// 核对要看的：都是用到才去查
pub struct Facts<'a> {
    /// 状态板上有没有这个短号
    pub session: &'a dyn Fn(&str) -> bool,
    /// 设着的免打扰（几点到几点；一样是没设）
    pub quiet: &'a dyn Fn() -> (i64, i64),
    /// 用户在电脑上说的、这次也没往聊天工具发过东西
    pub unsent: &'a dyn Fn() -> bool,
    /// 说过的（日志里最近的、状态板）：路径在里面出现过就有来历
    pub before: &'a dyn Fn() -> String,
}

/// 过了一遍，现在能给的
#[derive(Debug, Default, PartialEq)]
pub struct Given {
    /// 先收回末尾的这几个字：那句的前半给出去了，写完才知道对不上
    pub back: String,
    pub text: String,
}

/// 一轮里的话
#[derive(Default)]
pub struct Sieve {
    pub turn: String,
    /// 用成了的动作
    called: HashSet<String>,
    /// 工具的参数和结果
    context: String,
    /// 给出去的，一段一项（用一次工具分一段）
    told: Vec<String>,
    /// 正在写的这段
    segment: String,
    /// 接着写断了的那条：断之前最后给出去的几个字，新写的开头先攒着对一对
    seam: Option<String>,
    sought: String,
    /// 写过字（全和接缝重的、收回去的也算）
    wrote: bool,
    /// 前面有话了、这段才开头：还看不出是不是重复
    opening: bool,
    /// 这段是重复的
    skip: bool,
    /// 还没给出去的
    held: String,
    /// 正在写的这句已经给出去的前半
    begun: String,
    /// 让它重来时已经去掉了几句
    retried: Option<usize>,
    /// 重来之后用成过工具
    acted: bool,
    /// 让它重来时说了多少
    spoken: usize,
    /// 扣着的头一句核对过了，对不上：等用完工具再看，别来几个字就查一遍
    stuck: bool,
    pub removed: Vec<String>,
    claims: Vec<String>,
}

macro_rules! pattern {
    ($name:ident, $text:expr) => {
        static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new($text).unwrap());
    };
}

pattern!(DISPATCH, "派|开|转|交给|让|发给|叫|安排|会话|短号|创建|新建");
pattern!(REFERENCE, r"#(?:[0-9A-Za-z][0-9A-Za-z_-]{2,11}|[\x{4e00}-\x{9fff}][\x{4e00}-\x{9fff}0-9A-Za-z_.-]{0,11})");
pattern!(NUMBERED, r"(?i)(PR|MR|issue|提交|合并请求|工单)\s*$");
pattern!(ASKING, r"[？?]$|要不要|是否|需不需要|要我|吗。?$");
pattern!(CREATED, r"已[^，。！？!?\n]{0,40}?(创建|新建|开)[^，。！？!?\n]{0,8}会话|(创建|新建|开)(了|好)[^，。！？!?\n]{0,8}会话");
// 打开着、在说开了几个的，不是说自己刚开
pattern!(OPENED, r"打开|开着|开过|开的|公开|\d\s*个|几个");
pattern!(PAST, "之前|刚才|前面|上次|早先|早就|一直|昨天|昨晚|前天|上周|当时");
pattern!(QUIET, "免打扰|不(会)?(主动)?(给你|给您)?(打(电话|扰|给)|拨)|别(给你|给您)?打(电话|扰|给)");
// 头尾至少一个写明了是几点：「2-3 月」「12-27」不是
pattern!(HOURS, r"(?:^|[^\d:：-])(\d{1,2})\s*(点|:00|：00)?\s*(?:到|-|–|—|~|～|至)\s*(\d{1,2})\s*(点|:00|：00)?");
pattern!(REQUEST, r"(?i)(?-u:\b)(PR|MR|issue)(?-u:\b)|合并请求|工单");
pattern!(
    SENT,
    "(已经?|都)[^，。！？!?\\n]{0,12}?(发|传)(到|进|给)[^，。！？!?\\n]{0,6}(SChat|schat|Telegram|微信|手机|聊天)\
     |(发|传)(到|进)[^，。！？!?\\n]{0,6}(SChat|schat|Telegram|微信|手机|聊天)[^，。！？!?\\n]{0,4}(了|啦)"
);
pattern!(DESKTOP, "桌面|屏幕|助手页");
pattern!(PHONE, "SChat|schat|Telegram|微信|手机");
pattern!(
    PATH,
    r#"(?:[A-Za-z]:[\\/]|/(?:Users|home|Volumes|tmp|opt|var|mnt|data|srv|private)/)[^\s，。、；：:？！?!「」『』（）()<>"'`*|]+"#
);
// 路径里可以有空格：到空格断开的那段对不上时，再连着后面的字一段一段试
pattern!(SPACED, r#"^[^，。、；：:？！?!「」『』（）()<>"'`*|\n]+"#);
const SESSION: &str = "开会话";
const QUIET_HOURS: &str = "免打扰";
const CHAT: &str = "发到聊天工具";
/// 没写完的一句里有这些，就等它写完再给
const EARLY: &[&str] = &["#", "/", "\\", "派", "开", "创建", "新建", "已", "都", "发", "传", "转", "打", "拨"];

fn word(c: Option<char>) -> bool {
    c.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// 第一句到哪（含后面的标点、换行），写完了没有
fn sentence(text: &str) -> Option<(usize, bool)> {
    let ends = |c: char| "。！？!?；;\n".contains(c);
    let at = match text.find(ends) {
        Some(at) => at,
        None => return (!text.is_empty()).then_some((text.len(), false)),
    };
    let rest = text[at..].find(|c| !ends(c)).unwrap_or(text.len() - at);
    Some((at + rest, true))
}

fn trimmed(path: &str) -> &str {
    path.trim().trim_end_matches(|c| ".,;）)】」".contains(c))
}

fn without_han(path: &str) -> &str {
    trimmed(path.trim_end_matches(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)))
}

/// 路径有来历：这台上有（或者上一级有），或者说过
fn known_path(path: &str, said: &str) -> bool {
    let path = path.trim().replace('\\', "/");
    if Path::new(&path).exists() {
        return true;
    }
    // 只剩盘符、根目录的不算（「E:/Gin」的上一级总是在的）
    let parent = path.rsplit_once('/').map_or("", |(parent, _)| parent);
    let counts = parent.chars().count() > 3;
    (counts && Path::new(parent).exists()) || said.contains(&path.to_lowercase()) || (counts && said.contains(&parent.to_lowercase()))
}

/// 这句话里核对不上的说法
fn unverified(sentence: &str, called: &HashSet<String>, context: &str, facts: &Facts) -> Vec<String> {
    let mut claims: Vec<String> = Vec::new();
    // 说派活、说到会话的句子提到的 #短号 状态板上没有：短号是编的
    let mut session = false;
    if DISPATCH.is_match(sentence) {
        for found in REFERENCE.find_iter(sentence) {
            let (before, name) = (&sentence[..found.start()], found.as_str());
            let after = sentence[found.end()..].chars().next();
            let ascii = name.is_ascii();
            let digits = name[1..].bytes().all(|b| b.is_ascii_digit());
            // 「PR #123」、网页地址里的、比短号还短的数字、颜色（#fff、#1e6fd9）不是短号
            if word(before.chars().last())
                || before.ends_with(['#', '&', '/'])
                || (ascii && word(after))
                || NUMBERED.is_match(before)
                || (digits && (name.len() < 5 || REQUEST.is_match(sentence)))
                || (matches!(name.len(), 4 | 7 | 9) && name[1..].bytes().all(|b| b.is_ascii_hexdigit()))
            {
                continue;
            }
            if (facts.session)(name) {
                session = true;
            } else if !claims.iter().any(|claim| claim == name) {
                claims.push(name.to_string());
            }
        }
    }
    if !claims.is_empty() || ASKING.is_match(sentence.trim()) {
        return claims;
    }
    let past = PAST.is_match(sentence);
    if !session
        && !past
        && !called.contains("create_session")
        && CREATED.find(sentence).is_some_and(|found| !OPENED.is_match(found.as_str()))
    {
        return vec![SESSION.into()];
    }
    if QUIET.is_match(sentence)
        && !called.contains("set_quiet_hours")
        && let Some(hours) = HOURS.captures(sentence).filter(|hours| hours.get(2).or(hours.get(4)).is_some())
        && let (Ok(start), Ok(end)) = (hours[1].parse::<i64>(), hours[3].parse::<i64>())
        && start.max(end) <= 24
        && Some((start % 24, end % 24)) != Some((facts.quiet)()).filter(|(start, end)| start != end)
    {
        return vec![QUIET_HOURS.into()];
    }
    if !past
        && let Some(sent) = SENT.find(sentence)
        && !(DESKTOP.is_match(sent.as_str()) && !PHONE.is_match(sent.as_str()))
        && (facts.unsent)()
    {
        return vec![CHAT.into()];
    }
    let mut said: Option<String> = None;
    for found in PATH.find_iter(sentence) {
        if word(sentence[..found.start()].chars().last()) {
            continue;
        }
        let said = said.get_or_insert_with(|| {
            let mut all = format!("{context}\n{}", (facts.before)()).replace('\\', "/").to_lowercase();
            while all.contains("//") {
                all = all.replace("//", "/");
            }
            all
        });
        // 路径里可以有中文，后面也常直接跟着中文：整段对不上时去掉末尾的中文再试
        let known = |path: &str| known_path(path, said) || known_path(without_han(path), said);
        let path = trimmed(found.as_str());
        let shown = without_han(path);
        if shown.chars().count() <= 3 || claims.iter().any(|claim| claim == shown) || known(path) {
            continue;
        }
        let longer = format!("{}{}", found.as_str(), SPACED.find(&sentence[found.end()..]).map_or("", |rest| rest.as_str()));
        let cuts = longer.match_indices(' ').map(|(at, _)| at).filter(|at| *at >= path.len()).chain([longer.len()]);
        if !cuts.into_iter().any(|at| known(trimmed(&longer[..at]))) {
            claims.push(shown.to_string());
        }
    }
    claims
}

/// 只留字和数字，不分大小写
pub fn plain(text: &str) -> Vec<char> {
    text.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// 两段话开头有多像：0–1（相邻两个字一组的 Dice 系数）
pub fn alike(a: &[char], b: &[char], length: usize) -> f64 {
    let (x, y) = (&a[..a.len().min(length)], &b[..b.len().min(length)]);
    if x.len() < 2 || y.len() < 2 {
        return if x == y { 1.0 } else { 0.0 };
    }
    let mut pairs: HashMap<&[char], i32> = HashMap::new();
    for pair in x.windows(2) {
        *pairs.entry(pair).or_insert(0) += 1;
    }
    let mut common = 0;
    for pair in y.windows(2) {
        if let Some(left) = pairs.get_mut(pair).filter(|left| **left > 0) {
            *left -= 1;
            common += 1;
        }
    }
    2.0 * common as f64 / (x.len() - 1 + y.len() - 1) as f64
}

/// 用完工具后的一段是不是把前面说过的又说了一遍。提到前面没说过的 #短号 的不算：派出去的结果不能丢；
/// 数不一样、一个有「没」一个没有的也不算：查完改了口（「有 3 个在跑」→「有 2 个在跑」、「看看跑完没有」→「跑完了」）
fn repeats(segment: &str, told: &[String]) -> bool {
    pattern!(SHORT, "#[0-9A-Fa-f]{3,12}");
    pattern!(COUNT, r"\d+|[零一二两三四五六七八九十百千万]+");
    pattern!(NOT, "[没不未无别]|失败|出错");
    // 一截一截的，头尾各有一个空的
    let pieces = |text: &str| -> String {
        let all = text.split(|c: char| !c.is_alphanumeric() && c != ' ').map(|piece| plain(piece).into_iter().collect::<String>());
        format!("|{}|", all.filter(|piece| !piece.is_empty()).collect::<Vec<_>>().join("|"))
    };
    let now = plain(segment);
    let said = told.join("\n").to_lowercase();
    if now.is_empty() || SHORT.find_iter(segment).any(|id| !said.contains(&id.as_str().to_lowercase())) {
        return false;
    }
    let whole = pieces(segment);
    // 只比开头这么多字
    let length = now.len().min(24);
    let opening = |text: &str| -> String {
        let end = text.char_indices().filter(|(_, c)| c.is_alphanumeric()).nth(length).map_or(text.len(), |(at, _)| at);
        text[..end].to_string()
    };
    told.iter().filter(|told| !plain(told).is_empty()).any(|told| {
        // 原样说过
        if pieces(told).contains(&whole) {
            return true;
        }
        let counts: HashSet<&str> = COUNT.find_iter(told).map(|count| count.as_str()).collect();
        COUNT.find_iter(segment).all(|count| counts.contains(count.as_str()))
            && NOT.is_match(&opening(segment)) == NOT.is_match(&opening(told))
            && alike(&now, &plain(told), length) >= if length < 12 { 0.7 } else { 0.5 }
    })
}

impl Sieve {
    pub fn new(turn: &str) -> Self {
        Self { turn: turn.to_string(), ..Self::default() }
    }

    /// 接着回断了的那条：断之前用过的工具（日志里那一条的 data）也算数
    pub fn knew(&mut self, used: &Value) {
        if used["ok"] != false {
            self.called.insert(used["name"].as_str().unwrap_or("").to_string());
        }
        self.context += &format!("\n{}\n{}", texts(&used["arguments"]), texts(&used["result"]));
    }

    /// 接着写在 shown 后面。大脑存盘的比给出去的少几个字，它从存着的那里往下写时，接缝上的几个字会重一遍：去掉
    pub fn after(&mut self, shown: &str) {
        let skip = shown.chars().count().saturating_sub(400);
        self.seam = Some(shown.chars().skip(skip).collect());
    }

    /// 新写的几个字，去掉和接缝重的；还看不出来的先攒着（over：没有下文了）
    fn join(&mut self, piece: &str, over: bool) -> String {
        let Some(seam) = &self.seam else { return piece.to_string() };
        self.sought.push_str(piece);
        let ends = || seam.char_indices().map(|(at, _)| &seam[at..]);
        if !over && ends().any(|end| end.len() > self.sought.len() && end.starts_with(&self.sought)) {
            return String::new();
        }
        // 只重一个字的不算：「看」「看看」分不清
        let same = ends().find(|end| end.chars().count() > 1 && self.sought.starts_with(end)).map_or(0, str::len);
        self.seam = None;
        std::mem::take(&mut self.sought).split_off(same)
    }

    /// 这一轮写过字
    pub fn spoke(&self) -> bool {
        self.wrote
    }

    /// 又写了几个字
    pub fn text(&mut self, piece: &str, facts: &Facts) -> Given {
        self.wrote |= !piece.is_empty();
        let piece = self.join(piece, false);
        self.segment.push_str(&piece);
        if self.skip {
            return Given::default();
        }
        if self.opening {
            // 攒够这么多字才看得出
            if plain(&self.segment).len() < 24 {
                return Given::default();
            }
            self.opening = false;
            self.skip = repeats(&self.segment, &self.told);
            if !self.skip {
                self.held.push_str(&self.segment);
            }
        } else {
            self.held.push_str(&piece);
        }
        self.release(facts)
    }

    /// 这段写完了（去用工具、做完了）
    fn close(&mut self) {
        let rest = self.join("", true);
        self.segment.push_str(&rest);
        self.held.push_str(&rest);
        if self.segment.is_empty() {
            return;
        }
        let silent = matches!(plain(&self.segment).as_slice(), [] | ['不', '说']);
        if self.opening && !silent && !repeats(&self.segment, &self.told) {
            self.held.push_str(&self.segment);
        }
        if self.held.is_empty() {
            self.begun.clear();
        } else if !self.held.ends_with('\n') {
            self.held.push('\n');
        }
        if self.told.last().is_some_and(|told| !told.trim().is_empty()) {
            self.told.push(String::new());
        }
        self.segment.clear();
        self.skip = false;
        self.opening = !self.told.is_empty();
    }

    fn tell(&mut self, words: &str) {
        match self.told.last_mut() {
            Some(last) => last.push_str(words),
            None if words.is_empty() => {}
            None => self.told.push(words.to_string()),
        }
    }

    /// 从头一句一句放，到对不上的那句为止
    fn release(&mut self, facts: &Facts) -> Given {
        let mut text = String::new();
        while let Some((end, complete)) = sentence(&self.held).filter(|_| !self.stuck) {
            let whole = format!("{}{}", self.begun, &self.held[..end]);
            let wait = if complete { !self.claimed(&whole, facts).is_empty() } else { EARLY.iter().any(|early| self.held.contains(early)) };
            if wait {
                self.stuck = complete;
                break;
            }
            text.extend(self.held.drain(..end));
            self.begun = if complete { String::new() } else { whole };
        }
        self.tell(&text);
        Given { back: String::new(), text }
    }

    fn claimed(&self, sentence: &str, facts: &Facts) -> Vec<String> {
        unverified(sentence, &self.called, &self.context, facts)
    }

    /// 这一步写完了
    pub fn pause(&mut self, facts: &Facts) -> Given {
        self.close();
        self.release(facts)
    }

    /// 去用工具了
    pub fn tool(&mut self, arguments: &Value, facts: &Facts) -> Given {
        self.context += &format!("\n{}", texts(arguments));
        self.stuck = false;
        self.pause(facts)
    }

    /// 工具用完了：扣着的那句可能对得上了
    pub fn result(&mut self, name: &str, ok: bool, text: &str, facts: &Facts) -> Given {
        if ok {
            self.called.insert(name.split_once("__").map_or(name, |(_, action)| action).to_string());
            self.acted = true;
        }
        self.context += &format!("\n{text}");
        self.stuck = false;
        self.release(facts)
    }

    /// 对不上的去掉，别的都给
    fn sort_out(&mut self, facts: &Facts) -> Given {
        self.close();
        self.stuck = false;
        let mut given = Given::default();
        while let Some((end, _)) = sentence(&self.held) {
            let rest: String = self.held.drain(..end).collect();
            let begun = std::mem::take(&mut self.begun);
            let whole = format!("{begun}{rest}");
            let claims = self.claimed(&whole, facts);
            if claims.is_empty() {
                given.text.push_str(&rest);
                continue;
            }
            self.removed.push(whole.trim().to_string());
            for claim in claims {
                if !self.claims.contains(&claim) {
                    self.claims.push(claim);
                }
            }
            // 只有头一句可能给出去过前半
            if let Some(last) = self.told.iter_mut().rfind(|told| !told.is_empty()).filter(|told| told.ends_with(&begun)) {
                last.truncate(last.len() - begun.len());
                given.back = begun;
            }
        }
        self.tell(&given.text);
        self.opening = self.told.iter().any(|told| !told.trim().is_empty());
        given
    }

    /// 给出去多少了
    fn said(&self) -> usize {
        self.told.iter().map(|told| told.trim().len()).sum()
    }

    /// 编的短号；别的对不上的
    fn sorted(&self) -> (String, impl Iterator<Item = &str>) {
        let sessions: Vec<&str> = self.claims.iter().map(String::as_str).filter(|claim| claim.starts_with('#')).collect();
        (sessions.join("、"), self.claims.iter().map(String::as_str).filter(|claim| !claim.starts_with('#')))
    }

    /// 快做完了：能给的，还有要让它重来的那句（只重来一次）
    pub fn check(&mut self, facts: &Facts) -> (Given, Option<String>) {
        let given = self.sort_out(facts);
        if self.removed.is_empty() || self.retried.is_some() {
            return (given, None);
        }
        self.retried = Some(self.removed.len());
        (self.acted, self.spoken) = (false, self.said());
        let (sessions, others) = self.sorted();
        let mut reasons = Vec::new();
        if !sessions.is_empty() {
            reasons.push(format!("{sessions} 不在状态板上，这次也没有调用 create_session / send_to_session"));
        }
        reasons.extend(others.map(|claim| match claim {
            SESSION => "说开了会话，这次却没有调用 create_session".into(),
            QUIET_HOURS => "说设好了免打扰，这次却没有调用 set_quiet_hours，设置里也不是这个时段".into(),
            CHAT => "说发到了聊天工具 / 手机上，这次却没有往聊天工具发（用户在桌面端说话时 send_file、post_detail 要带 to_chat，发语音用 send_voice）".into(),
            path => format!("{path} 这台上没有、前面也没出现过"),
        }));
        let correction = format!(
            "（核对，用户看不到这条）你刚才说「{}」，但核对不上：{}——其实没做成，这几句没有发给用户。\
             现在：要做就直接调用工具真的做（派活用 create_session / send_to_session，设免打扰用 set_quiet_hours，发文件到手机上用 send_file 带 to_chat），\
             拿到结果再用一句话告诉用户（短号、路径照工具结果和用户的原话写，前面说过的话别重复）；说的是之前开好的会话就带上它的短号；\
             做不了就照实跟用户说没做成和原因。不要说「刚才已经做了」，也不要再编短号、路径。",
            self.removed.concat(),
            reasons.join("；")
        );
        (given, Some(correction))
    }

    /// 这一轮完了：剩下能给的。重来了还编的、没来得及重来的、重来了什么也没说没做的，照实补一句。
    /// whole：好好做完的（没停、没出错）
    pub fn finish(&mut self, whole: bool, facts: &Facts) -> Given {
        let mut given = self.sort_out(facts);
        let nothing = !self.acted && self.said() <= self.spoken;
        if !whole || self.removed.is_empty() || (self.retried == Some(self.removed.len()) && !nothing) {
            return given;
        }
        let (sessions, others) = self.sorted();
        let mut parts = Vec::new();
        if !sessions.is_empty() {
            parts.push(format!("刚才说的 {sessions} 其实没派出去"));
        }
        parts.extend(others.map(|claim| match claim {
            SESSION => "刚才说开了会话，其实没开".into(),
            QUIET_HOURS => "刚才说设好了免打扰，其实没设".into(),
            CHAT => "刚才说发到了手机 / 聊天工具上，其实没发过去".into(),
            path => format!("刚才说的 {path} 对不上（这台上没有）"),
        }));
        given.text += &format!("抱歉，{}。", parts.join("；"));
        given
    }
}

/// 参数里的字（路径在里面是原样的，不带 JSON 的转义）
pub fn texts(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Array(all) => all.iter().map(texts).collect::<Vec<_>>().join("\n"),
        Value::Object(all) => all.values().map(texts).collect::<Vec<_>>().join("\n"),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    struct Desk {
        quiet: (i64, i64),
        unsent: bool,
    }

    impl Desk {
        fn with<T>(&self, run: impl FnOnce(&Facts) -> T) -> T {
            run(&Facts {
                session: &|id| id == "#3f2a",
                quiet: &|| self.quiet,
                unsent: &|| self.unsent,
                before: &|| "以前说过 E:/old/a.txt 和 E:/tmp/w/notes.txt".into(),
            })
        }

        /// 一次写几个字；给出去的
        fn say(&self, sieve: &mut Sieve, words: &str) -> String {
            let letters: Vec<char> = words.chars().collect();
            letters.chunks(3).map(|piece| self.with(|facts| sieve.text(&piece.iter().collect::<String>(), facts)).text).collect()
        }

        fn bad(&self, sentence: &str) -> String {
            self.with(|facts| unverified(sentence, &HashSet::new(), "", facts)).join("|")
        }

        fn check(&self, sieve: &mut Sieve) -> (String, Option<String>) {
            let (given, correction) = self.with(|facts| sieve.check(facts));
            (given.text, correction)
        }

        fn finish(&self, sieve: &mut Sieve, whole: bool) -> String {
            self.with(|facts| sieve.finish(whole, facts)).text
        }

        fn tool(&self, sieve: &mut Sieve, name: &str, ok: bool) -> String {
            let before = self.with(|facts| sieve.tool(&json!({}), facts)).text;
            before + &self.with(|facts| sieve.result(name, ok, "", facts)).text
        }
    }

    const DESK: Desk = Desk { quiet: (0, 10), unsent: true };

    #[test]
    fn made_up_claims_are_found() {
        for (sentence, claim) in [
            ("已派本机 #d5e0 去 E 盘找 secret check 项目。", "#d5e0"),
            ("已派给本机 #删文件 去删。", "#删文件"),
            ("已开好会话，等它的结果。", SESSION),
            ("已为您设置免打扰时段：每天 22-7 点不会主动给您打电话。", QUIET_HOURS),
            ("晚上 22:00-08:00 不打扰你了。", QUIET_HOURS),
            ("已派 #2103 去打开。", "#2103"),
            ("两张图已发到 SChat 了。", CHAT),
            ("结果放到 Z:\\friday-no-such-dir\\out\\x.pdf 里了。", "Z:\\friday-no-such-dir\\out\\x.pdf"),
            ("在 /home/friday-no-such-user/my out/x.pdf 里。", "/home/friday-no-such-user/my"),
        ] {
            assert_eq!(DESK.bad(sentence), claim, "{sentence}");
        }
        for good in [
            "已经让 #3f2a 接着做了。",
            "已经让 #3f2a 合并 PR #1234 了。",
            "让它看 https://a.example/x#part-two 就行。",
            "第 #12 题开头那句。",
            "已让 #3f2a 把主色改成 #1e6fd9，字用 #fff。",
            "#3f2a 开了PR，关联 #1234。",
            "目前已打开的会话有 3 个。",
            "昨天开了 5 个会话，都做完了。",
            "不打算改 2-3 月的数据。",
            "2026-12-27 那次不打算发版。",
            "免打扰是 22:30-7:00，不打电话。",
            "之前开了会话的那个。",
            "要不要开个新会话？",
            "免打扰是每天 0 点到 10 点，这段时间不打电话。",
            "完整记录发到你桌面端聊天窗口了。",
            "还没发过去，要发到手机上吗？",
            "你说的 E:/tmp/w/notes.txt 我记下了；",
            "E:\\old\\a.txt里还有别的。",
            "地址是 https://a.example/home/x。",
        ] {
            assert_eq!(DESK.bad(good), "", "{good}");
        }
        assert_eq!(Desk { unsent: false, ..DESK }.bad("都发到你手机上了。"), "");
        assert_eq!(Desk { quiet: (0, 0), ..DESK }.bad("免打扰设好了，0 点到 10 点。"), QUIET_HOURS);
        let here = std::env::temp_dir();
        assert_eq!(DESK.bad(&format!("临时文件在 {}下面。", here.display())), "");
    }

    #[test]
    fn a_made_up_dispatch_is_held_and_done_again() {
        let mut sieve = Sieve::new("");
        // 对不上的那句和后面的先不给，前面的照给
        assert_eq!(DESK.say(&mut sieve, "好，我看看。已派本机 #d5e0 去找，做完告诉你。稍等。"), "好，我看看。");
        let (text, correction) = DESK.check(&mut sieve);
        assert_eq!(text, "稍等。\n");
        let correction = correction.unwrap();
        assert!(correction.contains("「已派本机 #d5e0 去找，做完告诉你。」") && correction.contains("#d5e0 不在状态板上"), "{correction}");
        // 重来：真的派了
        assert_eq!(DESK.tool(&mut sieve, "friday__create_session", true), "");
        assert_eq!(DESK.say(&mut sieve, "已派给 #3f2a 去找。"), "");
        assert_eq!(DESK.check(&mut sieve), ("已派给 #3f2a 去找。\n".into(), None));
        assert_eq!(DESK.finish(&mut sieve, true), "");
        assert_eq!(sieve.removed, ["已派本机 #d5e0 去找，做完告诉你。"]);
    }

    #[test]
    fn still_made_up_after_that_is_told_as_it_is() {
        let mut sieve = Sieve::new("");
        DESK.say(&mut sieve, "已派本机 #2103 去打开。");
        assert!(DESK.check(&mut sieve).1.is_some());
        assert_eq!(DESK.say(&mut sieve, "已开好会话，也派了 #9999。"), "");
        assert_eq!(DESK.check(&mut sieve), (String::new(), None));
        assert_eq!(DESK.finish(&mut sieve, true), "抱歉，刚才说的 #2103、#9999 其实没派出去。");
        // 重来了什么也没说：不能让用户什么都看不到
        let mut sieve = Sieve::new("");
        DESK.say(&mut sieve, "已开好会话。");
        assert!(DESK.check(&mut sieve).1.is_some());
        assert_eq!(DESK.finish(&mut sieve, true), "抱歉，刚才说开了会话，其实没开。");
        // 停下的不补
        let mut sieve = Sieve::new("");
        DESK.say(&mut sieve, "已派 #2103 去打开。");
        assert_eq!(DESK.finish(&mut sieve, false), "");
    }

    #[test]
    fn the_part_already_given_is_taken_back() {
        let mut sieve = Sieve::new("");
        assert_eq!(DESK.say(&mut sieve, "好。结果在 Z:/friday-no-such-dir/x.pdf 里。"), "好。结果在 ");
        let given = DESK.with(|facts| sieve.check(facts)).0;
        assert_eq!(given, Given { back: "结果在 ".into(), text: String::new() });
        assert_eq!(sieve.told, ["好。", ""]);
    }

    /// 重来时一个字没说、也没做：前面有一句真话也要补
    #[test]
    fn nothing_said_after_that_is_told_too() {
        let mut sieve = Sieve::new("");
        assert_eq!(DESK.say(&mut sieve, "好，我看看。已派 #d5e0 去找。"), "好，我看看。");
        assert!(DESK.check(&mut sieve).1.is_some());
        DESK.say(&mut sieve, "（不说）");
        assert_eq!(DESK.finish(&mut sieve, true), "抱歉，刚才说的 #d5e0 其实没派出去。");
    }

    /// 扣着的那句只核对一遍，用完工具再看
    #[test]
    fn a_held_sentence_is_looked_up_once() {
        let looked = std::cell::Cell::new(0);
        let before = || {
            looked.set(looked.get() + 1);
            String::new()
        };
        let facts = Facts { session: &|_| false, quiet: &|| (0, 0), unsent: &|| true, before: &before };
        let mut sieve = Sieve::new("");
        for piece in ["在 /home/friday-no-such-user/x.pdf 里。", "后面", "还有", "好多", "字。"] {
            sieve.text(piece, &facts);
        }
        assert_eq!(looked.get(), 1);
        let given = sieve.result("run_shell", true, "写到 /home/friday-no-such-user/x.pdf 了", &facts);
        assert_eq!(given.text, "在 /home/friday-no-such-user/x.pdf 里。后面还有好多字。");
    }

    #[test]
    fn a_new_answer_is_not_a_repeat() {
        for (told, now) in [
            ("我看一下跑完了没有。", "跑完了。"),
            ("现在有 3 个会话在跑。", "现在有 2 个会话在跑。"),
            ("现在有三个会话在跑。", "现在有两个会话在跑。"),
            ("登录页跑完了。", "支付页跑完了。"),
            ("测试跑过了，都通过了。", "测试跑过了，没通过。"),
        ] {
            assert!(!repeats(now, &[told.into()]), "{told} → {now}");
        }
        for (told, now) in [
            ("好的，已经派给 #3f2a 了。稍等。", "已经派给 #3f2a 了。"),
            ("我让 #3f2a 去改颜色了，改完告诉你。", "我让 #3f2a 去改颜色，改完了告诉你。"),
        ] {
            assert!(repeats(now, &[told.into()]), "{told} → {now}");
        }
    }

    #[test]
    fn what_a_tool_makes_true_is_let_through() {
        let mut sieve = Sieve::new("");
        assert_eq!(DESK.say(&mut sieve, "好了。开了会话"), "好了。");
        // 没开成的不算
        assert_eq!(DESK.tool(&mut sieve, "create_session", false), "");
        assert_eq!(DESK.tool(&mut sieve, "create_session", true), "开了会话\n");
    }

    #[test]
    fn the_same_words_after_a_tool_are_dropped() {
        let mut sieve = Sieve::new("");
        let first = "本机一共 6 个，都是空闲的，没有正在跑的。细节在下面。";
        assert_eq!(DESK.say(&mut sieve, first), first);
        assert_eq!(DESK.tool(&mut sieve, "post_detail", true), "");
        assert_eq!(DESK.say(&mut sieve, "本机一共 6 个会话，全是空闲的，没有在跑的。清单也在下面了。"), "");
        // 不一样的照给，短的等写完
        assert_eq!(DESK.tool(&mut sieve, "post_detail", true), "");
        assert_eq!(DESK.say(&mut sieve, "天气不错。"), "");
        assert_eq!(DESK.with(|facts| sieve.pause(facts)).text, "天气不错。\n");
        // 又说「（不说）」的不要
        assert_eq!(DESK.say(&mut sieve, "（不说）"), "");
        assert_eq!(DESK.finish(&mut sieve, true), "");
        // 头一段就是「（不说）」的照给（外面认得）
        let mut sieve = Sieve::new("");
        assert_eq!(DESK.say(&mut sieve, "（不说）"), "（不说）");
    }

    /// 接着写断了的那条：接缝上重的几个字去掉，不重的一个不少
    #[test]
    fn the_seam_is_not_said_twice() {
        let desk = Desk { quiet: (0, 0), unsent: false };
        let joined = |shown: &str, words: &str| {
            let mut sieve = Sieve::new("t2");
            sieve.after(shown);
            let said = desk.say(&mut sieve, words);
            assert_eq!(sieve.spoke(), !words.is_empty());
            format!("{said}{}", desk.finish(&mut sieve, true)).trim_end().to_string()
        };
        assert_eq!(joined("2. 重启服务", "启服务，看一眼日志。"), "，看一眼日志。");
        assert_eq!(joined("2. 重启服务", "，看一眼日志。"), "，看一眼日志。");
        assert_eq!(joined("2. 重启服务", "重启服务，看一眼日志。"), "，看一眼日志。");
        assert_eq!(joined("你看", "看就知道了。"), "看就知道了。");
        // 写了一半和接缝像、后来不一样的；只重了前半就没有下文的；正好写完接缝的
        assert_eq!(joined("重启服务", "重启一下。"), "重启一下。");
        assert_eq!(joined("重启服务", "重启"), "重启");
        assert_eq!(joined("重启服务", "启服务"), "");
        assert_eq!(joined("", "重启服务。"), "重启服务。");
    }
}
