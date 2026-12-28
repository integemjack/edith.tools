//! Windows：经 SSH 起的程序在没有桌面的 0 号会话里，还挂在那次 SSH 的作业里、拿着它的管道。常驻那份、大脑要起到这个用户登录着的
//! 桌面里去，和坐在那台电脑前面打开的一样——怎么去是 EDITH 的事（它的 src/desktop.rs：edith --to-desktop）。没有桌面可去、
//! EDITH 旧得不认的，就地起，脱离这次 SSH。

use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};

unsafe extern "system" {
    fn ProcessIdToSessionId(process: u32, session: *mut u32) -> i32;
    fn SetHandleInformation(handle: *mut std::ffi::c_void, mask: u32, flags: u32) -> i32;
    fn GetCurrentProcess() -> *mut std::ffi::c_void;
    fn CloseHandle(handle: *mut std::ffi::c_void) -> i32;
}

#[link(name = "advapi32")]
unsafe extern "system" {
    fn OpenProcessToken(process: *mut std::ffi::c_void, access: u32, token: *mut *mut std::ffi::c_void) -> i32;
    fn GetTokenInformation(token: *mut std::ffi::c_void, class: u32, into: *mut u32, size: u32, needed: *mut u32) -> i32;
}

/// 这个进程有管理员权限（看不出来的当没有）
pub fn elevated() -> bool {
    const TOKEN_QUERY: u32 = 8;
    const TOKEN_ELEVATION: u32 = 20;
    let (mut token, mut given, mut needed) = (std::ptr::null_mut(), 0u32, 0u32);
    unsafe {
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let known = GetTokenInformation(token, TOKEN_ELEVATION, &mut given, 4, &mut needed) != 0;
        CloseHandle(token);
        known && given != 0
    }
}

/// 就地起，不挂在这次 SSH 的作业里、不开窗口（DETACHED_PROCESS 不行：没有控制台的，它跑 git 这些时每次冒一个黑窗口）
pub fn apart(command: &mut Command) -> std::io::Result<Child> {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
    const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
    // sshd 传下来的管道不给它：它拿着的话，这头断了 SSH 也一直等到它退才算完
    for handle in (4..0x10000usize).step_by(4) {
        unsafe { SetHandleInformation(handle as _, 1, 0) };
    }
    command.creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP | CREATE_BREAKAWAY_FROM_JOB);
    // 作业不许脱离（有的 SSH 服务这样）：退回不脱离（SSH 断了可能跟着结束，下次连上来再起）
    command.spawn().or_else(|_| command.creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP).spawn())
}

/// 起到桌面里去：回来的是陪着它的那个（它退了才退）。这里就有桌面、去不了的是 None
pub fn send<'a>(program: &Path, args: impl IntoIterator<Item = &'a str>, dir: &Path, log: &Path) -> Option<Child> {
    use std::io::BufRead;
    let mut session = 1;
    if unsafe { ProcessIdToSessionId(std::process::id(), &mut session) } == 0 || session != 0 {
        return None;
    }
    // 自己的设置带过去；连大脑用的令牌不写进文件
    let ours = |name: &str| (name.starts_with("EDITH_") || name.starts_with("FRIDAY_")) && !name.starts_with("EDITH_ACCESS");
    let order = serde_json::json!({
        "program": program,
        "args": args.into_iter().collect::<Vec<_>>(),
        "dir": dir,
        "log": log,
        "env": std::env::vars().filter(|(name, _)| ours(name)).collect::<Vec<_>>(),
    });
    let file = std::env::temp_dir().join(format!("edith-order-{}.json", uuid::Uuid::new_v4().simple()));
    std::fs::write(&file, order.to_string()).ok()?;
    let child = Command::new(crate::edith_program())
        .arg("--to-desktop")
        .arg(&file)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(0x0800_0000)
        .spawn();
    let started = child.ok().and_then(|mut child| {
        let mut said = String::new();
        let _ = std::io::BufReader::new(child.stdout.take()?).read_line(&mut said);
        if said.trim() == "started" {
            return Some(child);
        }
        let _ = child.wait();
        None
    });
    let _ = std::fs::remove_file(&file);
    started
}
