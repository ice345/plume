//! daemon（`plumed`）與客戶端（GUI、CLI）之間的連線協議。
//!
//! 一條連線上是一串信封：
//!
//! ```text
//! u32  len    // 之後的位元組數（小端）
//! u8   tag    // 'C' 控制 · 'F' 終端幀 · 'I' 輸入
//! ...  body
//! ```
//!
//! - **控制**（雙向）：UTF-8 JSON。客戶端送 [`Call`]，daemon 回 [`ServerMessage`]。
//!   量小、好除錯，CLI 的 `--json` 直接沿用同一套型別。
//! - **終端幀**（daemon → 客戶端）：`u64 session` + 一批 [`plume_proto::codec`] 編碼過的幀。
//!   客戶端照會話分流後原樣交給終端視圖，和進程內時一樣。
//! - **輸入**（客戶端 → daemon）：`u64 session` + 已編碼的鍵盤、貼上、輸入法位元組。
//!   打字頻繁，不走 JSON。
//!
//! 連線建立後，客戶端的第一個呼叫必須是 [`Request::Hello`]，協議版本不同就被拒絕。

use std::path::PathBuf;

pub use plume_agents::{AgentState, AgentStatus, BlockReason, Report, Source};
pub use plume_git::{Changes, DiffStat, FileDiff};
pub use plume_handoff::{Handoff, Run, RunSpec, Spec as HandoffSpec};
use plume_proto::SessionId;
use serde::{Deserialize, Serialize};

#[cfg(unix)]
mod client;
#[cfg(unix)]
pub mod logfile;
#[cfg(unix)]
pub use client::{
    Client, ProtocolMismatch, connect, connect_timeout, ensure_daemon, private_dir, upgrade,
};

/// 協議版本。daemon 與 GUI、CLI 隨同一版本發佈；版本不同時客戶端要請舊 daemon 結束再重啟。
pub const PROTOCOL: u32 = 15;

/// 單一信封的上限：一批幀可能含一個快照（上限 32 MB）再加上一些輸出。
pub const MAX_ENVELOPE: usize = 64 * 1024 * 1024;

const TAG_CONTROL: u8 = b'C';
const TAG_FRAMES: u8 = b'F';
const TAG_INPUT: u8 = b'I';

// ---------- 信封 ----------

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Envelope {
    /// JSON 控制訊息。
    Control(Vec<u8>),
    /// 某個會話的一批已編碼幀。
    Frames { session: SessionId, bytes: Vec<u8> },
    /// 送給某個會話的輸入。
    Input { session: SessionId, bytes: Vec<u8> },
}

impl Envelope {
    pub fn control<T: Serialize>(msg: &T) -> Self {
        Envelope::Control(serde_json::to_vec(msg).expect("control messages serialize"))
    }

    /// 附加到 `out`。
    pub fn encode(&self, out: &mut Vec<u8>) {
        let (tag, session, body) = match self {
            Envelope::Control(b) => (TAG_CONTROL, None, b),
            Envelope::Frames { session, bytes } => (TAG_FRAMES, Some(*session), bytes),
            Envelope::Input { session, bytes } => (TAG_INPUT, Some(*session), bytes),
        };
        let len = 1 + session.map_or(0, |_| 8) + body.len();
        out.reserve(4 + len);
        out.extend_from_slice(&(len as u32).to_le_bytes());
        out.push(tag);
        if let Some(s) = session {
            out.extend_from_slice(&s.0.to_le_bytes());
        }
        out.extend_from_slice(body);
    }

    pub fn to_vec(&self) -> Vec<u8> {
        let mut v = Vec::new();
        self.encode(&mut v);
        v
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecodeError {
    TooLarge(usize),
    UnknownTag(u8),
    Malformed(&'static str),
}

impl std::fmt::Display for DecodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DecodeError::TooLarge(n) => write!(f, "envelope of {n} bytes exceeds the limit"),
            DecodeError::UnknownTag(t) => write!(f, "unknown envelope tag {t:#04x}"),
            DecodeError::Malformed(what) => write!(f, "malformed envelope: {what}"),
        }
    }
}

impl std::error::Error for DecodeError {}

/// 累積位元組串流，切出完整的信封。串流可能在任何位置被切開。
#[derive(Debug, Default)]
pub struct Decoder {
    buf: Vec<u8>,
    start: usize,
}

impl Decoder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, bytes: &[u8]) {
        if self.start > 0 && self.start == self.buf.len() {
            self.buf.clear();
            self.start = 0;
        }
        self.buf.extend_from_slice(bytes);
    }

    pub fn next_envelope(&mut self) -> Result<Option<Envelope>, DecodeError> {
        let avail = &self.buf[self.start..];
        if avail.len() < 4 {
            return Ok(None);
        }
        let len = u32::from_le_bytes(avail[..4].try_into().unwrap()) as usize;
        if len > MAX_ENVELOPE {
            return Err(DecodeError::TooLarge(len));
        }
        if len == 0 {
            return Err(DecodeError::Malformed("empty envelope"));
        }
        if avail.len() < 4 + len {
            return Ok(None);
        }
        let body = &avail[4..4 + len];
        let env = match body[0] {
            TAG_CONTROL => Envelope::Control(body[1..].to_vec()),
            tag @ (TAG_FRAMES | TAG_INPUT) => {
                if body.len() < 9 {
                    return Err(DecodeError::Malformed("missing session id"));
                }
                let session = SessionId(u64::from_le_bytes(body[1..9].try_into().unwrap()));
                let bytes = body[9..].to_vec();
                if tag == TAG_FRAMES {
                    Envelope::Frames { session, bytes }
                } else {
                    Envelope::Input { session, bytes }
                }
            }
            t => return Err(DecodeError::UnknownTag(t)),
        };
        self.start += 4 + len;
        // 前面消化掉的部分夠多時才搬移，避免每個信封都複製。
        if self.start > 1024 * 1024 && self.start * 2 > self.buf.len() {
            self.buf.drain(..self.start);
            self.start = 0;
        }
        Ok(Some(env))
    }
}

// ---------- 控制訊息 ----------

/// 客戶端的一次呼叫；daemon 以同一個 `id` 回覆。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Call {
    pub id: u64,
    #[serde(flatten)]
    pub request: Request,
}

// 一則一則地送，不會存一大堆：不為了省幾百個位元組多包一層。
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Request {
    /// 連線後的第一個呼叫。
    Hello {
        proto: u32,
        client: String,
    },
    Ping,
    /// 呼叫者在哪個終端（`plume` 沒有指名終端時）。plumed 從呼叫者的程序往上找；
    /// 環境裡的 `PLUME_TERMINAL` 不一定可靠（Codex 在共用的背景服務裡跑工具，環境是服務啟動時的）。
    /// 舊版 plumed 不認得這個呼叫：客戶端改用環境變數。
    Whoami,
    /// 列出所有會話。
    List,
    /// 開一個新會話。
    Spawn(SpawnRequest),
    /// 做過的對話（終端已經關了、還接得回去的），最近的在前。
    Past {
        limit: usize,
    },
    /// 忘掉一段做過的對話：不再列出來（代理自己的紀錄不動）。
    ForgetPast {
        agent: String,
        agent_session: String,
    },
    /// 開一個新終端，接回一段做過的對話（在它原來的資料夾）。
    Continue {
        agent: String,
        agent_session: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        scrollback: Option<usize>,
    },
    /// 開始接收某個會話的幀：daemon 先送快照，之後接著送增量。
    Attach {
        session: u64,
    },
    Detach {
        session: u64,
    },
    /// 這個客戶端希望的尺寸。PTY 的尺寸由最近有輸入的客戶端決定。
    Resize {
        session: u64,
        cols: u16,
        rows: u16,
    },
    /// 這個面板畫的配色：plumed 的引擎用它回答程式對顏色與深淺的查詢（nvim 靠它選淺色或深色）。
    Colors {
        session: u64,
        foreground: [u8; 3],
        background: [u8; 3],
        cursor: [u8; 3],
        ansi: [[u8; 3]; 16],
    },
    /// 缺號或檢查點不一致：請 daemon 送新快照。
    Resync {
        session: u64,
    },
    /// 清掉回滾，畫面留著。
    ClearScrollback {
        session: u64,
    },
    /// 結束會話的子程式。
    Kill {
        session: u64,
    },
    /// 在待續或已結束的會話裡，用原來的程式與目錄重新開始（接在原來的回滾後面）。
    Resume {
        session: u64,
    },
    /// 代理狀態的上報：`plume report`（協議）或 `plume hook`（hook）。
    Report {
        /// 指名的終端（`plume report`、Claude Code 的 hook：環境裡的 `PLUME_TERMINAL`）。
        /// None（Codex 的 hook）：由 plumed 找——Codex 在共用的背景服務裡跑 hook，服務的環境是
        /// 它啟動時的、可能是別的終端；依呼叫者的祖先程序、代理的會話 ID、工作目錄與畫面上的指示找。
        session: Option<u64>,
        source: Source,
        report: Report,
    },
    /// 使用者看過這個終端了：「已完成」變成「空閒」。
    Seen {
        session: u64,
    },
    /// 回答一個權限請求（必須指名請求編號；daemon 先確認畫面上是對話框才送按鍵）。
    Answer {
        request: String,
        allow: bool,
    },
    /// 終端所在的 git 工作目錄相對 HEAD 的變更（現算）。
    Changes {
        session: u64,
    },
    /// 一個檔案相對 HEAD 的 diff。`old_path`：改名前的路徑（變更清單給的）。
    Diff {
        session: u64,
        path: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        old_path: Option<String>,
    },
    /// 開一張交接單（草稿，或直接排隊送出）。同一個交出者、同一個基準提交已經有進行中的交接時，
    /// 不開新的，回那一張（`duplicate`）。
    Handoff(HandoffSpec),
    /// 接手者會收到的全文（不開交接單）。
    HandoffPreview(HandoffSpec),
    /// 這個工作區的交接單（依 ID）。
    Handoffs,
    /// 送出草稿、取消、重試。（不叫 `id`：呼叫本身的 `id` 和請求攤在同一層。）
    HandoffAct {
        handoff: u64,
        action: HandoffAction,
    },
    /// 並行執行：每個代理一個 worktree、一張交接（M4-06）。
    Parallel(RunSpec),
    /// 這個工作區的並行執行（依 ID）。
    Runs,
    /// 採用一個 lane、清掉 worktree。
    RunAct {
        run: u64,
        action: RunAction,
    },
    /// 廣播（M4-07）：同一句話貼給幾個終端裡的代理並按 Enter。`dry_run` 只列出收件者。
    Broadcast(BroadcastSpec),
    /// GUI 的佈局（JSON，格式由 GUI 決定；daemon 只負責存）。
    GetLayout,
    SetLayout {
        layout: String,
    },
    /// 請 daemon 換成 `program`（新版的 plumed）：程序不變，終端裡的程式繼續跑。
    /// 回覆 `Done` 之後連線會斷，再連上就是新的。這個呼叫不必先握手，協議版本不同也能換。
    Upgrade {
        program: PathBuf,
    },
    /// 請 daemon 結束（所有會話跟著結束）。
    Shutdown,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpawnRequest {
    /// 不給就用使用者的登入 shell。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub env: Vec<(String, String)>,
    pub cols: u16,
    pub rows: u16,
    /// 保留的 scrollback 行數（要和客戶端還原快照時用的一致）。不給用 daemon 的預設。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scrollback: Option<usize>,
}

/// daemon 送給客戶端的控制訊息。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ServerMessage {
    Reply {
        id: u64,
        #[serde(flatten)]
        result: Reply,
    },
    Event {
        #[serde(flatten)]
        event: Event,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reply {
    Ok(Response),
    Error(String),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Response {
    Welcome {
        proto: u32,
        version: String,
        pid: u32,
        /// 存不下來的原因（磁碟滿、沒有寫入權限、資料庫打不開）；沒問題是 None。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        storage: Option<String>,
    },
    Pong,
    Whoami {
        /// 找到的終端。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        session: Option<u64>,
        /// 呼叫者不在任何終端裡，而是在這個代理共用的背景服務裡（例如 `codex app-server`）：
        /// 這時環境裡的 `PLUME_TERMINAL` 不能信。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        shared: Option<String>,
    },
    Sessions {
        sessions: Vec<SessionInfo>,
    },
    Spawned {
        session: u64,
    },
    Past {
        past: Vec<PastAgent>,
    },
    Layout {
        layout: Option<String>,
    },
    /// 送出了回答。`closed`：對話框在 1.5 秒內消失了。
    Answered {
        session: u64,
        closed: bool,
    },
    /// 不在 git 倉庫裡時兩個都是 None。
    Changes {
        root: Option<PathBuf>,
        changes: Option<Changes>,
    },
    Diff {
        diff: FileDiff,
    },
    Handoff {
        handoff: Box<Handoff>,
        /// 已經有一張同樣的在進行：這是那一張，沒有開新的。
        #[serde(default)]
        duplicate: bool,
    },
    Handoffs {
        handoffs: Vec<Handoff>,
    },
    Preview {
        text: String,
    },
    Run {
        run: Box<Run>,
    },
    Runs {
        runs: Vec<Run>,
    },
    Broadcast {
        deliveries: Vec<Delivery>,
    },
    Done,
}

/// 廣播要送的話與收件者。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BroadcastSpec {
    /// 發的人所在的終端：不送給自己，全文寫明從哪裡來。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<u64>,
    /// 收件的終端；空的是和 `from` 同一個專案裡、有代理的終端（見 `everywhere`）。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub to: Vec<u64>,
    /// 沒有指名收件者時，其他專案的代理也送。沒有 `from`（不在 Plume 的終端裡發）時一律都送。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub everywhere: bool,
    /// 只送給這個代理（claude、codex）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    pub text: String,
    /// 只列出收件者與會不會送，不送（給人確認）。
    #[serde(default)]
    pub dry_run: bool,
}

/// 一個收件者：送了（或會送），或為什麼不送。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Delivery {
    pub session: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    pub state: AgentState,
    pub send: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// 和代理做過的一段對話。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PastAgent {
    pub agent: String,
    /// 代理自己的會話 ID。
    pub agent_session: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// 終端當時的標題（代理自己寫的摘要；可能是空的）。
    #[serde(default)]
    pub title: String,
    /// 代理最後說的話。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// 最後一輪做完的時刻（Unix 秒）。
    pub at: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionInfo {
    pub id: u64,
    pub program: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<PathBuf>,
    pub title: String,
    pub cols: u16,
    pub rows: u16,
    /// 子程式已結束時的結束碼；還在跑是 null（`plume ls --json` 的欄位固定）。
    #[serde(default)]
    pub exit_code: Option<i32>,
    /// 目前接收這個會話的客戶端數。
    pub clients: usize,
    /// daemon 重啟前還在跑：畫面與回滾還原了，程式要 `Resume` 才會重新開始。
    #[serde(default)]
    pub pending: bool,
    /// 終端前景的程序名（回到提示字元時是 shell 自己）。
    #[serde(default)]
    pub foreground: Option<String>,
    /// 有人在裡面打過字（或一開始就指定了程式）。剛開、還沒用過的 shell 是 false。
    #[serde(default)]
    pub used: bool,
    /// 為了交接開的：交出者的終端。放在它旁邊，不放在你正在看的分頁。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub beside: Option<u64>,
    /// 並行執行的一個代理：第幾次並行執行（`p-1` 的 1）。它們有自己的分頁。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<u64>,
    /// 代理狀態（沒有代理時 state 是 unknown）。
    #[serde(default)]
    pub agent: AgentStatus,
    /// 終端所在的 git 工作目錄與相對 HEAD 的變更（上次算的；不在倉庫裡是 None）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git: Option<GitSummary>,
}

/// 對一次並行執行做的事。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum RunAction {
    /// 把這個 lane（`1` 或名稱）相對基準提交的變更套到原本的工作目錄。
    Adopt { lane: String },
    /// 把採用的變更從原本的工作目錄拿掉，回到還沒採用（worktree 還沒清掉時）。
    Undo,
    /// 拿掉 worktree 與分支。有代理還在裡面做事時一律拒絕。
    Clean {
        /// 還沒採用任何一個也清（各個 lane 的變更會不見）。
        #[serde(default)]
        discard: bool,
        /// 裡面還開著（閒著的）終端也清。
        #[serde(default)]
        open_terminals: bool,
    },
}

/// 對一張交接單做的事。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HandoffAction {
    /// 送出草稿。
    Send,
    /// 取消（草稿、排隊中、已送出但接手者還沒開始）。
    Cancel,
    /// 重試失敗或取消的交接。
    Retry,
}

/// 終端所在的工作目錄摘要（側欄與 `plume ls` 用；完整清單用 `Request::Changes`）。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitSummary {
    pub root: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    pub stat: DiffStat,
}

/// daemon 主動通知（所有連線都會收到）。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Event {
    SessionAdded {
        session: u64,
    },
    SessionExited {
        session: u64,
        code: i32,
    },
    /// 待續或已結束的會話重新開始了。
    SessionResumed {
        session: u64,
    },
    SessionClosed {
        session: u64,
    },
    /// 終端裡的程式用終端序列（OSC 9、777）送的通知。有代理在說話的終端不送這個（代理的狀態自己會通知）。
    Notified {
        session: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
        body: String,
    },
    /// 代理狀態變了（仲裁後）。
    Agent {
        session: u64,
        status: Box<AgentStatus>,
    },
    /// 交接單變了（新開、狀態、結果）。
    Handoff {
        handoff: Box<Handoff>,
    },
    /// 並行執行變了（lane 的狀態、量好的變更、採用、清掉）。
    Run {
        run: Box<Run>,
    },
    /// 終端所在的工作目錄或它的變更變了（行數沒變、內容變了也發；離開倉庫時 git 是 None）。
    Git {
        session: u64,
        git: Option<GitSummary>,
    },
    /// 存不存得下來變了（`problem` 是原因；None 是恢復了）。
    Storage {
        problem: Option<String>,
    },
}

// ---------- 路徑 ----------

/// daemon 的 socket。`PLUME_SOCKET` 可覆蓋（測試、同時跑兩套環境時用）。
///
/// - macOS：`~/Library/Application Support/Plume/plumed.sock`
/// - Linux：`$XDG_RUNTIME_DIR/plume/plumed.sock`（沒有就用 `~/.local/state/plume`）
/// - Windows：M2-07 改用 named pipe。
pub fn socket_path() -> PathBuf {
    if let Some(p) = std::env::var_os("PLUME_SOCKET") {
        return PathBuf::from(p);
    }
    default_socket_path()
}

/// 不看 `PLUME_SOCKET` 的預設位置。
pub fn default_socket_path() -> PathBuf {
    runtime_dir().join("plumed.sock")
}

fn runtime_dir() -> PathBuf {
    if cfg!(target_os = "macos") {
        dirs::data_dir()
            .unwrap_or_else(std::env::temp_dir)
            .join("Plume")
    } else if cfg!(windows) {
        dirs::data_local_dir()
            .unwrap_or_else(std::env::temp_dir)
            .join("Plume")
    } else {
        dirs::runtime_dir()
            .or_else(dirs::state_dir)
            .unwrap_or_else(std::env::temp_dir)
            .join("plume")
    }
}

/// 和 socket 放在一起的檔案：單實例鎖、daemon 的 log。
pub fn sibling(socket: &std::path::Path, name: &str) -> PathBuf {
    socket
        .parent()
        .map(|d| d.join(name))
        .unwrap_or_else(|| PathBuf::from(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_round_trip() {
        let request = Request::Colors {
            session: 3,
            foreground: [1, 2, 3],
            background: [250, 252, 255],
            cursor: [22, 93, 173],
            ansi: [[7, 8, 9]; 16],
        };
        let json = serde_json::to_string(&Call { id: 9, request }).unwrap();
        let back: Call = serde_json::from_str(&json).unwrap();
        assert!(matches!(
            back.request,
            Request::Colors {
                session: 3,
                background: [250, 252, 255],
                ..
            }
        ));
    }

    #[test]
    fn envelopes_survive_arbitrary_splits() {
        let msgs = vec![
            Envelope::control(&Call {
                id: 1,
                request: Request::Hello {
                    proto: PROTOCOL,
                    client: "test".into(),
                },
            }),
            Envelope::Frames {
                session: SessionId(7),
                bytes: (0..=255).collect(),
            },
            Envelope::Input {
                session: SessionId(u64::MAX),
                bytes: "終端\r".into(),
            },
            Envelope::Input {
                session: SessionId(1),
                bytes: Vec::new(),
            },
        ];
        let mut wire = Vec::new();
        for m in &msgs {
            m.encode(&mut wire);
        }
        for step in [1, 2, 3, 5, 7, 64, wire.len()] {
            let mut d = Decoder::new();
            let mut got = Vec::new();
            for chunk in wire.chunks(step) {
                d.push(chunk);
                while let Some(e) = d.next_envelope().unwrap() {
                    got.push(e);
                }
            }
            assert_eq!(got, msgs, "step {step}");
        }
    }

    #[test]
    fn rejects_garbage() {
        let mut d = Decoder::new();
        d.push(&[2, 0, 0, 0, b'X', 0]);
        assert_eq!(d.next_envelope(), Err(DecodeError::UnknownTag(b'X')));
        let mut d = Decoder::new();
        d.push(&u32::MAX.to_le_bytes());
        assert!(matches!(d.next_envelope(), Err(DecodeError::TooLarge(_))));
        let mut d = Decoder::new();
        d.push(&[3, 0, 0, 0, b'F', 1, 2]);
        assert_eq!(
            d.next_envelope(),
            Err(DecodeError::Malformed("missing session id"))
        );
    }

    /// 請求和呼叫的 `id` 攤在同一層：請求不能有叫 `id` 的欄位（解析不了，客戶端會一直等）。
    #[test]
    fn requests_do_not_clash_with_the_call_id() {
        let spec: HandoffSpec = serde_json::from_str(
            r#"{"from":1,"to":{"kind":"new","agent":"codex"},"task":"review"}"#,
        )
        .unwrap();
        for request in [
            Request::Handoff(spec.clone()),
            Request::HandoffPreview(spec),
            Request::Handoffs,
            Request::HandoffAct {
                handoff: 4,
                action: HandoffAction::Retry,
            },
            Request::Parallel(RunSpec {
                from: 1,
                agents: vec!["claude".into(), "codex".into()],
                task: "分頁".into(),
                acceptance: String::new(),
                committed_only: true,
            }),
            Request::Runs,
            Request::RunAct {
                run: 2,
                action: RunAction::Adopt { lane: "1".into() },
            },
            Request::RunAct {
                run: 2,
                action: RunAction::Clean {
                    discard: true,
                    open_terminals: false,
                },
            },
            Request::Broadcast(BroadcastSpec {
                everywhere: true,
                from: Some(1),
                to: vec![2, 3],
                agent: None,
                text: "等 main rebase 完再繼續".into(),
                dry_run: true,
            }),
            Request::Changes { session: 2 },
            Request::Diff {
                session: 2,
                path: "a.rs".into(),
                old_path: None,
            },
        ] {
            let call = Call { id: 7, request };
            let json = serde_json::to_string(&call).unwrap();
            assert_eq!(serde_json::from_str::<Call>(&json).unwrap(), call, "{json}");
        }
    }

    #[test]
    fn control_messages_are_readable_json() {
        let call = Call {
            id: 3,
            request: Request::Spawn(SpawnRequest {
                program: Some("/bin/zsh".into()),
                cols: 80,
                rows: 24,
                ..Default::default()
            }),
        };
        let json = serde_json::to_string(&call).unwrap();
        assert_eq!(
            json,
            r#"{"id":3,"op":"spawn","program":"/bin/zsh","cols":80,"rows":24}"#
        );
        assert_eq!(serde_json::from_str::<Call>(&json).unwrap(), call);

        let reply = ServerMessage::Reply {
            id: 3,
            result: Reply::Ok(Response::Spawned { session: 9 }),
        };
        let json = serde_json::to_string(&reply).unwrap();
        assert_eq!(
            json,
            r#"{"kind":"reply","id":3,"ok":{"type":"spawned","session":9}}"#
        );
        assert_eq!(serde_json::from_str::<ServerMessage>(&json).unwrap(), reply);

        let ev = ServerMessage::Event {
            event: Event::SessionExited {
                session: 9,
                code: 0,
            },
        };
        let json = serde_json::to_string(&ev).unwrap();
        assert_eq!(
            json,
            r#"{"kind":"event","event":"session_exited","session":9,"code":0}"#
        );
        assert_eq!(serde_json::from_str::<ServerMessage>(&json).unwrap(), ev);
    }
}
