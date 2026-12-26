//! GUI 與 plumed 之間的連線（Unix）。
//!
//! - **一條控制連線**：開會話、列出、關閉，以及 daemon 的事件。只有小訊息，不會被終端幀卡住。
//! - **每個面板一條連線**：接上那個會話，收它的幀，送它的輸入與尺寸。
//!   面板跟不上時，讀取執行緒停在交給面板的那一步，socket 跟著塞住，壓力一路傳回 daemon：
//!   daemon 給這個客戶端的佇列溢位，改送一個快照（跳過中間的輸出）。和會話在 GUI 程序裡時一樣，
//!   GUI 不會試圖解析每一個位元組而把主執行緒塞滿。

use std::collections::HashMap;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use plume_ipc::{
    Call, Decoder, Envelope, Event, Reply, Request, Response, ServerMessage, SessionInfo,
    SpawnRequest,
};
use plume_proto::{ClientMessage, SessionId};
use plume_pty::Spawn;
use plume_session::{Control, RemoteControl, SessionHandle};

/// 每個面板的 wire 能堆幾批。滿了讀取執行緒就等（見模組說明）。
/// 刻意很少：GUI 落後時要盡快讓 daemon 知道、改送快照，而不是在 GUI 這邊堆出解析不完的積壓。
const WIRE_BATCHES: usize = 8;

#[derive(Clone)]
pub struct Remote(Arc<Inner>);

struct Inner {
    socket: PathBuf,
    writer: Mutex<UnixStream>,
    next_id: AtomicU64,
    pending: Mutex<HashMap<u64, mpsc::SyncSender<Reply>>>,
    daemon_pid: u32,
    daemon_version: String,
    /// 連上時 daemon 存不下來的原因（之後的變化經 `Event::Storage`）。
    storage: Option<String>,
}

impl Remote {
    /// 連上 plumed（沒在跑就啟動 `plumed`）。回傳連線與 daemon 的事件；
    /// 事件通道關閉表示連線斷了。
    pub fn connect(socket: &Path, plumed: &Path) -> Result<(Self, async_channel::Receiver<Event>)> {
        let client = plume_ipc::ensure_daemon(socket, plumed, "gui")?;
        let pid = client.daemon_pid;
        let version = client.daemon_version.clone();
        let storage = client.storage.clone();
        let (stream, decoder, early) = client.into_parts();
        let reader = stream.try_clone()?;
        let inner = Arc::new(Inner {
            socket: socket.into(),
            writer: Mutex::new(stream),
            next_id: AtomicU64::new(1_000),
            pending: Mutex::new(HashMap::new()),
            daemon_pid: pid,
            daemon_version: version,
            storage,
        });
        let (ev_tx, ev_rx) = async_channel::unbounded();
        let weak = Arc::downgrade(&inner);
        std::thread::Builder::new()
            .name("plumed-control".into())
            .spawn(move || control_loop(reader, decoder, early, weak, ev_tx))?;
        Ok((Self(inner), ev_rx))
    }

    pub fn daemon_pid(&self) -> u32 {
        self.0.daemon_pid
    }

    /// 在跑的 plumed 是別的版本（更新 Plume 之後，舊的 plumed 還在顧著終端）：它的版本。
    pub fn other_version(&self) -> Option<String> {
        let v = &self.0.daemon_version;
        (v != env!("CARGO_PKG_VERSION")).then(|| v.clone())
    }

    /// 連上時 daemon 存不下來的原因。
    pub fn storage(&self) -> Option<String> {
        self.0.storage.clone()
    }

    /// 呼叫並等回覆（本機 socket，通常不到 1 ms）。
    pub fn call(&self, request: Request) -> Result<Response> {
        self.call_within(request, Duration::from_secs(5))
    }

    fn call_within(&self, request: Request, wait: Duration) -> Result<Response> {
        let id = self.0.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = mpsc::sync_channel(1);
        self.0.pending.lock().unwrap().insert(id, tx);
        let sent = write_envelope(&self.0.writer, &Envelope::control(&Call { id, request }));
        if let Err(e) = sent {
            self.0.pending.lock().unwrap().remove(&id);
            return Err(e);
        }
        match rx.recv_timeout(wait) {
            Ok(Reply::Ok(r)) => Ok(r),
            Ok(Reply::Error(e)) => Err(anyhow!(e)),
            Err(_) => {
                self.0.pending.lock().unwrap().remove(&id);
                bail!(plume_i18n::t!("daemon-no-answer"))
            }
        }
    }

    pub fn list(&self) -> Result<Vec<SessionInfo>> {
        match self.call(Request::List)? {
            Response::Sessions { sessions } => Ok(sessions),
            other => bail!(plume_i18n::t!(
                "daemon-unexpected",
                reply = format!("{other:?}")
            )),
        }
    }

    pub fn spawn(&self, spec: &Spawn, scrollback: usize) -> Result<u64> {
        let req = SpawnRequest {
            program: Some(spec.program.to_string_lossy().into_owned()),
            args: spec
                .args
                .iter()
                .map(|a| a.to_string_lossy().into_owned())
                .collect(),
            cwd: spec.cwd.clone(),
            env: spec
                .env
                .iter()
                .map(|(k, v)| {
                    (
                        k.to_string_lossy().into_owned(),
                        v.to_string_lossy().into_owned(),
                    )
                })
                .collect(),
            cols: 80,
            rows: 24,
            scrollback: Some(scrollback),
        };
        match self.call(Request::Spawn(req))? {
            Response::Spawned { session } => Ok(session),
            other => bail!(plume_i18n::t!(
                "daemon-unexpected",
                reply = format!("{other:?}")
            )),
        }
    }

    /// 做過的對話（終端已經關了、還接得回去的），最近的在前。
    pub fn past(&self, limit: usize) -> Result<Vec<plume_ipc::PastAgent>> {
        match self.call(Request::Past { limit })? {
            Response::Past { past } => Ok(past),
            other => bail!(plume_i18n::t!(
                "daemon-unexpected",
                reply = format!("{other:?}")
            )),
        }
    }

    /// 忘掉一段做過的對話。
    pub fn forget_past(&self, p: &plume_ipc::PastAgent) {
        self.send_only(Request::ForgetPast {
            agent: p.agent.clone(),
            agent_session: p.agent_session.clone(),
        });
    }

    /// 開一個新終端接回一段做過的對話。
    pub fn continue_past(&self, p: &plume_ipc::PastAgent, scrollback: usize) -> Result<u64> {
        match self.call(Request::Continue {
            agent: p.agent.clone(),
            agent_session: p.agent_session.clone(),
            scrollback: Some(scrollback),
        })? {
            Response::Spawned { session } => Ok(session),
            other => bail!(plume_i18n::t!(
                "daemon-unexpected",
                reply = format!("{other:?}")
            )),
        }
    }

    /// 為這個面板開一條連線、接上會話：回傳和進程內一樣的控制柄，終端視圖不必知道會話在哪裡。
    pub fn attach(&self, session: u64) -> Result<SessionHandle> {
        let mut c = plume_ipc::connect(&self.0.socket, "gui-pane")?;
        c.call(Request::Attach { session })?;
        let (stream, decoder, early) = c.into_parts();
        let reader = stream.try_clone()?;
        let (tx, rx) = async_channel::bounded(WIRE_BATCHES);
        std::thread::Builder::new()
            .name(format!("plumed-pane-{session}"))
            .spawn(move || pane_loop(reader, decoder, early, tx))?;
        Ok(SessionHandle {
            id: SessionId(session),
            client: 0,
            wire: rx,
            control: Control::remote(Arc::new(PaneLink {
                writer: Mutex::new(stream),
                session,
                next_id: AtomicU64::new(1),
            })),
        })
    }

    /// 結束會話的子程式（關掉面板時）。不等回覆。
    /// 不等回覆就送出：結果經事件回來（SessionClosed、SessionResumed），主執行緒不必等。
    fn send_only(&self, request: Request) {
        let id = self.0.next_id.fetch_add(1, Ordering::Relaxed);
        let _ = write_envelope(&self.0.writer, &Envelope::control(&Call { id, request }));
    }

    pub fn kill(&self, session: u64) {
        self.send_only(Request::Kill { session });
    }

    /// 待續或已結束的會話用原來的程式重新開始。
    pub fn resume(&self, session: u64) {
        self.send_only(Request::Resume { session });
    }

    /// 回答權限請求；Ok(true)：對話框關掉了。plumed 要看畫面、等對話框消失，可能要 2 秒：不要在 UI 執行緒呼叫。
    pub fn answer(&self, request: &str, allow: bool) -> Result<bool> {
        match self.call(Request::Answer {
            request: request.into(),
            allow,
        })? {
            Response::Answered { closed, .. } => Ok(closed),
            other => bail!(plume_i18n::t!(
                "daemon-unexpected",
                reply = format!("{other:?}")
            )),
        }
    }

    /// 終端所在的 git 工作目錄相對 HEAD 的變更。要跑 git（大倉庫可能好幾秒）：不要在 UI 執行緒呼叫。
    pub fn changes(&self, session: u64) -> Result<(Option<PathBuf>, Option<plume_git::Changes>)> {
        match self.call_within(Request::Changes { session }, Duration::from_secs(60))? {
            Response::Changes { root, changes } => Ok((root, changes)),
            other => bail!(plume_i18n::t!(
                "daemon-unexpected",
                reply = format!("{other:?}")
            )),
        }
    }

    /// 一個檔案相對 HEAD 的 diff。不要在 UI 執行緒呼叫。
    pub fn diff(
        &self,
        session: u64,
        path: String,
        old_path: Option<String>,
    ) -> Result<plume_git::FileDiff> {
        let request = Request::Diff {
            session,
            path,
            old_path,
        };
        match self.call_within(request, Duration::from_secs(60))? {
            Response::Diff { diff } => Ok(diff),
            other => bail!(plume_i18n::t!(
                "daemon-unexpected",
                reply = format!("{other:?}")
            )),
        }
    }

    /// 交接單（plumed 啟動以來與資料庫裡的）。
    pub fn handoffs(&self) -> Result<Vec<plume_handoff::Handoff>> {
        match self.call(Request::Handoffs)? {
            Response::Handoffs { handoffs } => Ok(handoffs),
            other => bail!(plume_i18n::t!(
                "daemon-unexpected",
                reply = format!("{other:?}")
            )),
        }
    }

    /// 開一張交接單；回傳它，與是不是已經有同樣的（要跑 git：不要在 UI 執行緒呼叫）。
    pub fn handoff(&self, spec: plume_handoff::Spec) -> Result<(plume_handoff::Handoff, bool)> {
        match self.call_within(Request::Handoff(spec), Duration::from_secs(60))? {
            Response::Handoff { handoff, duplicate } => Ok((*handoff, duplicate)),
            other => bail!(plume_i18n::t!(
                "daemon-unexpected",
                reply = format!("{other:?}")
            )),
        }
    }

    /// 接手者會收到的全文（要跑 git：不要在 UI 執行緒呼叫）。
    pub fn handoff_preview(&self, spec: plume_handoff::Spec) -> Result<String> {
        match self.call_within(Request::HandoffPreview(spec), Duration::from_secs(60))? {
            Response::Preview { text } => Ok(text),
            other => bail!(plume_i18n::t!(
                "daemon-unexpected",
                reply = format!("{other:?}")
            )),
        }
    }

    pub fn handoff_act(
        &self,
        handoff: u64,
        action: plume_ipc::HandoffAction,
    ) -> Result<(plume_handoff::Handoff, bool)> {
        match self.call(Request::HandoffAct { handoff, action })? {
            Response::Handoff { handoff, duplicate } => Ok((*handoff, duplicate)),
            other => bail!(plume_i18n::t!(
                "daemon-unexpected",
                reply = format!("{other:?}")
            )),
        }
    }

    /// 並行執行（plumed 啟動以來與資料庫裡的）。
    pub fn runs(&self) -> Result<Vec<plume_handoff::run::Run>> {
        match self.call(Request::Runs)? {
            Response::Runs { runs } => Ok(runs),
            other => bail!(plume_i18n::t!(
                "daemon-unexpected",
                reply = format!("{other:?}")
            )),
        }
    }

    /// 開始一次並行執行（要開 worktree：不要在 UI 執行緒呼叫）。
    pub fn parallel(&self, spec: plume_handoff::run::RunSpec) -> Result<plume_handoff::run::Run> {
        match self.call_within(Request::Parallel(spec), Duration::from_secs(120))? {
            Response::Run { run } => Ok(*run),
            other => bail!(plume_i18n::t!(
                "daemon-unexpected",
                reply = format!("{other:?}")
            )),
        }
    }

    /// 採用一個 lane、清掉 worktree（要跑 git：不要在 UI 執行緒呼叫）。
    pub fn run_act(
        &self,
        run: u64,
        action: plume_ipc::RunAction,
    ) -> Result<plume_handoff::run::Run> {
        match self.call_within(Request::RunAct { run, action }, Duration::from_secs(120))? {
            Response::Run { run } => Ok(*run),
            other => bail!(plume_i18n::t!(
                "daemon-unexpected",
                reply = format!("{other:?}")
            )),
        }
    }

    /// 廣播；`dry_run` 只列出收件者（真的送時要等貼上後按 Enter：不要在 UI 執行緒呼叫）。
    pub fn broadcast(&self, spec: plume_ipc::BroadcastSpec) -> Result<Vec<plume_ipc::Delivery>> {
        match self.call_within(Request::Broadcast(spec), Duration::from_secs(30))? {
            Response::Broadcast { deliveries } => Ok(deliveries),
            other => bail!(plume_i18n::t!(
                "daemon-unexpected",
                reply = format!("{other:?}")
            )),
        }
    }

    /// 使用者看過這個終端了（代理的「已完成」變成「空閒」）。
    pub fn seen(&self, session: u64) {
        self.send_only(Request::Seen { session });
    }

    pub fn layout(&self) -> Option<String> {
        match self.call(Request::GetLayout) {
            Ok(Response::Layout { layout }) => layout,
            _ => None,
        }
    }

    pub fn set_layout(&self, layout: String) {
        self.send_only(Request::SetLayout { layout });
    }
}

fn write_envelope(writer: &Mutex<UnixStream>, env: &Envelope) -> Result<()> {
    writer
        .lock()
        .unwrap()
        .write_all(&env.to_vec())
        .context(plume_i18n::t!("daemon-write-failed"))
}

/// 一個面板和它的會話之間的連線。
struct PaneLink {
    writer: Mutex<UnixStream>,
    session: u64,
    next_id: AtomicU64,
}

impl PaneLink {
    /// 不等回覆的呼叫（回覆由這條連線的讀取執行緒丟掉）。
    fn notify(&self, request: Request) -> bool {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        write_envelope(&self.writer, &Envelope::control(&Call { id, request })).is_ok()
    }
}

impl RemoteControl for PaneLink {
    fn send(&self, msg: ClientMessage) -> bool {
        let session = self.session;
        match msg {
            ClientMessage::Input(bytes) => write_envelope(
                &self.writer,
                &Envelope::Input {
                    session: SessionId(session),
                    bytes,
                },
            )
            .is_ok(),
            ClientMessage::Resize(s) => self.notify(Request::Resize {
                session,
                cols: s.cols,
                rows: s.rows,
            }),
            ClientMessage::Resync => self.notify(Request::Resync { session }),
            ClientMessage::ClearScrollback => self.notify(Request::ClearScrollback { session }),
            ClientMessage::Colors(c) => self.notify(Request::Colors {
                session,
                foreground: c.foreground,
                background: c.background,
                cursor: c.cursor,
                ansi: c.ansi,
            }),
        }
    }

    /// 關掉這條連線：daemon 在連線結束時讓這個客戶端離開會話。
    fn detach(&self) {
        let _ = self
            .writer
            .lock()
            .unwrap()
            .shutdown(std::net::Shutdown::Both);
    }
}

/// 面板連線的讀取：把幀交給面板，面板跟不上就等。
///
/// 一次讀進來的所有信封合成一批再交出去：面板每醒來一次處理得越多，主執行緒花在排程上的時間越少。
fn pane_loop(
    mut stream: UnixStream,
    mut decoder: Decoder,
    early: std::collections::VecDeque<Envelope>,
    wire: async_channel::Sender<Vec<u8>>,
) {
    // 這條連線上的控制訊息只有 resize、resync 的回覆與事件，面板不需要。
    fn take(batch: &mut Vec<u8>, env: Envelope) {
        if let Envelope::Frames { bytes, .. } = env {
            if batch.is_empty() {
                *batch = bytes;
            } else {
                batch.extend_from_slice(&bytes);
            }
        }
    }
    let mut batch: Vec<u8> = Vec::new();
    'outer: {
        for env in early {
            take(&mut batch, env);
        }
        let mut buf = vec![0u8; 256 * 1024];
        loop {
            loop {
                match decoder.next_envelope() {
                    Ok(Some(env)) => take(&mut batch, env),
                    Ok(None) => break,
                    Err(e) => {
                        log::error!("plumed 面板連線協議錯誤：{e}");
                        break 'outer;
                    }
                }
            }
            if !batch.is_empty() && wire.send_blocking(std::mem::take(&mut batch)).is_err() {
                break 'outer;
            }
            match stream.read(&mut buf) {
                Ok(0) | Err(_) => break 'outer,
                Ok(n) => decoder.push(&buf[..n]),
            }
        }
    }
    // 面板關了（wire 丟掉）或連線斷了：關掉連線，daemon 讓這個客戶端離開。
    let _ = stream.shutdown(std::net::Shutdown::Both);
}

/// 控制連線的讀取：回覆交給等待中的呼叫，事件轉給工作台。
fn control_loop(
    mut stream: UnixStream,
    mut decoder: Decoder,
    early: std::collections::VecDeque<Envelope>,
    inner: std::sync::Weak<Inner>,
    events: async_channel::Sender<Event>,
) {
    let dispatch = |env: Envelope| -> bool {
        let Some(inner) = inner.upgrade() else {
            return false;
        };
        if let Envelope::Control(bytes) = env {
            match serde_json::from_slice::<ServerMessage>(&bytes) {
                Ok(ServerMessage::Reply { id, result }) => {
                    if let Some(tx) = inner.pending.lock().unwrap().remove(&id) {
                        let _ = tx.send(result);
                    }
                }
                Ok(ServerMessage::Event { event }) => {
                    let _ = events.try_send(event);
                }
                Err(e) => log::warn!("plumed 送來無法解析的控制訊息：{e}"),
            }
        }
        true
    };
    for env in early {
        if !dispatch(env) {
            return;
        }
    }
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        loop {
            match decoder.next_envelope() {
                Ok(Some(env)) => {
                    if !dispatch(env) {
                        return;
                    }
                }
                Ok(None) => break,
                Err(e) => {
                    log::error!("plumed 控制連線協議錯誤：{e}");
                    return;
                }
            }
        }
        match stream.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => decoder.push(&buf[..n]),
        }
    }
    log::warn!("plumed 連線中斷");
    if let Some(inner) = inner.upgrade() {
        inner.pending.lock().unwrap().clear();
    }
    // 事件通道跟著這個執行緒結束而關閉，工作台據此顯示斷線。
}
