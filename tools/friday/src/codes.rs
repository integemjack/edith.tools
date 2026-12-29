//! 终端里的命令成没成、人打的整行是什么，只有 shell 自己知道：起它的时候带一小段，打了一行记下这一行，完了记一个退出码，
//! 都在临时文件里。人自己的配置照常读、一个字不改。不认识的 shell、配置里把提示符钩子整个换掉的没有，照旧只说跑完了、
//! 写看到的那个进程；老的 bash（4.4 以前，macOS 自带的）只有退出码。
//! 同桌面客户端的 codes.rs（本机的它自己记；改了两处一起改，各种配置的测试在那边）。

use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::typed::Typed;

/// 停在提示符上是 Some(None)
pub type On = Option<Option<SystemTime>>;

/// 一个终端的：放在自己的临时目录里，关了就删
pub struct Codes(PathBuf);

/// 起这个 shell 要带的
pub struct Kit {
    pub args: Vec<String>,
    pub env: Option<(String, String)>,
    pub codes: Codes,
}

impl Codes {
    fn file(&self) -> PathBuf {
        self.0.join("codes")
    }

    /// 记到哪了
    pub fn len(&self) -> u64 {
        self.file().metadata().map_or(0, |m| m.len())
    }

    /// 从 at 往后头一个
    pub fn after(&self, at: u64) -> Option<i32> {
        std::fs::read_to_string(self.file()).ok()?.get(at as usize..)?.lines().next()?.trim().parse().ok()
    }

    /// 停没停在提示符上：打了还没跑完的，是什么时候打的。外面看得出来的 shell 不说（None）
    pub fn on(&self) -> On {
        let on = std::fs::read(self.0.join("on")).ok()?;
        Some((!on.is_empty()).then(|| self.0.join("typed").metadata().ok()?.modified().ok()).flatten())
    }

    /// 刚打的那一行：since（Unix 秒）以后打的才算。早就打了的是别的命令：shell 换成别的了，没人再记
    pub fn line(&self, since: i64) -> Option<Typed> {
        let path = self.0.join("typed");
        let at = path.metadata().ok()?.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?;
        // 差一两秒是取整的
        if (at.as_secs() as i64) < since - 1 {
            return None;
        }
        let mut text = Vec::new();
        std::fs::File::open(path).ok()?.take(4096).read_to_end(&mut text).ok()?;
        let text = String::from_utf8_lossy(&text);
        if !self.0.join("before").exists() {
            return Typed::of(&text, true);
        }
        // bash 说的是历史里最后一条（「  12  make」）。带问号的和打之前一样：是又打了一遍，还是没记上，分不出来
        let line = text.trim_start_matches('?');
        let said = line.trim_start().trim_start_matches(|c: char| c.is_ascii_digit());
        Typed::of(said.get(2..)?, line.len() == text.len())
    }
}

impl Drop for Codes {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// login：当登录 shell 起
pub fn kit(program: &str, login: bool) -> Option<Kit> {
    make(program, login, std::env::var("ZDOTDIR").ok())
}

/// was：原来就有的 ZDOTDIR
fn make(program: &str, login: bool, was: Option<String>) -> Option<Kit> {
    let name = Path::new(program).file_stem()?.to_str()?.to_lowercase();
    let codes = Codes(std::env::temp_dir().join(format!("edith-shell-{}", uuid::Uuid::new_v4().simple())));
    let dir = codes.0.to_str()?.to_string();
    let file = codes.file().to_str()?.to_string();
    let typed = codes.0.join("typed").to_str()?.to_string();
    let before = codes.0.join("before").to_str()?.to_string();
    let on = codes.0.join("on").to_str()?.to_string();
    let quoted = |text: &str| format!("'{}'", text.replace('\'', r"'\''"));
    let own = login.then(|| "-l".to_string());
    let (script, args, env) = match name.as_str() {
        "zsh" => {
            // 它先读 ZDOTDIR 里的：读我们的，那里再换回原来的
            let back = was.map_or("unset ZDOTDIR".into(), |was| format!("export ZDOTDIR={}", quoted(&was)));
            (Some((".zshenv", ZSH.replace("@BACK@", &back))), own.into_iter().collect(), Some(("ZDOTDIR".to_string(), dir)))
        }
        "bash" => {
            // 登录的不看 --rcfile：照它登录时的顺序自己读
            let read = if login { BASH_LOGIN } else { "[ ! -r ~/.bashrc ] || . ~/.bashrc" };
            (Some(("bashrc", BASH.replace("@READ@", read))), vec!["--rcfile".into(), format!("{dir}/bashrc")], None)
        }
        "fish" => {
            let quoted = |text: &str| format!("'{}'", text.replace('\\', r"\\").replace('\'', r"\'"));
            (
                None,
                own.into_iter().chain(["-C".into(), FISH.replace("@FILE@", &quoted(&file)).replace("@TYPED@", &quoted(&typed))]).collect(),
                None,
            )
        }
        "powershell" | "pwsh" => {
            use base64::Engine;
            let quoted = |text: &str| format!("'{}'", text.replace('\'', "''"));
            let script = POWERSHELL.replace("@FILE@", &quoted(&file)).replace("@TYPED@", &quoted(&typed)).replace("@ON@", &quoted(&on));
            let script: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
            let script = base64::engine::general_purpose::STANDARD.encode(script);
            (None, ["-NoLogo", "-NoExit", "-EncodedCommand", &script].map(str::to_string).to_vec(), None)
        }
        _ => return None,
    };
    #[cfg_attr(windows, allow(unused_mut))]
    let mut maker = std::fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut maker, 0o700);
    maker.create(&codes.0).ok()?;
    std::fs::write(codes.file(), "").ok()?;
    if let Some((name, script)) = script {
        std::fs::write(
            codes.0.join(name),
            script.replace("@FILE@", &quoted(&file)).replace("@TYPED@", &quoted(&typed)).replace("@BEFORE@", &quoted(&before)),
        )
        .ok()?;
    }
    Some(Kit { args, env, codes })
}

const ZSH: &str = r#"# EDITH 的终端：打了一行记下是什么，完了记下退出码，好说哪条成没成。你自己的配置照常读
@BACK@
_edith_said() {
  { builtin print -r -- $? >> @FILE@ } 2>/dev/null
}
_edith_typed() {
  { builtin print -rn -- "${1##[[:space:]]*}" >| @TYPED@ } 2>/dev/null
}
precmd_functions=(_edith_said $precmd_functions)
preexec_functions=(_edith_typed $preexec_functions)
[[ ! -r ${ZDOTDIR-$HOME}/.zshenv ]] || source ${ZDOTDIR-$HOME}/.zshenv
"#;

/// 里面再开的 bash 不记（set -a 会把函数也传下去）。PS0 是打了一行、还没跑的时候
const BASH: &str = r#"# EDITH 的终端：打了一行记下是什么，完了记下退出码，好说哪条成没成。你自己的配置照常读
@READ@
_edith_pid=$$
_edith_said() {
  local code=$?
  [ $$ != "$_edith_pid" ] || { builtin echo $code >>@FILE@; HISTTIMEFORMAT= builtin history 1 >|@BEFORE@; }
  return $code
}
_edith_typed() {
  [ $$ = "$_edith_pid" ] || return
  local line=$(HISTTIMEFORMAT= builtin history 1)
  [ "$line" != "$(<@BEFORE@)" ] || line=?$line
  builtin printf %s "$line" >|@TYPED@
}
{ PS0='$({ _edith_typed; } 2>/dev/null)'${PS0-}; } 2>/dev/null
{ PROMPT_COMMAND="{ _edith_said; } 2>/dev/null"${PROMPT_COMMAND:+$'\n'$PROMPT_COMMAND}; } 2>/dev/null
"#;

const BASH_LOGIN: &str = r#"[ ! -r /etc/profile ] || . /etc/profile
if [ -r ~/.bash_profile ]; then . ~/.bash_profile
elif [ -r ~/.bash_login ]; then . ~/.bash_login
elif [ -r ~/.profile ]; then . ~/.profile
fi"#;

const FISH: &str = "function _edith_said --on-event fish_postexec; set -l code $status; test -w @FILE@; and echo $code >>@FILE@; end
function _edith_typed --on-event fish_preexec; test -w @FILE@; and string match -rv '^\\s' -- \"$argv[1]\" >@TYPED@; end";

/// $? 说没成、退出码又是 0 的说不准：写个问号，当不知道。用别名接在 prompt、读一行的那个函数前面：配置重读一遍、
/// PSReadLine 重新载入会把同名的函数换掉，换不掉别名。Windows 上从外面看不出停没停在提示符上，它自己说：on 是空的在等人打字，
/// 有字在跑；没有这个文件（没有 PSReadLine）说不出来，照旧看它有没有子进程
const POWERSHELL: &str = r#"function global:_edith_prompt {
  $ok = $global:?
  $code = if ($ok) { 0 } elseif ($global:LASTEXITCODE) { $global:LASTEXITCODE } else { '?' }
  try { [IO.File]::Delete(@ON@) } catch {}
  Add-Content -LiteralPath @FILE@ -Value $code -ErrorAction Ignore
  if (!$ok) { Write-Error '-' -ErrorAction Ignore }
  & $function:prompt
}
Set-Alias prompt _edith_prompt -Scope Global
if ($function:PSConsoleHostReadLine) {
  function global:_edith_read {
    $ok = $global:?
    if (!$function:PSConsoleHostReadLine) { return }
    try { [IO.File]::WriteAllText(@ON@, '') } catch {}
    if (!$ok) { Write-Error '-' -ErrorAction Ignore }
    $line = & $function:PSConsoleHostReadLine
    try { [IO.File]::WriteAllText(@TYPED@, $line); [IO.File]::WriteAllText(@ON@, '1') } catch {}
    $line
  }
  Set-Alias PSConsoleHostReadLine _edith_read -Scope Global
}"#;
