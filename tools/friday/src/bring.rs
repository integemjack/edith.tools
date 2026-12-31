//! 从这台的 Friday 搬过来的另一半（`bring.list` / `bring.take`，参数都带 `data`、`assistant`：它的数据在哪、助手的数据在哪；`prefs`：它的设置，大脑读好的）：
//! 归这个工具管的定时任务、脚本工具、钩子、助手的设置、和助手聊过的、聊天工具、声纹、自己加的音色、装着的本地能力、内置钩子的开关、去哪下模型。对话、模型、记忆这些是大脑搬的（edith 的 src/friday.rs），
//! 两个目录也是大脑在 `import.list` 里说的。两边存法一样，照着放就行；Friday 那边只读，不改。
//!
//! 会自己动手的（定时任务、聊天工具）搬过来先停着：Friday 还开着的话，一件事会做两遍、两边抢同一个机器人的消息。

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use friday_core::secret_store::Vault;
use friday_core::{engines, script_tools};
use serde_json::{Map, Value, json};
use sha2::Digest;

use crate::{assistant, channels, hooks, learn, loops, plugins, powers, scripts, voice, voiceprint};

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
    /// 自己加的音色：那边的文件、名字
    Voice(PathBuf, String),
    /// 装着的本地能力：哪个、哪种平台包
    Power(String, String),
    /// 内置钩子（`hooks.setBuiltin` 的参数）
    Builtin(Value),
    /// 去哪下模型
    Source(Value),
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
const SETTINGS: [(&str, &str); 18] = [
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
    ("voicePatience", "停多久算说完"),
    ("voiceOnlyEnrolled", "只回应你的声音"),
    ("voiceprintStrictness", "声纹认得多严"),
    ("speakNotices", "主动说的念不念"),
    ("approveFromChannels", "在聊天工具里批准"),
    ("brainApproves", "它自己批准"),
    ("fullFromChannels", "从聊天工具开全权会话"),
];

/// 和它说话的几样：Friday 记在自己的设置里，这边在助手的设置里
const VOICE: [(&str, &str); 4] = [
    ("voiceMode.patience", "voicePatience"),
    ("voiceMode.onlyEnrolled", "voiceOnlyEnrolled"),
    ("voiceMode.voiceprintStrictness", "voiceprintStrictness"),
    ("voiceMode.speakNotices", "speakNotices"),
];

/// 这台的 Friday 数据在哪（同大脑的 friday.rs）：FRIDAY_DATA_DIR；设置里换过位置的（默认位置的 storage.json 记着）；默认的
fn home() -> Option<PathBuf> {
    match std::env::var_os("FRIDAY_DATA_DIR").filter(|dir| !dir.is_empty()) {
        Some(dir) => Some(dir.into()),
        None => crate::commands::friday_data_dir(),
    }
}

/// 用户没点就自己去看的：桌面、文稿、下载、iCloud 里的不碰（macOS 会弹窗问）
fn open(dir: PathBuf) -> Option<PathBuf> {
    let user = crate::user_home();
    let asks = ["Desktop", "Documents", "Downloads", "Library/Mobile Documents"].iter().any(|name| dir.starts_with(user.join(name)));
    (!(cfg!(target_os = "macos") && asks) && dir.is_dir()).then_some(dir)
}

/// 它的本地能力装在哪：换过存放位置的在数据目录旁边，没换的在数据目录里，Windows 上在 LOCALAPPDATA 里
fn powers_beside(data: &Path) -> impl Iterator<Item = PathBuf> {
    let moved = data.ends_with("Data").then(|| data.with_file_name("Powers"));
    let base = |key: &str| std::env::var_os(key).filter(|_| cfg!(windows)).map(|base| Path::new(&base).join("Friday"));
    let local = base("LOCALAPPDATA").filter(|_| base("APPDATA").is_some_and(|usual| usual == data));
    [moved, Some(data.join("Powers")), local.map(|dir| dir.join("Powers"))].into_iter().flatten()
}

/// 装本地能力时先看它那份（powers.rs）
pub fn powers_dir() -> Option<PathBuf> {
    let home = home()?;
    let moved = text(&crate::read_json_file(&home.join("storage.json")), "root").to_string();
    let found = if moved.is_empty() { powers_beside(&home).find_map(open) } else { open(Path::new(&moved).join("Powers")) };
    found.filter(|dir| *dir != powers::root())
}

/// 它的模型文件夹（设置里选的；换过存放位置的是那里的 Models）：和默认缓存一样，里面下好的这边直接用
pub fn models_dir() -> Option<PathBuf> {
    let storage = crate::read_json_file(&home()?.join("storage.json"));
    let (chosen, root) = (text(&storage, "models"), text(&storage, "root"));
    let dir = if chosen.is_empty() { (!root.is_empty()).then(|| Path::new(root).join("Models"))? } else { PathBuf::from(chosen) };
    open(dir)
}

struct Friday {
    data: PathBuf,
    assistant: PathBuf,
    prefs: Value,
}

impl Friday {
    fn read(&self, name: &str) -> Value {
        crate::read_json_file(&self.data.join(name))
    }

    /// 它自己加的音色：名字、文件
    fn voices(&self) -> Vec<(String, PathBuf)> {
        let powers = powers_beside(&self.data).find(|dir| dir.is_dir());
        let files = powers.and_then(|dir| std::fs::read_dir(dir.join("voice/models/user-voices")).ok()).into_iter().flatten().flatten();
        let mut all: Vec<_> = files
            .filter_map(|file| {
                let name = file.file_name().to_string_lossy().strip_suffix(".gguf")?.to_string();
                (!name.is_empty() && !name.starts_with('.')).then(|| (name, file.path()))
            })
            .collect();
        all.sort();
        all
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

    fn has_voice(&self, name: &str) -> bool {
        powers::keeps_voice(name) || self.voices().iter().any(|(voice, _)| voice == name)
    }

    /// 助手的设置里和这边不一样的。开关不带：两边都开着会抢同一个机器人
    fn settings(&self) -> Map<String, Value> {
        let mut theirs = crate::read_json_file(&self.assistant.join("settings.json")).as_object().cloned().unwrap_or_default();
        let (ours, usual, engines) = (assistant::config(), assistant::defaults(), self.engines());
        for (key, here) in VOICE {
            let value = &self.prefs[key];
            let fits = value.is_boolean() || value.as_i64().is_some_and(|value| (0..3).contains(&value));
            if fits && value.is_boolean() == usual[here].is_boolean() && *value != usual[here] {
                theirs.insert(here.into(), value.clone());
            }
        }
        let mut new = Map::new();
        for (key, value) in theirs.iter().filter(|(key, _)| *key != "enabled") {
            let value = match value.as_str() {
                Some(id) if key.ends_with("EngineID") => json!(engines.get(id).filter(|id| !id.is_empty())),
                // 这边没有、那边也找不到文件的音色
                Some(voice) if key == "voice" && !voice.is_empty() && !self.has_voice(voice) => continue,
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

    /// 内置钩子、去哪下模型：它改过、和这边不一样的
    fn switches(&self) -> Vec<One> {
        let (ours, engines) = (crate::read_json_file(&crate::serve_dir().join("settings.json")), self.engines());
        let mut all = Vec::new();
        for (key, name) in [("catalog", "会话第一条消息附记忆和技能的目录"), ("organize", "做完一轮整理记忆和经验")]
        {
            let off = self.prefs[format!("builtinHook.{key}")] == false && learn::hook_enabled(key);
            let now = text(&ours["builtinHooks"], "organizeModel");
            let model = self.prefs[format!("builtinHook.{key}.model")].as_str().and_then(|id| engines.get(id));
            let model = model.filter(|id| key == "organize" && !id.is_empty() && *id != now);
            let about: Vec<&str> = [off.then_some("关掉"), model.map(|_| "用选好的模型")].into_iter().flatten().collect();
            if !about.is_empty() {
                let what = What::Builtin(json!({ "key": key, "enabled": off.then_some(false), "model": model }));
                all.push(One { careful: model.is_some() && !now.is_empty(), ..One::new("setting", key, name, about.join("、"), what) });
            }
        }
        // 不是它就是默认的魔搭
        let from = json!("huggingFace");
        if self.prefs["downloadSource"] == from && ours["downloadSource"] != from {
            all.push(One::new("setting", "downloadSource", "去哪下模型", "Hugging Face".into(), What::Source(from)));
        }
        all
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
        all.extend(self.switches());
        for (id, title, target, about) in powers::lent() {
            all.push(One::new("power", &id, &title, about, What::Power(id.clone(), target)));
        }
        // 排在助手的设置前面：设置里选的那个音色先搬到
        for (name, file) in self.voices().into_iter().filter(|(name, _)| !powers::keeps_voice(name)) {
            all.push(One::new("voice", &name, &name, "自己加的音色".into(), What::Voice(file, name.clone())));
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
                let mut settings = settings.clone();
                // 那个音色没一起搬来
                if settings.get("voice").and_then(Value::as_str).is_some_and(|voice| !voice.is_empty() && !powers::keeps_voice(voice)) {
                    settings.remove("voice");
                }
                assistant::adopt(&settings);
                Ok(())
            }
            What::Journal => assistant::adopt_journal(&self.assistant),
            What::Channel(channel, token) => {
                channels::adopt(channel, token);
                Ok(())
            }
            What::Voiceprint(print) => {
                voiceprint::adopt(print)?;
                voice::voiceprint_changed();
                Ok(())
            }
            What::Voice(file, name) => powers::adopt_voice(file, name),
            // 在后台装：它有的直接用，缺的才下（设置 › 能力里看得到装到哪了）
            What::Power(id, target) => {
                powers::install(id, target);
                Ok(())
            }
            What::Builtin(params) => learn::set_builtin(params).map_err(|(_, error)| error),
            What::Source(from) => {
                crate::update_serve_settings(|settings| drop(settings.insert("downloadSource".into(), from.clone())));
                Ok(())
            }
        }
    }
}

pub fn request(method: &str, params: &Value) -> crate::Reply {
    let dir = |key: &str| Path::new(text(params, key)).to_path_buf();
    let friday = Friday { data: dir("data"), assistant: dir("assistant"), prefs: params["prefs"].clone() };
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
