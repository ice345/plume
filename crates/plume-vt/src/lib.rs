//! 終端引擎抽象。
//!
//! daemon 與 GUI 各持有一個引擎實例，餵同一串位元組。[`VtEngine`] 只放兩端都需要的
//! 操作：餵資料、resize、取快照與從快照還原、算網格雜湊、讀純文字、取回應。渲染所需的
//! 逐格資料由具體引擎（目前是 [`GhosttyEngine`]）直接提供給 `plume-term-view`。
//!
//! v0.3 決定只保留這個 trait、暫不實作第二套引擎（見 PROPOSAL §2.2）。

mod ghostty;

pub use ghostty::{
    FindHit, FindStatus, GhosttyEngine, LINK_SCHEMES, LinkSpan, PasteOutcome, SelectUnit,
};
/// 渲染器（plume-term-view）直接讀 libghostty 的 render state，故重新匯出。
pub use libghostty_vt;
pub use plume_proto::{GridSize, TermColors};

/// 回滾上限的預設值（行）。
pub const DEFAULT_SCROLLBACK_LINES: usize = 10_000;

pub trait VtEngine: Sized {
    /// 全新的引擎。
    fn new(size: GridSize, scrollback_lines: usize) -> anyhow::Result<Self>;

    /// 從 [`VtEngine::snapshot`] 的輸出還原。
    fn restore(snapshot: &[u8], scrollback_lines: usize) -> anyhow::Result<Self>;

    /// 目前的格子尺寸。
    fn size(&self) -> GridSize;

    /// 餵入 PTY 輸出。不會失敗：輸入被視為不可信，錯誤的序列只會被忽略。
    /// 位元組可以在任何位置被切開（轉義序列、UTF-8 都可以跨兩次呼叫）。
    fn feed(&mut self, bytes: &[u8]);

    /// 改變尺寸；主畫面會依 soft wrap 重新排版。
    fn resize(&mut self, size: GridSize) -> anyhow::Result<()>;

    /// 完整狀態的快照（含回滾、alt screen、模式、未完成的轉義序列）。
    fn snapshot(&mut self) -> anyhow::Result<Vec<u8>>;

    /// 作用區（不含使用者捲動）的雜湊：文字、樣式、游標。兩端比對用。
    fn grid_hash(&mut self) -> anyhow::Result<u64>;

    /// 作用區的純文字，每行去掉行尾空白（測試與 `plume capture` 用）。
    fn plain_text(&mut self) -> anyhow::Result<String>;

    /// 引擎對查詢序列（DA、DSR 等）產生的回應。只有權威端（daemon）應把它寫回 PTY。
    fn take_responses(&mut self) -> Vec<u8>;
}
