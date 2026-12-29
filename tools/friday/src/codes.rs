//! 终端里的命令成没成、人打的整行是什么，只有 shell 自己知道：起它的时候带一小段，打了一行记下这一行，完了记一个退出码，
//! 都在临时文件里。人自己的配置照常读、一个字不改。不认识的 shell、配置里把提示符钩子整个换掉的没有，照旧只说跑完了、
//! 写看到的那个进程；老的 bash（4.4 以前，macOS 自带的）只有退出码。
//! 放到后台的跑完时 shell 停在提示符上，不会自己来记：给它发一个本来谁都不理的信号（SIGURG），听见了才记。
//! 同桌面客户端的 codes.rs（本机的它自己记；改了两处一起改，各种配置的测试在那边）。

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use crate::typed::Typed;

/// 停在提示符上是 Some(None)
pub type On = Option<Option<SystemTime>>;

/// 临时目录叫什么开头
const NAME: &str = "edith-shell-";

/// 一个终端的：放在自己的临时目录里，关了就删。开着的时候锁着里面的 held：程序怎么没的锁都会松，别的看得出这个目录没人要了
pub struct Codes(PathBuf, Option<File>);

/// 起这个 shell 要带的
pub struct Kit {
    pub args: Vec<String>,
    pub env: Option<(String, String)>,
    pub codes: Codes,
}

impl Codes {
    /// 先锁好再放 codes：有 codes 又锁得上的才是没人要的
    fn new(temp: &Path, id: &str) -> Option<Codes> {
        let mut codes = Codes(temp.join(format!("{NAME}{id}")), None);
        #[cfg_attr(windows, allow(unused_mut))]
        let mut maker = std::fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut maker, 0o700);
        maker.create(&codes.0).ok()?;
        let held = codes.0.join("held");
        // 有的网络盘不会锁：当没有
        match File::create(&held).and_then(|f| f.lock().map(|()| f)) {
            Ok(f) => codes.1 = Some(f),
            Err(_) => _ = std::fs::remove_file(held),
        }
        // 有的 shell 只肯往已经有的文件后面接
        ["apart", "codes"].iter().try_for_each(|name| std::fs::write(codes.0.join(name), "")).ok()?;
        Some(codes)
    }

    fn file(&self) -> PathBuf {
        self.0.join("codes")
    }

    /// 删掉。Windows 上 shell 还没走干净时，它开着的文件删不掉、也还会往里写：过一会儿再删
    pub fn clear(&self, times: u32) -> bool {
        gone(&self.0, times)
    }

    /// 记到哪了
    pub fn len(&self) -> u64 {
        self.file().metadata().map_or(0, |m| m.len())
    }

    /// 放到后台的这一组最后那个进程：管道成没成看它。每停到提示符上一回，shell 列一遍
    pub fn last(&self, group: u32) -> Option<i64> {
        last(&std::fs::read_to_string(self.0.join("jobs")).ok()?, group)
    }

    /// 要问的是这几个；写好了再发信号
    pub fn ask(&self, all: &[i64]) {
        let _ = std::fs::write(self.0.join("ask"), all.iter().map(|key| format!("{key}\n")).collect::<String>());
    }

    /// 放到后台的这个成没成：还没说是 None，说了可是说不准是 Some(None)
    pub fn apart(&self, key: i64) -> Option<Option<i32>> {
        apart(&std::fs::read_to_string(self.0.join("apart")).ok()?, key, cfg!(windows))
    }

    /// 是 bash：4.3 以后的停在提示符上时，光收到 SIGURG 不当场理会
    pub fn drowsy(&self) -> bool {
        self.0.join("bashrc").exists()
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
        self.1 = None;
        if !self.clear(1) {
            let dir = self.0.clone();
            std::thread::spawn(move || gone(&dir, 100));
        }
    }
}

/// jobs 里这一组最后那个进程。zsh、fish：「running:+:12=done:13=running」；bash：「[1]+ 12 Running  make」，管道里后面的各占一行
fn last(jobs: &str, group: u32) -> Option<i64> {
    let mut all: Vec<Vec<i64>> = Vec::new();
    let first = |text: &str| text.split_whitespace().next()?.parse().ok();
    for line in jobs.lines() {
        if let Some((_, rest)) = line.strip_prefix('[').and_then(|l| l.split_once(']')) {
            all.push(first(rest.trim_start_matches(['+', '-'])).into_iter().collect());
        } else if line.starts_with(' ') {
            all.last_mut()?.extend(first(line));
        } else {
            all.push(line.split(':').skip(2).filter_map(|p| p.split_once('=')?.0.parse().ok()).collect());
        }
    }
    all.into_iter().find(|job| job.first() == Some(&(group as i64)))?.pop()
}

/// 一行一个：哪个进程、退出码；后面还有话的是 shell 也不知道。near：PowerShell 记的不是哪个进程，是什么时候起的（毫秒），
/// 进程紧跟着就起来，下一个还没起；每回整个重写，头一行是写的时候（那时还没起的不在里面），还在跑的写「-」
fn apart(said: &str, key: i64, near: bool) -> Option<Option<i32>> {
    let mut all =
        said.lines().filter_map(|line| line.split_once(' ')).filter_map(|(at, code)| Some((at.parse::<i64>().ok()?, code.trim_end())));
    let code = if near {
        all.next().filter(|(at, _)| *at >= key)?;
        all.filter(|(began, _)| *began <= key + 20).max_by_key(|(began, _)| *began)?.1
    } else {
        all.rfind(|(pid, _)| *pid == key)?.1
    };
    (code != "-").then(|| code.parse().ok())
}

/// 最多试几回，每回隔 50 毫秒
fn gone(dir: &Path, times: u32) -> bool {
    (0..times).any(|n| {
        if n > 0 {
            std::thread::sleep(Duration::from_millis(50));
        }
        std::fs::remove_dir_all(dir).is_ok() || !dir.exists()
    })
}

/// 上次闪退、被强行结束、关机时没来得及删的：里面有终端里最后打的那一行原文
pub fn sweep() {
    std::thread::spawn(|| sweep_in(&std::env::temp_dir()));
}

fn sweep_in(temp: &Path) {
    let ours = |e: &std::fs::DirEntry| e.file_name().to_str().is_some_and(|n| n.starts_with(NAME));
    for dir in std::fs::read_dir(temp).into_iter().flatten().flatten().filter(ours).map(|e| e.path()) {
        if own(&dir) && left(&dir) {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

/// 是目录（不是指到别处的），是自己的：Linux 上 /tmp 大家一起用
fn own(dir: &Path) -> bool {
    dir.symlink_metadata().is_ok_and(|m| {
        #[cfg(unix)]
        let mine = std::os::unix::fs::MetadataExt::uid(&m) == unsafe { libc::geteuid() };
        #[cfg(windows)]
        let mine = true;
        mine && m.is_dir()
    })
}

/// 没人要了：锁得上。老版本的没有锁，刚建的还没锁上，说不准：一星期没动过才算
fn left(dir: &Path) -> bool {
    match File::options().write(true).open(dir.join("held")) {
        Ok(held) if dir.join("codes").exists() => held.try_lock().is_ok(),
        _ => {
            let old = |m: std::io::Result<std::fs::Metadata>| {
                m.and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|t| t > Duration::from_secs(7 * 86400)))
            };
            old(dir.metadata()) && std::fs::read_dir(dir).is_ok_and(|mut all| all.all(|e| old(e.and_then(|e| e.metadata()))))
        }
    }
}

/// login：当登录 shell 起
pub fn kit(program: &str, login: bool) -> Option<Kit> {
    make(program, login, std::env::var("ZDOTDIR").ok())
}

/// was：原来就有的 ZDOTDIR
fn make(program: &str, login: bool, was: Option<String>) -> Option<Kit> {
    let name = Path::new(program).file_stem()?.to_str()?.to_lowercase();
    let (temp, id) = (std::env::temp_dir(), uuid::Uuid::new_v4().simple().to_string());
    let dir = temp.join(format!("{NAME}{id}")).to_str()?.to_string();
    // 我们的那段里 @CODES@ 这样的是哪个文件
    let fill = |script: &str, quoted: &dyn Fn(&str) -> String| {
        let put = |script: String, name: &str| {
            script.replace(&format!("@{}@", name.to_uppercase()), &quoted(&format!("{dir}{}{name}", std::path::MAIN_SEPARATOR)))
        };
        ["codes", "typed", "before", "on", "jobs", "ask", "apart"].into_iter().fold(script.to_string(), put)
    };
    let quoted = |text: &str| format!("'{}'", text.replace('\'', r"'\''"));
    let own = login.then(|| "-l".to_string());
    let (script, args, env) = match name.as_str() {
        "zsh" => {
            // 它先读 ZDOTDIR 里的：读我们的，那里再换回原来的
            let back = was.map_or("unset ZDOTDIR".into(), |was| format!("export ZDOTDIR={}", quoted(&was)));
            (
                Some((".zshenv", fill(&ZSH.replace("@BACK@", &back), &quoted))),
                own.into_iter().collect(),
                Some(("ZDOTDIR".to_string(), dir.clone())),
            )
        }
        "bash" => {
            // 登录的不看 --rcfile：照它登录时的顺序自己读
            let read = if login { BASH_LOGIN } else { "[ ! -r ~/.bashrc ] || . ~/.bashrc" };
            (Some(("bashrc", fill(&BASH.replace("@READ@", read), &quoted))), vec!["--rcfile".into(), format!("{dir}/bashrc")], None)
        }
        "fish" => {
            let quoted = |text: &str| format!("'{}'", text.replace('\\', r"\\").replace('\'', r"\'"));
            (None, own.into_iter().chain(["-C".into(), fill(FISH, &quoted)]).collect(), None)
        }
        "powershell" | "pwsh" => {
            use base64::Engine;
            let quoted = |text: &str| format!("'{}'", text.replace('\'', "''"));
            let script: Vec<u8> = fill(POWERSHELL, &quoted).encode_utf16().flat_map(u16::to_le_bytes).collect();
            let script = base64::engine::general_purpose::STANDARD.encode(script);
            (None, ["-NoLogo", "-NoExit", "-EncodedCommand", &script].map(str::to_string).to_vec(), None)
        }
        _ => return None,
    };
    let codes = Codes::new(&temp, &id)?;
    if let Some((name, script)) = script {
        std::fs::write(codes.0.join(name), script).ok()?;
    }
    Some(Kit { args, env, codes })
}

const ZSH: &str = r#"# EDITH 的终端：打了一行记下是什么，完了记下退出码，好说哪条成没成。你自己的配置照常读
@BACK@
_edith_said() {
  { builtin print -r -- $? >> @CODES@; builtin print -rl -- "${(@v)jobstates}" >| @JOBS@ } 2>/dev/null
}
_edith_typed() {
  { builtin print -rn -- "${1##[[:space:]]*}" >| @TYPED@ } 2>/dev/null
}
# 问放到后台的成没成。在里面一层问：问过一次就没了，你自己的 wait 还要用
_edith_asked() {
  setopt localoptions no_xtrace
  local p s c
  while builtin read -r p; do
    s=$(builtin wait $p 2>&1) && c=0 || c=$?
    builtin print -r -- "$p $c$s"
  done < @ASK@ >> @APART@
}
trap '{ _edith_asked } 2>/dev/null' URG
precmd_functions=(_edith_said $precmd_functions)
preexec_functions=(_edith_typed $preexec_functions)
[[ ! -r ${ZDOTDIR-$HOME}/.zshenv ]] || source ${ZDOTDIR-$HOME}/.zshenv
"#;

/// 里面再开的 bash 不记（set -a 会把函数也传下去）。PS0 是打了一行、还没跑的时候。
/// 问放到后台的那句（URG）里只有定义函数、没有命令：有命令就会惊动人自己的 DEBUG 陷阱。4.3 以后的停在提示符上时，
/// 要 readline 自己也管的信号（WINCH）才叫得醒它，还得有人接：有放到后台的时候接一下，什么也不做。
/// 有人接了，拖窗口就会打断 wait，所以 wait 的时候不接
const BASH: &str = r#"# EDITH 的终端：打了一行记下是什么，完了记下退出码，好说哪条成没成。你自己的配置照常读
@READ@
_edith_pid=$$ _edith_ask=@ASK@ _edith_apart=@APART@
_edith_said() {
  local code=$?
  [ $$ != "$_edith_pid" ] || {
    builtin echo $code >>@CODES@; HISTTIMEFORMAT= builtin history 1 >|@BEFORE@
    builtin jobs -p >|@JOBS@
    [ ! -s @JOBS@ ] || {
      builtin echo "$(builtin jobs -l)" >|@JOBS@
      [ $BASH_VERSINFO -lt 4 ] || [ -n "$(builtin trap -p WINCH)" ] || builtin trap '_edith_none() { :; }' WINCH
    }
  }
  return $code
}
[ $BASH_VERSINFO -lt 4 ] || [ "$(builtin type -t wait)" != builtin ] || function wait {
  [[ $$ != "$_edith_pid" || $(builtin trap -p WINCH) != *_edith_none* ]] || builtin trap - WINCH
  builtin wait "$@"
}
builtin trap '{ _edith_none() { :; }; } 2>/dev/null <<<"$({ set +x; } 2>/dev/null
  while builtin read -r p; do s=$(builtin wait "$p" 2>&1) && c=0 || c=$?; builtin echo "$p $c$s"; done <"$_edith_ask" >>"$_edith_apart")"' URG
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

/// 放到后台的，最后那个进程完了它会说一声，不用问。没等到我们听就完了的（管道里前面的还在跑）漏了：整个完了再听一回，它马上就说
const FISH: &str = "function _edith_hear
  function _edith_over_$argv[1] --on-process-exit $argv[1]
    functions -e _edith_over_$argv[2]
    test -w @CODES@; and echo $argv[2..3] >>@APART@
  end
end
function _edith_said --on-event fish_postexec
  set -l code $status
  test -w @CODES@; or return
  echo $code >>@CODES@
  set -l all
  for g in (jobs -g)
    set -l p (jobs -p $g)
    set -a all ::(string join =: $p)=
    functions -q _edith_end_$p[-1]; and continue
    _edith_hear $p[-1]
    function _edith_end_$p[-1] --on-job-exit $p[-1] --inherit-variable p
      functions -e _edith_end_$p[-1]
      functions -q _edith_over_$p[-1]; and _edith_hear $p[-1]
    end
  end
  printf '%s\\n' $all >@JOBS@
end
function _edith_typed --on-event fish_preexec; test -w @CODES@; and string match -rv '^\\s' -- \"$argv[1]\" >@TYPED@; end";

/// $? 说没成、退出码又是 0 的说不准：写个问号，当不知道。用别名接在 prompt、读一行的那个函数前面：配置重读一遍、
/// PSReadLine 重新载入会把同名的函数换掉，换不掉别名。Windows 上从外面看不出停没停在提示符上，它自己说：on 是空的在等人打字，
/// 有字在跑；没有这个文件（没有 PSReadLine）说不出来，照旧看它有没有子进程。
/// Start-Job 的没做成（Failed）才说得准；做完了的里头那条命令成没成它也不知道，写问号。停在提示符上时它自己说变了没有
/// （不用 OnIdle：打了一半字的时候新的 PSReadLine 不给）
const POWERSHELL: &str = r#"function global:_edith_prompt {
  $ok = $global:?
  $code = if ($ok) { 0 } elseif ($global:LASTEXITCODE) { $global:LASTEXITCODE } else { '?' }
  try { [IO.File]::Delete(@ON@) } catch {}
  Add-Content -LiteralPath @CODES@ -Value $code -ErrorAction Ignore
  _edith_jobs
  if (!$ok) { Write-Error '-' -ErrorAction Ignore }
  & $function:prompt
}
function global:_edith_jobs {
  $all = @(Get-Job | Where-Object PSJobTypeName -eq BackgroundJob)
  if (!$all) { return }
  $on = @($all | Where-Object State -eq Running)
  $on | Where-Object { $global:_edith_on -notcontains $_.InstanceId } | ForEach-Object {
    $null = Register-ObjectEvent $_ StateChanged -SupportEvent -Action {
      _edith_jobs
      if ($Sender.PSEndTime) { Unregister-Event -SubscriptionId $EventSubscriber.SubscriptionId -Force }
    }
  }
  $global:_edith_on = @($on | ForEach-Object InstanceId)
  $said = @("$([DateTimeOffset]::Now.ToUnixTimeMilliseconds()) now") + @($all | Where-Object PSBeginTime | ForEach-Object {
    "$(([DateTimeOffset]$_.PSBeginTime).ToUnixTimeMilliseconds()) $(switch ($_.State) { Failed { 1 } Stopped { 130 } Completed { '?' } default { '-' } })"
  })
  try { [IO.File]::WriteAllLines(@APART@, [string[]]$said) } catch {}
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
