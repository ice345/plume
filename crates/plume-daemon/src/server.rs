//! Unix socket 伺服器。

use std::collections::HashMap;
use std::fs::{File, TryLockError};
use std::future::Future;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use plume_ipc::{
    Call, Decoder, Envelope, Event, PROTOCOL, Reply, Request, Response, ServerMessage, SessionInfo,
    SpawnRequest, private_dir,
};
use plume_proto::{ClientMessage, GridSize, SessionId};
use plume_pty::Spawn;
use plume_session::{Control, Options, Session, SessionEvent};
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

/// 已取得單實例鎖、綁好 socket，還沒開始服務。
pub struct Daemon {
    listener: std::os::unix::net::UnixListener,
    path: PathBuf,
    /// 持有到程序結束：鎖在檔案描述子關閉時釋放，daemon 當掉也不會留下過期的鎖。
    _lock: File,
}

struct State {
    shutdown: Notify,
    uid: u32,
    sessions: Mutex<HashMap<u64, Arc<Entry>>>,
    next_session: AtomicU64,
    session_events: async_channel::Sender<SessionEvent>,
    events: broadcast::Sender<Event>,
    opts: Options,
}

/// daemon 持有的一個會話。
struct Entry {
    session: Session,
    program: String,
    cwd: Option<PathBuf>,
}

impl State {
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
        let mut spec = match &req.program {
            Some(p) => req.args.iter().fold(Spawn::new(p), |s, a| s.arg(a)),
            None => Spawn::login_shell(),
        };
        if let Some(dir) = &req.cwd {
            spec = spec.cwd(dir);
        }
        for (k, v) in &req.env {
            spec = spec.env(k, v);
        }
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
        self.sessions.lock().unwrap().insert(
            id,
            Arc::new(Entry {
                session,
                program,
                cwd: req.cwd,
            }),
        );
        let _ = self.events.send(Event::SessionAdded { session: id });
        Ok(id)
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
                    cwd: e.cwd.clone(),
                    title: st.title,
                    cols: st.size.cols,
                    rows: st.size.rows,
                    exit_code: st.exit_code,
                    clients: st.clients,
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
                SessionEvent::Exited { session, code } => {
                    let _ = self.events.send(Event::SessionExited {
                        session: session.0,
                        code,
                    });
                }
                SessionEvent::Ended { session } => {
                    let entry = self.sessions.lock().unwrap().remove(&session.0);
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
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// 服務到收到 `Shutdown` 或 `stop` 完成為止，結束時刪掉 socket。必須在 tokio 執行環境裡呼叫。
    pub async fn serve(self, stop: impl Future<Output = ()>) -> Result<()> {
        let listener = UnixListener::from_std(self.listener.try_clone()?)?;
        // SAFETY：getuid 沒有前置條件、不會失敗。
        let uid = unsafe { libc::getuid() };
        let (ev_tx, ev_rx) = async_channel::unbounded();
        let state = Arc::new(State {
            shutdown: Notify::new(),
            uid,
            sessions: Mutex::new(HashMap::new()),
            next_session: AtomicU64::new(1),
            session_events: ev_tx,
            events: broadcast::channel(256).0,
            opts: Options::daemon(),
        });
        tokio::spawn(state.clone().pump(ev_rx));
        log::info!(
            "plumed {} 在 {}",
            env!("CARGO_PKG_VERSION"),
            self.path.display()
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
        state.kill_all().await;
        log::info!("plumed 結束");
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
    })
}

fn attached_control(attached: &HashMap<u64, Attached>, session: u64) -> Result<&Control> {
    attached
        .get(&session)
        .map(|a| &a.control)
        .ok_or_else(|| anyhow!("沒有接上會話 {session}"))
}
