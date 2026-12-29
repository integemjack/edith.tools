//! 终端里的命令成没成，只有 shell 自己知道：起它的时候带一小段，每条命令完了往临时文件里记一个退出码。
//! 人自己的配置照常读、一个字不改。不认识的 shell、配置里把提示符钩子整个换掉的没有，照旧只说跑完了。
//! 同桌面客户端的 codes.rs（本机的它自己记；改了两处一起改，各种配置的测试在那边）。

use std::path::{Path, PathBuf};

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
            let file = file.replace('\\', r"\\").replace('\'', r"\'");
            (None, own.into_iter().chain(["-C".into(), FISH.replace("@FILE@", &format!("'{file}'"))]).collect(), None)
        }
        "powershell" | "pwsh" => {
            use base64::Engine;
            let script: Vec<u8> = POWERSHELL
                .replace("@FILE@", &format!("'{}'", file.replace('\'', "''")))
                .encode_utf16()
                .flat_map(u16::to_le_bytes)
                .collect();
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
        std::fs::write(codes.0.join(name), script.replace("@FILE@", &quoted(&file))).ok()?;
    }
    Some(Kit { args, env, codes })
}

const ZSH: &str = r#"# EDITH 的终端：每条命令完了记一下退出码，好说它成没成。你自己的配置照常读
@BACK@
_edith_said() {
  { builtin print -r -- $? >> @FILE@ } 2>/dev/null
}
precmd_functions=(_edith_said $precmd_functions)
[[ ! -r ${ZDOTDIR-$HOME}/.zshenv ]] || source ${ZDOTDIR-$HOME}/.zshenv
"#;

/// 里面再开的 bash 不记（set -a 会把函数也传下去）
const BASH: &str = r#"# EDITH 的终端：每条命令完了记一下退出码，好说它成没成。你自己的配置照常读
@READ@
_edith_pid=$$
_edith_said() {
  local code=$?
  [ $$ != "$_edith_pid" ] || builtin echo $code >>@FILE@
  return $code
}
{ PROMPT_COMMAND="{ _edith_said; } 2>/dev/null"${PROMPT_COMMAND:+$'\n'$PROMPT_COMMAND}; } 2>/dev/null
"#;

const BASH_LOGIN: &str = r#"[ ! -r /etc/profile ] || . /etc/profile
if [ -r ~/.bash_profile ]; then . ~/.bash_profile
elif [ -r ~/.bash_login ]; then . ~/.bash_login
elif [ -r ~/.profile ]; then . ~/.profile
fi"#;

const FISH: &str = "function _edith_said --on-event fish_postexec; set -l code $status; test -w @FILE@; and echo $code >>@FILE@; end";

/// $? 说没成、退出码又是 0 的说不准：写个问号，当不知道
const POWERSHELL: &str = r#"$global:_edith_prompt = $function:prompt
function global:prompt {
  $ok = $global:?
  $code = if ($ok) { 0 } elseif ($global:LASTEXITCODE) { $global:LASTEXITCODE } else { '?' }
  Add-Content -LiteralPath @FILE@ -Value $code -ErrorAction Ignore
  if (!$ok) { Write-Error '-' -ErrorAction Ignore }
  & $global:_edith_prompt
}"#;
