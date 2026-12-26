//! Unix socket 伺服器。
//!
//! 持久化（M2-04、M2-06）：socket 旁的 `plume.db` 記下每個終端（程式、目錄、尺寸、狀態）與它的回滾快照。
//! 快照在背景定期存（只存有變化的），daemon 正常結束前再存一次。daemon 重啟後每個終端都還原成
//! 沒有子程式的會話：上次還在跑的標為「待續」，`Resume` 用原來的程式與目錄重新開始。
//! 資料庫出錯只記 log，不影響終端本身。
//!
//! 代理狀態（M3）：每個終端一個 [`Arbiter`]。上報來自終端輸出裡的 OSC 7501（會話執行緒截取）、
//! `plume report` 與 `plume hook`（連線送來）；每秒重新仲裁一次（過時的判定讓位），
//! 終端的前景回到 shell 就表示代理不在了。狀態變了就廣播 [`Event::Agent`]。
//! 終端裡的程式拿到 `PLUME_TERMINAL`（會話 ID）與 `PLUME_SOCKET`，hook 用它們找回自己的終端。
//!
//! 畫面檢測（M3-07）：有代理（hook 說的，或前景程序是清單認得的代理）的終端，輸出停下來時、
//! 以及每秒（畫面變了的話）看一眼可見畫面，按檢測清單判斷，當作最低優先級的來源。
//! `PLUME_RECORD=<目錄>` 時，hook 或協議改變狀態後 0.6 秒錄下畫面，以那個狀態為標註
//! （黃金測試的 recorded 樣本；內容是使用者的畫面，留在本機，由使用者決定要不要分享）。

mod handoff;
mod handover;
mod parallel;
mod tutti;

use std::collections::HashMap;
use std::fs::{File, TryLockError};
use std::future::Future;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use plume_agents::screen::Detector;
use plume_agents::{AgentState, AgentStatus, Arbiter, Report, Source};
use plume_i18n::t;
use plume_ipc::{
    Call, Decoder, Envelope, Event, PROTOCOL, Reply, Request, Response, ServerMessage, SessionInfo,
    SpawnRequest, private_dir,
};
use plume_proto::{ClientMessage, GridSize, SessionId};
use plume_pty::Spawn;
use plume_session::{Control, Dormant, Options, Session, SessionEvent};
use plume_store::{AgentRecord, NewTerminal, Store, TerminalState};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::{Notify, broadcast, mpsc, oneshot, watch};

pub use handover::FORMAT as HANDOVER_FORMAT;

#[derive(Debug)]
pub enum BindError {
    /// 同一個 socket 已有 daemon 在跑。
    AlreadyRunning(PathBuf),
    Other(anyhow::Error),
}

impl std::fmt::Display for BindError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BindError::AlreadyRunning(p) => write!(
                f,
                "{}",
                t!("d-already-running", path = p.display().to_string())
            ),
            BindError::Other(e) => write!(f, "{e:#}"),
        }
    }
}

impl std::error::Error for BindError {}

impl From<anyhow::Error> for BindError {
    fn from(e: anyhow::Error) -> Self {
        BindError::Other(e)
    }
}

impl From<std::io::Error> for BindError {
    fn from(e: std::io::Error) -> Self {
        BindError::Other(e.into())
    }
}

/// 回滾快照多久存一次（只存有變化的會話）。
const SAVE_EVERY: Duration = Duration::from_secs(5);

/// 已取得單實例鎖、綁好 socket，還沒開始服務。
pub struct Daemon {
    listener: std::os::unix::net::UnixListener,
    path: PathBuf,
    /// 持有到程序結束：鎖在檔案描述子關閉時釋放，daemon 當掉也不會留下過期的鎖。
    lock: File,
    /// 上一個 plumed 交過來、還在跑的終端（[`Daemon::take_over`]）。
    taken: Option<handover::Taken>,
    store: Option<PathBuf>,
    save_every: Duration,
    record: Option<PathBuf>,
    agent_commands: HashMap<String, String>,
    manifests: Option<PathBuf>,
    stall: Duration,
    /// 測試用：資料庫的頁數上限（模擬磁碟滿）。
    store_pages: Option<u32>,
    /// 每個呼叫前照設定檔重新決定介面語言（plumed 程序；測試不跟，固定用預設語言）。
    follow_language: bool,
}

struct State {
    follow_language: bool,
    /// 要換成新版的請求。
    upgrade: mpsc::Sender<handover::Upgrade>,
    /// 正要換成新版：連線先不處理，不開始新的事。
    leaving: watch::Sender<bool>,
    /// 做到一半、不能被打斷的事有幾件。
    working: AtomicU64,
    shutdown: Notify,
    uid: u32,
    sessions: Mutex<HashMap<u64, Arc<Entry>>>,
    next_session: AtomicU64,
    session_events: async_channel::Sender<SessionEvent>,
    events: broadcast::Sender<Event>,
    opts: Options,
    store: Option<Mutex<Store>>,
    /// 資料庫的路徑（訊息用）。
    db_path: Option<PathBuf>,
    /// 存不下來的原因（M5-03）；None 是沒問題。
    storage: Mutex<Option<String>>,
    workspace: i64,
    /// GUI 的佈局（有資料庫時也存進去）。
    layout: Mutex<Option<String>>,
    /// 結束中：會話被 daemon 結束時不要把它們記成「已結束」或刪掉，下次啟動時是「待續」。
    stopping: AtomicBool,
    /// 給終端裡的程式的 `PLUME_SOCKET`。
    socket: PathBuf,
    /// 等你的請求編號（`q-1`、`q-2` …，整個 daemon 共用）。
    request_ids: AtomicU64,
    detector: Detector,
    /// `PLUME_RECORD`：錄下標註過的畫面樣本。
    record: Option<PathBuf>,
    /// 接回代理時用的執行檔（測試用；預設是清單裡的名字，經登入 shell 的 PATH 找）。
    agent_commands: HashMap<String, String>,
    /// 只看得到畫面的接手者，畫面空閒多久還沒回報結果，交接就算失敗。
    stall: Duration,
    /// 目錄 → git 工作目錄的快取。
    repos: crate::gitwatch::Repos,
    /// 交接單（M4-03）。
    handoffs: Mutex<handoff::Book>,
    /// 正在送出排隊中的交接（同時只有一個）。
    dispatching: AtomicBool,
    /// 並行執行（M4-06）。
    runs: Mutex<parallel::Runs>,
}

// 接回代理時，原來的程式是這些 shell 就經它執行（`-l -c '…; exec <shell> -l'`）。
use plume_pty::SHELLS;

/// 接回代理的程式與參數（見 [`State::agent_resume`]）。`login`：原來是登入 shell 時用哪個 shell。
fn resume_launch(
    launch: &Launch,
    rec: &AgentRecord,
    argv: &[String],
    is_agent: impl Fn(&str) -> bool,
    login: &str,
) -> Option<Launch> {
    let mut launch = launch.clone();
    if let Some(dir) = rec.cwd.clone().filter(|d| d.is_dir()) {
        launch.cwd = Some(dir);
    }
    let base = |p: &str| {
        Path::new(p)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    };
    let shell = match &launch.program {
        None => Some(login.to_owned()),
        Some(p) if SHELLS.contains(&base(p).as_str()) => Some(p.clone()),
        Some(_) => None,
    };
    match (shell, &launch.program) {
        (Some(sh), _) => {
            let cmd = argv
                .iter()
                .map(|a| sh_quote(a))
                .collect::<Vec<_>>()
                .join(" ");
            launch.args = vec![
                "-l".into(),
                "-c".into(),
                format!("{cmd}; exec {} -l", sh_quote(&sh)),
            ];
            launch.program = Some(sh);
        }
        // 終端直接跑代理（`plume spawn -- claude`）：用同一個執行檔接回。
        (None, Some(p)) if is_agent(&base(p)) => {
            launch.args = argv[1..].to_vec();
        }
        _ => return None,
    }
    Some(launch)
}

/// 單引號包起來給 shell（裡面的單引號寫成 `'\''`）。
fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// 代理狀態仲裁多久重新跑一次（過時、前景改變）。
const AGENT_TICK: Duration = Duration::from_secs(1);

/// 只看得到畫面（沒有 hook）的接手者，畫面空閒多久還沒回報結果，交接就算失敗。
const STALL: Duration = Duration::from_secs(20);

/// 做過的對話：代理最後說的話留多長（字元）、幾天以內的才列出來。
const PAST_MESSAGE: usize = 1200;
const PAST_DAYS: i64 = 30;

/// 找 hook 來自哪個終端時，畫面多久以內動過才算（見 [`State::reporter_by_screen`]）。
const REPORTER_RECENT_MS: u64 = 10_000;

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// 一個終端的代理狀態。
#[derive(Default)]
struct Agent {
    arbiter: Arbiter,
    /// 代理上報時終端的前景程序。之後前景回到 shell，就表示代理不在了（當掉、或沒有結束的 hook）。
    foreground: Option<u32>,
    /// 代理這一輪最後的回覆（Stop hook）：交接的結果、交出者的摘要。新的一輪開始時清掉。
    last_message: Option<String>,
    /// 使用者打到一半的字（遮過的）。
    draft: crate::draft::Draft,
    /// 上一則程式自己送的通知，與送的時刻。
    notified: Option<(u64, plume_agents::osc::Notification)>,
}

/// 重新開始一個會話需要的東西。
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Launch {
    /// None：登入 shell。
    program: Option<String>,
    args: Vec<String>,
    cwd: Option<PathBuf>,
    env: Vec<(String, String)>,
}

/// 終端裡的 PATH：後面補上 plumed 所在的資料夾（`plume` 和它放在一起）。從 Finder 開的 App，
/// PATH 裡沒有 plume；終端裡的 `plume report`、代理的 hook、你自己打的 `plume` 都要找得到它。
/// 放在最後：使用者自己裝的 plume 優先；登入 shell 的 path_helper 也會保留它。已經有了就是 None。
fn session_path() -> Option<&'static std::ffi::OsString> {
    static PATH: std::sync::OnceLock<Option<std::ffi::OsString>> = std::sync::OnceLock::new();
    PATH.get_or_init(|| {
        let dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
        let current = std::env::var_os("PATH").unwrap_or_default();
        if std::env::split_paths(&current).any(|p| p == dir) {
            return None;
        }
        std::env::join_paths(std::env::split_paths(&current).chain([dir])).ok()
    })
    .as_ref()
}

impl Launch {
    /// 只是一個登入 shell（沒有指定要跑什麼）：還沒打字以前是空的。
    fn plain_shell(&self) -> bool {
        let shell = |p: &str| {
            std::env::var("SHELL").is_ok_and(|s| s == p)
                || Path::new(p)
                    .file_name()
                    .is_some_and(|n| SHELLS.iter().any(|s| *s == n))
        };
        self.program.as_deref().is_none_or(shell) && self.args.iter().all(|a| a == "-l")
    }

    fn spawn(&self, session: u64, socket: &Path) -> Spawn {
        let mut spec = match &self.program {
            Some(p) => self.args.iter().fold(Spawn::new(p), |s, a| s.arg(a)),
            None => Spawn::login_shell(),
        };
        if let Some(dir) = &self.cwd {
            spec = spec.cwd(dir);
        }
        for (k, v) in &self.env {
            spec = spec.env(k, v);
        }
        if !self.env.iter().any(|(k, _)| k == "PATH")
            && let Some(path) = session_path()
        {
            spec = spec.env("PATH", path);
        }
        // 終端裡的程式（代理的 hook、plume report）用這兩個找回自己的終端。
        spec.env("PLUME_TERMINAL", session.to_string())
            .env("PLUME_SOCKET", socket)
    }
}

/// daemon 持有的一個會話。
struct Entry {
    session: Session,
    program: String,
    launch: Launch,
    /// 資料庫裡的終端 ID（跨 daemon 重啟不變）。
    terminal: Option<i64>,
    /// 最後存進資料庫的快照的序號。
    saved_seq: AtomicU64,
    agent: Mutex<Agent>,
    /// 資料庫裡記著的代理（daemon 重啟後接回用）。
    agent_record: Mutex<Option<AgentRecord>>,
    /// 上次看畫面時的序號（沒變就不必再看）。
    screen_seq: AtomicU64,
    /// 正在看畫面（同一個終端不同時看兩次）。
    detecting: AtomicBool,
    /// 畫面最後一次變化的時間（Unix 毫秒；找 hook 來自哪個終端時用）。
    screen_at: AtomicU64,
    /// 終端所在的 git 工作目錄與變更摘要。
    git: Mutex<crate::gitwatch::Watch>,
    /// 有人送過輸入，或一開始就指定了程式（見 [`Launch::plain_shell`]）。
    used: AtomicBool,
    /// 為了交接、並行執行開的（只在這一次 daemon 裡記得：之後的位置在佈局裡）。
    opened_for: std::sync::OnceLock<OpenedFor>,
}

/// 這個終端是為了哪張交接開的。
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
struct OpenedFor {
    /// 交出者的終端。
    from: u64,
    /// 並行執行。
    run: Option<u64>,
}

impl Entry {
    fn new(session: Session, program: String, launch: Launch, terminal: Option<i64>) -> Self {
        Self {
            session,
            program,
            launch,
            terminal,
            saved_seq: AtomicU64::new(0),
            agent: Mutex::default(),
            agent_record: Mutex::default(),
            screen_seq: AtomicU64::new(u64::MAX),
            detecting: AtomicBool::new(false),
            screen_at: AtomicU64::new(0),
            git: Mutex::default(),
            used: AtomicBool::new(true),
            opened_for: Default::default(),
        }
    }

    /// 有人在這個終端打了字（或 `plume send`）：不是沒用過的了，也記著輸入框裡有沒有打到一半的字。
    fn typed(&self, bytes: &[u8]) {
        self.used.store(true, Ordering::Relaxed);
        let mut a = self.agent.lock().unwrap();
        // 代理在等回答：按的是選項。
        let dialog = a.arbiter.status().state == AgentState::Blocked;
        a.draft.typed(bytes, dialog, std::time::Instant::now());
    }

    /// 現在貼上文字會和使用者打到一半的字黏在一起。
    fn typing(&self) -> bool {
        let a = self.agent.lock().unwrap();
        a.draft.busy(std::time::Instant::now())
    }

    /// 把輸入送進終端（plumed 自己送的：交接、廣播、回答）。
    fn input(&self, bytes: Vec<u8>) {
        self.used.store(true, Ordering::Relaxed);
        self.session.input(bytes);
    }
}

impl State {
    /// 寫一筆進資料庫；沒有資料庫或出錯時回 None。成功、失敗都更新「存不存得下來」
    /// （失敗時 log 只在原因變了時記，磁碟滿時不會每幾秒記一次）。
    fn with_store<T>(&self, what: &str, f: impl FnOnce(&Store) -> Result<T>) -> Option<T> {
        let store = self.store.as_ref()?.lock().unwrap();
        let result = f(&store);
        drop(store);
        match result {
            Ok(v) => {
                self.set_storage(None);
                Some(v)
            }
            Err(e) => {
                let problem = crate::storage::write_problem(self.db_path.as_deref(), what, &e);
                if self.set_storage(Some(problem)) {
                    log::warn!("資料庫：{what}失敗：{e:#}");
                }
                None
            }
        }
    }

    /// 從資料庫讀；出錯時記 log、回 None（不影響「存不存得下來」）。
    fn read_store<T>(&self, what: &str, f: impl FnOnce(&Store) -> Result<T>) -> Option<T> {
        let store = self.store.as_ref()?.lock().unwrap();
        match f(&store) {
            Ok(v) => Some(v),
            Err(e) => {
                log::warn!("資料庫：{what}失敗：{e:#}");
                None
            }
        }
    }

    /// 更新「存不存得下來」，變了就告訴客戶端。回傳有沒有變。
    fn set_storage(&self, problem: Option<String>) -> bool {
        let mut cur = self.storage.lock().unwrap();
        if *cur == problem {
            return false;
        }
        match &problem {
            Some(p) => log::warn!("{p}"),
            None if cur.is_some() => log::info!("資料庫恢復可以寫入了"),
            None => {}
        }
        *cur = problem.clone();
        drop(cur);
        let _ = self.events.send(Event::Storage { problem });
        true
    }

    fn entry(&self, id: u64) -> Result<Arc<Entry>> {
        self.sessions
            .lock()
            .unwrap()
            .get(&id)
            .cloned()
            .ok_or_else(|| anyhow!(t!("cli-no-session", id = id)))
    }

    fn spawn(&self, req: SpawnRequest) -> Result<u64> {
        self.spawn_for(req, None)
    }

    fn spawn_for(&self, req: SpawnRequest, opened_for: Option<OpenedFor>) -> Result<u64> {
        let id = self.next_session.fetch_add(1, Ordering::Relaxed);
        let launch = Launch {
            program: req.program.clone(),
            args: req.args.clone(),
            cwd: req.cwd.clone(),
            env: req.env.clone(),
        };
        let spec = launch.spawn(id, &self.socket);
        let used = !launch.plain_shell();
        let size = GridSize::new(req.cols.max(2), req.rows.max(1));
        self.start(id, launch, spec, size, req.scrollback, |e| {
            e.used.store(used, Ordering::Relaxed);
            if let Some(o) = opened_for {
                let _ = e.opened_for.set(o);
            }
        })
    }

    /// 開一個終端：`spec` 是這次要跑的，`launch` 是之後「重新開始」用的。`prepare` 在別人看得到它之前跑。
    fn start(
        &self,
        id: u64,
        launch: Launch,
        spec: Spawn,
        size: GridSize,
        scrollback: Option<usize>,
        prepare: impl FnOnce(&Entry),
    ) -> Result<u64> {
        let program = spec.program.to_string_lossy().into_owned();
        let mut opts = self.opts.clone();
        if let Some(lines) = scrollback {
            opts.scrollback_lines = lines.clamp(100, 1_000_000);
        }
        let session = Session::start(
            SessionId(id),
            spec,
            size,
            opts,
            Some(self.session_events.clone()),
        )?;
        let terminal = self.with_store("記下新終端", |s| {
            s.add_terminal(
                self.workspace,
                &NewTerminal {
                    session: Some(id),
                    program: launch.program.clone(),
                    args: launch.args.clone(),
                    env: launch.env.clone(),
                    cwd: launch.cwd.clone(),
                    cols: size.cols,
                    rows: size.rows,
                },
            )
        });
        let entry = Entry::new(session, program, launch, terminal);
        prepare(&entry);
        self.sessions.lock().unwrap().insert(id, Arc::new(entry));
        let _ = self.events.send(Event::SessionAdded { session: id });
        Ok(id)
    }

    /// 做完一輪：記下這段對話，終端關了之後還找得到它（見 [`State::past`]）。
    fn remember(&self, e: &Entry, status: &AgentStatus, message: &str) {
        let (Some(name), Some(session)) = (&status.agent, &status.agent_session) else {
            return;
        };
        let past = plume_store::PastAgent {
            agent: AgentRecord {
                name: name.clone(),
                session: session.clone(),
                cwd: status.cwd.as_ref().map(PathBuf::from),
            },
            branch: status.branch.clone(),
            title: e.session.status().title,
            message: Some(message.chars().take(PAST_MESSAGE).collect()),
            updated_at: (now_ms() / 1000) as i64,
        };
        self.with_store("記下對話", |s| s.remember_past(&past));
    }

    /// 做過、現在沒有開著、還接得回去的對話，最近的在前。資料夾不見了的（清掉的 worktree）、
    /// 太久以前的（代理自己也會刪掉舊的紀錄）不算。
    fn past(&self, limit: usize) -> Vec<plume_ipc::PastAgent> {
        let open: Vec<(String, String)> = self
            .entries()
            .iter()
            .filter_map(|(_, e)| {
                let r = e.agent_record.lock().unwrap();
                r.as_ref().map(|r| (r.name.clone(), r.session.clone()))
            })
            .collect();
        let oldest = (now_ms() / 1000) as i64 - PAST_DAYS * 24 * 3600;
        self.read_store("讀做過的對話", |s| s.past())
            .unwrap_or_default()
            .into_iter()
            .filter(|p| p.updated_at >= oldest)
            .filter(|p| !open.contains(&(p.agent.name.clone(), p.agent.session.clone())))
            .filter(|p| p.agent.cwd.as_ref().is_none_or(|d| d.is_dir()))
            .filter(|p| {
                self.detector
                    .manifest(&p.agent.name)
                    .is_some_and(|m| m.resume(&p.agent.session).is_some())
            })
            .take(limit)
            .map(|p| plume_ipc::PastAgent {
                agent: p.agent.name,
                agent_session: p.agent.session,
                cwd: p.agent.cwd,
                branch: p.branch,
                title: p.title,
                message: p.message,
                at: p.updated_at.max(0) as u64,
            })
            .collect()
    }

    /// 開一個新終端，接回一段做過的對話；代理結束後回到 shell。
    fn continue_past(&self, agent: &str, session: &str, scrollback: Option<usize>) -> Result<u64> {
        let rec = self
            .past(usize::MAX)
            .into_iter()
            .find(|p| p.agent == agent && p.agent_session == session)
            .map(|p| AgentRecord {
                name: p.agent,
                session: p.agent_session,
                cwd: p.cwd,
            })
            .ok_or_else(|| anyhow!(t!("d-past-gone")))?;
        let launch = Launch {
            cwd: rec.cwd.clone(),
            ..Launch::default()
        };
        let id = self.next_session.fetch_add(1, Ordering::Relaxed);
        let spec = self
            .agent_spawn(id, &launch, &rec)
            .ok_or_else(|| anyhow!(t!("d-past-gone")))?;
        let size = GridSize::new(80, 24);
        self.start(id, launch, spec, size, scrollback, |e| {
            self.seed_agent(e, &rec)
        })?;
        // 馬上讓清單與側欄知道是誰，也記進資料庫：plumed 這時重啟也接得回來。
        if let Ok(e) = self.entry(id) {
            self.publish(id, &e);
        }
        Ok(id)
    }

    /// 待續或已結束的會話：用原來的程式與目錄重新開始。
    fn resume(&self, id: u64) -> Result<()> {
        let e = self.entry(id)?;
        let record = e.agent_record.lock().unwrap().clone();
        let agent = self.agent_resume(id, &e);
        let resumed = agent.is_some();
        let spec = agent.unwrap_or_else(|| e.launch.spawn(id, &self.socket));
        // 先清掉舊的代理狀態，再開始：接回的代理很快就會上報新的。
        self.reset_agent(id, &e);
        // 接回代理時我們知道是誰、哪個會話：先記著。Codex 接回時不觸發 SessionStart，
        // 送出第一個指示前都不會上報；這期間 daemon 再重啟也要能再接回。
        if let (true, Some(rec)) = (resumed, &record) {
            self.seed_agent(&e, rec);
            self.publish(id, &e);
        }
        e.session.resume(&spec, &t!("d-restarted"))?;
        e.git.lock().unwrap().dirty = true;
        if let Some(t) = e.terminal {
            self.with_store("記下重新開始", |s| {
                s.set_state(t, TerminalState::Running)
            });
        }
        let _ = self.events.send(Event::SessionResumed { session: id });
        Ok(())
    }

    /// 接回代理的會話：終端裡記著一個沒有結束的代理（daemon 重啟前還在跑）時，
    /// 用清單的 `resume` 命令在代理的工作目錄重新開始。原來的程式是 shell 時，代理結束後回到那個 shell。
    /// 認不得（沒有記錄、清單沒寫、會話 ID 不對、程式既不是 shell 也不是代理）就是 None：照原樣重新開始。
    fn agent_resume(&self, id: u64, e: &Entry) -> Option<Spawn> {
        let rec = e.agent_record.lock().unwrap().clone()?;
        self.agent_spawn(id, &e.launch, &rec)
    }

    /// 在 `launch` 的位置接回 `rec` 這段對話。
    fn agent_spawn(&self, id: u64, launch: &Launch, rec: &AgentRecord) -> Option<Spawn> {
        let m = self.detector.manifest(&rec.name)?;
        let mut argv = m.resume(&rec.session)?;
        if let Some(bin) = self.agent_commands.get(&rec.name) {
            argv[0] = bin.clone();
        }
        let login = std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".into());
        let launch = resume_launch(launch, rec, &argv, |p| m.is_process(p), &login)?;
        log::info!("終端 {id}：接回 {} 的會話 {}", rec.name, rec.session);
        Some(launch.spawn(id, &self.socket))
    }

    /// 終端裡的代理變了：記進資料庫（daemon 重啟後接回用）。daemon 結束中不記：
    /// 那時代理被一起結束，下次啟動要接回它。
    fn persist_agent(&self, e: &Entry, status: &AgentStatus) {
        if self.stopping.load(Ordering::Relaxed) {
            return;
        }
        let rec = match (&status.agent, &status.agent_session) {
            (Some(name), Some(session)) => Some(AgentRecord {
                name: name.clone(),
                session: session.clone(),
                cwd: status.cwd.as_ref().map(PathBuf::from),
            }),
            _ => None,
        };
        {
            let mut cur = e.agent_record.lock().unwrap();
            if *cur == rec {
                return;
            }
            *cur = rec.clone();
        }
        if let Some(t) = e.terminal {
            self.with_store("記下代理", |s| s.set_agent(t, rec.as_ref()));
        }
    }

    /// daemon 啟動時：把資料庫裡的終端還原成沒有子程式的會話（依原來的順序）。
    /// `live`：上一個 plumed 交過來、還在跑的，接著跑。
    fn restore(&self, live: Vec<(handover::Live, Vec<u8>)>) -> usize {
        let mut running = std::collections::HashSet::new();
        let mut taken = std::collections::HashSet::new();
        for (l, vt) in live {
            let (id, terminal) = (l.id, l.terminal);
            match self.adopt(l, vt) {
                Ok(()) => {
                    taken.insert(id);
                    running.extend(terminal);
                }
                Err(e) => {
                    log::error!("接不住終端 {id}，它變成待續：{e:#}");
                    self.handoff_target_gone(id);
                }
            }
        }
        let Some(store) = &self.store else { return 0 };
        let store = store.lock().unwrap();
        let terminals = match store
            .mark_running_as_pending()
            .and_then(|_| store.terminals(Some(self.workspace)))
        {
            Ok(t) => t,
            Err(e) => {
                log::warn!("資料庫：讀取終端失敗：{e:#}");
                return 0;
            }
        };
        // 會話 ID 跨 daemon 重啟不變：交接單、並行執行、GUI 的分頁都記著它，重新編號會讓
        // 「重試」「前往」跑到別的終端。新的 ID 從用過的（包括只留在交接單裡的）後面接下去。
        let used: Vec<u64> = terminals.iter().filter_map(|t| t.session).collect();
        let named = self.handoffs.lock().unwrap().last_session();
        let next = used.iter().copied().max().unwrap_or(0).max(named) + 1;
        self.next_session.fetch_max(next, Ordering::Relaxed);
        let mut restored = 0;
        for t in terminals {
            if running.contains(&t.id) {
                if let Err(e) = store.set_state(t.id, TerminalState::Running) {
                    log::warn!("資料庫：記下終端還在跑失敗：{e:#}");
                }
                continue;
            }
            let snap = store.load_scrollback(t.id).unwrap_or_else(|e| {
                log::warn!("終端 {} 的回滾讀不出來，改用空白畫面：{e:#}", t.id);
                None
            });
            let (vt, size) = match snap {
                Some(s) => (Some(s.vt), GridSize::new(s.cols, s.rows)),
                None => (None, GridSize::new(t.cols.max(2), t.rows.max(1))),
            };
            let dormant = match t.state {
                TerminalState::Exited(c) => Dormant::Exited(c),
                _ => Dormant::Pending,
            };
            let id = t
                .session
                .filter(|s| *s > 0 && taken.insert(*s))
                .unwrap_or_else(|| self.next_session.fetch_add(1, Ordering::Relaxed));
            let session = match Session::restore(
                SessionId(id),
                vt,
                size,
                dormant,
                self.opts.clone(),
                Some(self.session_events.clone()),
            ) {
                Ok(s) => s,
                Err(e) => {
                    log::warn!("無法還原終端 {}：{e:#}", t.id);
                    continue;
                }
            };
            if let Err(e) = store.set_session(t.id, Some(id)) {
                log::warn!("資料庫：記下會話 ID 失敗：{e:#}");
            }
            let launch = Launch {
                program: t.program.clone(),
                args: t.args.clone(),
                cwd: t.cwd.clone(),
                env: t.env.clone(),
            };
            let program = launch
                .spawn(id, &self.socket)
                .program
                .to_string_lossy()
                .into_owned();
            let entry = Entry::new(session, program, launch, Some(t.id));
            // 待續的終端裡有沒結束的代理：先讓清單與側欄知道是誰，按 Enter 時接回它的會話。
            if let (TerminalState::Pending, Some(rec)) = (t.state, &t.agent) {
                self.seed_agent(&entry, rec);
                // 資料庫裡本來就是這筆：直接記著，不必再寫一次。
                *entry.agent_record.lock().unwrap() = Some(rec.clone());
            }
            self.sessions.lock().unwrap().insert(id, Arc::new(entry));
            restored += 1;
        }
        restored
    }

    /// 把有變化的會話的回滾存進資料庫（阻塞：在 spawn_blocking 裡呼叫）。回傳存了幾個。
    fn save_dirty(&self) -> usize {
        if self.store.is_none() {
            return 0;
        }
        let entries: Vec<Arc<Entry>> = self.sessions.lock().unwrap().values().cloned().collect();
        let mut saved = 0;
        for e in entries {
            let Some(t) = e.terminal else { continue };
            let st = e.session.status();
            if st.seq == e.saved_seq.load(Ordering::Relaxed) {
                continue;
            }
            let Some(snap) = e.session.snapshot(Duration::from_secs(2)) else {
                continue;
            };
            let ok = self.with_store("存回滾", |s| {
                s.save_scrollback(t, snap.size.cols, snap.size.rows, &snap.vt)?;
                s.set_size(t, snap.size.cols, snap.size.rows)?;
                s.set_title(t, &st.title)
            });
            if ok.is_some() {
                e.saved_seq.store(snap.seq, Ordering::Relaxed);
                saved += 1;
            }
        }
        saved
    }

    async fn saver(self: Arc<Self>, every: Duration) {
        let mut tick = tokio::time::interval(every);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        tick.tick().await;
        loop {
            tick.tick().await;
            if self.stopping.load(Ordering::Relaxed) {
                break;
            }
            let state = self.clone();
            let started = std::time::Instant::now();
            if let Ok(n) = tokio::task::spawn_blocking(move || state.save_dirty()).await
                && n > 0
            {
                log::debug!(
                    "存了 {n} 個終端的回滾，{:.1} ms",
                    started.elapsed().as_secs_f64() * 1e3
                );
            }
        }
    }

    /// 沒有指名終端的上報（hook、終端裡的 `plume report`）來自哪個終端（不阻塞的部分）：
    /// 1. 上報的程序是哪個終端的子孫（Claude Code 的 hook、終端裡跑的命令）；
    /// 2. 不在任何終端裡（Codex 在共用的背景服務裡跑 hook，環境是服務啟動時的）：
    ///    代理的會話 ID 已經對上某個終端就是它。
    ///
    /// 還沒對上的會話見 [`State::reporter_by_screen`]。
    fn reporter(&self, peer: Option<u32>, report: &Report) -> Option<u64> {
        let entries = self.entries();
        if let Some(pid) = peer
            && let (Some(id), _) = self.ancestry(&entries, pid)
        {
            return Some(id);
        }
        let agent_session = report.agent_session.as_deref()?;
        entries
            .iter()
            .find(|(_, e)| {
                e.agent
                    .lock()
                    .unwrap()
                    .arbiter
                    .status()
                    .agent_session
                    .as_deref()
                    == Some(agent_session)
            })
            .map(|(id, _)| *id)
    }

    /// 從程序 `pid` 往上找：第一個是哪個終端的程序（終端 ID）；沒有的話，路上經過的、有共用背景服務的
    /// 代理程序（不在任何終端裡的這種程序就是它的服務，例如 `codex app-server`）。Claude Code 在自己的
    /// 程序裡跑工具：在 tmux 裡時它也不在終端的程序樹裡，但環境變數是對的，不算。
    fn ancestry(&self, entries: &[(u64, Arc<Entry>)], pid: u32) -> (Option<u64>, Option<String>) {
        let roots: HashMap<u32, u64> = entries
            .iter()
            .filter_map(|(id, e)| Some((e.session.status().pid?, *id)))
            .collect();
        let mut agent = None;
        let mut p = pid;
        for _ in 0..64 {
            if let Some(&id) = roots.get(&p) {
                return (Some(id), None);
            }
            if agent.is_none() {
                agent = plume_pty::process_name(p)
                    .and_then(|n| self.detector.by_process(&n))
                    .filter(|m| m.has_service())
                    .map(|m| m.name.clone());
            }
            match plume_pty::process_parent(p) {
                Some(up) if up > 1 && up != p => p = up,
                _ => break,
            }
        }
        (None, agent)
    }

    /// `plume` 沒有指名終端時，呼叫它的程序在哪個終端（`Request::Whoami`）。
    ///
    /// 在某個終端的程序樹裡就是那個終端。不在的話：
    /// - 在代理共用的背景服務裡（Codex 的工具在 `codex app-server` 裡跑，環境是服務啟動時的）：
    ///   前景是這個代理、呼叫者的工作目錄在它的工作目錄裡的終端，最近的只有一個時就是它；
    ///   找不到或不只一個就說不知道（`shared` 告訴客戶端環境變數不能信）。
    /// - 其他（tmux、nohup 等脫離了終端的程序）：不知道，客戶端照環境變數。
    fn whoami(&self, peer: Option<u32>) -> Response {
        let unknown = Response::Whoami {
            session: None,
            shared: None,
        };
        let Some(pid) = peer else {
            return unknown;
        };
        let entries = self.entries();
        let (found, agent) = self.ancestry(&entries, pid);
        if found.is_some() {
            return Response::Whoami {
                session: found,
                shared: None,
            };
        }
        let Some(agent) = agent else {
            return unknown;
        };
        let canon = |d: std::path::PathBuf| std::fs::canonicalize(d).ok();
        let cwd = plume_pty::process_cwd(pid).and_then(canon);
        let manifest = self.detector.manifest(&agent);
        let mut near: Vec<(usize, u64)> = match (manifest, cwd) {
            (Some(m), Some(cwd)) => entries
                .iter()
                .filter_map(|(id, e)| {
                    let st = e.session.status();
                    if st.pending
                        || st.exit_code.is_some()
                        || !st
                            .foreground_name
                            .as_deref()
                            .is_some_and(|n| m.is_process(n))
                    {
                        return None;
                    }
                    let dir = st
                        .foreground
                        .and_then(plume_pty::process_cwd)
                        .and_then(canon)?;
                    cwd.starts_with(&dir)
                        .then(|| (dir.components().count(), *id))
                })
                .collect(),
            _ => Vec::new(),
        };
        near.sort_unstable_by_key(|n| std::cmp::Reverse(n.0));
        let session = match near.as_slice() {
            [(depth, id), rest @ ..] if rest.first().is_none_or(|r| r.0 < *depth) => Some(*id),
            _ => None,
        };
        Response::Whoami {
            session,
            shared: Some(agent),
        }
    }

    /// 還沒對上終端的代理會話送出了指示（阻塞：要看畫面）：前景是這個代理、工作目錄相同、
    /// 畫面剛動過、而且畫面上看得到這段指示的終端，只有一個時就是它。
    /// 寧可漏掉一次狀態，也不要記到別的終端上（同一個目錄裡可能還有不在 Plume 裡的同一種代理）。
    fn reporter_by_screen(&self, report: &Report) -> Option<u64> {
        let snippets: Vec<String> = report
            .prompt
            .as_deref()?
            .lines()
            .map(|l| l.trim().chars().take(12).collect::<String>())
            .filter(|l| l.chars().count() >= 4)
            .collect();
        if snippets.is_empty() {
            return None;
        }
        let manifest = self.detector.manifest(report.agent.as_deref()?)?;
        let cwd = std::fs::canonicalize(report.cwd.as_deref()?).ok()?;
        let now = now_ms();
        let found: Vec<u64> = self
            .entries()
            .into_iter()
            .filter(|(_, e)| {
                let st = e.session.status();
                !st.pending
                    && st.exit_code.is_none()
                    && now.saturating_sub(e.screen_at.load(Ordering::Relaxed)) <= REPORTER_RECENT_MS
                    && st
                        .foreground_name
                        .as_deref()
                        .is_some_and(|n| manifest.is_process(n))
                    && st
                        .foreground
                        .and_then(plume_pty::process_cwd)
                        .and_then(|d| std::fs::canonicalize(d).ok())
                        .is_some_and(|d| d == cwd)
            })
            .filter(|(_, e)| {
                e.session
                    .screen_text(Duration::from_millis(500))
                    .is_some_and(|(text, _)| snippets.iter().any(|s| text.contains(s.as_str())))
            })
            .map(|(id, _)| id)
            .collect();
        match found.as_slice() {
            [id] => Some(*id),
            _ => None,
        }
    }

    fn entries(&self) -> Vec<(u64, Arc<Entry>)> {
        self.sessions
            .lock()
            .unwrap()
            .iter()
            .map(|(&id, e)| (id, e.clone()))
            .collect()
    }

    /// 終端裡的程式要通知使用者（OSC 9、777）。
    fn notified(&self, id: u64, note: plume_agents::osc::Notification) {
        let Ok(e) = self.entry(id) else { return };
        {
            let mut a = e.agent.lock().unwrap();
            // Claude Code、Codex 自己也會送：hook 說的已經通知過了。
            if matches!(
                a.arbiter.status().source,
                Some(Source::Hook | Source::Protocol)
            ) {
                return;
            }
            // 輸出不可信：一秒最多一則，剛送過一樣的不再送。
            let now = now_ms();
            if a.notified.as_ref().is_some_and(|(at, last)| {
                let since = now.saturating_sub(*at);
                since < 1_000 || (since < 10_000 && *last == note)
            }) {
                return;
            }
            a.notified = Some((now, note.clone()));
        }
        let _ = self.events.send(Event::Notified {
            session: id,
            title: note.title,
            body: note.body,
        });
    }

    /// 套用一則代理狀態的上報。
    fn report(self: &Arc<Self>, id: u64, source: Source, report: &Report) -> Result<()> {
        let e = self.entry(id)?;
        let fg = e.session.status().foreground;
        let (changed, before, after) = {
            let mut a = e.agent.lock().unwrap();
            // 代理（hook、協議）上報時的前景程序：之後前景回到 shell 就表示代理不在了。
            if !report.ended && source != Source::Screen {
                a.foreground = fg;
            }
            if let Some(m) = &report.message {
                a.last_message = Some(m.clone());
            } else if report.state == Some(AgentState::Working) && source != Source::Screen {
                a.last_message = None;
            }
            // 指示送出了（不管按的是哪個鍵）、代理結束了：輸入框是空的。
            if report.prompt.is_some() || report.ended {
                a.draft.clear();
            }
            let before = (a.arbiter.status().state, a.arbiter.status().reason);
            let changed = a.arbiter.apply(source, report, now_ms(), &self.request_ids);
            (changed, before, a.arbiter.status().clone())
        };
        // 畫面每變一次都判定一次：只記它改變了結果的那幾次。
        if (report.state.is_some() || report.ended)
            && (source != Source::Screen || after.state != before.0)
        {
            log::debug!(
                "終端 {id}：{source:?} 報 {:?}{} → {:?}",
                report.state,
                if report.ended { "（結束）" } else { "" },
                after.state
            );
        }
        if changed {
            self.publish(id, &e);
        }
        // 不只一個請求在等：看畫面上的對話框問的是哪一個。
        if source == Source::Hook && e.agent.lock().unwrap().arbiter.waiting() > 1 {
            let state = self.clone();
            tokio::task::spawn_blocking(move || state.detect(id, true));
        }
        if let Some(m) = &report.message {
            self.remember(&e, &after, m);
        }
        // 代理做完一步（可能改了檔案）或停下來了：變更該重算。
        if report.step.is_some() || (after.state, after.reason) != before {
            e.git.lock().unwrap().dirty = true;
        }
        if source != Source::Screen
            && (after.state, after.reason) != before
            && after.source == Some(source)
            && let Some(dir) = &self.record
        {
            self.record_sample(dir.clone(), id, e, after);
        }
        Ok(())
    }

    /// 看一眼畫面，按檢測清單判斷（阻塞：在 spawn_blocking 裡呼叫）。`force` 時畫面沒變也看。
    fn detect(self: &Arc<Self>, id: u64, force: bool) {
        let Ok(e) = self.entry(id) else { return };
        if e.detecting.swap(true, Ordering::AcqRel) {
            return;
        }
        let st = e.session.status();
        let changed = st.seq != e.screen_seq.load(Ordering::Relaxed);
        if changed {
            e.screen_at.store(now_ms(), Ordering::Relaxed);
        }
        if force || changed {
            let (agent, screen) = {
                let a = e.agent.lock().unwrap();
                (
                    a.arbiter.status().agent.clone(),
                    a.arbiter.screen_state().is_some(),
                )
            };
            let running = st.exit_code.is_none() && !st.pending;
            let process = st.foreground_name.clone().filter(|_| running);
            // 沒有代理的終端不看；畫面之前有判定的要看，才能在代理離開後清掉它。
            let relevant = running
                && (agent.is_some()
                    || process
                        .as_deref()
                        .is_some_and(|p| self.detector.knows_process(p))
                    || screen);
            if !relevant {
                e.screen_seq.store(st.seq, Ordering::Relaxed);
            } else if let Some((text, seq)) = e.session.screen_text(Duration::from_millis(500)) {
                e.screen_seq.store(seq, Ordering::Relaxed);
                let seen = self
                    .detector
                    .detect(agent.as_deref(), process.as_deref(), &text);
                let report = seen
                    .as_ref()
                    .map(|d| d.report())
                    .unwrap_or_else(|| Report::state(AgentState::Unknown));
                let _ = self.report(id, Source::Screen, &report);
                if let Some(d) = seen.filter(|d| d.state == AgentState::Blocked) {
                    self.show_wait(id, &e, &d);
                }
            }
        }
        e.detecting.store(false, Ordering::Release);
    }

    /// 好幾個請求在等時，顯示畫面上問的那一個。
    fn show_wait(&self, id: u64, e: &Entry, d: &plume_agents::screen::Detection) {
        let changed = {
            let mut a = e.agent.lock().unwrap();
            if a.arbiter.waiting() == 0 {
                return;
            }
            let cwd = a.arbiter.status().cwd.clone();
            let now = now_ms();
            a.arbiter.show_wait(
                |reason, ask| {
                    d.reason == Some(reason)
                        && match ask {
                            Some(ask) => d.asks(ask, cwd.as_deref()),
                            None => reason != plume_agents::BlockReason::Permission,
                        }
                },
                now,
                &self.request_ids,
            )
        };
        if changed {
            self.publish(id, e);
        }
    }

    /// 錄一個樣本：等畫面跟上（0.6 秒），狀態還是同一個才錄，標註就是那個狀態。
    fn record_sample(
        self: &Arc<Self>,
        dir: PathBuf,
        id: u64,
        e: Arc<Entry>,
        label: plume_agents::AgentStatus,
    ) {
        let state = self.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(600));
            let now = e.agent.lock().unwrap().arbiter.status().clone();
            if (now.state, now.reason, &now.request) != (label.state, label.reason, &label.request)
                || state.entry(id).is_err()
            {
                return;
            }
            let Some((text, _)) = e.session.screen_text(Duration::from_secs(1)) else {
                return;
            };
            // 畫面分不出「已完成」與「空閒」。
            let s = match label.state {
                AgentState::Done => AgentState::Idle,
                s => s,
            };
            let mut head = format!("#! state={}", s.as_str());
            if let (AgentState::Blocked, Some(r)) = (s, label.reason) {
                head.push_str(&format!(" reason={}", r.as_str()));
            }
            head.push_str(" origin=recorded");
            let agent = label.agent.as_deref().unwrap_or("unknown");
            let dir = dir.join(agent.replace(['/', '.'], "_"));
            let file = dir.join(format!("{}-{}.txt", now_ms(), s.as_str()));
            let body = format!("{head}\n{}\n", text.trim_end());
            if let Err(err) =
                std::fs::create_dir_all(&dir).and_then(|_| std::fs::write(&file, body))
            {
                log::warn!("錄不下畫面樣本 {}：{err}", file.display());
            }
        });
    }

    /// 回答一個權限請求（`plume approve/deny`、側欄的「等你」）。阻塞：在 spawn_blocking 裡呼叫。
    ///
    /// 必須指名請求；送按鍵之前確認畫面上真的是那個代理的權限對話框（檢測清單），
    /// 不是就不送（例如使用者已經在終端裡回答了、或對話框長得不一樣）。送出後寫入審計日誌，
    /// 等一下再看畫面：對話框還在就告訴呼叫者。沒有送出的（不是權限請求、畫面上沒有對話框等）
    /// 也記一筆，寫明原因。
    fn answer(self: &Arc<Self>, request: &str, allow: bool) -> Result<Response> {
        let result = self.answer_inner(request, allow);
        if let Err(err) = &result {
            self.audit(&serde_json::json!({
                "at": now_ms(),
                "action": if allow { "approve" } else { "deny" },
                "request": request,
                "refused": format!("{err:#}"),
            }));
        }
        result
    }

    fn answer_inner(self: &Arc<Self>, request: &str, allow: bool) -> Result<Response> {
        let (id, e, status) = {
            let sessions = self.sessions.lock().unwrap();
            sessions
                .iter()
                .find_map(|(&id, e)| {
                    let st = e.agent.lock().unwrap().arbiter.request(request)?;
                    Some((id, e.clone(), st))
                })
                .ok_or_else(|| anyhow!(t!("d-no-request", request = request)))?
        };
        if status.reason != Some(plume_agents::BlockReason::Permission) {
            bail!(t!(
                "d-not-permission",
                request = request,
                id = id,
                kind = match status.reason {
                    Some(plume_agents::BlockReason::Question) => "question",
                    Some(plume_agents::BlockReason::Login) => "login",
                    _ => "other",
                }
            ));
        }
        let st = e.session.status();
        let process = st.foreground_name.clone();
        let look = || {
            let (text, _) = e
                .session
                .screen_text(Duration::from_millis(500))
                .ok_or_else(|| anyhow!(t!("d-terminal-silent", id = id)))?;
            Ok::<_, anyhow::Error>(self.detector.detect(
                status.agent.as_deref(),
                process.as_deref(),
                &text,
            ))
        };
        let dialog = look()?.filter(|d| {
            d.state == AgentState::Blocked
                && d.reason == Some(plume_agents::BlockReason::Permission)
        });
        let Some(dialog) = dialog else {
            bail!(t!(
                "d-no-dialog",
                id = id,
                agent = status.agent.clone().unwrap_or_else(|| t!("agent"))
            ));
        };
        let keys = if allow { &dialog.approve } else { &dialog.deny };
        let Some(keys) = keys else {
            bail!(t!(
                "d-no-keys",
                agent = &dialog.agent,
                allow = if allow { "yes" } else { "no" }
            ));
        };
        // 一個終端可以同時有好幾個請求在排隊（子代理並行）：記著的是最後一個，畫面上的可能是另一個。
        // 對話框寫的不是這個請求的全文，就不送按鍵。
        let same = status
            .ask
            .as_ref()
            .is_some_and(|a| dialog.asks(a, status.cwd.as_deref()));
        if !same {
            bail!(t!(
                "d-other-dialog",
                id = id,
                agent = status.agent.clone().unwrap_or_else(|| t!("agent"))
            ));
        }
        e.input(keys.as_bytes().to_vec());
        self.audit(&serde_json::json!({
            "at": now_ms(),
            "action": if allow { "approve" } else { "deny" },
            "request": request,
            "session": id,
            "agent": status.agent,
            "detail": status.detail,
            "ask": status.ask,
            "dialog": dialog.dialog,
        }));
        // 對話框通常在 0.1 秒內消失；等到 1.5 秒。接著跳出來的是別的請求時，這一個也算結束了。
        let deadline = std::time::Instant::now() + Duration::from_millis(1500);
        let closed = loop {
            std::thread::sleep(Duration::from_millis(100));
            let still = look().ok().flatten().is_some_and(|d| {
                d.state == AgentState::Blocked
                    && d.reason == dialog.reason
                    && status
                        .ask
                        .as_ref()
                        .is_some_and(|a| d.asks(a, status.cwd.as_deref()))
            });
            if !still {
                break true;
            }
            if std::time::Instant::now() >= deadline {
                break false;
            }
        };
        // 不等 hook：畫面已經不是這個對話框了，馬上重新判斷，換下一個在等的請求。
        self.detect(id, true);
        if closed {
            let changed = e.agent.lock().unwrap().arbiter.answered(
                request,
                allow,
                now_ms(),
                &self.request_ids,
            );
            if changed {
                self.publish(id, &e);
            }
        }
        Ok(Response::Answered {
            session: id,
            closed,
        })
    }

    /// 還開著、而且（shell 或前景程式的）工作目錄在 `dirs` 的某一個裡面的終端：(終端, 那個資料夾)。
    fn terminals_in(&self, dirs: &[PathBuf]) -> Vec<(u64, PathBuf)> {
        let canon = |d: &Path| std::fs::canonicalize(d).ok();
        let dirs: Vec<(PathBuf, &PathBuf)> =
            dirs.iter().filter_map(|d| Some((canon(d)?, d))).collect();
        self.entries()
            .into_iter()
            .filter_map(|(id, e)| {
                let st = e.session.status();
                if st.exit_code.is_some() {
                    return None;
                }
                // 待續的（plumed 重啟過）還沒有程式：按 Enter 會回到原來的目錄，也算開在那裡。
                let here = if st.pending {
                    let agent = e.agent_record.lock().unwrap().clone();
                    vec![e.launch.cwd.clone(), agent.and_then(|a| a.cwd)]
                } else {
                    [st.pid, st.foreground]
                        .into_iter()
                        .map(|p| p.and_then(plume_pty::process_cwd))
                        .collect()
                };
                here.into_iter()
                    .flatten()
                    .filter_map(|d| canon(&d))
                    .find_map(|cwd| {
                        dirs.iter()
                            .find(|(real, _)| cwd.starts_with(real))
                            .map(|(_, d)| (id, (*d).clone()))
                    })
            })
            .collect()
    }

    /// `plume send`：沒有接上會話的客戶端送進去的輸入（記進審計日誌）。
    fn send_input(&self, session: u64, client: &str, peer: Option<u32>, bytes: Vec<u8>) {
        let Ok(e) = self.entry(session) else {
            return;
        };
        let from = peer.and_then(|pid| self.ancestry(&self.entries(), pid).0);
        let text = String::from_utf8_lossy(&bytes);
        let clipped: String = text.chars().take(2000).collect();
        self.audit(&serde_json::json!({
            "at": now_ms(),
            "action": "send",
            "session": session,
            "from": from,
            "client": client,
            "bytes": bytes.len(),
            "text": clipped,
        }));
        e.typed(&bytes);
        e.input(bytes);
    }

    /// 審計日誌：socket 旁的 `audit.log`，一行一筆 JSON（0600）。
    fn audit(&self, entry: &serde_json::Value) {
        use std::io::Write;
        let path = plume_ipc::sibling(&self.socket, "audit.log");
        let mut opts = std::fs::OpenOptions::new();
        opts.create(true).append(true);
        std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
        if let Err(err) = opts.open(&path).and_then(|mut f| writeln!(f, "{entry}")) {
            log::warn!("寫不進審計日誌 {}：{err}", path.display());
        }
    }

    fn seen(&self, id: u64) -> Result<()> {
        let e = self.entry(id)?;
        let changed = e
            .agent
            .lock()
            .unwrap()
            .arbiter
            .seen(now_ms(), &self.request_ids);
        if changed {
            self.publish(id, &e);
        }
        Ok(())
    }

    /// 程式結束或重新開始：忘掉它的代理狀態。
    /// 終端現在的目錄：代理報的工作目錄 > 前景程序的 > shell 的 > 開終端時的。
    fn session_dir(&self, e: &Entry) -> Option<PathBuf> {
        let agent_cwd = e.agent.lock().unwrap().arbiter.status().cwd.clone();
        if let Some(d) = agent_cwd.map(PathBuf::from).filter(|d| d.is_dir()) {
            return Some(d);
        }
        let st = e.session.status();
        [st.foreground, st.pid]
            .into_iter()
            .flatten()
            .find_map(plume_pty::process_cwd)
            .or_else(|| e.launch.cwd.clone())
    }

    /// 重算終端的變更（阻塞：跑 git）。摘要變了就發 `Event::Git`。回傳工作目錄與完整的變更。
    fn refresh_git(&self, id: u64) -> Result<(Option<PathBuf>, Option<plume_git::Changes>)> {
        let e = self.entry(id)?;
        let result = (|| -> Result<_> {
            let Some(repo) = self.session_dir(&e).and_then(|d| self.repos.find(&d)) else {
                return Ok((None, None));
            };
            let changes = repo.changes()?;
            Ok((Some(repo.root().to_path_buf()), Some(changes)))
        })();
        let (summary, print) = match &result {
            Ok((Some(root), Some(c))) => (
                Some(plume_ipc::GitSummary {
                    root: root.clone(),
                    branch: c.head.branch.clone(),
                    stat: c.stat(),
                }),
                crate::gitwatch::fingerprint(root, c),
            ),
            Ok(_) => (None, 0),
            // git 出錯（例如倉庫正在 rebase 中被鎖）：保留上次的摘要，下次再算。
            Err(_) => {
                let g = e.git.lock().unwrap();
                (g.summary.clone(), g.print)
            }
        };
        let changed = {
            let mut g = e.git.lock().unwrap();
            g.busy = false;
            g.dirty = false;
            g.last = Some(std::time::Instant::now());
            let changed = g.summary != summary || g.print != print;
            g.summary = summary.clone();
            g.print = print;
            changed
        };
        if changed {
            let _ = self.events.send(Event::Git {
                session: id,
                git: summary,
            });
        }
        result
    }

    /// 一個檔案相對 HEAD 的 diff（阻塞）。
    fn git_diff(&self, id: u64, path: &str, old_path: Option<&str>) -> Result<Response> {
        crate::gitwatch::check_path(path)?;
        if let Some(old) = old_path {
            crate::gitwatch::check_path(old)?;
        }
        let e = self.entry(id)?;
        let repo = self
            .session_dir(&e)
            .and_then(|d| self.repos.find(&d))
            .ok_or_else(|| anyhow!(t!("cli-not-git", id = id)))?;
        Ok(Response::Diff {
            diff: repo.diff(path, old_path)?,
        })
    }

    /// 要跑一陣子的呼叫（看畫面、跑 git）：在 spawn_blocking 裡執行，不擋住連線。
    fn blocking(self: &Arc<Self>, request: Request) -> Result<Response> {
        match request {
            Request::Answer { request, allow } => self.answer(&request, allow),
            Request::Changes { session } => {
                let (root, changes) = self.refresh_git(session)?;
                Ok(Response::Changes { root, changes })
            }
            Request::Diff {
                session,
                path,
                old_path,
            } => self.git_diff(session, &path, old_path.as_deref()),
            Request::Handoff(spec) => self.handoff_create(spec),
            Request::HandoffPreview(spec) => self.handoff_preview(spec),
            Request::Parallel(spec) => self.parallel_create(spec),
            Request::RunAct { run, action } => self.run_act(run, action),
            Request::Broadcast(spec) => self.broadcast(spec),
            other => bail!("not a blocking call: {other:?}"),
        }
    }

    /// 先讓仲裁器知道終端裡是哪個代理、哪個會話（daemon 重啟後還原、接回代理時）。
    /// 之後的 `publish` 會把它記進資料庫。
    fn seed_agent(&self, e: &Entry, rec: &AgentRecord) {
        let report = Report {
            agent: Some(rec.name.clone()),
            agent_session: Some(rec.session.clone()),
            cwd: rec.cwd.as_ref().map(|c| c.to_string_lossy().into_owned()),
            ..Report::default()
        };
        e.agent
            .lock()
            .unwrap()
            .arbiter
            .apply(Source::Hook, &report, now_ms(), &self.request_ids);
    }

    fn reset_agent(&self, id: u64, e: &Entry) {
        let changed = {
            let mut a = e.agent.lock().unwrap();
            a.foreground = None;
            a.draft.clear();
            a.arbiter.reset()
        };
        if changed {
            self.publish(id, e);
        }
    }

    fn publish(&self, id: u64, e: &Entry) {
        let status = e.agent.lock().unwrap().arbiter.status().clone();
        self.persist_agent(e, &status);
        self.observe_handoffs(id, e, &status);
        let _ = self.events.send(Event::Agent {
            session: id,
            status: Box::new(status),
        });
    }

    /// 每秒：過時的判定讓位；前景回到 shell 的終端忘掉代理。
    async fn agent_ticker(self: Arc<Self>) {
        let mut tick = tokio::time::interval(AGENT_TICK);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tick.tick().await;
            let entries: Vec<(u64, Arc<Entry>)> = self
                .sessions
                .lock()
                .unwrap()
                .iter()
                .map(|(&id, e)| (id, e.clone()))
                .collect();
            for (id, e) in entries {
                let st = e.session.status();
                let now = now_ms();
                let changed = {
                    let mut a = e.agent.lock().unwrap();
                    let mut changed = a.arbiter.tick(now, &self.request_ids);
                    // 還沒上報過的代理（接回後還沒送指示）：前景程序名就是它時也記下前景，
                    // 它結束、前景回到 shell 時才會忘掉它（不然下次重啟會接回已經結束的會話）。
                    if a.foreground.is_none()
                        && let (Some(fg), Some(shell), Some(name)) =
                            (st.foreground, st.pid, st.foreground_name.as_deref())
                        && fg != shell
                        && a.arbiter.status().agent.as_deref().is_some_and(|agent| {
                            self.detector
                                .manifest(agent)
                                .is_some_and(|m| m.is_process(name))
                        })
                    {
                        a.foreground = Some(fg);
                    }
                    if let (Some(fg), Some(shell)) = (st.foreground, st.pid)
                        && fg == shell
                        && a.foreground.is_some_and(|f| f != shell)
                    {
                        a.foreground = None;
                        a.draft.clear();
                        changed |= a.arbiter.agent_left(now, &self.request_ids);
                    }
                    changed
                };
                if changed {
                    self.publish(id, &e);
                }
                // 變更：有動靜且隔夠久、或太久沒算（在 spawn_blocking 裡跑 git）。
                if !st.pending && st.exit_code.is_none() {
                    let mut g = e.git.lock().unwrap();
                    if g.due(std::time::Instant::now()) {
                        g.busy = true;
                        drop(g);
                        let (state, work) = (self.clone(), self.work());
                        tokio::task::spawn_blocking(move || {
                            let _work = work;
                            let _ = state.refresh_git(id);
                        });
                    }
                }
                // 一直在動的畫面（代理的轉圈）等不到輸出停下來：每秒看一次。
                if st.seq != e.screen_seq.load(Ordering::Relaxed) {
                    let state = self.clone();
                    tokio::task::spawn_blocking(move || state.detect(id, false));
                }
            }
            // 排隊中的交接：接手者空下來了就送。
            if self.handoffs.lock().unwrap().has_queued() {
                self.kick();
            }
            // 進行中的交接：接手者只看得到畫面、停了很久卻沒回報結果，就算失敗。
            let stalled = self.stalled_handoffs();
            if !stalled.is_empty() {
                let state = self.clone();
                tokio::task::spawn_blocking(move || state.fail_stalled(stalled));
            }
            // 交給新的代理、它卻沒有啟動起來（沒裝）。
            self.fail_unstarted();
            // 並行執行：結束了的 lane 量它的變更。
            if self.runs.lock().unwrap().needs_measure() {
                let (state, work) = (self.clone(), self.work());
                tokio::task::spawn_blocking(move || {
                    let _work = work;
                    state.measure_runs()
                });
            }
        }
    }

    fn get_layout(&self) -> Option<String> {
        self.layout.lock().unwrap().clone()
    }

    fn set_layout(&self, layout: String) {
        self.with_store("存佈局", |s| s.set_layout(self.workspace, &layout));
        *self.layout.lock().unwrap() = Some(layout);
    }

    fn list(&self) -> Vec<SessionInfo> {
        let mut out: Vec<SessionInfo> = self
            .sessions
            .lock()
            .unwrap()
            .iter()
            .map(|(&id, e)| {
                let st = e.session.status();
                SessionInfo {
                    id,
                    program: e.program.clone(),
                    cwd: e.launch.cwd.clone(),
                    title: st.title,
                    cols: st.size.cols,
                    rows: st.size.rows,
                    exit_code: st.exit_code,
                    clients: st.clients,
                    pending: st.pending,
                    foreground: st.foreground_name,
                    used: e.used.load(Ordering::Relaxed),
                    beside: e.opened_for.get().map(|o| o.from),
                    run: e.opened_for.get().and_then(|o| o.run),
                    agent: e.agent.lock().unwrap().arbiter.status().clone(),
                    git: e.git.lock().unwrap().summary.clone(),
                }
            })
            .collect();
        out.sort_by_key(|s| s.id);
        out
    }

    /// 會話執行緒送來的通知：轉成事件廣播給所有連線；結束的會話從表上拿掉。
    async fn pump(self: Arc<Self>, rx: async_channel::Receiver<SessionEvent>) {
        while let Ok(ev) = rx.recv().await {
            match ev {
                SessionEvent::Report { session, report } => {
                    let _ = self.report(session.0, Source::Protocol, &report);
                }
                SessionEvent::Notified { session, note } => self.notified(session.0, note),
                SessionEvent::Quiet { session } => {
                    if let Ok(e) = self.entry(session.0) {
                        e.git.lock().unwrap().dirty = true;
                    }
                    let state = self.clone();
                    tokio::task::spawn_blocking(move || state.detect(session.0, false));
                }
                SessionEvent::Exited { session, code } => {
                    if let Ok(e) = self.entry(session.0) {
                        self.reset_agent(session.0, &e);
                    }
                    let terminal = self.entry(session.0).ok().and_then(|e| e.terminal);
                    if let (Some(t), false) = (terminal, self.stopping.load(Ordering::Relaxed)) {
                        self.with_store("記下結束", |s| {
                            s.set_state(t, TerminalState::Exited(code))
                        });
                    }
                    // daemon 結束時程式是被我們結束的，終端下次是「待續」：不告訴客戶端它結束或關了，
                    // 不然 Plume 會把面板拿掉（最後一個面板拿掉就整個退出）。
                    if !self.stopping.load(Ordering::Relaxed) {
                        self.handoff_target_gone(session.0);
                        let _ = self.events.send(Event::SessionExited {
                            session: session.0,
                            code,
                        });
                    }
                }
                SessionEvent::Ended { session } => {
                    let entry = self.sessions.lock().unwrap().remove(&session.0);
                    // 被關閉（kill）的終端從資料庫拿掉；daemon 結束時的不算，下次啟動是「待續」。
                    if let (Some(t), false) = (
                        entry.as_ref().and_then(|e| e.terminal),
                        self.stopping.load(Ordering::Relaxed),
                    ) {
                        self.with_store("刪掉關閉的終端", |s| s.remove_terminal(t));
                    }
                    if let Some(e) = entry.and_then(|e| Arc::try_unwrap(e).ok()) {
                        tokio::task::spawn_blocking(move || e.session.join());
                    }
                    if !self.stopping.load(Ordering::Relaxed) {
                        let _ = self
                            .events
                            .send(Event::SessionClosed { session: session.0 });
                    }
                }
            }
        }
    }

    /// 結束所有會話，最多等 2 秒。
    async fn kill_all(&self) {
        let entries: Vec<Arc<Entry>> = self.sessions.lock().unwrap().values().cloned().collect();
        for e in &entries {
            e.session.kill();
        }
        for _ in 0..100 {
            if entries.iter().all(|e| e.session.is_finished()) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
}

impl Daemon {
    /// 取得 `<socket>.lock` 的鎖，再綁定 socket（權限 0600，目錄 0700）。
    pub fn bind(path: &Path) -> Result<Self, BindError> {
        let dir = path
            .parent()
            .ok_or_else(|| anyhow!("socket 路徑沒有上層目錄"))?;
        private_dir(dir)?;
        let lock_path = path.with_extension("lock");
        let lock = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&lock_path)
            .with_context(|| format!("無法開啟 {}", lock_path.display()))?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => return Err(BindError::AlreadyRunning(path.into())),
            Err(TryLockError::Error(e)) => return Err(e.into()),
        }
        // 拿到鎖就表示沒有活著的 daemon：留下來的 socket 是上次當掉的，刪掉重綁。
        match std::fs::remove_file(path) {
            Ok(()) => log::info!("移除過期的 socket {}", path.display()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
        let listener = std::os::unix::net::UnixListener::bind(path)
            .with_context(|| format!("無法綁定 {}", path.display()))?;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
        listener.set_nonblocking(true)?;
        Ok(Self::new(listener, path.into(), lock))
    }

    fn new(listener: std::os::unix::net::UnixListener, path: PathBuf, lock: File) -> Self {
        Self {
            store: Some(plume_ipc::sibling(&path, "plume.db")),
            listener,
            path,
            lock,
            taken: None,
            save_every: SAVE_EVERY,
            record: std::env::var_os("PLUME_RECORD")
                .filter(|v| !v.is_empty())
                .map(PathBuf::from),
            agent_commands: HashMap::new(),
            manifests: None,
            stall: STALL,
            store_pages: None,
            follow_language: false,
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// 資料庫的位置（預設是 socket 旁的 `plume.db`）；None：不存任何東西。
    pub fn store(mut self, path: Option<PathBuf>) -> Self {
        self.store = path;
        self
    }

    /// 錄下標註過的畫面樣本的目錄（預設是 `PLUME_RECORD`）；None：不錄。
    pub fn record(mut self, dir: Option<PathBuf>) -> Self {
        self.record = dir;
        self
    }

    /// 接回或交接給新的某個代理時改用這個執行檔（測試用：不要真的執行代理）。
    pub fn agent_command(mut self, agent: &str, program: &str) -> Self {
        self.agent_commands.insert(agent.into(), program.into());
        self
    }

    /// 使用者自己寫的檢測清單放在哪裡（`~/.config/plume/manifests`）。
    pub fn manifests(mut self, dir: Option<PathBuf>) -> Self {
        self.manifests = dir;
        self
    }

    /// 只看得到畫面的接手者停多久算交接失敗（測試用；預設 20 秒）。
    pub fn handoff_stall(mut self, after: Duration) -> Self {
        self.stall = after;
        self
    }

    /// 回滾快照多久存一次（測試用）。
    pub fn save_every(mut self, every: Duration) -> Self {
        self.save_every = every;
        self
    }

    /// 回覆與交給代理的文字照使用者的介面語言（`PLUME_LANG`＞設定檔＞系統），設定檔改了就跟著換。
    pub fn follow_language(mut self) -> Self {
        self.follow_language = true;
        self
    }

    /// 測試用：資料庫最多長到這麼多頁，再寫就和磁碟滿了一樣失敗。
    #[doc(hidden)]
    pub fn limit_store_pages(mut self, pages: u32) -> Self {
        self.store_pages = Some(pages);
        self
    }

    /// 服務到收到 `Shutdown` 或 `stop` 完成為止，結束時刪掉 socket。必須在 tokio 執行環境裡呼叫。
    ///
    /// 換成新版（[`Request::Upgrade`]）時不會回來：這個程序變成新的程式。
    pub async fn serve(mut self, stop: impl Future<Output = ()>) -> Result<()> {
        let listener = UnixListener::from_std(self.listener.try_clone()?)?;
        // SAFETY：getuid 沒有前置條件、不會失敗。
        let uid = unsafe { libc::getuid() };
        let (ev_tx, ev_rx) = async_channel::unbounded();
        let (up_tx, mut up_rx) = mpsc::channel(1);
        let taken = self.taken.take();
        let mut storage = None;
        let store = self.store.as_deref().and_then(|p| match Store::open(p) {
            Ok(s) => {
                if let Some(n) = self.store_pages
                    && let Err(e) = s.limit_pages(n)
                {
                    log::warn!("{e:#}");
                }
                Some(s)
            }
            Err(e) => {
                log::error!(
                    "無法開啟資料庫 {}，這次不會保存任何東西：{e:#}",
                    p.display()
                );
                storage = Some(crate::storage::open_problem(p, &e));
                None
            }
        });
        let (workspace, layout) = store
            .as_ref()
            .and_then(|s| {
                let w = s.default_workspace().ok()?;
                let layout = s.workspace(w).ok().flatten().and_then(|w| w.layout);
                Some((w, layout))
            })
            .unwrap_or((0, None));
        let mut detector = Detector::builtin();
        if let Some(dir) = &self.manifests {
            let errors;
            (detector, errors) = detector.with_user_manifests(dir);
            for (f, e) in errors {
                log::warn!("檢測清單 {} 不能用：{e}", f.display());
            }
        }
        let layout = layout.or_else(|| taken.as_ref().and_then(|t| t.layout.clone()));
        let first = |f: fn(&handover::Taken) -> u64| AtomicU64::new(taken.as_ref().map_or(1, f));
        let state = Arc::new(State {
            follow_language: self.follow_language,
            upgrade: up_tx,
            leaving: watch::channel(false).0,
            working: AtomicU64::new(0),
            shutdown: Notify::new(),
            uid,
            sessions: Mutex::new(HashMap::new()),
            next_session: first(|t| t.next_session),
            session_events: ev_tx,
            events: broadcast::channel(256).0,
            opts: Options::daemon(),
            store: store.map(Mutex::new),
            db_path: self.store.clone(),
            storage: Mutex::new(storage),
            workspace,
            layout: Mutex::new(layout),
            stopping: AtomicBool::new(false),
            socket: self.path.clone(),
            request_ids: first(|t| t.next_request),
            detector,
            record: self.record.clone(),
            agent_commands: self.agent_commands.clone(),
            stall: self.stall,
            repos: Default::default(),
            handoffs: Mutex::default(),
            dispatching: AtomicBool::new(false),
            runs: Mutex::default(),
        });
        let restored = {
            let state = state.clone();
            tokio::task::spawn_blocking(move || {
                // 交接單先讀：它們記著的會話 ID 不能再給別的終端。
                state.load_handoffs(taken.is_some());
                state.load_runs();
                state.restore(taken.map(|t| t.sessions).unwrap_or_default())
            })
            .await?
        };
        tokio::spawn(state.clone().pump(ev_rx));
        tokio::spawn(state.clone().saver(self.save_every));
        tokio::spawn(state.clone().agent_ticker());
        log::info!(
            "plumed {} 在 {}{}",
            env!("CARGO_PKG_VERSION"),
            self.path.display(),
            if restored > 0 {
                format!("；還原 {restored} 個終端")
            } else {
                String::new()
            }
        );
        let running = state
            .entries()
            .iter()
            .filter(|(_, e)| e.session.status().pid.is_some())
            .count();
        if running > 0 {
            log::info!("{running} 個終端裡的程式接著跑");
        }
        tokio::pin!(stop);
        let result = loop {
            tokio::select! {
                // 先看要不要換：說好之後才連上來的，要留給新的程式接，不然它的連線會跟著斷。
                biased;
                Some(up) = up_rx.recv() => {
                    state.leaving.send_replace(true);
                    let _ = tokio::time::timeout(Duration::from_secs(1), up.replied).await;
                    let Err(e) = self.hand_over(&state, &up.program).await;
                    log::error!("沒有換成 {}，照舊：{e:#}", up.program.display());
                    state.leaving.send_replace(false);
                }
                _ = state.shutdown.notified() => break Ok(()),
                _ = &mut stop => break Ok(()),
                accepted = listener.accept() => match accepted {
                    Ok((stream, _)) => {
                        let state = state.clone();
                        tokio::spawn(async move {
                            if let Err(e) = connection(stream, state).await {
                                log::debug!("連線結束：{e:#}");
                            }
                        });
                    }
                    Err(e) => break Err(anyhow::Error::from(e).context("accept 失敗")),
                },
            }
        };
        let _ = std::fs::remove_file(&self.path);
        // 先存最後一次回滾，再結束會話（結束中的會話不會被記成「已結束」）。
        state.stopping.store(true, Ordering::Relaxed);
        let saved = {
            let state = state.clone();
            tokio::task::spawn_blocking(move || state.save_dirty())
                .await
                .unwrap_or(0)
        };
        state.kill_all().await;
        log::info!("plumed 結束（存了 {saved} 個終端的回滾）");
        result
    }
}

/// 這條連線接上的一個會話：控制端，與把它的幀搬到 socket 的工作。
struct Attached {
    control: Control,
    forward: tokio::task::JoinHandle<()>,
}

async fn connection(stream: UnixStream, state: Arc<State>) -> Result<()> {
    // 目錄 0700、socket 0600 已經擋掉其他使用者；這裡再確認一次對方的 uid。
    let cred = stream.peer_cred()?;
    if cred.uid() != state.uid {
        bail!(t!("d-wrong-uid", uid = cred.uid()));
    }
    let peer = cred.pid().and_then(|p| u32::try_from(p).ok());
    let (mut rd, mut wr) = stream.into_split();
    // 控制訊息優先、不限量；終端幀有上限：socket 寫不動時，壓力一路傳回會話，
    // 讓這個客戶端的佇列溢位、改收快照，而不是在 daemon 裡無限堆積。
    let (ctl_tx, mut ctl_rx) = mpsc::unbounded_channel::<Vec<u8>>();
    let (frames_tx, mut frames_rx) = mpsc::channel::<Vec<u8>>(4);
    let writer = tokio::spawn(async move {
        loop {
            let bytes = tokio::select! {
                biased;
                Some(b) = ctl_rx.recv() => b,
                Some(b) = frames_rx.recv() => b,
                else => break,
            };
            if wr.write_all(&bytes).await.is_err() {
                break;
            }
        }
    });
    let reply =
        |id: u64, result: Reply| Envelope::control(&ServerMessage::Reply { id, result }).to_vec();

    let mut events = state.events.subscribe();
    let mut leaving = state.leaving.subscribe();
    let mut upgrade: Option<oneshot::Sender<()>> = None;
    let mut attached: HashMap<u64, Attached> = HashMap::new();
    let mut dec = Decoder::new();
    let mut buf = vec![0u8; 64 * 1024];
    let mut client: Option<String> = None;
    let mut shutdown = false;
    'read: loop {
        let n = tokio::select! {
            n = rd.read(&mut buf) => n?,
            ev = events.recv() => {
                if let (Ok(event), Some(_)) = (ev, &client) {
                    let _ = ctl_tx.send(Envelope::control(&ServerMessage::Event { event }).to_vec());
                }
                continue;
            }
        };
        if n == 0 {
            break;
        }
        dec.push(&buf[..n]);
        while let Some(env) = dec.next_envelope()? {
            // 正要換成新版：記下的狀態已經定了，之後才做的事會不見。換了連線就斷，沒換才接著做。
            let _ = leaving.wait_for(|l| !*l).await;
            let bytes = match env {
                Envelope::Control(b) => b,
                Envelope::Input { session, bytes } => {
                    if client.is_none() {
                        break 'read;
                    }
                    if let Some(a) = attached.get(&session.0) {
                        if let Ok(e) = state.entry(session.0) {
                            e.typed(&bytes);
                        }
                        let _ = a.control.send(ClientMessage::Input(bytes));
                    } else {
                        // 沒有接上就送：`plume send`（GUI 的輸入走接上的連線）。
                        let who = client.as_deref().unwrap_or("");
                        state.send_input(session.0, who, peer, bytes);
                    }
                    continue;
                }
                Envelope::Frames { .. } => bail!("clients must not send terminal frames"),
            };
            let call: Call = match serde_json::from_slice(&bytes) {
                Ok(c) => c,
                Err(e) => {
                    // 回給那個呼叫（讀得出它的 id 的話），不然客戶端會一直等。
                    let id = serde_json::from_slice::<serde_json::Value>(&bytes)
                        .ok()
                        .and_then(|v| v.get("id")?.as_u64())
                        .unwrap_or(0);
                    let _ =
                        ctl_tx.send(reply(id, Reply::Error(t!("d-bad-call", e = e.to_string()))));
                    continue;
                }
            };
            let id = call.id;
            // 設定檔改了語言：之後的回覆與交給代理的文字照新的語言。
            if state.follow_language {
                plume_config::refresh_language();
            }
            let result = match (&client, call.request) {
                (
                    None,
                    Request::Hello {
                        proto,
                        client: name,
                    },
                ) => {
                    if proto != PROTOCOL {
                        let _ = ctl_tx.send(reply(
                            id,
                            Reply::Error(t!("d-protocol", daemon = PROTOCOL, client = proto)),
                        ));
                        break 'read;
                    }
                    log::debug!("{name} 連上（pid {:?}）", cred.pid());
                    client = Some(name);
                    Ok(Response::Welcome {
                        proto: PROTOCOL,
                        version: env!("CARGO_PKG_VERSION").into(),
                        pid: std::process::id(),
                        storage: state.storage.lock().unwrap().clone(),
                    })
                }
                // 不必先握手：協議版本不同的新版也要換得過來。
                (_, Request::Upgrade { program }) => {
                    let checked = {
                        let program = program.clone();
                        tokio::task::spawn_blocking(move || handover::check(&program))
                            .await
                            .map_err(|e| anyhow!("{e}"))
                            .and_then(|r| r)
                    };
                    let (replied, wait) = oneshot::channel();
                    let asked = checked.and_then(|()| {
                        let up = handover::Upgrade {
                            program,
                            replied: wait,
                        };
                        state
                            .upgrade
                            .try_send(up)
                            .map_err(|_| anyhow!(t!("d-upgrade-already")))
                    });
                    match asked {
                        Ok(()) => {
                            upgrade = Some(replied);
                            let _ = ctl_tx.send(reply(id, Reply::Ok(Response::Done)));
                            break 'read;
                        }
                        Err(e) => Err(e),
                    }
                }
                (None, _) => {
                    let _ = ctl_tx.send(reply(id, Reply::Error(t!("d-hello-first"))));
                    break 'read;
                }
                (Some(_), Request::Shutdown) => {
                    shutdown = true;
                    let _ = ctl_tx.send(reply(id, Reply::Ok(Response::Done)));
                    break 'read;
                }
                // 回答權限請求要看畫面、等對話框消失（最多約 2 秒），變更與 diff 要跑 git：
                // 不擋住這條連線上的其他呼叫。
                (
                    Some(_),
                    request @ (Request::Answer { .. }
                    | Request::Changes { .. }
                    | Request::Diff { .. }
                    | Request::Handoff(_)
                    | Request::HandoffPreview(_)
                    | Request::Parallel(_)
                    | Request::RunAct { .. }
                    | Request::Broadcast(_)),
                ) => {
                    let state = state.clone();
                    let ctl_tx = ctl_tx.clone();
                    let work = state.work();
                    tokio::spawn(async move {
                        let result = tokio::task::spawn_blocking(move || {
                            let _work = work;
                            state.blocking(request)
                        })
                        .await
                        .map_err(|e| anyhow!("{e}"))
                        .and_then(|r| r);
                        let result = match result {
                            Ok(r) => Reply::Ok(r),
                            Err(e) => Reply::Error(format!("{e:#}")),
                        };
                        let _ = ctl_tx
                            .send(Envelope::control(&ServerMessage::Reply { id, result }).to_vec());
                    });
                    continue;
                }
                (Some(_), request) => handle(&state, &mut attached, &frames_tx, peer, request),
            };
            let result = match result {
                Ok(r) => Reply::Ok(r),
                Err(e) => Reply::Error(format!("{e:#}")),
            };
            let _ = ctl_tx.send(reply(id, result));
        }
    }
    for (_, a) in attached.drain() {
        a.control.detach();
        a.forward.abort();
    }
    drop(frames_tx);
    drop(ctl_tx);
    // 先把回覆送出去再結束。
    let _ = writer.await;
    if let Some(replied) = upgrade {
        let _ = replied.send(());
    }
    if shutdown {
        state.shutdown.notify_one();
    }
    Ok(())
}

fn handle(
    state: &Arc<State>,
    attached: &mut HashMap<u64, Attached>,
    frames: &mpsc::Sender<Vec<u8>>,
    peer: Option<u32>,
    request: Request,
) -> Result<Response> {
    Ok(match request {
        Request::Hello { .. } => bail!(t!("d-hello-twice")),
        Request::Shutdown | Request::Upgrade { .. } => unreachable!("handled by the caller"),
        Request::Ping => Response::Pong,
        Request::Whoami => state.whoami(peer),
        Request::List => Response::Sessions {
            sessions: state.list(),
        },
        Request::Past { limit } => Response::Past {
            past: state.past(limit),
        },
        Request::ForgetPast {
            agent,
            agent_session,
        } => {
            state.with_store("忘掉對話", |s| s.forget_past(&agent, &agent_session));
            Response::Done
        }
        Request::Continue {
            agent,
            agent_session,
            scrollback,
        } => Response::Spawned {
            session: state.continue_past(&agent, &agent_session, scrollback)?,
        },
        Request::Spawn(req) => Response::Spawned {
            session: state.spawn(req)?,
        },
        Request::Attach { session } => {
            if attached.contains_key(&session) {
                bail!(t!("d-already-attached", id = session));
            }
            let h = state.entry(session)?.session.attach(None);
            let control = h.control.clone();
            let frames = frames.clone();
            let forward = tokio::spawn(async move {
                while let Ok(bytes) = h.wire.recv().await {
                    let env = Envelope::Frames {
                        session: h.id,
                        bytes,
                    };
                    if frames.send(env.to_vec()).await.is_err() {
                        break;
                    }
                }
            });
            attached.insert(session, Attached { control, forward });
            Response::Done
        }
        Request::Detach { session } => {
            let a = attached
                .remove(&session)
                .ok_or_else(|| anyhow!(t!("d-not-attached", id = session)))?;
            a.control.detach();
            a.forward.abort();
            Response::Done
        }
        Request::Resize {
            session,
            cols,
            rows,
        } => {
            attached_control(attached, session)?
                .send(ClientMessage::Resize(GridSize::new(cols, rows)))
                .map_err(|_| anyhow!(t!("d-session-ended", id = session)))?;
            Response::Done
        }
        Request::Resync { session } => {
            attached_control(attached, session)?
                .send(ClientMessage::Resync)
                .map_err(|_| anyhow!(t!("d-session-ended", id = session)))?;
            Response::Done
        }
        Request::ClearScrollback { session } => {
            attached_control(attached, session)?
                .send(ClientMessage::ClearScrollback)
                .map_err(|_| anyhow!(t!("d-session-ended", id = session)))?;
            Response::Done
        }
        Request::Colors {
            session,
            foreground,
            background,
            cursor,
            ansi,
        } => {
            attached_control(attached, session)?
                .send(ClientMessage::Colors(plume_proto::TermColors {
                    foreground,
                    background,
                    cursor,
                    ansi,
                }))
                .map_err(|_| anyhow!(t!("d-session-ended", id = session)))?;
            Response::Done
        }
        Request::Kill { session } => {
            state.entry(session)?.session.kill();
            Response::Done
        }
        Request::Resume { session } => {
            state.resume(session)?;
            Response::Done
        }
        Request::Report {
            session,
            source,
            report,
        } => {
            if source == Source::Screen {
                bail!(t!("d-screen-only"));
            }
            let session = match session {
                Some(id) => id,
                None => match state.reporter(peer, &report) {
                    Some(id) => id,
                    // 還沒對上終端的代理會話送出了指示：看畫面找（阻塞，另外跑；hook 不等回覆）。
                    None if report.prompt.is_some() => {
                        let state = state.clone();
                        tokio::task::spawn_blocking(move || {
                            match state.reporter_by_screen(&report) {
                                Some(id) => {
                                    let _ = state.report(id, source, &report);
                                }
                                None => log::debug!(
                                    "畫面上找不到 {:?} 的會話 {:?} 的指示",
                                    report.agent,
                                    report.agent_session
                                ),
                            }
                        });
                        return Ok(Response::Done);
                    }
                    None => {
                        log::debug!(
                            "找不到上報者（pid {peer:?}，{:?} 的會話 {:?}）所在的終端",
                            report.agent,
                            report.agent_session
                        );
                        bail!(t!("d-no-reporter"));
                    }
                },
            };
            state.report(session, source, &report)?;
            Response::Done
        }
        Request::Seen { session } => {
            state.seen(session)?;
            Response::Done
        }
        Request::Answer { .. }
        | Request::Changes { .. }
        | Request::Diff { .. }
        | Request::Handoff(_)
        | Request::HandoffPreview(_)
        | Request::Parallel(_)
        | Request::RunAct { .. }
        | Request::Broadcast(_) => unreachable!("handled by the caller"),
        Request::Handoffs => state.handoff_list(),
        Request::Runs => state.run_list(),
        Request::HandoffAct { handoff, action } => state.handoff_act(handoff, action)?,
        Request::GetLayout => Response::Layout {
            layout: state.get_layout(),
        },
        Request::SetLayout { layout } => {
            state.set_layout(layout);
            Response::Done
        }
    })
}

fn attached_control(attached: &HashMap<u64, Attached>, session: u64) -> Result<&Control> {
    attached
        .get(&session)
        .map(|a| &a.control)
        .ok_or_else(|| anyhow!(t!("d-not-attached", id = session)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(cwd: Option<&str>) -> AgentRecord {
        AgentRecord {
            name: "claude".into(),
            session: "s-1".into(),
            cwd: cwd.map(PathBuf::from),
        }
    }

    fn argv() -> Vec<String> {
        vec!["claude".into(), "--resume".into(), "s-1".into()]
    }

    #[test]
    fn resuming_an_agent_inside_a_shell() {
        let dir = std::env::temp_dir();
        let shell = Launch {
            program: None,
            cwd: Some("/nowhere/old".into()),
            ..Launch::default()
        };
        let l = resume_launch(
            &shell,
            &rec(dir.to_str()),
            &argv(),
            |p| p == "claude",
            "/bin/my shell's/zsh",
        )
        .unwrap();
        assert_eq!(l.program.as_deref(), Some("/bin/my shell's/zsh"));
        assert_eq!(
            l.args,
            [
                "-l",
                "-c",
                "'claude' '--resume' 's-1'; exec '/bin/my shell'\\''s/zsh' -l"
            ]
        );
        assert_eq!(l.cwd.as_deref(), Some(dir.as_path()));
        // 代理的目錄不在了：用原來的目錄。
        let l = resume_launch(
            &shell,
            &rec(Some("/nowhere/gone")),
            &argv(),
            |_| true,
            "/bin/zsh",
        )
        .unwrap();
        assert_eq!(l.cwd.as_deref(), Some(Path::new("/nowhere/old")));
        // 明寫的 shell 也一樣。
        let bash = Launch {
            program: Some("/usr/local/bin/bash".into()),
            args: vec!["-i".into()],
            ..Launch::default()
        };
        let l = resume_launch(&bash, &rec(None), &argv(), |_| false, "/bin/zsh").unwrap();
        assert_eq!(l.program.as_deref(), Some("/usr/local/bin/bash"));
        assert_eq!(
            l.args[2],
            "'claude' '--resume' 's-1'; exec '/usr/local/bin/bash' -l"
        );
    }

    #[test]
    fn resuming_an_agent_run_directly_or_not_at_all() {
        let direct = Launch {
            program: Some("/opt/bin/claude".into()),
            args: vec!["--model".into(), "x".into()],
            ..Launch::default()
        };
        let l = resume_launch(&direct, &rec(None), &argv(), |p| p == "claude", "/bin/zsh").unwrap();
        assert_eq!(l.program.as_deref(), Some("/opt/bin/claude"));
        assert_eq!(l.args, ["--resume", "s-1"]);
        // 不是 shell、也不是代理（例如包了一層的腳本）：不猜，照原樣重新開始。
        let wrapper = Launch {
            program: Some("/usr/bin/env".into()),
            ..Launch::default()
        };
        assert!(
            resume_launch(&wrapper, &rec(None), &argv(), |p| p == "claude", "/bin/zsh").is_none()
        );
    }
}
