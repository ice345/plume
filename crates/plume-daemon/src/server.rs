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

use std::collections::HashMap;
use std::fs::{File, TryLockError};
use std::future::Future;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use plume_agents::{Arbiter, Report, Source};
use plume_ipc::{
    Call, Decoder, Envelope, Event, PROTOCOL, Reply, Request, Response, ServerMessage, SessionInfo,
    SpawnRequest, private_dir,
};
use plume_proto::{ClientMessage, GridSize, SessionId};
use plume_pty::Spawn;
use plume_session::{Control, Dormant, Options, Session, SessionEvent};
use plume_store::{NewTerminal, Store, TerminalState};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::{Notify, broadcast, mpsc};

#[derive(Debug)]
pub enum BindError {
    /// 同一個 socket 已有 daemon 在跑。
    AlreadyRunning(PathBuf),
    Other(anyhow::Error),
}

impl std::fmt::Display for BindError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BindError::AlreadyRunning(p) => write!(f, "plumed 已經在跑（{}）", p.display()),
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
    _lock: File,
    store: Option<PathBuf>,
    save_every: Duration,
}

struct State {
    shutdown: Notify,
    uid: u32,
    sessions: Mutex<HashMap<u64, Arc<Entry>>>,
    next_session: AtomicU64,
    session_events: async_channel::Sender<SessionEvent>,
    events: broadcast::Sender<Event>,
    opts: Options,
    store: Option<Mutex<Store>>,
    workspace: i64,
    /// GUI 的佈局（有資料庫時也存進去）。
    layout: Mutex<Option<String>>,
    /// 結束中：會話被 daemon 結束時不要把它們記成「已結束」或刪掉，下次啟動時是「待續」。
    stopping: AtomicBool,
    /// 給終端裡的程式的 `PLUME_SOCKET`。
    socket: PathBuf,
    /// 等你的請求編號（`q-1`、`q-2` …，整個 daemon 共用）。
    request_ids: AtomicU64,
}

/// 代理狀態仲裁多久重新跑一次（過時、前景改變）。
const AGENT_TICK: Duration = Duration::from_secs(1);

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
}

/// 重新開始一個會話需要的東西。
#[derive(Clone, Debug, Default)]
struct Launch {
    /// None：登入 shell。
    program: Option<String>,
    args: Vec<String>,
    cwd: Option<PathBuf>,
    /// 只在這一次 daemon 裡記得（可能有密碼，不寫進資料庫）。
    env: Vec<(String, String)>,
}

impl Launch {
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
}

impl State {
    /// 對資料庫做一件事；沒有資料庫或出錯時記 log、回 None。
    fn with_store<T>(&self, what: &str, f: impl FnOnce(&Store) -> Result<T>) -> Option<T> {
        let store = self.store.as_ref()?.lock().unwrap();
        match f(&store) {
            Ok(v) => Some(v),
            Err(e) => {
                log::warn!("資料庫：{what}失敗：{e:#}");
                None
            }
        }
    }

    fn entry(&self, id: u64) -> Result<Arc<Entry>> {
        self.sessions
            .lock()
            .unwrap()
            .get(&id)
            .cloned()
            .ok_or_else(|| anyhow!("沒有會話 {id}"))
    }

    fn spawn(&self, req: SpawnRequest) -> Result<u64> {
        let id = self.next_session.fetch_add(1, Ordering::Relaxed);
        let launch = Launch {
            program: req.program.clone(),
            args: req.args.clone(),
            cwd: req.cwd.clone(),
            env: req.env.clone(),
        };
        let spec = launch.spawn(id, &self.socket);
        let program = spec.program.to_string_lossy().into_owned();
        let size = GridSize::new(req.cols.max(2), req.rows.max(1));
        let mut opts = self.opts.clone();
        if let Some(lines) = req.scrollback {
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
                    cwd: launch.cwd.clone(),
                    cols: size.cols,
                    rows: size.rows,
                },
            )
        });
        self.sessions.lock().unwrap().insert(
            id,
            Arc::new(Entry {
                session,
                program,
                launch,
                terminal,
                saved_seq: AtomicU64::new(0),
                agent: Mutex::default(),
            }),
        );
        let _ = self.events.send(Event::SessionAdded { session: id });
        Ok(id)
    }

    /// 待續或已結束的會話：用原來的程式與目錄重新開始。
    fn resume(&self, id: u64) -> Result<()> {
        let e = self.entry(id)?;
        e.session.resume(&e.launch.spawn(id, &self.socket))?;
        self.reset_agent(id, &e);
        if let Some(t) = e.terminal {
            self.with_store("記下重新開始", |s| {
                s.set_state(t, TerminalState::Running)
            });
        }
        let _ = self.events.send(Event::SessionResumed { session: id });
        Ok(())
    }

    /// daemon 啟動時：把資料庫裡的終端還原成沒有子程式的會話（依原來的順序）。
    fn restore(&self) -> usize {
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
        let mut restored = 0;
        for t in terminals {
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
            let id = self.next_session.fetch_add(1, Ordering::Relaxed);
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
                env: Vec::new(),
            };
            let program = launch
                .spawn(id, &self.socket)
                .program
                .to_string_lossy()
                .into_owned();
            self.sessions.lock().unwrap().insert(
                id,
                Arc::new(Entry {
                    session,
                    program,
                    launch,
                    terminal: Some(t.id),
                    saved_seq: AtomicU64::new(0),
                    agent: Mutex::default(),
                }),
            );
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

    /// 套用一則代理狀態的上報。
    fn report(&self, id: u64, source: Source, report: &Report) -> Result<()> {
        let e = self.entry(id)?;
        let fg = e.session.status().foreground;
        let changed = {
            let mut a = e.agent.lock().unwrap();
            if !report.ended {
                a.foreground = fg;
            }
            a.arbiter.apply(source, report, now_ms(), &self.request_ids)
        };
        if changed {
            self.publish(id, &e);
        }
        Ok(())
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
    fn reset_agent(&self, id: u64, e: &Entry) {
        let changed = {
            let mut a = e.agent.lock().unwrap();
            a.foreground = None;
            a.arbiter.reset()
        };
        if changed {
            self.publish(id, e);
        }
    }

    fn publish(&self, id: u64, e: &Entry) {
        let status = e.agent.lock().unwrap().arbiter.status().clone();
        let _ = self.events.send(Event::Agent {
            session: id,
            status,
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
                    if let (Some(fg), Some(shell)) = (st.foreground, st.pid)
                        && fg == shell
                        && a.foreground.is_some_and(|f| f != shell)
                    {
                        a.foreground = None;
                        changed |= a.arbiter.agent_left(now, &self.request_ids);
                    }
                    changed
                };
                if changed {
                    self.publish(id, &e);
                }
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
                    agent: e.agent.lock().unwrap().arbiter.status().clone(),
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
                    let _ = self.events.send(Event::SessionExited {
                        session: session.0,
                        code,
                    });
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
                    let _ = self
                        .events
                        .send(Event::SessionClosed { session: session.0 });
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
        Ok(Self {
            listener,
            path: path.into(),
            _lock: lock,
            store: Some(plume_ipc::sibling(path, "plume.db")),
            save_every: SAVE_EVERY,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// 資料庫的位置（預設是 socket 旁的 `plume.db`）；None：不存任何東西。
    pub fn store(mut self, path: Option<PathBuf>) -> Self {
        self.store = path;
        self
    }

    /// 回滾快照多久存一次（測試用）。
    pub fn save_every(mut self, every: Duration) -> Self {
        self.save_every = every;
        self
    }

    /// 服務到收到 `Shutdown` 或 `stop` 完成為止，結束時刪掉 socket。必須在 tokio 執行環境裡呼叫。
    pub async fn serve(self, stop: impl Future<Output = ()>) -> Result<()> {
        let listener = UnixListener::from_std(self.listener.try_clone()?)?;
        // SAFETY：getuid 沒有前置條件、不會失敗。
        let uid = unsafe { libc::getuid() };
        let (ev_tx, ev_rx) = async_channel::unbounded();
        let store = self.store.as_deref().and_then(|p| match Store::open(p) {
            Ok(s) => Some(s),
            Err(e) => {
                log::error!(
                    "無法開啟資料庫 {}，這次不會保存任何東西：{e:#}",
                    p.display()
                );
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
        let state = Arc::new(State {
            shutdown: Notify::new(),
            uid,
            sessions: Mutex::new(HashMap::new()),
            next_session: AtomicU64::new(1),
            session_events: ev_tx,
            events: broadcast::channel(256).0,
            opts: Options::daemon(),
            store: store.map(Mutex::new),
            workspace,
            layout: Mutex::new(layout),
            stopping: AtomicBool::new(false),
            socket: self.path.clone(),
            request_ids: AtomicU64::new(1),
        });
        let restored = {
            let state = state.clone();
            tokio::task::spawn_blocking(move || state.restore()).await?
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
        tokio::pin!(stop);
        let result = loop {
            tokio::select! {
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
                _ = state.shutdown.notified() => break Ok(()),
                _ = &mut stop => break Ok(()),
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
        bail!("拒絕 uid {} 的連線", cred.uid());
    }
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
            let bytes = match env {
                Envelope::Control(b) => b,
                Envelope::Input { session, bytes } => {
                    if client.is_none() {
                        break 'read;
                    }
                    if let Some(a) = attached.get(&session.0) {
                        let _ = a.control.send(ClientMessage::Input(bytes));
                    } else if let Ok(e) = state.entry(session.0) {
                        e.session.input(bytes);
                    }
                    continue;
                }
                Envelope::Frames { .. } => bail!("客戶端不該送終端幀"),
            };
            let call: Call = match serde_json::from_slice(&bytes) {
                Ok(c) => c,
                Err(e) => {
                    let _ = ctl_tx.send(reply(0, Reply::Error(format!("無法解析的呼叫：{e}"))));
                    continue;
                }
            };
            let id = call.id;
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
                            Reply::Error(format!(
                                "協議版本不符：plumed 是 {PROTOCOL}，客戶端是 {proto}"
                            )),
                        ));
                        break 'read;
                    }
                    log::debug!("{name} 連上（pid {:?}）", cred.pid());
                    client = Some(name);
                    Ok(Response::Welcome {
                        proto: PROTOCOL,
                        version: env!("CARGO_PKG_VERSION").into(),
                        pid: std::process::id(),
                    })
                }
                (None, _) => {
                    let _ = ctl_tx.send(reply(id, Reply::Error("第一個呼叫必須是 hello".into())));
                    break 'read;
                }
                (Some(_), Request::Shutdown) => {
                    shutdown = true;
                    let _ = ctl_tx.send(reply(id, Reply::Ok(Response::Done)));
                    break 'read;
                }
                (Some(_), request) => handle(&state, &mut attached, &frames_tx, request),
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
    if shutdown {
        state.shutdown.notify_one();
    }
    Ok(())
}

fn handle(
    state: &State,
    attached: &mut HashMap<u64, Attached>,
    frames: &mpsc::Sender<Vec<u8>>,
    request: Request,
) -> Result<Response> {
    Ok(match request {
        Request::Hello { .. } => bail!("已經握手過了"),
        Request::Shutdown => unreachable!("handled by the caller"),
        Request::Ping => Response::Pong,
        Request::List => Response::Sessions {
            sessions: state.list(),
        },
        Request::Spawn(req) => Response::Spawned {
            session: state.spawn(req)?,
        },
        Request::Attach { session } => {
            if attached.contains_key(&session) {
                bail!("已經接上會話 {session}");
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
                .ok_or_else(|| anyhow!("沒有接上會話 {session}"))?;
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
                .map_err(|_| anyhow!("會話 {session} 已經結束"))?;
            Response::Done
        }
        Request::Resync { session } => {
            attached_control(attached, session)?
                .send(ClientMessage::Resync)
                .map_err(|_| anyhow!("會話 {session} 已經結束"))?;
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
                bail!("畫面判定只由 plumed 自己做");
            }
            state.report(session, source, &report)?;
            Response::Done
        }
        Request::Seen { session } => {
            state.seen(session)?;
            Response::Done
        }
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
        .ok_or_else(|| anyhow!("沒有接上會話 {session}"))
}
