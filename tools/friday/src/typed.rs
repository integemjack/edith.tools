//! 人在终端里打的那一整行：列表、通知里照它写。带着的密钥、密码遮住，太长的截断。
//! 同桌面客户端的 typed.rs（本机的它自己整理；改了两处一起改，测试在那边）。

/// shell 说的，刚打的那一行
#[derive(Clone, Debug, PartialEq)]
pub struct Typed {
    pub line: String,
    /// 拿得准就是这一行。bash 从历史里看：和上一条一样的、不记历史的，分不出来
    pub sure: bool,
}

const SHELLS: [&str; 13] = ["sh", "bash", "zsh", "dash", "fish", "ksh", "csh", "tcsh", "nu", "pwsh", "powershell", "cmd", "su"];

impl Typed {
    /// 不照它写的是 None：空格开头的（shell 的老规矩：这行别记）；又开了一层 shell 的，里面跑什么写什么；
    /// 叫回以前那条的
    pub fn of(text: &str, sure: bool) -> Option<Typed> {
        let text = text.trim_start_matches('\u{feff}');
        if text.starts_with(char::is_whitespace) {
            return None;
        }
        let words: Vec<&str> = text.split_whitespace().collect();
        let first = *words.first()?;
        let own: Vec<&str> = words.iter().copied().skip_while(|word| ["sudo", "exec", "command"].contains(word)).collect();
        let program = own.first().map_or("", |word| word.rsplit(['/', '\\']).next().unwrap_or(word));
        let program = program.strip_suffix(".exe").unwrap_or(program);
        // sudo -s、bash -l 是；bash -c …、bash a.sh 不是
        let flags =
            |rest: &[&str]| rest.iter().skip(1).all(|word| word.starts_with("--") || word.starts_with('-') && !word.contains(['c', 'C']));
        let deeper = program == "su" || SHELLS.contains(&program) && flags(&own) || first == "sudo" && flags(&words);
        let back = first == "fg" || first == "bg" || first.starts_with('%');
        (!deeper && !back).then(|| Typed { line: words.join(" "), sure })
    }

    /// 在跑的这条（name）真是这一行里的
    pub fn fits(&self, name: &str) -> bool {
        self.sure || hush(&self.line.replace(['\'', '"', '\\'], "")).contains(name.trim_end_matches('…'))
    }

    /// 怎么写
    pub fn short(&self) -> String {
        short(&self.line)
    }

    /// 放到后台的那一条，怎么写。不是放到后台的是 None
    pub fn behind(&self) -> Option<Typed> {
        let line = self.line.strip_suffix('&')?.trim_end();
        (!line.is_empty()).then(|| Typed { line: line.into(), sure: self.sure })
    }
}

/// 遮住密钥，太长的截断
pub fn short(line: &str) -> String {
    let line = hush(line);
    let short: String = line.chars().take(120).collect();
    if short.len() < line.len() { format!("{short}…") } else { short }
}

const HIDDEN: &str = "••••";

/// 名字像装着密钥的
fn secretive(name: &str) -> bool {
    let name: String = name.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_lowercase()).collect();
    [
        "password",
        "passwd",
        "passphrase",
        "pass",
        "pwd",
        "secret",
        "token",
        "key",
        "auth",
        "authorization",
        "credential",
        "credentials",
        "cookie",
    ]
    .iter()
    .any(|end| name.ends_with(end))
}

/// 这些程序的这个参数后面跟着密码（连着写的、隔开写的）。mysql 的 -p 隔开写的是库名
const FLAGS: [(&[&str], &str, bool, bool); 5] = [
    (&["mysql", "mysqldump", "mysqladmin", "mysqlimport", "mariadb", "mariadb-dump", "mariadb-admin"], "-p", true, false),
    // docker 的 -p 是端口，docker login 的才是密码
    (&["sshpass", "mongo", "mongosh", "mongodump", "mongorestore", "7z", "7za", "7zz", "login"], "-p", true, true),
    (&["redis-cli"], "-a", true, true),
    (&["zip", "unzip"], "-P", true, true),
    (&["curl", "wget", "http", "https"], "-u", true, true),
];

/// 命令行里的密钥、密码换成点。只是写给人看的：拿不准的宁可多遮
pub fn hush(line: &str) -> String {
    let all: Vec<char> = line.chars().collect();
    let mut hide = vec![false; all.len()];
    let word = |c: char| c.is_ascii_alphanumeric() || "_-.".contains(c);
    let quote = |c: char| c == '"' || c == '\'';
    let until = |from: usize, stop: &dyn Fn(char) -> bool| (from..all.len()).find(|at| stop(all[*at])).unwrap_or(all.len());
    let skip = |from: usize, pass: &dyn Fn(char) -> bool| until(from, &|c| !pass(c));
    let text = |from: usize, to: usize| all[from..to].iter().collect::<String>();
    // 从这儿起的一个值到哪为止：带引号的到引号；$变量、$(…) 不是密钥本身
    let value = |from: usize, stop: &dyn Fn(char) -> bool| -> Option<(usize, usize)> {
        let first = *all.get(from)?;
        let (from, to) = if quote(first) {
            (from + 1, until(from + 1, &|c| c == first))
        } else {
            (from, until(from, &|c| c.is_whitespace() || stop(c)))
        };
        // 引号里的引号写成 \"
        let to = if to > from && quote(first) && all[to - 1] == '\\' { to - 1 } else { to };
        (from < to && !['$', '`', '%'].contains(&all[from])).then_some((from, to))
    };
    let setting = |to: usize| text(0, to).split_whitespace().any(|word| ["set", "setx", "config", "configure"].contains(&word));
    let mut hidden: Vec<(usize, usize)> = Vec::new();
    let mut at = 0;
    while at < all.len() {
        if !word(all[at]) {
            at += 1;
            continue;
        }
        let end = skip(at, &word);
        let name = text(at, end);
        // 有名的几家：开头就认得
        let known = [
            "sk-",
            "ghp_",
            "gho_",
            "ghs_",
            "ghu_",
            "ghr_",
            "github_pat_",
            "glpat-",
            "AKIA",
            "ASIA",
            "AIza",
            "xoxb-",
            "xoxp-",
            "xoxa-",
            "hf_",
            "npm_",
            "pypi-",
            "sk_live_",
            "rk_live_",
            "eyJ",
        ];
        if name.len() >= 20 && known.iter().any(|head| name.starts_with(head)) {
            hidden.push((at, end));
        } else if secretive(&name) {
            // 名字=值、"名字": "值"、名字: 值
            let after = skip(end, &|c| quote(c) || c == '\\');
            let sign = skip(after, &char::is_whitespace);
            let colon = all.get(sign) == Some(&':');
            if colon && all.get(sign + 1) != Some(&'/') || all.get(sign) == Some(&'=') {
                let from = skip(sign + 1, &|c| c.is_whitespace() || c == '\\' || c == '>');
                let lower = name.to_ascii_lowercase();
                // 请求头整个遮住；前面那个 Bearer 留着
                let found = if colon && (lower.ends_with("authorization") || lower.ends_with("cookie")) {
                    let to = until(from, &quote);
                    let kind = skip(from, &|c| c.is_ascii_alphabetic());
                    let kept = ["bearer", "basic", "token"].contains(&text(from, kind).to_ascii_lowercase().as_str()) && kind < to;
                    let from = if kept { skip(kind, &char::is_whitespace) } else { from };
                    (from < to && all[from] != '$').then_some((from, to))
                } else {
                    // 「auth: 加上登录」这种是句子
                    let sure = |(from, to): &(usize, usize)| {
                        !colon
                            || quote(all[from - 1])
                            || to - from >= 12
                            || all[*from..*to].iter().any(char::is_ascii_digit)
                            || ["pass", "pwd", "secret"].iter().any(|w| lower.contains(w))
                    };
                    value(from, &|c| "\"'&,;}|)\\".contains(c)).filter(sure)
                };
                hidden.extend(found);
            } else if after == end && sign > end && (all[at] == '-' || setting(at)) && !all.get(sign).is_some_and(|c| "-|&;<>".contains(*c))
            {
                // --password 值、set -x API_KEY 值
                hidden.extend(value(sign, &|c| "\"'&;|".contains(c)));
            }
        }
        at = end;
    }
    // 网址里的 用户:密码@、一长串@
    for at in 0..all.len().saturating_sub(2) {
        if all[at..at + 3] != [':', '/', '/'] {
            continue;
        }
        let end = until(at + 3, &|c| c.is_whitespace() || quote(c) || c == '/');
        let Some(host) = (at + 3..end).rev().find(|at| all[*at] == '@') else { continue };
        let from = (at + 3..host).find(|at| all[*at] == ':').map(|at| at + 1);
        hidden.extend(from.or((host - at > 22).then_some(at + 3)).map(|from| (from, host)));
    }
    // 各家自己的写法
    let mut words = Vec::new();
    let mut at = skip(0, &char::is_whitespace);
    while at < all.len() {
        let end = until(at, &char::is_whitespace);
        words.push((at, end));
        at = skip(end, &char::is_whitespace);
    }
    let said: Vec<String> = words.iter().map(|(from, to)| text(*from, *to)).collect();
    for (programs, flag, joined, apart) in FLAGS {
        let has = |word: &String| programs.contains(&word.rsplit('/').next().unwrap_or(word));
        for (n, one) in said.iter().enumerate().skip_while(|(_, one)| !has(one)) {
            let from = match one.strip_prefix(flag) {
                Some("") if apart => words.get(n + 1).map(|w| w.0),
                Some(rest) if joined && !rest.is_empty() => Some(words[n].0 + flag.len()),
                _ => None,
            };
            let Some((from, to)) = from.and_then(|from| value(from, &|_| false)) else { continue };
            // 用户:密码，只遮后面的
            let from = if flag == "-u" { (from..to).find(|at| all[*at] == ':').map(|at| at + 1) } else { Some(from) };
            hidden.extend(from.map(|from| (from, to)));
        }
    }
    hidden.iter().for_each(|(from, to)| hide[*from..*to].fill(true));
    let mut out = String::new();
    for (n, c) in all.iter().enumerate() {
        match hide[n] {
            false => out.push(*c),
            true if n == 0 || !hide[n - 1] => out.push_str(HIDDEN),
            true => {}
        }
    }
    out
}
