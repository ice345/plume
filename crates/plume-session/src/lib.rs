//! 一個終端會話：daemon 端的一切。
//!
//! ```text
//! PTY 讀取執行緒 ──┐
//!                  ├─→ 會話執行緒：權威引擎 → 序號器 → 每個客戶端一個 Outbox ─(編碼幀)→ wire 通道
//! 客戶端控制訊息 ──┘        └─ 查詢回應（DSR 等）寫回 PTY
//! ```
//!
//! 一個會話可以同時有多個客戶端（GUI、`plume capture`、另一台機器上的 GUI）。序號是會話共用的，
//! 佇列是每個客戶端各自的：慢的客戶端只會讓自己改收快照，不會拖慢別人。
//! PTY 的尺寸由**最近有輸入的客戶端**決定（只有一個客戶端時就是它）。
//!
//! 進程內（[`spawn`]）時客戶端離開就結束子程式；daemon（[`Session::start`]）裡會話獨立存在，
//! 客戶端來來去去，子程式結束後畫面也保留到被關閉為止。
//!
//! daemon 重啟後（M2-06），會話可以從存下來的回滾快照還原（[`Session::restore`]）：有畫面、沒有子程式，
//! 標為「待續」或「已結束」；[`Session::resume`] 在同一個會話裡重新開始程式，接在原來的回滾後面。
//! libghostty 的型別是 `!Send`，所以權威引擎在會話執行緒上建立、只在那裡使用。

use std::io::Read;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

#[cfg(unix)]
use anyhow::Context;
use anyhow::Result;
use plume_agents::osc::{self, Notification, Osc, Sniffer};
use plume_agents::program::{self, Board, Heard};
use plume_proto::{
    ClientMessage, FramePayload, GridSize, Outbox, OutboxStats, Sequencer, SessionId, codec,
};
use plume_pty::{Pty, Spawn};
use plume_vt::{GhosttyEngine, VtEngine};

/// 會話的調校參數。
#[derive(Debug, Clone)]
pub struct Options {
    pub scrollback_lines: usize,
    /// 每個客戶端佇列的位元組上限；超過就丟掉積壓、改送快照。
    pub outbox_limit: usize,
    /// wire 通道能容納的批次數。滿了就讓幀留在 Outbox（模擬 socket 寫不進去）。
    pub wire_batches: usize,
    /// 一個 wire 批次的大約上限。
    pub batch_bytes: usize,
    /// 輸出停下多久之後送檢查點。
    pub checkpoint_after: Duration,
    /// 最後一個客戶端離開就結束子程式（進程內）。daemon 設成 false。
    pub end_with_last_client: bool,
    /// 子程式結束後會話繼續存在、保留畫面，直到 [`Session::kill`]（daemon）。
    pub linger_after_exit: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            scrollback_lines: plume_vt::DEFAULT_SCROLLBACK_LINES,
            outbox_limit: 4 * 1024 * 1024,
            wire_batches: 32,
            batch_bytes: 256 * 1024,
            checkpoint_after: Duration::from_millis(120),
            end_with_last_client: true,
            linger_after_exit: false,
        }
    }
}

impl Options {
    /// daemon 用的設定：客戶端離開不結束子程式，子程式結束後保留畫面。
    pub fn daemon() -> Self {
        Self {
            end_with_last_client: false,
            linger_after_exit: true,
            ..Self::default()
        }
    }
}

/// 一個客戶端在會話裡的編號（會話內唯一，從 1 開始）。
pub type ClientId = u64;

/// 沒有接上的送件者（[`Session::input`]）。
const NO_CLIENT: ClientId = 0;

/// 客戶端送控制訊息用的一端：會話在同一個程序裡（[`spawn`]），或在 daemon 裡（[`Control::remote`]）。
#[derive(Clone)]
pub struct Control(ControlInner);

#[derive(Clone)]
enum ControlInner {
    Local {
        tx: mpsc::Sender<Msg>,
        client: ClientId,
    },
    Remote(Arc<dyn RemoteControl>),
}

/// 經 daemon 連線送控制訊息（GUI 的連線實作它）。
pub trait RemoteControl: Send + Sync {
    /// 送出；連線已斷時回 false。
    fn send(&self, msg: ClientMessage) -> bool;
    fn detach(&self);
}

impl std::fmt::Debug for Control {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.0 {
            ControlInner::Local { client, .. } => write!(f, "Control::Local({client})"),
            ControlInner::Remote(_) => write!(f, "Control::Remote"),
        }
    }
}

impl Control {
    pub fn remote(r: Arc<dyn RemoteControl>) -> Self {
        Control(ControlInner::Remote(r))
    }

    pub fn send(&self, msg: ClientMessage) -> Result<(), mpsc::SendError<ClientMessage>> {
        match &self.0 {
            ControlInner::Local { tx, client } => {
                tx.send(Msg::Client(*client, msg)).map_err(|e| match e.0 {
                    Msg::Client(_, m) => mpsc::SendError(m),
                    _ => unreachable!(),
                })
            }
            ControlInner::Remote(r) => {
                if r.send(msg.clone()) {
                    Ok(())
                } else {
                    Err(mpsc::SendError(msg))
                }
            }
        }
    }

    /// 離開會話（不再收幀）。只把 wire 丟掉也行，這個比較快。
    pub fn detach(&self) {
        match &self.0 {
            ControlInner::Local { tx, client } => {
                let _ = tx.send(Msg::Detach(*client));
            }
            ControlInner::Remote(r) => r.detach(),
        }
    }
}

/// 客戶端持有的一端。
#[derive(Debug, Clone)]
pub struct SessionHandle {
    pub id: SessionId,
    pub client: ClientId,
    /// 編碼後的幀，一個元素是一批（可含多幀）。
    pub wire: async_channel::Receiver<Vec<u8>>,
    pub control: Control,
}

/// 會話結束時的統計（`--bench` 與 M0 報告用）。
#[derive(Debug, Clone, Default)]
pub struct SessionReport {
    pub events: u64,
    pub bytes_in: u64,
    /// 所有客戶端佇列的合計。
    pub outbox: OutboxStats,
    pub exit_code: Option<i32>,
    /// 子程式是被會話結束的（客戶端都離開，或 [`Session::kill`]）。
    pub killed: bool,
    pub pid: Option<u32>,
}

/// 會話此刻的狀態（daemon 列出會話用）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Status {
    pub size: GridSize,
    pub title: String,
    pub exit_code: Option<i32>,
    pub clients: usize,
    pub pid: Option<u32>,
    /// 從快照還原、程式在 daemon 重啟前還在跑：等 [`Session::resume`]。
    pub pending: bool,
    /// 最後一個事件的序號：變了就表示畫面或尺寸變了（daemon 用來決定要不要存回滾）。
    pub seq: u64,
    /// 終端前景的程序（shell 跑命令時是那個命令；回到提示字元時是 shell 自己，等於 `pid`）。
    pub foreground: Option<u32>,
    pub foreground_name: Option<String>,
}

/// 還原的會話沒有子程式時的狀態。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dormant {
    /// daemon 重啟前還在跑。
    Pending,
    /// daemon 重啟前已經結束。
    Exited(i32),
}

/// 權威引擎的快照（存回滾用）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    pub size: GridSize,
    pub vt: Vec<u8>,
    pub seq: u64,
}

/// 執行中的會話交給 `exec` 之後的 plumed 需要的東西（[`Session::hand_over`]）。
#[cfg(unix)]
#[derive(Debug)]
pub struct Handed {
    /// PTY 主控端的描述元（還由這個會話持有）。
    pub fd: std::os::fd::RawFd,
    pub pid: u32,
    pub size: GridSize,
    pub vt: Vec<u8>,
    pub scrollback_lines: usize,
    /// 程式自己報過的狀態。
    pub board: Board,
}

/// 會話通知 daemon 的事。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionEvent {
    /// 輸出停下來了（送出檢查點的同時）：daemon 可以看一眼畫面。
    Quiet {
        session: SessionId,
    },
    /// 程式用 OSC 7501 上報的代理狀態（只有交給 daemon 的會話才看）。
    Report {
        session: SessionId,
        report: Box<plume_agents::Report>,
    },
    /// 程式用終端序列（OSC 9、777）送的通知。
    Notified {
        session: SessionId,
        note: Notification,
    },
    Exited {
        session: SessionId,
        code: i32,
    },
    /// 會話執行緒結束了（被關閉，或進程內的客戶端都離開）。
    Ended {
        session: SessionId,
    },
}

/// 重新開始程式前，把上一個程式留下的模式關掉：離開替代畫面、滑鼠追蹤（各種編碼）、
/// 焦點事件、bracketed paste、kitty 鍵盤協定（整疊彈出）、應用游標鍵與數字鍵盤模式；
/// 字型屬性、游標顯示、捲動範圍、插入與原點模式回到預設，自動換行打開。
/// 不用 DECSTR（`ESC [ ! p`）：它照規格會關掉自動換行。
const RESET_MODES: &str = concat!(
    "\x1b[?1049l",
    "\x1b[?9l\x1b[?1000l\x1b[?1002l\x1b[?1003l\x1b[?1005l\x1b[?1006l\x1b[?1015l\x1b[?1016l",
    "\x1b[?1004l\x1b[?2004l",
    "\x1b[<99u",
    "\x1b[?1l\x1b>",
    "\x1b[0m\x1b[?25h\x1b[r\x1b[4l\x1b[?6l\x1b[?7h",
);

enum Msg {
    Pty(Vec<u8>),
    PtyClosed,
    Attach {
        client: ClientId,
        wire: async_channel::Sender<Vec<u8>>,
        size: Option<GridSize>,
    },
    Detach(ClientId),
    Client(ClientId, ClientMessage),
    Kill,
    /// 在沒有子程式的會話裡重新開始（讀取執行緒由會話執行緒啟動，用這個 Sender 回報）。
    Resume {
        pty: Pty,
        reader: Box<dyn Read + Send>,
        tx: mpsc::Sender<Msg>,
        /// 分隔線上的字。
        mark: String,
    },
    Snapshot(mpsc::SyncSender<Option<Snapshot>>),
    /// 停下讀端、留下快照，準備交給新版的 plumed。
    #[cfg(unix)]
    HandOver(mpsc::SyncSender<Result<Option<Handed>>>),
    /// 讀端停下來了（之前讀到的都已經處理）。
    #[cfg(unix)]
    Paused,
    /// 沒有交出去：接著讀。
    #[cfg(unix)]
    CarryOn(mpsc::Sender<Msg>),
    /// 可見畫面的文字（畫面檢測用）。
    Text(mpsc::SyncSender<Option<(String, u64)>>),
}

/// 會話執行緒怎麼開始。
enum Start {
    Fresh {
        pty: Pty,
        size: GridSize,
    },
    Restored {
        vt: Option<Vec<u8>>,
        size: GridSize,
        dormant: Dormant,
    },
    /// 從 `exec` 之前的 plumed 接手，程式還在跑。
    #[cfg(unix)]
    Adopted {
        pty: Pty,
        size: GridSize,
        vt: Vec<u8>,
        board: Board,
    },
}

/// 一個執行中的會話。
pub struct Session {
    pub id: SessionId,
    tx: mpsc::Sender<Msg>,
    next_client: AtomicU64,
    wire_batches: usize,
    status: Arc<Mutex<Status>>,
    join: Option<thread::JoinHandle<SessionReport>>,
}

impl Session {
    /// 啟動子程式與會話執行緒，還沒有客戶端。
    pub fn start(
        id: SessionId,
        spec: Spawn,
        size: GridSize,
        opts: Options,
        events: Option<async_channel::Sender<SessionEvent>>,
    ) -> Result<Self> {
        let (pty, reader) = Pty::spawn(&spec, size)?;
        let (tx, rx) = mpsc::channel::<Msg>();
        let status = Status {
            size,
            pid: pty.pid(),
            ..Default::default()
        };
        spawn_reader(id, reader, tx.clone())?;
        Self::launch(id, Start::Fresh { pty, size }, status, opts, tx, rx, events)
    }

    /// 從存下來的回滾快照還原（daemon 重啟後）：有畫面、沒有子程式。`vt` 是 None 或還原失敗時是空白畫面。
    pub fn restore(
        id: SessionId,
        vt: Option<Vec<u8>>,
        size: GridSize,
        dormant: Dormant,
        opts: Options,
        events: Option<async_channel::Sender<SessionEvent>>,
    ) -> Result<Self> {
        let (tx, rx) = mpsc::channel::<Msg>();
        let status = Status {
            size,
            pending: dormant == Dormant::Pending,
            exit_code: match dormant {
                Dormant::Exited(c) => Some(c),
                Dormant::Pending => None,
            },
            ..Default::default()
        };
        let start = Start::Restored { vt, size, dormant };
        Self::launch(id, start, status, opts, tx, rx, events)
    }

    /// 接手 `exec` 之前交出來的會話（[`Session::hand_over`]）：程式一直在跑，畫面接著原來的。
    ///
    /// # Safety
    ///
    /// `handed.fd` 必須是開著的 PTY 主控端，之後歸這個會話所有。
    #[cfg(unix)]
    pub unsafe fn adopt(
        id: SessionId,
        handed: Handed,
        mut opts: Options,
        events: Option<async_channel::Sender<SessionEvent>>,
    ) -> Result<Self> {
        let size = handed.size;
        opts.scrollback_lines = handed.scrollback_lines;
        // SAFETY：呼叫端保證。
        let (pty, reader) = unsafe { Pty::adopt(handed.fd, handed.pid, size) }?;
        let (tx, rx) = mpsc::channel::<Msg>();
        let status = Status {
            size,
            pid: pty.pid(),
            ..Default::default()
        };
        spawn_reader(id, reader, tx.clone())?;
        let start = Start::Adopted {
            pty,
            size,
            vt: handed.vt,
            board: handed.board,
        };
        Self::launch(id, start, status, opts, tx, rx, events)
    }

    /// 準備交給 `exec` 之後的 plumed：停下讀端，留下畫面。沒有在跑的程式就回 `Ok(None)`。
    /// 回覆從通道來（幾個會話可以同時停）；之後不是 `exec` 就要 [`Session::carry_on`]。
    #[cfg(unix)]
    pub fn hand_over(&self) -> mpsc::Receiver<Result<Option<Handed>>> {
        let (reply, rx) = mpsc::sync_channel(1);
        let _ = self.tx.send(Msg::HandOver(reply));
        rx
    }

    /// 沒有交出去：接著讀輸出。
    #[cfg(unix)]
    pub fn carry_on(&self) {
        let _ = self.tx.send(Msg::CarryOn(self.tx.clone()));
    }

    fn launch(
        id: SessionId,
        start: Start,
        status: Status,
        opts: Options,
        tx: mpsc::Sender<Msg>,
        rx: mpsc::Receiver<Msg>,
        events: Option<async_channel::Sender<SessionEvent>>,
    ) -> Result<Self> {
        let status = Arc::new(Mutex::new(status));
        let wire_batches = opts.wire_batches;
        let shared = status.clone();
        let join = thread::Builder::new()
            .name(format!("session-{}", id.0))
            .spawn(move || {
                let report = run(id, start, opts, rx, &shared, events.as_ref());
                if let Some(ev) = &events {
                    let _ = ev.try_send(SessionEvent::Ended { session: id });
                }
                report
            })?;
        Ok(Self {
            id,
            tx,
            next_client: AtomicU64::new(1),
            wire_batches,
            status,
            join: Some(join),
        })
    }

    /// 在沒有子程式的會話（待續或已結束）裡重新開始：接在原來的畫面與回滾後面。
    ///
    /// 新的程式接在原來的內容下面，`mark` 是中間那條分隔線上的字（「重新開始」）。
    pub fn resume(&self, spec: &Spawn, mark: &str) -> Result<()> {
        let st = self.status();
        if st.exit_code.is_none() && !st.pending {
            anyhow::bail!("會話 {} 的程式還在執行", self.id.0);
        }
        let (pty, reader) = Pty::spawn(spec, st.size)?;
        self.tx
            .send(Msg::Resume {
                pty,
                reader,
                tx: self.tx.clone(),
                mark: mark.to_owned(),
            })
            .map_err(|_| anyhow::anyhow!("會話 {} 已經關閉", self.id.0))
    }

    /// 權威引擎此刻的快照。會話已經結束或逾時回 None。
    pub fn snapshot(&self, timeout: Duration) -> Option<Snapshot> {
        let (reply, rx) = mpsc::sync_channel(1);
        self.tx.send(Msg::Snapshot(reply)).ok()?;
        rx.recv_timeout(timeout).ok().flatten()
    }

    /// 可見畫面的文字與它對應的序號。會話已經結束或逾時回 None。
    pub fn screen_text(&self, timeout: Duration) -> Option<(String, u64)> {
        let (reply, rx) = mpsc::sync_channel(1);
        self.tx.send(Msg::Text(reply)).ok()?;
        rx.recv_timeout(timeout).ok().flatten()
    }

    /// 加入一個客戶端：先收到快照，之後是增量。`size` 是這個客戶端希望的尺寸。
    pub fn attach(&self, size: Option<GridSize>) -> SessionHandle {
        let client = self.next_client.fetch_add(1, Ordering::Relaxed);
        let (wire_tx, wire_rx) = async_channel::bounded::<Vec<u8>>(self.wire_batches);
        let _ = self.tx.send(Msg::Attach {
            client,
            wire: wire_tx,
            size,
        });
        SessionHandle {
            id: self.id,
            client,
            wire: wire_rx,
            control: Control(ControlInner::Local {
                tx: self.tx.clone(),
                client,
            }),
        }
    }

    /// 不接上就送輸入（`plume send`）：不會因此改變 PTY 尺寸。
    pub fn input(&self, bytes: Vec<u8>) {
        let _ = self
            .tx
            .send(Msg::Client(NO_CLIENT, ClientMessage::Input(bytes)));
    }

    /// 結束子程式；子程式已結束時關閉會話。
    pub fn kill(&self) {
        let _ = self.tx.send(Msg::Kill);
    }

    pub fn status(&self) -> Status {
        self.status.lock().map(|s| s.clone()).unwrap_or_default()
    }

    pub fn is_finished(&self) -> bool {
        self.join.as_ref().is_none_or(|j| j.is_finished())
    }

    /// 等會話執行緒結束。
    pub fn join(mut self) -> SessionReport {
        self.join
            .take()
            .and_then(|j| j.join().ok())
            .unwrap_or_default()
    }
}

/// 進程內：啟動一個會話並接上唯一的客戶端（客戶端離開就結束子程式）。
pub fn spawn(
    id: SessionId,
    spec: Spawn,
    size: GridSize,
    opts: Options,
) -> Result<(SessionHandle, thread::JoinHandle<SessionReport>)> {
    let mut session = Session::start(id, spec, size, opts, None)?;
    let handle = session.attach(Some(size));
    let join = session.join.take().expect("just started");
    Ok((handle, join))
}

fn spawn_reader(id: SessionId, reader: Box<dyn Read + Send>, tx: mpsc::Sender<Msg>) -> Result<()> {
    thread::Builder::new()
        .name(format!("pty-read-{}", id.0))
        .spawn(move || read_pty(reader, tx))?;
    Ok(())
}

fn read_pty(mut reader: Box<dyn Read + Send>, tx: mpsc::Sender<Msg>) {
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        match reader.read(&mut buf) {
            // 有人叫它停（[`Session::hand_over`]）。
            #[cfg(unix)]
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                let _ = tx.send(Msg::Paused);
                return;
            }
            Ok(0) | Err(_) => break,
            Ok(n) => {
                if tx.send(Msg::Pty(buf[..n].to_vec())).is_err() {
                    return;
                }
            }
        }
    }
    let _ = tx.send(Msg::PtyClosed);
}

struct Slot {
    id: ClientId,
    outbox: Outbox,
    wire: async_channel::Sender<Vec<u8>>,
    /// 這個客戶端希望的尺寸。
    size: Option<GridSize>,
}

/// 會話執行緒的狀態。
struct Run {
    id: SessionId,
    /// 還原的會話在 [`Session::resume`] 之前沒有子程式。
    pty: Option<Pty>,
    engine: GhosttyEngine,
    seq: Sequencer,
    opts: Options,
    clients: Vec<Slot>,
    /// 決定 PTY 尺寸的客戶端：最近有輸入的那個。
    active: Option<ClientId>,
    last_output: Option<Instant>,
    closed: bool,
    /// 還原的待續會話，還沒重新開始。
    pending: bool,
    /// 這一次的結束已經通知 daemon 了（重新開始後歸零）。
    exit_reported: bool,
    report: SessionReport,
    stats: OutboxStats,
    /// 交給 daemon 的會話：截取 OSC 7501 上報（進程內的會話不看）。
    events: Option<async_channel::Sender<SessionEvent>>,
    sniffer: Sniffer,
    oscs: Vec<Osc>,
    /// 程式自己報過的狀態（OSC 7501）。
    board: Board,
    /// 上次查前景程序的時刻。
    foreground_checked: Option<Instant>,
    /// 等讀端停下來就回覆（[`Session::hand_over`]）。
    #[cfg(unix)]
    handing: Option<mpsc::SyncSender<Result<Option<Handed>>>>,
    /// 讀端停著。
    #[cfg(unix)]
    paused: bool,
    /// 說了不交、讀端卻還沒停好：停好就接著讀。
    #[cfg(unix)]
    carry: Option<mpsc::Sender<Msg>>,
}

/// 多久查一次終端的前景程序。
const FOREGROUND_POLL: Duration = Duration::from_millis(500);

impl Run {
    /// 把一個事件編號、放進每個客戶端的佇列。
    fn push_event(&mut self, payload: FramePayload) -> u64 {
        let s = self.seq.advance();
        if let Some((last, rest)) = self.clients.split_last_mut() {
            for c in rest {
                c.outbox.push_event(s, payload.clone());
            }
            last.outbox.push_event(s, payload);
        }
        s
    }

    fn push_checkpoint(&mut self) {
        if self.clients.is_empty() {
            return;
        }
        if let Ok(h) = self.engine.grid_hash() {
            let s = self.seq.last();
            debug_check(self.id, s, &mut self.engine);
            for c in &mut self.clients {
                c.outbox.push_checkpoint(s, h);
            }
        }
    }

    fn resize(&mut self, new: GridSize) {
        if new == self.engine.size() || new.cols == 0 || new.rows == 0 || self.closed {
            return;
        }
        if let Some(p) = self.pty.as_mut() {
            let _ = p.resize(new);
        }
        if self.engine.resize(new).is_ok() {
            self.push_event(FramePayload::Resize(new));
            // reflow 在快照還原的客戶端上不保證一致（libghostty 1.0.2 的邊角情況），
            // 所以 resize 之後立刻送檢查點，對不上就由客戶端請求快照。
            self.push_checkpoint();
            self.last_output = Some(Instant::now());
        }
    }

    /// 決定尺寸的客戶端換了（或它換了尺寸）：套用它的尺寸。
    fn follow_active(&mut self) {
        let want = self
            .active
            .and_then(|a| self.clients.iter().find(|c| c.id == a))
            .and_then(|c| c.size);
        if let Some(s) = want {
            self.resize(s);
        }
    }

    fn remove_client(&mut self, id: ClientId) {
        if let Some(i) = self.clients.iter().position(|c| c.id == id) {
            let c = self.clients.remove(i);
            add_stats(&mut self.stats, c.outbox.stats());
        }
        if self.active == Some(id) {
            // 換成最近加入的客戶端。
            self.active = self.clients.last().map(|c| c.id);
            self.follow_active();
        }
    }

    fn handle(&mut self, msg: Msg) {
        match msg {
            Msg::Pty(bytes) => {
                if self.events.is_some() {
                    self.sniffer.feed(&bytes, &mut self.oscs);
                    for o in std::mem::take(&mut self.oscs) {
                        self.heard(&o);
                    }
                }
                self.engine.feed(&bytes);
                self.report.bytes_in += bytes.len() as u64;
                self.report.events += 1;
                self.push_event(FramePayload::Output(bytes));
                let answers = self.engine.take_responses();
                if !answers.is_empty()
                    && let Some(p) = self.pty.as_mut()
                {
                    let _ = p.write_all(&answers);
                }
                self.last_output = Some(Instant::now());
            }
            Msg::PtyClosed => {
                let code = self.pty.as_mut().map_or(-1, |p| p.wait().unwrap_or(-1));
                self.report.exit_code = Some(code);
                self.push_event(FramePayload::Exit(code));
                self.closed = true;
                // 正要交出去時程式結束了：沒有東西要交。
                #[cfg(unix)]
                if let Some(reply) = self.handing.take() {
                    let _ = reply.try_send(Ok(None));
                }
            }
            #[cfg(unix)]
            Msg::HandOver(reply) => match self.pty.as_mut().filter(|_| !self.closed) {
                Some(_) if self.paused => {
                    let handed = self.handed();
                    let _ = reply.try_send(handed.map(Some));
                }
                Some(p) => {
                    p.pause();
                    self.handing = Some(reply);
                }
                None => {
                    let _ = reply.try_send(Ok(None));
                }
            },
            #[cfg(unix)]
            Msg::Paused => {
                self.paused = true;
                if let Some(tx) = self.carry.take() {
                    self.read_on(tx);
                } else if let Some(reply) = self.handing.take() {
                    let handed = self.handed();
                    let _ = reply.try_send(handed.map(Some));
                }
            }
            #[cfg(unix)]
            Msg::CarryOn(tx) => {
                if self.paused {
                    self.read_on(tx);
                } else if self.handing.take().is_some() {
                    self.carry = Some(tx);
                }
            }
            Msg::Attach { client, wire, size } => {
                self.clients.push(Slot {
                    id: client,
                    outbox: Outbox::new(self.id, self.opts.outbox_limit),
                    wire,
                    size,
                });
                if self.active.is_none() {
                    self.active = Some(client);
                    self.follow_active();
                }
            }
            Msg::Detach(client) => self.remove_client(client),
            Msg::Client(client, ClientMessage::Input(bytes)) => {
                if !self.closed
                    && let Some(p) = self.pty.as_mut()
                {
                    let _ = p.write_all(&bytes);
                }
                if client != NO_CLIENT && self.active != Some(client) {
                    self.active = Some(client);
                    self.follow_active();
                }
            }
            Msg::Client(client, ClientMessage::Resize(new)) => {
                if let Some(c) = self.clients.iter_mut().find(|c| c.id == client) {
                    c.size = Some(new);
                }
                if self.active == Some(client) {
                    self.resize(new);
                }
            }
            Msg::Client(client, ClientMessage::Resync) => {
                if let Some(c) = self.clients.iter_mut().find(|c| c.id == client) {
                    c.outbox.request_resync();
                }
            }
            Msg::Client(_, ClientMessage::Colors(colors)) => {
                // 程式問顏色（OSC 10/11/4）或深淺（CSI ? 996 n）時由這個引擎回答；
                // 深淺改變時通知訂閱了 mode 2031 的程式。
                let _ = self.engine.set_colors(&colors);
                let answers = self.engine.take_responses();
                if !answers.is_empty()
                    && !self.closed
                    && let Some(p) = self.pty.as_mut()
                {
                    let _ = p.write_all(&answers);
                }
            }
            Msg::Client(_, ClientMessage::ClearScrollback) => {
                if let Some(bytes) = self.engine.clear_scrollback() {
                    self.push_event(FramePayload::Output(bytes.to_vec()));
                    self.last_output = Some(Instant::now());
                }
            }
            Msg::Kill => {}
            Msg::Resume {
                pty,
                reader,
                tx,
                mark: label,
            } => {
                if !self.closed {
                    // 已經在跑（重複的請求）：不要留下第二個子程式。
                    let mut pty = pty;
                    let _ = pty.kill();
                    return;
                }
                if spawn_reader(self.id, reader, tx).is_err() {
                    let mut pty = pty;
                    let _ = pty.kill();
                    return;
                }
                self.pty = Some(pty);
                self.sniffer = Sniffer::default();
                self.board = Board::default();
                self.closed = false;
                self.pending = false;
                self.exit_reported = false;
                self.report.exit_code = None;
                self.report.killed = false;
                // 被結束的程式（例如 daemon 結束時還在跑的代理）留下的模式不帶給新的程式，
                // 不然新的 shell 會收到滑鼠、kitty 鍵盤協定的序列。
                self.engine.feed(RESET_MODES.as_bytes());
                let mut mark = RESET_MODES.as_bytes().to_vec();
                // 新的程式接在原來的內容下面，中間畫一條淡淡的分隔線（所有客戶端都看得到）。
                // 游標可能停在舊介面的中間（輸入框裡）：先移到最後一行有字的下面。
                let used = self
                    .engine
                    .plain_text()
                    .map(|t| t.trim_end().lines().count())
                    .unwrap_or(0);
                if used == 0 {
                    mark.extend_from_slice(b"\x1b[H");
                } else {
                    mark.extend_from_slice(format!("\x1b[{used};1H\r\n").as_bytes());
                }
                let line = format!("\x1b[2m── {label} ──\x1b[0m\r\n");
                let line = line.as_bytes();
                self.engine.feed(&mark[RESET_MODES.len()..]);
                self.engine.feed(line);
                mark.extend_from_slice(line);
                self.push_event(FramePayload::Output(mark));
                self.last_output = Some(Instant::now());
                self.follow_active();
            }
            Msg::Snapshot(reply) => {
                let snap = self.engine.snapshot().ok().map(|vt| Snapshot {
                    size: self.engine.size(),
                    vt,
                    seq: self.seq.last(),
                });
                let _ = reply.try_send(snap);
            }
            Msg::Text(reply) => {
                let text = self.engine.plain_text().ok().map(|t| (t, self.seq.last()));
                let _ = reply.try_send(text);
            }
        }
    }

    /// 換一個讀端接著讀。
    #[cfg(unix)]
    fn read_on(&mut self, tx: mpsc::Sender<Msg>) {
        self.paused = false;
        if let Some(Ok(reader)) = self.pty.as_mut().map(|p| p.reader()) {
            let _ = spawn_reader(self.id, reader, tx);
        }
    }

    /// 讀端停好了：PTY、子程序與畫面（沒收完的序列也在快照裡）。
    #[cfg(unix)]
    fn handed(&mut self) -> Result<Handed> {
        let (fd, pid) = self
            .pty
            .as_ref()
            .and_then(|p| p.handle())
            .context("pty is closed")?;
        Ok(Handed {
            fd,
            pid,
            size: self.engine.size(),
            vt: self.engine.snapshot()?,
            scrollback_lines: self.opts.scrollback_lines,
            board: self.board.clone(),
        })
    }

    /// 程式用終端序列告訴我們的事：狀態、通知、殼層回到提示列。
    fn heard(&mut self, o: &Osc) {
        let Some(ev) = &self.events else { return };
        let report = match o.code {
            osc::OSC_PLUME => match self.board.hear(&o.data) {
                Heard::Report(r) => Some(*r),
                Heard::Query => {
                    // 排在引擎的回答（DA 之類）前面：程式常把它當成「問完了」的記號。
                    if let Some(p) = self.pty.as_mut() {
                        let _ = p.write_all(program::CAPABILITIES.as_bytes());
                    }
                    None
                }
                Heard::Nothing => None,
            },
            osc::OSC_SHELL if o.data.starts_with(b"A") => self.board.settle(),
            osc::RIS => self.board.wipe(),
            _ => {
                if let Some(note) = o.notification() {
                    let _ = ev.try_send(SessionEvent::Notified {
                        session: self.id,
                        note,
                    });
                }
                None
            }
        };
        if let Some(r) = report {
            let _ = ev.try_send(SessionEvent::Report {
                session: self.id,
                report: Box::new(r),
            });
        }
    }

    /// 需要快照的客戶端共用同一份快照（還原 1 萬行約 4 ms，不要每個客戶端各做一次）。
    fn snapshots(&mut self) {
        let mut snap: Option<Vec<u8>> = None;
        let (last, size) = (self.seq.last(), self.engine.size());
        for c in &mut self.clients {
            if !c.outbox.needs_snapshot() {
                continue;
            }
            if snap.is_none() {
                snap = self.engine.snapshot().ok();
            }
            if let Some(vt) = &snap {
                c.outbox.push_snapshot(last, size, vt.clone());
            }
        }
    }

    /// 把佇列搬到 wire：通道滿了就留在 Outbox（可能因此溢位而改送快照）。
    /// 回傳離開了的客戶端，以及這次有沒有送出東西。
    fn flush(&mut self) -> (Vec<ClientId>, bool) {
        let mut gone = Vec::new();
        let mut sent = false;
        for c in &mut self.clients {
            if c.wire.is_closed() {
                gone.push(c.id);
                continue;
            }
            while !c.outbox.is_empty() && !c.wire.is_full() {
                let mut batch = Vec::new();
                while batch.len() < self.opts.batch_bytes {
                    let Some(f) = c.outbox.pop() else { break };
                    codec::encode(&f, &mut batch);
                }
                if c.wire.try_send(batch).is_err() {
                    break;
                }
                sent = true;
            }
        }
        (gone, sent)
    }

    /// 有客戶端的 wire 滿了、佇列裡還有東西。
    fn backlogged(&self) -> bool {
        self.clients.iter().any(|c| !c.outbox.is_empty())
    }
}

fn add_stats(total: &mut OutboxStats, s: OutboxStats) {
    total.snapshots += s.snapshots;
    total.overflows += s.overflows;
    total.resyncs += s.resyncs;
    total.dropped_events += s.dropped_events;
}

fn run(
    id: SessionId,
    start: Start,
    opts: Options,
    rx: mpsc::Receiver<Msg>,
    status: &Mutex<Status>,
    events: Option<&async_channel::Sender<SessionEvent>>,
) -> SessionReport {
    let lines = opts.scrollback_lines;
    let (pty, engine, dormant, board) = match start {
        Start::Fresh { pty, size } => (
            Some(pty),
            GhosttyEngine::new(size, lines),
            None,
            Board::default(),
        ),
        #[cfg(unix)]
        Start::Adopted {
            pty,
            size,
            vt,
            board,
        } => {
            // 快照讀不出來（換了終端引擎的格式）：空白畫面，程式照樣接著跑。
            let engine =
                GhosttyEngine::restore(&vt, lines).or_else(|_| GhosttyEngine::new(size, lines));
            (Some(pty), engine, None, board)
        }
        Start::Restored { vt, size, dormant } => {
            let restored = vt.and_then(|vt| GhosttyEngine::restore(&vt, lines).ok());
            let engine = match restored {
                Some(e) => Ok(e),
                None => GhosttyEngine::new(size, lines),
            };
            (None, engine, Some(dormant), Board::default())
        }
    };
    let report = SessionReport {
        pid: pty.as_ref().and_then(|p| p.pid()),
        exit_code: match dormant {
            Some(Dormant::Exited(c)) => Some(c),
            _ => None,
        },
        ..Default::default()
    };
    let Ok(engine) = engine else {
        return report;
    };
    let mut r = Run {
        id,
        pty,
        engine,
        seq: Sequencer::new(),
        opts,
        clients: Vec::new(),
        active: None,
        last_output: None,
        closed: dormant.is_some(),
        pending: dormant == Some(Dormant::Pending),
        // 還原時已經結束的，daemon 已經知道了。
        exit_reported: report.exit_code.is_some(),
        report,
        stats: OutboxStats::default(),
        events: events.cloned(),
        sniffer: Sniffer::default(),
        oscs: Vec::new(),
        board,
        foreground_checked: None,
        #[cfg(unix)]
        handing: None,
        #[cfg(unix)]
        paused: false,
        #[cfg(unix)]
        carry: None,
    };
    let mut had_client = false;
    let mut kill_requested = false;
    let mut last_exit_poll = Instant::now();
    // wire 滿了時多久回來看一次：客戶端讀走以後沒有東西會叫醒這個執行緒，
    // 不輪詢的話，一陣輸出的尾巴要等到下一個訊息或檢查點（最多 250 ms）才送得出去。
    // 一直送不出去（客戶端卡住）就逐步放慢，送出去了就回到 1 ms。
    const BACKLOG_POLL_MIN: Duration = Duration::from_millis(1);
    const BACKLOG_POLL_MAX: Duration = Duration::from_millis(50);
    let mut backlog_poll = BACKLOG_POLL_MIN;

    loop {
        // 等下一個訊息；有未送的檢查點時最多等到該送的時候。
        let mut wait = match r.last_output {
            Some(t) => r.opts.checkpoint_after.saturating_sub(t.elapsed()),
            None => Duration::from_millis(250),
        };
        if r.backlogged() {
            wait = wait.min(backlog_poll);
        }
        let first = match rx.recv_timeout(wait) {
            Ok(m) => Some(m),
            Err(mpsc::RecvTimeoutError::Timeout) => None,
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        };
        // 一次處理所有已到的訊息，讓輸出成批。
        for msg in first
            .into_iter()
            .chain(std::iter::from_fn(|| rx.try_recv().ok()))
        {
            if matches!(msg, Msg::Kill) {
                kill_requested = true;
                if !r.closed
                    && let Some(p) = r.pty.as_mut()
                {
                    // 子程式結束後讀端會 EOF，照常走 PtyClosed。
                    let _ = p.kill();
                    r.report.killed = true;
                    if cfg!(windows) {
                        p.close();
                    }
                }
            }
            if matches!(msg, Msg::Attach { .. }) {
                had_client = true;
            }
            r.handle(msg);
        }

        // ConPTY 在子進程結束後不會自己關閉輸出：發現子進程結束，就關掉 pseudoconsole，
        // 讀端吐完剩下的輸出後收到 EOF，照常走 PtyClosed。Unix 的讀端本來就會 EOF。
        if cfg!(windows)
            && !r.closed
            && let Some(p) = r.pty.as_mut()
            && !p.is_closed()
            && last_exit_poll.elapsed() >= Duration::from_millis(100)
        {
            last_exit_poll = Instant::now();
            if let Ok(Some(_)) = p.try_wait() {
                p.close();
            }
        }

        if let Some(t) = r.last_output
            && t.elapsed() >= r.opts.checkpoint_after
        {
            r.push_checkpoint();
            r.last_output = None;
            // 輸出停下來了：daemon 這時候看一眼畫面（對話框出現後通常不再輸出）。
            if let Some(ev) = &r.events {
                let _ = ev.try_send(SessionEvent::Quiet { session: id });
            }
        }

        r.snapshots();
        let (gone, sent) = r.flush();
        for id in gone {
            r.remove_client(id);
        }
        backlog_poll = if sent || !r.backlogged() {
            BACKLOG_POLL_MIN
        } else {
            (backlog_poll * 2).min(BACKLOG_POLL_MAX)
        };

        if let (Some(code), false) = (r.report.exit_code, r.exit_reported) {
            r.exit_reported = true;
            if let Some(ev) = events {
                let _ = ev.try_send(SessionEvent::Exited { session: id, code });
            }
        }
        if let Ok(mut s) = status.lock() {
            s.size = r.engine.size();
            s.exit_code = r.report.exit_code;
            s.clients = r.clients.len();
            s.pending = r.pending;
            s.seq = r.seq.last();
            s.pid = r.pty.as_ref().and_then(|p| p.pid());
            if r.foreground_checked
                .is_none_or(|t| t.elapsed() >= FOREGROUND_POLL)
            {
                r.foreground_checked = Some(Instant::now());
                let fg = r
                    .pty
                    .as_ref()
                    .filter(|_| !r.closed)
                    .and_then(|p| p.foreground());
                // 名字也每次重讀：shell 先 fork 再 exec，同一個 pid 一開始是 shell、之後才是程式。
                let name = fg.and_then(plume_pty::process_name);
                if fg != s.foreground || name != s.foreground_name {
                    s.foreground = fg;
                    s.foreground_name = name;
                }
            }
            if let Ok(t) = r.engine.terminal().title()
                && t != s.title.as_bytes()
            {
                s.title = String::from_utf8_lossy(t).into_owned();
            }
        }

        let flushed = r.clients.iter().all(|c| c.outbox.is_empty());
        if r.opts.end_with_last_client && had_client && r.clients.is_empty() {
            break;
        }
        if r.closed && flushed && (!r.opts.linger_after_exit || kill_requested) {
            break;
        }
    }
    // 進程內：客戶端離開（關掉面板）就結束子進程，不留在背景。
    if !r.closed
        && let Some(p) = r.pty.as_mut()
    {
        let _ = p.kill();
        let _ = p.wait();
        r.report.killed = true;
    }
    let mut stats = r.stats;
    for c in &r.clients {
        add_stats(&mut stats, c.outbox.stats());
    }
    r.report.outbox = stats;
    r.report
}

/// `PLUME_DEBUG_CHECKS=1`：每個檢查點印出 daemon 端的網格，和客戶端失敗時印出的對照。
fn debug_check(id: SessionId, seq: u64, engine: &mut GhosttyEngine) {
    if std::env::var_os("PLUME_DEBUG_CHECKS").is_some()
        && let Ok(dump) = engine.grid_dump()
    {
        eprintln!("[check daemon s{} seq {seq}]\n{}", id.0, dump.join("\n"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use plume_proto::{Receiver, Verdict};

    /// 端到端：真 PTY → 會話 → 編碼幀 → 客戶端引擎；中途 resize；兩端網格一致。
    #[test]
    fn client_mirrors_the_session() {
        // 卡住時讓 CI 盡快失敗，不要等到整個工作逾時。
        std::thread::spawn(|| {
            std::thread::sleep(Duration::from_secs(60));
            eprintln!("client_mirrors_the_session: no exit after 60s");
            std::process::exit(1);
        });
        #[cfg(unix)]
        let spec = Spawn::new("/bin/sh").arg("-c").arg(
            "printf '\\033[1;34mPlume\\033[0m 終端\\n'; sleep 0.3; tput cols; for i in 1 2 3; do echo line-$i; done; sleep 0.3",
        );
        #[cfg(windows)]
        let spec = Spawn::new("cmd.exe")
            .arg("/c")
            .arg("echo Plume& ping -n 2 127.0.0.1 >nul& echo line-1");
        let (h, join) = spawn(
            SessionId(1),
            spec,
            GridSize::new(60, 10),
            Options::default(),
        )
        .unwrap();

        let mut rx = Receiver::new();
        let mut dec = codec::Decoder::new();
        let mut engine: Option<GhosttyEngine> = None;
        let mut checks = 0;
        let mut exit = None;
        let mut resized = false;
        while exit.is_none() {
            let Ok(batch) = h.wire.recv_blocking() else {
                break;
            };
            dec.push(&batch);
            while let Some(f) = dec.next_frame().unwrap() {
                match rx.accept(&f) {
                    Verdict::Reset => {
                        let FramePayload::Snapshot { vt, .. } = &f.payload else {
                            unreachable!()
                        };
                        engine = Some(GhosttyEngine::restore(vt, 1000).unwrap());
                    }
                    Verdict::Apply => {
                        let e = engine.as_mut().unwrap();
                        match &f.payload {
                            FramePayload::Output(b) => {
                                e.feed(b);
                                e.take_responses();
                            }
                            FramePayload::Resize(s) => e.resize(*s).unwrap(),
                            FramePayload::Exit(c) => exit = Some(*c),
                            _ => {}
                        }
                    }
                    Verdict::Check => {
                        let FramePayload::Checkpoint { grid_hash } = f.payload else {
                            unreachable!()
                        };
                        assert_eq!(engine.as_mut().unwrap().grid_hash().unwrap(), grid_hash);
                        checks += 1;
                    }
                    v => panic!("unexpected verdict {v:?}"),
                }
                // 第一個快照可能已經包含這行，所以每處理完一幀就檢查。
                if !resized
                    && engine
                        .as_mut()
                        .is_some_and(|e| e.plain_text().unwrap().contains("Plume"))
                {
                    h.control
                        .send(ClientMessage::Resize(GridSize::new(72, 12)))
                        .unwrap();
                    resized = true;
                }
            }
        }
        let report = join.join().unwrap();
        let text = engine.unwrap().plain_text().unwrap();
        assert_eq!(exit, Some(0));
        #[cfg(unix)]
        assert!(text.contains("Plume 終端"), "{text}");
        #[cfg(windows)]
        assert!(text.contains("Plume"), "{text}");
        assert!(text.contains("line-1"), "{text}");
        #[cfg(unix)]
        assert!(text.contains("72"), "tput cols after resize: {text}");
        assert!(checks >= 1, "expected at least one checkpoint");
        assert_eq!(report.outbox.overflows, 0);
    }

    /// 客戶端離開（關掉面板）時，子進程要跟著結束，不留在背景。
    #[test]
    fn closing_the_client_ends_the_program() {
        #[cfg(unix)]
        let spec = Spawn::new("/bin/sh").arg("-c").arg("sleep 30");
        #[cfg(windows)]
        let spec = Spawn::new("cmd.exe")
            .arg("/c")
            .arg("ping -n 30 127.0.0.1 >nul");
        let (h, join) =
            spawn(SessionId(9), spec, GridSize::new(40, 5), Options::default()).unwrap();
        std::thread::sleep(Duration::from_millis(300));
        let started = Instant::now();
        h.wire.close();
        drop(h);
        let report = join.join().unwrap();
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "session took {:?}",
            started.elapsed()
        );
        assert!(report.killed);
        assert_eq!(report.exit_code, None);
        #[cfg(unix)]
        {
            let pid = report.pid.expect("pid").to_string();
            let alive = std::process::Command::new("kill")
                .args(["-0", &pid])
                .status()
                .unwrap()
                .success();
            assert!(!alive, "child {pid} is still running");
        }
    }

    /// 說要交出去、後來沒有交：輸出一行都不少，程式照樣收得到輸入。
    #[cfg(unix)]
    #[test]
    fn a_session_that_is_not_handed_over_carries_on() {
        let s = Session::start(
            SessionId(1),
            Spawn::new("/bin/sh").arg("-c").arg(
                "i=0; while [ $i -lt 400 ]; do i=$((i+1)); echo row-$i; sleep 0.001; done; read x; echo got-$x; sleep 60",
            ),
            GridSize::new(40, 500),
            Options::daemon(),
            None,
        )
        .unwrap();
        let text = || {
            s.screen_text(Duration::from_secs(5))
                .map(|(t, _)| t)
                .unwrap_or_default()
        };
        let until = |what: &str| {
            let deadline = Instant::now() + Duration::from_secs(20);
            while !text().contains(what) {
                assert!(Instant::now() < deadline, "no {what}: {}", text());
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        until("row-5");
        for _ in 0..5 {
            let h = s.hand_over().recv_timeout(Duration::from_secs(5)).unwrap();
            let h = h.unwrap().expect("still running");
            assert!(!h.vt.is_empty() && h.fd > 2);
            // 停著的時候再問一次，馬上回答。
            let again = s.hand_over().recv_timeout(Duration::from_secs(5)).unwrap();
            assert_eq!(again.unwrap().unwrap().pid, h.pid);
            s.carry_on();
        }
        // 還沒停好就說不交了。
        let _ = s.hand_over();
        s.carry_on();
        until("row-400");
        s.input(b"hi\r".to_vec());
        until("got-hi");
        let all = text();
        let rows: Vec<&str> = all.lines().filter(|l| l.starts_with("row-")).collect();
        assert_eq!(rows.len(), 400);
        assert!(
            rows.iter()
                .enumerate()
                .all(|(i, r)| r.trim_end() == format!("row-{}", i + 1))
        );
        s.kill();
        s.join();
    }
}
