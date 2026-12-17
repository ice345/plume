//! `plume` 的命令列：和 plumed 說話，不開視窗。給代理與腳本用。
//!
//! ```text
//! plume ls [--json]
//! plume spawn [--cwd DIR] [--size 120x40] [--json] [--] [PROGRAM ARGS...]
//! plume send ID [--enter] [--] TEXT...        # TEXT 為 - 時讀標準輸入
//! plume capture ID [--all] [--json]           # --all 含 scrollback
//! plume wait ID [--text TEXT | --until STATE,...] [--timeout SECS] [--json]
//! plume kill ID
//! plume resume ID
//! plume report [ID] --state STATE [--reason R] [--detail TEXT] ...   # ID 預設是 $PLUME_TERMINAL
//! plume hook claude|codex                     # 代理的 hook 呼叫；從標準輸入讀載荷
//! plume integrate claude|codex [--uninstall | --status] [--dry-run]
//! plume licenses                              # 第三方授權（在終端機裡用 $PAGER 或 less 翻頁）
//! ```

// 解析與結束碼只有 Unix 的命令用到；Windows 版的 daemon 在 M2-07。
#![cfg_attr(not(unix), allow(dead_code))]

use anyhow::anyhow;

/// 結束碼。`wait` 成功時傳回程式自己的結束碼，所以它自己的錯誤用 125。
pub mod code {
    pub const OK: i32 = 0;
    pub const ERROR: i32 = 1;
    pub const USAGE: i32 = 2;
    pub const NO_DAEMON: i32 = 3;
    pub const NO_SESSION: i32 = 4;
    pub const TIMEOUT: i32 = 124;
    pub const WAIT_FAILED: i32 = 125;
}

const COMMANDS: &[&str] = &[
    "ls",
    "spawn",
    "send",
    "capture",
    "wait",
    "kill",
    "resume",
    "report",
    "hook",
    "integrate",
    "approve",
    "deny",
    "changes",
    "diff",
    "handoff",
    "cue",
    "handoffs",
    "parallel",
    "divisi",
    "broadcast",
    "tutti",
    "licenses",
    "help",
];

const HELP: &str = "\
plume — 終端工作台

  plume [--panes N] [--dark] [--cmd CMD]      打開視窗
  plume ls [--json]                           列出會話
  plume spawn [--cwd DIR] [--size 120x40] [--json] [--] [PROGRAM ARGS...]
                                              開一個會話（不給程式就是登入 shell），印出 ID
  plume send ID [--enter] [--] TEXT...        送輸入（TEXT 為 - 時讀標準輸入；--enter 最後按 Enter）
  plume capture ID [--all] [--json]           印出畫面文字（--all 含 scrollback）
  plume wait ID [--text TEXT | --until STATE,...] [--timeout SECS] [--json]
                                              等程式結束（傳回它的結束碼）、等畫面出現 TEXT，
                                              或等代理進入某個狀態（idle working blocked done errored）
  plume kill ID                               結束程式並關閉會話（已結束的會話也用它關閉）
  plume resume ID                             在待續或已結束的會話裡，用原來的程式與目錄重新開始

  plume report [ID] [--state STATE] [--reason permission|question|login] [--detail TEXT]
               [--activity TEXT] [--plan 3/7] [--tests 12/18] [--agent NAME] [--branch NAME]
               [--agent-session ID] [--cwd DIR] [--step ok|failed] [--message TEXT] [--end]
                                              上報代理狀態（在 Plume 的終端裡 ID 可省略）
  plume approve REQUEST | plume deny REQUEST   回答一個權限請求（REQUEST 是 ls 的 q-N；必須指名，
                                              plumed 先確認畫面上是對話框才送按鍵）
  plume changes [ID] [--json]                 終端所在的 git 工作目錄相對 HEAD 的變更（含未追蹤的檔案）
  plume diff [ID] PATH [--json]               一個檔案相對 HEAD 的 diff（PATH 相對工作目錄的根）
  plume handoff [ID] --to ID|claude|codex --task TEXT [--accept TEXT] [--diff none|files|full]
                [--notes TEXT] [--write] [--draft] [--no-summary] [--preview] [--wait] [--timeout SECS] [--json]
                                              把一段工作交給另一個代理（別名 cue）：交給開著的終端，或在
                                              這裡的工作目錄開新的代理。預設唯讀、帶上檔案清單與交出者最後的
                                              回覆；--preview 印出接手者會收到的全文；--wait 等它做完，印出它
                                              的回覆（ID 在 Plume 的終端裡可以省略，TEXT 為 - 時讀標準輸入）
  plume handoff send|cancel|retry h-N         送出草稿、取消、重試
  plume handoffs [--json]                     列出交接
  plume parallel [ID] TASK... [--agents claude,codex] [--accept TEXT] [--wait] [--timeout SECS] [--json]
                                              並行執行（別名 divisi）：同一個任務交給幾個代理，各自在倉庫裡的
                                              worktree（.plume/worktrees/p-N-代理，分支 plume/p-N-代理）從目前的
                                              提交開始做；--wait 等全部做完，印出比較（狀態、測試、變更、用時）
  plume parallel ls | show p-N [--json]       列出並行執行、看一次的比較
  plume parallel adopt p-N LANE               採用一個（1、2… 或代理名稱）：把它相對基準提交的變更套到原本的
                                              工作目錄（套不上就什麼都不改）
  plume parallel clean p-N [--force]          拿掉這次的 worktree 與分支（還沒採用任何一個時要 --force）
  plume broadcast [--to ID,ID] [--agent claude|codex] [--yes] [--dry-run] [--json] TEXT...
                                              廣播（別名 tutti）：同一句話貼給每個有代理的終端並按 Enter（或只給
                                              --to 的終端）。先列出收件者與會不會送，確認後才送；不在終端機裡
                                              （代理、腳本）要加 --yes。不送：沒有代理的終端、在等你回答的代理。
                                              每次送出都記進審計日誌（TEXT 為 - 時讀標準輸入）
  plume hook claude|codex                     給代理的 hook 用：從標準輸入讀載荷，轉成狀態上報
  plume integrate claude|codex [--uninstall | --status] [--dry-run]
                                              裝上（或拿掉）代理的 hook 與技能文件，讓 Plume 知道代理的狀態
  plume licenses                              第三方授權清單（在終端機裡用 $PAGER 或 less 翻頁）


  plume help [命令]                           說明（也可以 plume 命令 --help）
  plume --version                             版本

結束碼：0 成功 · 1 錯誤 · 2 用法錯誤 · 3 plumed 沒有在跑 · 4 沒有這個會話 · 124 逾時
        · wait 傳回程式的結束碼，wait 自己出錯時是 125
";

/// 結束碼的說明（每個命令的說明後面也附上）。
const EXIT_CODES: &str = "\
結束碼：0 成功 · 1 錯誤 · 2 用法錯誤 · 3 plumed 沒有在跑 · 4 沒有這個會話 · 124 逾時
        · wait 傳回程式的結束碼，wait 自己出錯時是 125
";

/// 別名 → 說明裡用的名字。
fn canonical(cmd: &str) -> &str {
    match cmd {
        "cue" => "handoff",
        "divisi" => "parallel",
        "tutti" => "broadcast",
        "deny" => "approve",
        other => other,
    }
}

/// 一個命令的說明：`HELP` 裡以 `  plume 命令` 開頭的段落（含縮排的續行），加上結束碼。
fn command_help(cmd: &str) -> String {
    let prefix = format!("  plume {}", canonical(cmd));
    let mut out = String::new();
    let mut taking = false;
    for line in HELP.lines() {
        let entry = line.starts_with("  plume ");
        if entry {
            taking = line
                .strip_prefix(&prefix)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with(' '));
        } else if !line.starts_with("    ") {
            taking = false;
        }
        if taking {
            out.push_str(line);
            out.push('\n');
        }
    }
    if out.is_empty() {
        return HELP.into();
    }
    format!("{out}\n{EXIT_CODES}")
}

/// 命令列裡要的是說明（`-h`、`--help`）：在 `--` 之前；`spawn` 只看程式之前的部分
/// （之後的參數屬於程式，`plume spawn vim --help` 是 vim 的說明）。
fn wants_help(cmd: &str, rest: &[String]) -> bool {
    let mut it = rest.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "-h" | "--help" => return true,
            "--" => return false,
            "--cwd" | "--size" if cmd == "spawn" => {
                it.next();
            }
            a if cmd == "spawn" && !a.starts_with('-') => return false,
            _ => {}
        }
    }
    false
}

/// 和 `word` 最像的命令（打錯字時提示）。
fn closest(word: &str) -> Option<&'static str> {
    fn distance(a: &str, b: &str) -> usize {
        let b: Vec<char> = b.chars().collect();
        let mut row: Vec<usize> = (0..=b.len()).collect();
        for (i, ca) in a.chars().enumerate() {
            let mut prev = row[0];
            row[0] = i + 1;
            for (j, cb) in b.iter().enumerate() {
                let cur = row[j + 1];
                row[j + 1] = (prev + usize::from(ca != *cb)).min(row[j] + 1).min(cur + 1);
                prev = cur;
            }
        }
        row[b.len()]
    }
    COMMANDS
        .iter()
        .map(|c| (distance(word, c), *c))
        .filter(|(d, c)| *d <= 2.max(c.len() / 3))
        .min()
        .map(|(_, c)| c)
}

/// 第一個參數是子命令時執行並回傳結束碼；不是就回 None（開視窗）。
/// `--help`、`--version` 與打錯的命令也在這裡處理（不開視窗）。
pub fn run(args: &[String]) -> Option<i32> {
    let cmd = args.first()?;
    match cmd.as_str() {
        "-h" | "--help" => {
            print!("{HELP}");
            return Some(code::OK);
        }
        "-V" | "--version" | "version" => {
            println!("plume {}", env!("CARGO_PKG_VERSION"));
            return Some(code::OK);
        }
        c if !c.starts_with('-') && !COMMANDS.contains(&c) => {
            match closest(c) {
                Some(near) => eprintln!(
                    "plume：沒有 {c} 這個命令；是要 plume {near} 嗎？（plume help 列出所有命令）"
                ),
                None => eprintln!("plume：沒有 {c} 這個命令（plume help 列出所有命令）"),
            }
            return Some(code::USAGE);
        }
        c if !COMMANDS.contains(&c) => return None,
        _ => {}
    }
    let rest = &args[1..];
    if cmd != "help" && wants_help(cmd, rest) {
        print!("{}", command_help(cmd));
        return Some(code::OK);
    }
    let result = match cmd.as_str() {
        "help" => {
            match rest.first() {
                Some(c) if COMMANDS.contains(&c.as_str()) => print!("{}", command_help(c)),
                _ => print!("{HELP}"),
            }
            Ok(code::OK)
        }
        "licenses" => licenses(),
        #[cfg(unix)]
        _ => unix::dispatch(cmd, rest),
        #[cfg(not(unix))]
        _ => {
            let _ = rest;
            Err(Failure(
                code::NO_DAEMON,
                anyhow!("Windows 版的 plumed 在 M2-07"),
            ))
        }
    };
    Some(match result {
        Ok(c) => c,
        Err(Failure(c, e)) => {
            eprintln!("plume {cmd}：{e:#}");
            c
        }
    })
}

/// 隨 App 附上的第三方授權清單（`scripts/third_party.py` 產生）。
pub const THIRD_PARTY_LICENSES: &str = include_str!("../../../THIRD_PARTY_LICENSES.txt");

/// `plume licenses`：印出第三方授權。輸出是終端機時交給 `$PAGER`（預設 `less`）翻頁，
/// 翻頁程式開不起來就直接印。
fn licenses() -> Result<i32, Failure> {
    use std::io::{IsTerminal, Write};
    if std::io::stdout().is_terminal() {
        let pager = std::env::var("PAGER")
            .ok()
            .filter(|p| !p.trim().is_empty())
            .unwrap_or_else(|| "less".into());
        let mut words = pager.split_whitespace();
        if let Some(prog) = words.next() {
            let mut cmd = std::process::Command::new(prog);
            cmd.args(words).stdin(std::process::Stdio::piped());
            if std::env::var_os("LESSCHARSET").is_none() {
                // 清單是 UTF-8；locale 不是 UTF-8 時 less 會把中文顯示成位元組碼。
                cmd.env("LESSCHARSET", "utf-8");
            }
            let child = cmd.spawn();
            if let Ok(mut child) = child {
                if let Some(mut stdin) = child.stdin.take() {
                    // 使用者在讀完前就離開翻頁程式時寫入會失敗（EPIPE）：不算錯。
                    let _ = stdin.write_all(THIRD_PARTY_LICENSES.as_bytes());
                }
                let _ = child.wait();
                return Ok(code::OK);
            }
        }
    }
    let mut out = std::io::stdout().lock();
    match out.write_all(THIRD_PARTY_LICENSES.as_bytes()) {
        Ok(()) => Ok(code::OK),
        Err(e) if e.kind() == std::io::ErrorKind::BrokenPipe => Ok(code::OK),
        Err(e) => Err(anyhow!(e).into()),
    }
}

/// 帶結束碼的錯誤。
struct Failure(i32, anyhow::Error);

impl From<anyhow::Error> for Failure {
    fn from(e: anyhow::Error) -> Self {
        Failure(code::ERROR, e)
    }
}

/// 列出類的命令（ls、handoffs）：沒有 daemon 就是沒有東西，不為了列出而啟動它。
/// 但舊版的 plumed 佔著 socket 時，它的會話與交接只是看不到，不能說成「沒有」。
#[cfg(unix)]
fn no_daemon_is_empty<T>(e: anyhow::Error) -> Result<Vec<T>, Failure> {
    if e.downcast_ref::<plume_ipc::ProtocolMismatch>().is_some() {
        return Err(Failure(code::NO_DAEMON, e));
    }
    Ok(Vec::new())
}

fn usage(msg: impl Into<String>) -> Failure {
    Failure(code::USAGE, anyhow!("{}（加 --help 看用法）", msg.into()))
}

/// 簡單的參數：旗標（含值）與位置參數；`--` 之後全部是位置參數。
struct Parsed {
    flags: Vec<(String, Option<String>)>,
    positional: Vec<String>,
}

impl Parsed {
    /// 一般命令：選項可以放在任何位置。
    fn new(args: &[String], with_value: &[&str], switches: &[&str]) -> Result<Self, Failure> {
        Self::parse(args, with_value, switches, false)
    }

    /// `spawn`：第一個位置參數（程式）之後的全部原樣交給程式（`plume spawn vim --clean`）。
    fn command(args: &[String], with_value: &[&str], switches: &[&str]) -> Result<Self, Failure> {
        Self::parse(args, with_value, switches, true)
    }

    fn parse(
        args: &[String],
        with_value: &[&str],
        switches: &[&str],
        stop_at_program: bool,
    ) -> Result<Self, Failure> {
        let mut flags = Vec::new();
        let mut positional = Vec::new();
        let mut it = args.iter();
        while let Some(a) = it.next() {
            if a == "--" || (stop_at_program && !positional.is_empty()) {
                if a != "--" {
                    positional.push(a.clone());
                }
                positional.extend(it.cloned());
                break;
            }
            if with_value.contains(&a.as_str()) {
                let v = it.next().ok_or_else(|| usage(format!("{a} 需要一個值")))?;
                flags.push((a.clone(), Some(v.clone())));
            } else if switches.contains(&a.as_str()) {
                flags.push((a.clone(), None));
            } else if a.starts_with("--") {
                return Err(usage(format!("不認得的選項 {a}")));
            } else {
                positional.push(a.clone());
            }
        }
        Ok(Self { flags, positional })
    }

    fn has(&self, name: &str) -> bool {
        self.flags.iter().any(|(k, _)| k == name)
    }

    fn value(&self, name: &str) -> Option<&str> {
        self.flags
            .iter()
            .rev()
            .find(|(k, _)| k == name)
            .and_then(|(_, v)| v.as_deref())
    }

    fn session(&self) -> Result<u64, Failure> {
        let id = self
            .positional
            .first()
            .ok_or_else(|| usage("需要會話 ID"))?;
        id.parse()
            .map_err(|_| usage(format!("會話 ID 要是數字：{id}")))
    }
}

/// 和 plumed 說話的命令（Unix；Windows 版的 daemon 在 M2-07）。
#[cfg(unix)]
mod unix {
    use std::io::{Read, Write};
    use std::time::{Duration, Instant};

    use anyhow::{Result, anyhow};
    use plume_ipc::{
        AgentState, AgentStatus, BlockReason, Call, Envelope, Event, Report, Request, Response,
        ServerMessage, SessionInfo, Source, SpawnRequest,
    };
    use plume_proto::{FramePayload, SessionId, Verdict};
    use plume_vt::{GhosttyEngine, VtEngine};
    use serde_json::json;

    use super::{Failure, Parsed, code, usage};

    pub(super) fn dispatch(cmd: &str, args: &[String]) -> Result<i32, Failure> {
        match cmd {
            "ls" => ls(args),
            "spawn" => spawn(args),
            "send" => send(args),
            "capture" => capture(args),
            "wait" => wait(args),
            "kill" => kill(args),
            "resume" => resume(args),
            "report" => report(args),
            "hook" => hook(args),
            "integrate" => integrate(args),
            "changes" => changes(args),
            "handoff" | "cue" => handoff(args),
            "handoffs" => handoffs(args),
            "parallel" | "divisi" => parallel(args),
            "broadcast" | "tutti" => broadcast(args),
            "diff" => diff(args),
            "approve" => answer(args, true),
            "deny" => answer(args, false),
            _ => unreachable!(),
        }
    }

    fn connect() -> Result<plume_ipc::Client, Failure> {
        plume_ipc::connect(&plume_ipc::socket_path(), "cli")
            .map_err(|e| Failure(code::NO_DAEMON, e.context("plumed 沒有在跑")))
    }

    fn list(c: &mut plume_ipc::Client) -> Result<Vec<SessionInfo>, Failure> {
        match c.call(Request::List)? {
            Response::Sessions { sessions } => Ok(sessions),
            other => Err(anyhow!("意外的回覆：{other:?}").into()),
        }
    }

    /// 找會話；沒有就是結束碼 4。
    fn find(c: &mut plume_ipc::Client, id: u64) -> Result<SessionInfo, Failure> {
        list(c)?
            .into_iter()
            .find(|s| s.id == id)
            .ok_or_else(|| Failure(code::NO_SESSION, anyhow!("沒有會話 {id}")))
    }

    fn ls(args: &[String]) -> Result<i32, Failure> {
        let p = Parsed::new(args, &[], &["--json"])?;
        // 沒有 daemon 就是沒有會話：不為了列出而啟動它。
        let sessions = match plume_ipc::connect(&plume_ipc::socket_path(), "cli") {
            Ok(mut c) => {
                if let Some(problem) = &c.storage {
                    eprintln!("注意：{problem}");
                }
                list(&mut c)?
            }
            Err(e) => super::no_daemon_is_empty(e)?,
        };
        if p.has("--json") {
            println!(
                "{}",
                serde_json::to_string(&sessions).map_err(anyhow::Error::from)?
            );
            return Ok(code::OK);
        }
        let mut out = std::io::stdout().lock();
        let _ = writeln!(
            out,
            "{:<4} {:<10} {:<8} {:<7} {:<24} {:<18} TITLE",
            "ID", "STATE", "SIZE", "CLIENTS", "PROGRAM", "AGENT"
        );
        for s in &sessions {
            let state = match (s.pending, s.exit_code) {
                (true, _) => "pending".to_string(),
                (_, None) => "running".to_string(),
                (_, Some(c)) => format!("exited {c}"),
            };
            let agent = match (&s.agent.agent, s.agent.state) {
                (None, AgentState::Unknown) => "-".to_string(),
                (name, state) => format!(
                    "{}{}{}",
                    name.as_deref().map(|n| format!("{n}:")).unwrap_or_default(),
                    state.as_str(),
                    s.agent
                        .request
                        .as_deref()
                        .map(|q| format!(" {q}"))
                        .unwrap_or_default()
                ),
            };
            let _ = writeln!(
                out,
                "{:<4} {:<10} {:<8} {:<7} {:<24} {:<18} {}",
                s.id,
                state,
                format!("{}x{}", s.cols, s.rows),
                s.clients,
                s.program,
                agent,
                s.title
            );
        }
        Ok(code::OK)
    }

    fn spawn(args: &[String]) -> Result<i32, Failure> {
        let p = Parsed::command(args, &["--cwd", "--size"], &["--json"])?;
        let (cols, rows) = match p.value("--size") {
            None => (120, 40),
            Some(s) => {
                let (c, r) = s
                    .split_once(['x', 'X', '×'])
                    .ok_or_else(|| usage(format!("--size 要像 120x40：{s}")))?;
                let parse = |v: &str| v.trim().parse::<u16>().ok().filter(|n| *n > 0);
                match (parse(c), parse(r)) {
                    (Some(c), Some(r)) => (c, r),
                    _ => return Err(usage(format!("--size 要像 120x40：{s}"))),
                }
            }
        };
        let cwd = match p.value("--cwd") {
            Some(d) => {
                Some(std::fs::canonicalize(d).map_err(|e| usage(format!("--cwd {d}：{e}")))?)
            }
            None => std::env::current_dir().ok(),
        };
        let spec = match p.positional.split_first() {
            Some((prog, rest)) => rest
                .iter()
                .fold(plume_pty::Spawn::new(prog), |s, a| s.arg(a)),
            None => plume_pty::Spawn::login_shell(),
        };
        let plumed = std::env::current_exe()
            .map_err(anyhow::Error::from)?
            .with_file_name("plumed");
        let mut c = plume_ipc::ensure_daemon(&plume_ipc::socket_path(), &plumed, "cli")
            .map_err(|e| Failure(code::NO_DAEMON, e))?;
        let req = SpawnRequest {
            program: Some(spec.program.to_string_lossy().into_owned()),
            args: spec
                .args
                .iter()
                .map(|a| a.to_string_lossy().into_owned())
                .collect(),
            cwd,
            env: Vec::new(),
            cols,
            rows,
            scrollback: None,
        };
        let Response::Spawned { session } = c.call(Request::Spawn(req))? else {
            return Err(anyhow!("意外的回覆").into());
        };
        if p.has("--json") {
            println!("{}", json!({ "session": session }));
        } else {
            println!("{session}");
        }
        Ok(code::OK)
    }

    fn send(args: &[String]) -> Result<i32, Failure> {
        let p = Parsed::new(args, &[], &["--enter"])?;
        let id = p.session()?;
        let words = &p.positional[1..];
        let mut bytes = if words.len() == 1 && words[0] == "-" {
            let mut b = Vec::new();
            std::io::stdin()
                .read_to_end(&mut b)
                .map_err(anyhow::Error::from)?;
            b
        } else {
            words.join(" ").into_bytes()
        };
        if p.has("--enter") {
            bytes.push(b'\r');
        }
        if bytes.is_empty() {
            return Err(usage("沒有要送的內容"));
        }
        let mut c = connect()?;
        let info = find(&mut c, id)?;
        if info.pending || info.exit_code.is_some() {
            return Err(anyhow!(
                "會話 {id} 沒有程式在跑（{}；plume resume {id} 重新開始）",
                if info.pending { "待續" } else { "已結束" }
            )
            .into());
        }
        c.send(&Envelope::Input {
            session: SessionId(id),
            bytes,
        })?;
        // 確認 daemon 收到了（同一條連線，按順序處理）。
        c.call(Request::Ping)?;
        Ok(code::OK)
    }

    fn resume(args: &[String]) -> Result<i32, Failure> {
        let p = Parsed::new(args, &[], &[])?;
        let id = p.session()?;
        let mut c = connect()?;
        find(&mut c, id)?;
        c.call(Request::Resume { session: id })?;
        Ok(code::OK)
    }

    fn kill(args: &[String]) -> Result<i32, Failure> {
        let p = Parsed::new(args, &[], &[])?;
        let id = p.session()?;
        let mut c = connect()?;
        find(&mut c, id)?;
        c.call(Request::Kill { session: id })?;
        Ok(code::OK)
    }

    /// 接上會話、照 GUI 的方式還原畫面的客戶端。
    struct Mirror {
        dec: plume_proto::codec::Decoder,
        rx: plume_proto::Receiver,
        engine: Option<GhosttyEngine>,
        exit: Option<i32>,
    }

    impl Mirror {
        fn new() -> Self {
            Self {
                dec: plume_proto::codec::Decoder::new(),
                rx: plume_proto::Receiver::new(),
                engine: None,
                exit: None,
            }
        }

        /// 套用一批幀。要重同步時回 true。
        fn apply(&mut self, bytes: &[u8]) -> Result<bool> {
            self.dec.push(bytes);
            let mut resync = false;
            while let Some(f) = self.dec.next_frame()? {
                match self.rx.accept(&f) {
                    Verdict::Reset => {
                        if let FramePayload::Snapshot { vt, .. } = &f.payload {
                            self.engine = Some(GhosttyEngine::restore(
                                vt,
                                plume_vt::DEFAULT_SCROLLBACK_LINES,
                            )?);
                        }
                    }
                    Verdict::Apply => {
                        let Some(e) = self.engine.as_mut() else {
                            continue;
                        };
                        match &f.payload {
                            FramePayload::Output(b) => {
                                e.feed(b);
                                e.take_responses();
                            }
                            FramePayload::Resize(s) => e.resize(*s)?,
                            FramePayload::Exit(c) => self.exit = Some(*c),
                            _ => {}
                        }
                    }
                    Verdict::Check => {
                        if let (FramePayload::Checkpoint { grid_hash }, Some(e)) =
                            (&f.payload, self.engine.as_mut())
                            && e.grid_hash()? != *grid_hash
                        {
                            resync = true;
                        }
                    }
                    Verdict::Resync => resync = true,
                    Verdict::Stale | Verdict::Waiting => {}
                }
            }
            Ok(resync)
        }

        fn screen(&mut self) -> String {
            self.engine
                .as_mut()
                .and_then(|e| e.plain_text().ok())
                .unwrap_or_default()
        }
    }

    /// 去掉結尾的空行。
    fn trim_end_lines(s: &str) -> String {
        s.trim_end_matches(['\n', ' ']).to_string()
    }

    fn capture(args: &[String]) -> Result<i32, Failure> {
        let p = Parsed::new(args, &[], &["--all", "--json"])?;
        let id = p.session()?;
        let mut c = connect()?;
        let info = find(&mut c, id)?;
        c.call(Request::Attach { session: id })?;
        c.set_read_timeout(Some(Duration::from_millis(100)))?;
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut m = Mirror::new();
        while m.engine.is_none() {
            if Instant::now() >= deadline {
                return Err(Failure(code::TIMEOUT, anyhow!("5 秒內沒有收到畫面")));
            }
            if let Ok(Envelope::Frames { bytes, .. }) = c.recv() {
                m.apply(&bytes)?;
            }
        }
        let e = m.engine.as_mut().unwrap();
        let text = if p.has("--all") {
            e.select_all()?;
            let t = e.selection_text()?.unwrap_or_default();
            let _ = e.clear_selection();
            t
        } else {
            e.plain_text()?
        };
        let text = trim_end_lines(&text);
        if p.has("--json") {
            let size = e.size();
            println!(
                "{}",
                json!({
                    "session": id,
                    "cols": size.cols,
                    "rows": size.rows,
                    "title": info.title,
                    "exit_code": info.exit_code,
                    "lines": text.lines().collect::<Vec<_>>(),
                })
            );
        } else {
            println!("{text}");
        }
        Ok(code::OK)
    }

    fn wait(args: &[String]) -> Result<i32, Failure> {
        let p = Parsed::new(args, &["--text", "--until", "--timeout"], &["--json"])?;
        let id = p.session()?;
        let timeout = match p.value("--timeout") {
            Some(v) => Some(Duration::from_secs_f64(
                v.parse::<f64>()
                    .ok()
                    .filter(|s| *s >= 0.0)
                    .ok_or_else(|| usage(format!("--timeout 要是秒數：{v}")))?,
            )),
            None => None,
        };
        let json = p.has("--json");
        // wait 自己的錯誤用 125，不和程式的結束碼混在一起。
        let fail = |f: Failure| {
            if f.0 == code::ERROR {
                Failure(code::WAIT_FAILED, f.1)
            } else {
                f
            }
        };
        let mut c = connect().map_err(fail)?;
        let info = find(&mut c, id).map_err(fail)?;
        let deadline = timeout.map(|t| Instant::now() + t);
        c.set_read_timeout(Some(Duration::from_millis(100)))
            .map_err(|e| fail(e.into()))?;

        if let Some(text) = p.value("--text") {
            c.call(Request::Attach { session: id })
                .map_err(|e| fail(e.into()))?;
            let mut m = Mirror::new();
            loop {
                if m.engine.is_some() && m.screen().contains(text) {
                    if json {
                        println!("{}", json!({ "session": id, "matched": true }));
                    }
                    return Ok(code::OK);
                }
                if let Some(code) = m.exit {
                    return Err(fail(
                        anyhow!("程式結束了（{code}），畫面上沒有出現「{text}」").into(),
                    ));
                }
                if deadline.is_some_and(|d| Instant::now() >= d) {
                    return Err(Failure(
                        code::TIMEOUT,
                        anyhow!("逾時，畫面上沒有出現「{text}」"),
                    ));
                }
                match c.recv() {
                    Ok(Envelope::Frames { bytes, .. }) => {
                        if m.apply(&bytes).map_err(|e| fail(e.into()))? {
                            c.call(Request::Resync { session: id })
                                .map_err(|e| fail(e.into()))?;
                        }
                    }
                    Ok(Envelope::Control(b)) => {
                        if let Ok(ServerMessage::Event {
                            event: Event::SessionClosed { session },
                        }) = serde_json::from_slice(&b)
                            && session == id
                        {
                            return Err(fail(anyhow!("會話被關閉了").into()));
                        }
                    }
                    _ => {}
                }
            }
        }

        if let Some(until) = p.value("--until") {
            let wanted = until
                .split(',')
                .map(|w| {
                    AgentState::parse(w.trim())
                        .filter(|s| *s != AgentState::Unknown)
                        .ok_or_else(|| {
                            usage(format!(
                                "--until 要是 idle、working、blocked、done、errored：{w}"
                            ))
                        })
                })
                .collect::<Result<Vec<_>, _>>()?;
            let done = |status: &AgentStatus| {
                if json {
                    println!(
                        "{}",
                        serde_json::to_string(&json!({ "session": id, "agent": status }))
                            .unwrap_or_default()
                    );
                }
                Ok(code::OK)
            };
            if wanted.contains(&info.agent.state) {
                return done(&info.agent);
            }
            loop {
                if deadline.is_some_and(|d| Instant::now() >= d) {
                    return Err(Failure(
                        code::TIMEOUT,
                        anyhow!("逾時，代理還是 {}", info.agent.state.as_str()),
                    ));
                }
                match c.recv() {
                    Ok(Envelope::Control(b)) => match serde_json::from_slice(&b) {
                        Ok(ServerMessage::Event {
                            event: Event::Agent { session, status },
                        }) if session == id && wanted.contains(&status.state) => {
                            return done(&status);
                        }
                        Ok(ServerMessage::Event {
                            event:
                                Event::SessionExited { session, .. } | Event::SessionClosed { session },
                        }) if session == id => {
                            return Err(fail(anyhow!("程式結束了，代理沒有進入 {until}").into()));
                        }
                        _ => {}
                    },
                    Ok(_) => {}
                    Err(e) if is_timeout(&e) => {}
                    Err(e) => return Err(fail(e.into())),
                }
            }
        }

        // 等程式結束，傳回它的結束碼。
        let report = |code: i32| {
            if json {
                println!("{}", json!({ "session": id, "exit_code": code }));
            }
            Ok(code)
        };
        if let Some(code) = info.exit_code {
            return report(code);
        }
        if info.pending {
            return Err(fail(
                anyhow!("會話 {id} 待續，沒有程式在跑（plume resume {id} 重新開始）").into(),
            ));
        }
        loop {
            if deadline.is_some_and(|d| Instant::now() >= d) {
                return Err(Failure(code::TIMEOUT, anyhow!("逾時，程式還在跑")));
            }
            match c.recv() {
                Ok(Envelope::Control(b)) => match serde_json::from_slice(&b) {
                    Ok(ServerMessage::Event {
                        event: Event::SessionExited { session, code },
                    }) if session == id => return report(code),
                    Ok(ServerMessage::Event {
                        event: Event::SessionClosed { session },
                    }) if session == id => {
                        return Err(fail(anyhow!("會話被關閉了").into()));
                    }
                    _ => {}
                },
                Ok(_) => {}
                // 讀取逾時：回頭檢查期限；連線斷了：wait 失敗。
                Err(e) if is_timeout(&e) => {}
                Err(e) => return Err(fail(e.into())),
            }
        }
    }

    fn is_timeout(e: &anyhow::Error) -> bool {
        e.downcast_ref::<std::io::Error>()
            .or_else(|| e.root_cause().downcast_ref::<std::io::Error>())
            .is_some_and(|io| {
                matches!(
                    io.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                )
            })
    }

    /// 環境裡的 `PLUME_TERMINAL`（plumed 給終端裡的程式設定的）。
    fn env_terminal() -> Option<u64> {
        std::env::var("PLUME_TERMINAL").ok()?.trim().parse().ok()
    }

    /// 這個程序所在的 Plume 終端；不在 Plume 的終端裡（沒有 `PLUME_TERMINAL`）是 None。
    ///
    /// 環境變數可能是別的終端留下的：Codex 在共用的背景服務裡跑工具，環境是服務啟動時的。
    /// 所以先問 plumed（它從這個程序往上找）；它認不出、而且這是代理共用的背景服務時就報錯、
    /// 請呼叫者指名，不拿可能不對的終端去交接或回報。
    fn own_terminal() -> Result<Option<u64>, Failure> {
        let Some(env) = env_terminal() else {
            return Ok(None);
        };
        let Ok(mut c) = connect() else {
            return Ok(Some(env));
        };
        match c.call(Request::Whoami) {
            Ok(Response::Whoami {
                session: Some(id), ..
            }) => Ok(Some(id)),
            Ok(Response::Whoami {
                session: None,
                shared: Some(agent),
            }) => Err(usage(format!(
                "認不出這是哪個終端：這個命令在 {agent} 共用的背景服務裡執行，\
                 環境裡的 PLUME_TERMINAL={env} 可能是別的終端留下的。指名終端 ID（plume ls 看）"
            ))),
            // 舊版 plumed 不認得這個呼叫；或程序脫離了終端（tmux、nohup）：照環境變數。
            _ => Ok(Some(env)),
        }
    }

    /// 自己的終端；不在 Plume 的終端裡就是用法錯誤（要指名 `what`）。
    fn need_own(what: &str) -> Result<u64, Failure> {
        own_terminal()?.ok_or_else(|| usage(format!("需要{what}（不在 Plume 的終端裡）")))
    }

    fn report(args: &[String]) -> Result<i32, Failure> {
        let p = Parsed::new(
            args,
            &[
                "--state",
                "--reason",
                "--detail",
                "--activity",
                "--plan",
                "--tests",
                "--agent",
                "--agent-session",
                "--branch",
                "--cwd",
                "--step",
                "--message",
            ],
            &["--end"],
        )?;
        let id = match p.positional.first() {
            Some(_) => p.session()?,
            None => need_own("會話 ID")?,
        };
        let parse_with = |flag: &str, f: &dyn Fn(&str) -> bool| -> Result<(), Failure> {
            match p.value(flag) {
                Some(v) if !f(v) => Err(usage(format!("{flag} 的值不對：{v}"))),
                _ => Ok(()),
            }
        };
        parse_with("--state", &|v| AgentState::parse(v).is_some())?;
        parse_with("--reason", &|v| BlockReason::parse(v).is_some())?;
        parse_with("--plan", &|v| plume_agents::Progress::parse(v).is_some())?;
        parse_with("--tests", &|v| plume_agents::Progress::parse(v).is_some())?;
        parse_with("--step", &|v| v == "ok" || v == "failed")?;
        let text = |flag: &str| p.value(flag).map(str::to_owned);
        let report = Report {
            state: p.value("--state").and_then(AgentState::parse),
            reason: p.value("--reason").and_then(BlockReason::parse),
            detail: text("--detail"),
            agent: text("--agent"),
            agent_session: text("--agent-session"),
            activity: text("--activity"),
            branch: text("--branch"),
            cwd: text("--cwd"),
            plan: p.value("--plan").and_then(plume_agents::Progress::parse),
            tests: p.value("--tests").and_then(plume_agents::Progress::parse),
            step: p.value("--step").map(|v| {
                if v == "failed" {
                    plume_agents::Step::Failed
                } else {
                    plume_agents::Step::Ok
                }
            }),
            ended: p.has("--end"),
            message: p.value("--message").map(str::to_owned),
            prompt: None,
        };
        let mut c = connect()?;
        find(&mut c, id)?;
        c.call(Request::Report {
            session: Some(id),
            source: Source::Protocol,
            report,
        })?;
        Ok(code::OK)
    }

    /// `plume approve q-3` / `plume deny q-3`。
    /// 給了數字就是會話 ID，不然在 Plume 的終端裡用自己的。回傳 ID 與剩下的參數。
    fn session_or_own(positional: &[String]) -> Result<(u64, &[String]), Failure> {
        match positional.first().map(|a| a.parse::<u64>()) {
            Some(Ok(id)) => Ok((id, &positional[1..])),
            _ => Ok((need_own("會話 ID")?, positional)),
        }
    }

    fn changes(args: &[String]) -> Result<i32, Failure> {
        let p = Parsed::new(args, &[], &["--json"])?;
        let (id, rest) = session_or_own(&p.positional)?;
        if !rest.is_empty() {
            return Err(usage("plume changes [ID] [--json]"));
        }
        let mut c = connect()?;
        find(&mut c, id)?;
        let Response::Changes { root, changes } = c.call(Request::Changes { session: id })? else {
            return Err(anyhow!("意外的回覆").into());
        };
        if p.has("--json") {
            println!(
                "{}",
                serde_json::json!({ "root": root, "changes": changes })
            );
            return Ok(code::OK);
        }
        let (Some(root), Some(ch)) = (root, changes) else {
            println!("終端 {id} 不在 git 倉庫裡");
            return Ok(code::OK);
        };
        let at = match (&ch.head.branch, &ch.head.sha) {
            (Some(b), _) => b.clone(),
            (None, Some(sha)) => format!("分離於 {}", &sha[..sha.len().min(7)]),
            (None, None) => "還沒有提交".into(),
        };
        println!("{}（{at}）· {}", root.display(), ch.stat());
        for f in &ch.files {
            let name = match &f.old_path {
                Some(old) => format!("{old} → {}", f.path),
                None => f.path.clone(),
            };
            let counts = if f.binary {
                "二進位".to_string()
            } else {
                format!("+{} −{}", f.insertions, f.deletions)
            };
            println!("{}  {name}  {counts}", f.status.mark());
        }
        Ok(code::OK)
    }

    fn diff(args: &[String]) -> Result<i32, Failure> {
        let p = Parsed::new(args, &[], &["--json"])?;
        let (id, rest) = session_or_own(&p.positional)?;
        let [path] = rest else {
            return Err(usage("plume diff [ID] PATH [--json]"));
        };
        let mut c = connect()?;
        find(&mut c, id)?;
        // 改名的檔案：從變更清單找出原來的路徑（diff 兩邊都要）。
        let old_path = match c.call(Request::Changes { session: id })? {
            Response::Changes {
                changes: Some(ch), ..
            } => ch
                .files
                .into_iter()
                .find(|f| &f.path == path)
                .and_then(|f| f.old_path),
            _ => None,
        };
        let Response::Diff { diff } = c.call(Request::Diff {
            session: id,
            path: path.clone(),
            old_path,
        })?
        else {
            return Err(anyhow!("意外的回覆").into());
        };
        if p.has("--json") {
            println!(
                "{}",
                serde_json::to_string(&diff).map_err(anyhow::Error::from)?
            );
            return Ok(code::OK);
        }
        if diff.binary {
            println!("{path}：二進位檔案");
            return Ok(code::OK);
        }
        for h in &diff.hunks {
            println!(
                "@@ -{},{} +{},{} @@ {}",
                h.old_start, h.old_lines, h.new_start, h.new_lines, h.section
            );
            for l in &h.lines {
                let mark = match l.kind {
                    plume_git::LineKind::Context => ' ',
                    plume_git::LineKind::Add => '+',
                    plume_git::LineKind::Del => '-',
                };
                println!("{mark}{}", l.text);
            }
        }
        if diff.truncated {
            println!("（太長，只列出前 {} 行）", plume_git::MAX_DIFF_LINES);
        }
        Ok(code::OK)
    }

    fn handoff(args: &[String]) -> Result<i32, Failure> {
        use plume_handoff::{DiffMode, Permission, Spec, Target};
        if let Some(action) = args.first().and_then(|a| match a.as_str() {
            "send" => Some(plume_ipc::HandoffAction::Send),
            "cancel" => Some(plume_ipc::HandoffAction::Cancel),
            "retry" => Some(plume_ipc::HandoffAction::Retry),
            _ => None,
        }) {
            return handoff_act(action, &args[1..]);
        }
        let p = Parsed::new(
            args,
            &[
                "--to",
                "--task",
                "--accept",
                "--diff",
                "--notes",
                "--timeout",
            ],
            &[
                "--write",
                "--draft",
                "--no-summary",
                "--preview",
                "--wait",
                "--json",
            ],
        )?;
        let from = match p.positional.as_slice() {
            [] => need_own("交出者的會話 ID")?,
            [id] => id
                .parse()
                .map_err(|_| usage(format!("會話 ID 要是數字：{id}")))?,
            _ => return Err(usage("plume handoff [ID] --to ID|claude|codex --task TEXT")),
        };
        let to = p.value("--to").ok_or_else(|| {
            usage("要指名接手者：--to <會話 ID>，或 --to claude|codex 開新的代理")
        })?;
        let to = match to.parse::<u64>() {
            Ok(session) => Target::Terminal { session },
            Err(_) => Target::New { agent: to.into() },
        };
        // 標準輸入只能讀一次：--task 和 --notes 只有一個可以是 -。
        let mut stdin_used = false;
        let mut text = |name: &str| -> Result<Option<String>, Failure> {
            match p.value(name) {
                Some("-") if stdin_used => Err(usage("只有一個選項可以從標準輸入讀")),
                Some("-") => {
                    stdin_used = true;
                    let mut s = String::new();
                    std::io::stdin()
                        .read_to_string(&mut s)
                        .map_err(anyhow::Error::from)?;
                    Ok(Some(s))
                }
                v => Ok(v.map(str::to_owned)),
            }
        };
        let task = text("--task")?
            .filter(|t| !t.trim().is_empty())
            .ok_or_else(|| usage("要寫任務：--task TEXT"))?;
        let acceptance = text("--accept")?.unwrap_or_default();
        let notes = text("--notes")?;
        let diff = match p.value("--diff").unwrap_or("files") {
            "none" => DiffMode::None,
            "files" => DiffMode::Files,
            "full" => DiffMode::Full,
            other => return Err(usage(format!("--diff 要是 none、files、full：{other}"))),
        };
        let timeout = match p.value("--timeout") {
            Some(v) => Some(Duration::from_secs_f64(
                v.parse::<f64>()
                    .ok()
                    .filter(|s| *s >= 0.0)
                    .ok_or_else(|| usage(format!("--timeout 要是秒數：{v}")))?,
            )),
            None => None,
        };
        let spec = Spec {
            from,
            to,
            task,
            acceptance,
            summary: !p.has("--no-summary"),
            output: None,
            notes,
            diff,
            permission: if p.has("--write") {
                Permission::Write
            } else {
                Permission::ReadOnly
            },
            draft: p.has("--draft"),
        };
        let json = p.has("--json");
        let mut c = connect()?;
        if p.has("--preview") {
            let Response::Preview { text } = c.call(Request::HandoffPreview(spec))? else {
                return Err(anyhow!("意外的回覆").into());
            };
            if json {
                println!("{}", json!({ "text": text }));
            } else {
                print!("{text}");
            }
            return Ok(code::OK);
        }
        let Response::Handoff { handoff, duplicate } = c.call(Request::Handoff(spec))? else {
            return Err(anyhow!("意外的回覆").into());
        };
        if !p.has("--wait") {
            if json {
                println!("{}", json!({ "handoff": handoff, "duplicate": duplicate }));
            } else if duplicate {
                println!(
                    "已經有同樣的交接 {}（{}；同一個終端、同一個基準提交），沒有開新的",
                    handoff.label(),
                    handoff.state.name()
                );
            } else {
                println!(
                    "{} {}：{}",
                    handoff.label(),
                    handoff.state.name(),
                    describe(&handoff)
                );
            }
            return Ok(code::OK);
        }
        if !json {
            eprintln!(
                "{} {}{}，等它做完…",
                handoff.label(),
                handoff.state.name(),
                if duplicate {
                    "（已經有同樣的交接，等那一張）"
                } else {
                    ""
                }
            );
        }
        wait_handoff(&mut c, *handoff, timeout, json)
    }

    /// 「交給 codex（新終端）· 唯讀 · 2 個檔案 · +13 −3」。
    fn describe(h: &plume_handoff::Handoff) -> String {
        let to = match (&h.to, h.to_session) {
            (plume_handoff::Target::Terminal { session }, _) => format!("交給終端 {session}"),
            (plume_handoff::Target::New { agent }, Some(s)) => format!("交給 {agent}（終端 {s}）"),
            (plume_handoff::Target::New { agent }, None) => format!("交給新的 {agent}"),
        };
        let mut parts = vec![to];
        parts.push(match h.permission {
            plume_handoff::Permission::ReadOnly => "唯讀".into(),
            plume_handoff::Permission::Write => "可寫".into(),
        });
        if let Some(w) = &h.worktree {
            parts.push(w.stat.to_string());
        }
        parts.join(" · ")
    }

    /// 等交接結束：完成時印出接手者的回覆；失敗、取消是錯誤。
    fn wait_handoff(
        c: &mut plume_ipc::Client,
        mut h: plume_handoff::Handoff,
        timeout: Option<Duration>,
        json: bool,
    ) -> Result<i32, Failure> {
        use plume_handoff::State;
        let deadline = timeout.map(|t| Instant::now() + t);
        c.set_read_timeout(Some(Duration::from_millis(100)))?;
        while !h.state.finished() {
            if deadline.is_some_and(|d| Instant::now() >= d) {
                return Err(Failure(
                    code::TIMEOUT,
                    anyhow!("逾時，{} 還在{}", h.label(), h.state.name()),
                ));
            }
            match c.recv() {
                Ok(Envelope::Control(b)) => {
                    if let Ok(ServerMessage::Event {
                        event: Event::Handoff { handoff },
                    }) = serde_json::from_slice(&b)
                        && handoff.id == h.id
                    {
                        h = *handoff;
                    }
                }
                Ok(_) => {}
                Err(e) if is_timeout(&e) => {}
                Err(e) => return Err(e.into()),
            }
        }
        if json {
            println!(
                "{}",
                serde_json::to_string(&h).map_err(anyhow::Error::from)?
            );
        }
        match h.state {
            State::Done => {
                if !json {
                    println!(
                        "{}",
                        h.result.as_deref().unwrap_or("（接手者沒有留下回覆）")
                    );
                }
                Ok(code::OK)
            }
            _ => Err(anyhow!(
                "{} {}{}",
                h.label(),
                h.state.name(),
                h.error
                    .as_deref()
                    .map(|e| format!("：{e}"))
                    .unwrap_or_default()
            )
            .into()),
        }
    }

    fn handoff_act(action: plume_ipc::HandoffAction, args: &[String]) -> Result<i32, Failure> {
        let p = Parsed::new(args, &[], &["--json"])?;
        let [label] = p.positional.as_slice() else {
            return Err(usage("要指名交接，例如 h-3（plume handoffs 的 ID 欄）"));
        };
        let id = plume_handoff::parse_label(label)
            .ok_or_else(|| usage(format!("{label} 不是交接編號：交接編號長得像 h-3")))?;
        let mut c = connect()?;
        let Response::Handoff { handoff, duplicate } = c.call(Request::HandoffAct {
            handoff: id,
            action,
        })?
        else {
            return Err(anyhow!("意外的回覆").into());
        };
        if p.has("--json") {
            println!("{}", json!({ "handoff": handoff, "duplicate": duplicate }));
        } else if duplicate {
            println!(
                "已經有同樣的交接 {}（{}），沒有再送",
                handoff.label(),
                handoff.state.name()
            );
        } else {
            println!("{} {}", handoff.label(), handoff.state.name());
        }
        Ok(code::OK)
    }

    fn parallel(args: &[String]) -> Result<i32, Failure> {
        match args.first().map(String::as_str) {
            Some("ls") => return runs(&args[1..]),
            Some("show") => return run_show(&args[1..]),
            Some("adopt") => return run_act(&args[1..], true),
            Some("clean") => return run_act(&args[1..], false),
            _ => {}
        }
        let p = Parsed::new(
            args,
            &["--agents", "--task", "--accept", "--timeout"],
            &["--wait", "--json"],
        )?;
        let (from, rest) = match p.positional.first().map(|a| a.parse::<u64>()) {
            Some(Ok(id)) => (id, &p.positional[1..]),
            _ => (need_own("來源終端的會話 ID")?, p.positional.as_slice()),
        };
        let task = match p.value("--task") {
            Some(t) if !rest.is_empty() => {
                return Err(usage(format!(
                    "任務給了兩次：--task {t:?} 與 {:?}",
                    rest.join(" ")
                )));
            }
            Some(t) => t.to_owned(),
            None => rest.join(" "),
        };
        if task.trim().is_empty() {
            return Err(usage(
                "要寫任務：plume parallel \"實作分頁 API\" --agents claude,codex",
            ));
        }
        let agents: Vec<String> = p
            .value("--agents")
            .unwrap_or("claude,codex")
            .split(',')
            .map(|a| a.trim().to_owned())
            .filter(|a| !a.is_empty())
            .collect();
        let timeout = match p.value("--timeout") {
            Some(v) => Some(Duration::from_secs_f64(
                v.parse::<f64>()
                    .ok()
                    .filter(|s| *s >= 0.0)
                    .ok_or_else(|| usage(format!("--timeout 要是秒數：{v}")))?,
            )),
            None => None,
        };
        let spec = plume_handoff::RunSpec {
            from,
            agents,
            task,
            acceptance: p.value("--accept").unwrap_or_default().to_owned(),
        };
        let json = p.has("--json");
        let mut c = connect()?;
        let Response::Run { run } = c.call(Request::Parallel(spec))? else {
            return Err(anyhow!("意外的回覆").into());
        };
        if !p.has("--wait") {
            if json {
                println!("{}", json!({ "run": run }));
            } else {
                started(&run);
            }
            return Ok(code::OK);
        }
        if !json {
            started(&run);
            eprintln!("等每個代理做完…");
        }
        wait_run(&mut c, *run, timeout, json)
    }

    fn started(run: &plume_handoff::Run) {
        println!("{} 開始：{}", run.label(), run.task);
        if let Some(n) = &run.note {
            println!("注意：{n}");
        }
        for (i, l) in run.lanes.iter().enumerate() {
            println!(
                "  {} {:<9} {}  {}",
                i + 1,
                l.name,
                plume_handoff::label(l.handoff),
                l.worktree.display()
            );
        }
    }

    /// 每個 lane 都結束、量好了。
    fn settled(r: &plume_handoff::Run) -> bool {
        r.finished() && (r.cleaned || r.lanes.iter().all(|l| l.measured))
    }

    fn wait_run(
        c: &mut plume_ipc::Client,
        mut run: plume_handoff::Run,
        timeout: Option<Duration>,
        json: bool,
    ) -> Result<i32, Failure> {
        let deadline = timeout.map(|t| Instant::now() + t);
        c.set_read_timeout(Some(Duration::from_millis(100)))?;
        while !settled(&run) {
            if deadline.is_some_and(|d| Instant::now() >= d) {
                return Err(Failure(
                    code::TIMEOUT,
                    anyhow!("逾時，{} 還沒全部做完\n{}", run.label(), run.compare()),
                ));
            }
            match c.recv() {
                Ok(Envelope::Control(b)) => {
                    if let Ok(ServerMessage::Event {
                        event: Event::Run { run: r },
                    }) = serde_json::from_slice(&b)
                        && r.id == run.id
                    {
                        run = *r;
                    }
                }
                Ok(_) => {}
                Err(e) if is_timeout(&e) => {}
                Err(e) => return Err(e.into()),
            }
        }
        if json {
            println!(
                "{}",
                serde_json::to_string(&run).map_err(anyhow::Error::from)?
            );
        } else {
            print!("{}", run.compare());
            println!(
                "採用其中一個：plume parallel adopt {} <編號或代理>",
                run.label()
            );
        }
        if run
            .lanes
            .iter()
            .any(|l| l.state == plume_handoff::State::Done)
        {
            Ok(code::OK)
        } else {
            Err(anyhow!("{} 沒有一個代理做完", run.label()).into())
        }
    }

    fn list_runs() -> Result<Vec<plume_handoff::Run>, Failure> {
        // 沒有 daemon 就是沒有並行執行：不為了列出而啟動它。
        match plume_ipc::connect(&plume_ipc::socket_path(), "cli") {
            Ok(mut c) => match c.call(Request::Runs)? {
                Response::Runs { runs } => Ok(runs),
                other => Err(anyhow!("意外的回覆：{other:?}").into()),
            },
            Err(_) => Ok(Vec::new()),
        }
    }

    fn runs(args: &[String]) -> Result<i32, Failure> {
        let p = Parsed::new(args, &[], &["--json"])?;
        let list = list_runs()?;
        if p.has("--json") {
            println!(
                "{}",
                serde_json::to_string(&list).map_err(anyhow::Error::from)?
            );
            return Ok(code::OK);
        }
        let snake = |s: plume_handoff::State| {
            serde_json::to_value(s)
                .ok()
                .and_then(|v| v.as_str().map(str::to_owned))
                .unwrap_or_default()
        };
        println!("{:<6} {:<9} {:<28} TASK", "ID", "STATE", "LANES");
        for r in &list {
            let state = if r.cleaned {
                "cleaned"
            } else if r.adopted.is_some() {
                "adopted"
            } else if r.finished() {
                "finished"
            } else {
                "running"
            };
            let lanes: Vec<String> = r
                .lanes
                .iter()
                .map(|l| format!("{}:{}", l.name, snake(l.state)))
                .collect();
            println!(
                "{:<6} {:<9} {:<28} {}",
                r.label(),
                state,
                lanes.join(","),
                r.task.lines().next().unwrap_or("")
            );
        }
        Ok(code::OK)
    }

    fn pick_run(label: &str) -> Result<u64, Failure> {
        plume_handoff::run::parse_run_label(label)
            .ok_or_else(|| usage(format!("{label} 不是並行執行的編號：長得像 p-3")))
    }

    fn run_show(args: &[String]) -> Result<i32, Failure> {
        let p = Parsed::new(args, &[], &["--json"])?;
        let [label] = p.positional.as_slice() else {
            return Err(usage("plume parallel show p-N"));
        };
        let id = pick_run(label)?;
        let run = list_runs()?
            .into_iter()
            .find(|r| r.id == id)
            .ok_or_else(|| anyhow!("沒有並行執行 p-{id}"))?;
        if p.has("--json") {
            println!(
                "{}",
                serde_json::to_string(&run).map_err(anyhow::Error::from)?
            );
        } else {
            print!("{}", run.compare());
            for (i, l) in run.lanes.iter().enumerate() {
                if let Some(r) = &l.result {
                    println!("\n── {} {} ──\n{r}", i + 1, l.name);
                }
            }
        }
        Ok(code::OK)
    }

    fn run_act(args: &[String], adopt: bool) -> Result<i32, Failure> {
        let p = Parsed::new(args, &[], &["--force", "--json"])?;
        let action = match (adopt, p.positional.as_slice()) {
            (true, [label, lane]) => (
                pick_run(label)?,
                plume_ipc::RunAction::Adopt { lane: lane.clone() },
            ),
            (false, [label]) => (
                pick_run(label)?,
                plume_ipc::RunAction::Clean {
                    force: p.has("--force"),
                },
            ),
            (true, _) => return Err(usage("plume parallel adopt p-N LANE")),
            (false, _) => return Err(usage("plume parallel clean p-N [--force]")),
        };
        let mut c = connect()?;
        let Response::Run { run } = c.call(Request::RunAct {
            run: action.0,
            action: action.1,
        })?
        else {
            return Err(anyhow!("意外的回覆").into());
        };
        if p.has("--json") {
            println!("{}", json!({ "run": run }));
        } else if adopt {
            let l = &run.lanes[run.adopted.unwrap_or(0)];
            println!(
                "{}：採用 {}，它的變更已經套到 {}（還沒提交）",
                run.label(),
                l.name,
                run.root.display()
            );
            println!(
                "不要了的 worktree 與分支：plume parallel clean {}",
                run.label()
            );
        } else {
            println!("{}：worktree 與分支已經清掉", run.label());
        }
        Ok(code::OK)
    }

    fn broadcast(args: &[String]) -> Result<i32, Failure> {
        use std::io::IsTerminal;
        let p = Parsed::new(
            args,
            &["--to", "--agent"],
            &["--yes", "--dry-run", "--json"],
        )?;
        let text = match p.positional.as_slice() {
            [dash] if dash == "-" => {
                let mut s = String::new();
                std::io::stdin()
                    .read_to_string(&mut s)
                    .map_err(anyhow::Error::from)?;
                s
            }
            words => words.join(" "),
        };
        if text.trim().is_empty() {
            return Err(usage(
                "要寫廣播的內容：plume broadcast \"等 main rebase 完再繼續\"",
            ));
        }
        let to = match p.value("--to") {
            Some(list) => list
                .split(',')
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .map(|s| {
                    s.parse::<u64>()
                        .map_err(|_| usage(format!("--to 要是會話 ID，用逗號分開：{s}")))
                })
                .collect::<Result<Vec<_>, _>>()?,
            None => Vec::new(),
        };
        // 發的人只是標示：認不出是哪個終端就不寫。
        let from = own_terminal().ok().flatten();
        let spec = |dry_run| plume_ipc::BroadcastSpec {
            from,
            to: to.clone(),
            agent: p.value("--agent").map(str::to_owned),
            text: text.clone(),
            dry_run,
        };
        let json = p.has("--json");
        let mut c = connect()?;
        let call =
            |c: &mut plume_ipc::Client, dry_run| -> Result<Vec<plume_ipc::Delivery>, Failure> {
                match c.call(Request::Broadcast(spec(dry_run)))? {
                    Response::Broadcast { deliveries } => Ok(deliveries),
                    other => Err(anyhow!("意外的回覆：{other:?}").into()),
                }
            };
        let list = |ds: &[plume_ipc::Delivery], out: &mut dyn Write| {
            for d in ds {
                let _ = writeln!(
                    out,
                    "  {:<4} {:<8} {:<8} {}",
                    d.session,
                    d.agent.as_deref().unwrap_or("—"),
                    d.state.as_str(),
                    match &d.reason {
                        None => "送".to_string(),
                        Some(r) => format!("不送：{r}"),
                    }
                );
            }
        };
        let plan = call(&mut c, true)?;
        let n = plan.iter().filter(|d| d.send).count();
        if p.has("--dry-run") {
            if json {
                println!("{}", json!({ "deliveries": plan }));
            } else {
                println!("會送給 {n} 個終端：");
                list(&plan, &mut std::io::stdout());
            }
            return Ok(code::OK);
        }
        if n == 0 {
            let mut msg = String::from("沒有可以送的終端");
            if !plan.is_empty() {
                let mut buf = Vec::new();
                list(&plan, &mut buf);
                msg.push_str(&format!("：\n{}", String::from_utf8_lossy(&buf).trim_end()));
            }
            return Err(anyhow!(msg).into());
        }
        if !p.has("--yes") {
            if !std::io::stdin().is_terminal() {
                let mut buf = Vec::new();
                list(&plan, &mut buf);
                return Err(usage(format!(
                    "廣播要先確認收件者：\n{}\n確認後加 --yes",
                    String::from_utf8_lossy(&buf).trim_end()
                )));
            }
            let mut err = std::io::stderr();
            let _ = writeln!(err, "廣播給 {n} 個終端：");
            list(&plan, &mut err);
            let _ = write!(err, "「{}」\n送出？[y/N] ", text.trim());
            let _ = err.flush();
            let mut answer = String::new();
            std::io::stdin()
                .read_line(&mut answer)
                .map_err(anyhow::Error::from)?;
            if !matches!(answer.trim(), "y" | "Y" | "yes") {
                eprintln!("沒有送");
                return Ok(code::ERROR);
            }
        }
        let done = call(&mut c, false)?;
        if json {
            println!("{}", json!({ "deliveries": done }));
        } else {
            let sent: Vec<String> = done
                .iter()
                .filter(|d| d.send)
                .map(|d| d.session.to_string())
                .collect();
            println!("送給了 {} 個終端（{}）", sent.len(), sent.join("、"));
            for d in done.iter().filter(|d| !d.send) {
                println!(
                    "  {} 沒送：{}",
                    d.session,
                    d.reason.as_deref().unwrap_or("")
                );
            }
        }
        Ok(code::OK)
    }

    fn handoffs(args: &[String]) -> Result<i32, Failure> {
        let p = Parsed::new(args, &[], &["--json"])?;
        // 沒有 daemon 就是沒有交接：不為了列出而啟動它。
        let list = match plume_ipc::connect(&plume_ipc::socket_path(), "cli") {
            Ok(mut c) => match c.call(Request::Handoffs)? {
                Response::Handoffs { handoffs } => handoffs,
                other => return Err(anyhow!("意外的回覆：{other:?}").into()),
            },
            Err(e) => super::no_daemon_is_empty(e)?,
        };
        if p.has("--json") {
            println!(
                "{}",
                serde_json::to_string(&list).map_err(anyhow::Error::from)?
            );
            return Ok(code::OK);
        }
        let mut out = std::io::stdout().lock();
        let _ = writeln!(
            out,
            "{:<6} {:<10} {:<5} {:<16} TASK",
            "ID", "STATE", "FROM", "TO"
        );
        for h in &list {
            let state = serde_json::to_value(h.state)
                .ok()
                .and_then(|v| v.as_str().map(str::to_owned))
                .unwrap_or_default();
            let to = match (&h.to, h.to_session) {
                (plume_handoff::Target::Terminal { session }, _) => session.to_string(),
                (plume_handoff::Target::New { agent }, Some(s)) => format!("{agent}:{s}"),
                (plume_handoff::Target::New { agent }, None) => format!("{agent}:new"),
            };
            let task: String = h
                .task
                .lines()
                .next()
                .unwrap_or("")
                .chars()
                .take(60)
                .collect();
            let _ = writeln!(
                out,
                "{:<6} {:<10} {:<5} {:<16} {}",
                h.label(),
                state,
                h.from.session,
                to,
                task
            );
        }
        Ok(code::OK)
    }

    fn answer(args: &[String], allow: bool) -> Result<i32, Failure> {
        let p = Parsed::new(args, &[], &[])?;
        let [request] = p.positional.as_slice() else {
            return Err(usage("要指名一個請求，例如 q-3（plume ls 的 AGENT 欄）"));
        };
        if !request.starts_with("q-") {
            return Err(usage(format!("{request} 不是請求編號：請求編號長得像 q-3")));
        }
        let mut c = connect()?;
        match c.call(Request::Answer {
            request: request.clone(),
            allow,
        })? {
            Response::Answered { closed: true, .. } => Ok(code::OK),
            Response::Answered {
                session,
                closed: false,
            } => Err(anyhow!("送出了按鍵，但對話框還在：到終端 {session} 看看").into()),
            other => Err(anyhow!("意外的回覆：{other:?}").into()),
        }
    }

    fn integrate(args: &[String]) -> Result<i32, Failure> {
        use plume_agents::hooks::Agent;
        use plume_agents::integrate as ig;
        let p = Parsed::new(args, &[], &["--uninstall", "--status", "--dry-run"])?;
        let agent = p
            .positional
            .first()
            .and_then(|a| Agent::parse(a))
            .ok_or_else(|| usage("plume integrate claude|codex"))?;
        let home = std::env::var_os("HOME")
            .map(std::path::PathBuf::from)
            .ok_or_else(|| anyhow!("沒有 HOME"))?;
        let paths = ig::Paths::of(agent, &home, |k| std::env::var(k).ok());
        let fail = |e: ig::anyhow_lite::Error| Failure(code::ERROR, anyhow!("{e}"));
        let name = match agent {
            Agent::Claude => "Claude Code",
            Agent::Codex => "Codex",
        };
        let dry = p.has("--dry-run");
        if p.has("--status") {
            let (n, skill) = ig::status_files(&paths).map_err(fail)?;
            println!(
                "{name}：{}（{}）；技能文件{}",
                if n > 0 {
                    format!("裝了 {n} 個 Plume 的 hook")
                } else {
                    "沒有裝 Plume 的 hook".into()
                },
                paths.hooks.display(),
                if skill { "在" } else { "不在" }
            );
            return Ok(code::OK);
        }
        if p.has("--uninstall") {
            let o = ig::uninstall_files(&paths, dry).map_err(fail)?;
            println!(
                "{}從 {} 拿掉 {} 個 Plume 的 hook{}",
                if dry { "（試跑）會" } else { "" },
                o.hooks_file.display(),
                o.hooks,
                o.backup
                    .map(|b| format!("（原檔備份在 {}）", b.display()))
                    .unwrap_or_default()
            );
            if let Some(s) = o.skill {
                println!(
                    "{}刪掉技能文件 {}",
                    if dry { "（試跑）會" } else { "" },
                    s.display()
                );
            }
            return Ok(code::OK);
        }
        let plume = std::env::current_exe()
            .and_then(std::fs::canonicalize)
            .map_err(anyhow::Error::from)?;
        let (o, text) = ig::install_files(agent, &paths, &plume, dry).map_err(fail)?;
        if dry {
            println!(
                "（試跑：沒有寫入任何檔案）{} 會變成：\n{text}",
                o.hooks_file.display()
            );
            return Ok(code::OK);
        }
        println!(
            "已在 {} 加入 {} 個 hook{}",
            o.hooks_file.display(),
            o.hooks,
            o.backup
                .map(|b| format!("（原檔備份在 {}）", b.display()))
                .unwrap_or_default()
        );
        if let Some(s) = o.skill {
            println!("技能文件：{}", s.display());
        }
        match agent {
            Agent::Claude => {
                println!("重新開始 claude 後生效。在 Plume 以外的終端裡，這些 hook 什麼都不做。")
            }
            Agent::Codex => println!(
                "Codex 只執行信任過的 hook：下次啟動 Codex 時選「Trust all and continue」（或在 Codex 裡輸入 /hooks），信任這 {} 個 hook。\n\
                 不在 Plume 裡的 Codex 也會跑這些 hook（Codex 在共用的背景服務裡跑 hook），plume 找不到它的終端就什麼都不記。",
                o.hooks
            ),
        }
        println!("拿掉：plume integrate {} --uninstall", agent.name());
        Ok(code::OK)
    }

    /// 代理的 hook：不在 Plume 的終端裡、plumed 不在、載荷看不懂，都安靜地成功結束，
    /// 什麼都不輸出（輸出會被代理當成 hook 的決定）。
    fn hook(args: &[String]) -> Result<i32, Failure> {
        let Some(agent) = args
            .first()
            .and_then(|a| plume_agents::hooks::Agent::parse(a))
        else {
            return Err(usage("plume hook claude|codex"));
        };
        // Claude Code 在自己的程序裡跑 hook：環境裡的 PLUME_TERMINAL 就是它的終端（不在 Plume 裡
        // 就什麼都不做）。Codex 在共用的背景服務裡跑 hook，環境是服務啟動時的（可能是別的終端，
        // 也可能沒有）：不指名，由 plumed 依代理的會話 ID、工作目錄與畫面上的指示找。
        let session = match agent {
            plume_agents::hooks::Agent::Claude => match env_terminal() {
                Some(id) => Some(id),
                None => return Ok(code::OK),
            },
            plume_agents::hooks::Agent::Codex => None,
        };
        let mut input = Vec::new();
        if std::io::stdin()
            .take(8 * 1024 * 1024)
            .read_to_end(&mut input)
            .is_err()
        {
            return Ok(code::OK);
        }
        let Ok(payload) = serde_json::from_slice::<serde_json::Value>(&input) else {
            return Ok(code::OK);
        };
        let report = plume_agents::hooks::report(agent, &payload);
        // 背景服務環境裡的 PLUME_SOCKET 可能是已經不在的 plumed：連不上就試預設的位置。
        let timeout = Duration::from_secs(2);
        let socket = plume_ipc::socket_path();
        let fallback = plume_ipc::default_socket_path();
        let Ok(mut c) = plume_ipc::connect_timeout(&socket, "hook", timeout).or_else(|e| {
            if socket == fallback {
                Err(e)
            } else {
                plume_ipc::connect_timeout(&fallback, "hook", timeout)
            }
        }) else {
            return Ok(code::OK);
        };
        // 不等回覆：daemon 會照順序處理同一條連線上的訊息，關閉連線前送出的也一樣。
        let _ = c.send(&Envelope::control(&Call {
            id: 1_000_000,
            request: Request::Report {
                session,
                source: Source::Hook,
                report,
            },
        }));
        Ok(code::OK)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_command_has_its_own_help() {
        for c in COMMANDS.iter().filter(|c| **c != "help") {
            let h = command_help(c);
            assert!(h.starts_with("  plume "), "{c} 沒有自己的說明：{h}");
            assert!(h.contains("結束碼"), "{c}");
        }
        let h = command_help("handoff");
        assert!(h.contains("plume handoff send|cancel|retry"), "{h}");
        assert!(!h.contains("plume handoffs"), "handoffs 是另一個命令：{h}");
        assert_eq!(command_help("cue"), h);
        assert!(command_help("deny").contains("plume deny REQUEST"));
        let ls = command_help("ls");
        assert!(!ls.contains("plume spawn"), "{ls}");
        assert!(command_help("parallel").contains("plume parallel adopt"));
    }

    #[test]
    fn help_flags_before_the_program_or_double_dash() {
        assert!(wants_help("ls", &s(&["--help"])));
        assert!(wants_help("handoff", &s(&["--to", "2", "-h"])));
        assert!(!wants_help("send", &s(&["1", "--", "-h"])));
        assert!(wants_help("spawn", &s(&["-h"])));
        assert!(wants_help("spawn", &s(&["--cwd", "x", "--help"])));
        assert!(!wants_help("spawn", &s(&["vim", "--help"])));
        assert!(!wants_help("spawn", &s(&["--", "-h"])));
    }

    #[test]
    fn typos_suggest_the_closest_command() {
        assert_eq!(closest("lss"), Some("ls"));
        assert_eq!(closest("hanoff"), Some("handoff"));
        assert_eq!(closest("parralel"), Some("parallel"));
        assert_eq!(closest("xyzzy"), None);
        assert_eq!(run(&s(&["lss"])), Some(code::USAGE));
        assert_eq!(run(&s(&["--version"])), Some(code::OK));
        // 旗標是視窗的參數（--panes 等）：交給視窗。
        assert_eq!(run(&s(&["--panes", "2"])), None);
    }

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn parses_flags_and_positionals() {
        let p = Parsed::new(
            &s(&["--size", "80x24", "--json", "--", "ls", "-la"]),
            &["--size"],
            &["--json"],
        )
        .ok()
        .unwrap();
        assert_eq!(p.value("--size"), Some("80x24"));
        assert!(p.has("--json"));
        assert_eq!(p.positional, ["ls", "-la"]);

        // spawn：程式之後的參數不當成 plume 的選項。
        let p = Parsed::command(
            &s(&["--json", "vim", "--clean", "--json"]),
            &["--size"],
            &["--json"],
        )
        .ok()
        .unwrap();
        assert_eq!(p.positional, ["vim", "--clean", "--json"]);
        // 其他命令：選項放在 ID 後面也認得。
        let p = Parsed::new(&s(&["3", "--enter", "hi"]), &[], &["--enter"])
            .ok()
            .unwrap();
        assert!(p.has("--enter"));
        assert_eq!(p.positional, ["3", "hi"]);

        assert!(Parsed::new(&s(&["--nope"]), &[], &[]).is_err());
        assert!(Parsed::new(&s(&["--size"]), &["--size"], &[]).is_err());
        let p = Parsed::new(&s(&["12"]), &[], &[]).ok().unwrap();
        assert_eq!(p.session().ok(), Some(12));
        assert!(
            Parsed::new(&s(&["x"]), &[], &[])
                .ok()
                .unwrap()
                .session()
                .is_err()
        );
    }

    #[test]
    fn only_subcommands_are_cli() {
        assert_eq!(run(&s(&["--panes", "2"])), None);
        assert_eq!(run(&[]), None);
        assert_eq!(run(&s(&["help"])), Some(code::OK));
    }
}
