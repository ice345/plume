//! Plume 的線上協議。
//!
//! daemon（`plumed`）持有 PTY 和權威的終端狀態；GUI 收到同一串位元組後在本地
//! 再解析一次用於渲染。兩端要保持一致，靠的是每一幀都帶的兩個數字：
//!
//! - `sequence`：同一個終端會話裡，每個改變狀態的事件（輸出、resize、結束）
//!   佔一個號，從 1 開始單調遞增。**快照不佔號**，它帶的是「已包含的最後一個
//!   事件」的號碼，客戶端之後從 `sequence + 1` 接著套用。
//! - `generation`：每條客戶端連線各自計數。daemon 每送一次快照就加一；客戶端
//!   丟棄 generation 比自己小的幀。初次連線、客戶端落後太多被丟棄積壓、客戶端
//!   偵測到缺號而請求重同步，都會產生新的快照與新的 generation。
//!
//! 另有不佔序號的檢查點（[`FramePayload::Checkpoint`]）：daemon 在一段輸出之後送出
//! 「已套用到哪一號 + 可見網格的雜湊」。客戶端在同一個位置比對自己的雜湊；缺了號或
//! 雜湊不同就請求重同步。這同時處理了「尾端缺號無從察覺」和「兩端解析不一致」。
//!
//! 這個 crate 只有純邏輯：幀的型別與編解碼（[`codec`]），送出端的序號器與
//! 每客戶端的有界佇列（[`Sequencer`]、[`Outbox`]），接收端的狀態機
//! （[`Receiver`]）。不依賴任何 I/O 或終端引擎，方便在 macOS 與 Windows 上
//! 做性質測試。

pub mod codec;
mod receiver;
mod sender;

pub use receiver::{Receiver, Verdict};
pub use sender::{Outbox, OutboxStats, Sequencer};

/// 一個終端會話的識別碼（daemon 內唯一）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SessionId(pub u64);

/// 終端的格子尺寸。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct GridSize {
    pub cols: u16,
    pub rows: u16,
}

impl GridSize {
    pub const fn new(cols: u16, rows: u16) -> Self {
        Self { cols, rows }
    }
}

/// 終端的配色（RGB）：預設前景、背景、游標與 ANSI 0–15。
///
/// 客戶端把自己畫的配色交給 daemon，權威引擎才能正確回答程式的查詢（OSC 10/11/12/4、
/// `CSI ? 996 n`），並在深淺改變時通知訂閱的程式（mode 2031）。nvim 靠 OSC 11 決定
/// `background` 是 light 還是 dark。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TermColors {
    pub foreground: [u8; 3],
    pub background: [u8; 3],
    pub cursor: [u8; 3],
    pub ansi: [[u8; 3]; 16],
}

impl TermColors {
    /// 背景是深色（相對亮度低於 0.5 的感知亮度；和 Ghostty 的判斷相同）。
    pub fn is_dark(&self) -> bool {
        let [r, g, b] = self.background.map(|v| v as f64 / 255.0);
        0.299 * r + 0.587 * g + 0.114 * b < 0.5
    }
}

/// 客戶端送給 daemon 的訊息（M0 先在進程內傳遞；M2 起走 IPC 控制面）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClientMessage {
    /// 已由終端引擎編碼過的鍵盤輸入、貼上內容或輸入法確認的文字。
    Input(Vec<u8>),
    /// 客戶端希望的 PTY 尺寸。daemon 套用後以帶序號的 `Resize` 幀通知所有客戶端。
    Resize(GridSize),
    /// 缺號或檢查點不一致：請 daemon 丟掉積壓、送新快照。
    Resync,
    /// 這個客戶端畫的配色（見 [`TermColors`]）。
    Colors(TermColors),
    /// 清掉回滾，畫面留著。daemon 清了以後當成輸出送給每個客戶端。
    ClearScrollback,
}

/// 一個終端資料幀。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TerminalFrame {
    pub session_id: SessionId,
    pub sequence: u64,
    pub generation: u64,
    pub payload: FramePayload,
}

/// 幀的內容。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FramePayload {
    /// PTY 的原始輸出位元組。
    Output(Vec<u8>),
    /// PTY 尺寸改變。和輸出排在同一條序列裡，客戶端按序套用。
    Resize(GridSize),
    /// 完整狀態：引擎的快照位元組（libghostty 的快照格式，含回滾、alt screen 與未完成的
    /// 轉義序列）。daemon 與 GUI 隨同一版本發佈，格式一致。
    Snapshot { size: GridSize, vt: Vec<u8> },
    /// 子進程結束，帶結束碼。
    Exit(i32),
    /// 檢查點：不佔序號，`sequence` 為已套用的最後一個事件；帶權威引擎此刻的網格雜湊。
    Checkpoint { grid_hash: u64 },
    /// 預留：若改為 daemon 單端解析，推送網格差量。
    GridDelta(Vec<u8>),
}

impl FramePayload {
    /// 佔用佇列預算時計算的大小（位元組）。
    pub fn cost(&self) -> usize {
        match self {
            FramePayload::Output(b) | FramePayload::GridDelta(b) => b.len(),
            FramePayload::Snapshot { vt, .. } => vt.len(),
            FramePayload::Resize(_) | FramePayload::Exit(_) => 4,
            FramePayload::Checkpoint { .. } => 8,
        }
    }

    /// 是否為會佔用序號的事件（輸出、resize、結束）。
    pub fn is_event(&self) -> bool {
        matches!(
            self,
            FramePayload::Output(_) | FramePayload::Resize(_) | FramePayload::Exit(_)
        )
    }
}
