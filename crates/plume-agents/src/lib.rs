//! 代理狀態（M3）。
//!
//! 狀態有三個來源，按優先級仲裁（[`Arbiter`]）：
//!
//! 1. **協議**：程式自己用 OSC 7501（[`program`]；早期的寫法是 [`protocol`]）或 `plume report` 上報。
//! 2. **hook**：`plume integrate claude|codex` 裝好的 hook 每次觸發時執行 `plume hook <代理>`，
//!    把代理的 hook 載荷轉成上報（[`hooks`]）。
//! 3. **畫面**：按檢測清單比對畫面上的文字（M3-07）。
//!
//! 這個 crate 只有邏輯，不碰 IO：會話執行緒用 [`osc::Sniffer`] 看輸出，daemon 用 [`Arbiter`]
//! 決定每個終端此刻的 [`AgentStatus`]，客戶端只負責顯示。

use serde::{Deserialize, Serialize};

pub mod arbiter;
pub mod hooks;
pub mod integrate;
pub mod notify;
pub mod osc;
pub mod program;
pub mod protocol;
pub mod screen;

pub use arbiter::Arbiter;

/// 代理此刻在做什麼。介面上的字：空閒 · 執行中 · 等你 · 已完成 · 出錯（「待續」是會話層的事）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentState {
    /// 沒有來源說得出來（沒有代理，或認不得畫面）。
    #[default]
    Unknown,
    Idle,
    Working,
    /// 等人：權限、提問或登入（[`BlockReason`]）。
    Blocked,
    /// 這一輪做完了，還沒被看過；看過就變成空閒。
    Done,
    Errored,
}

impl AgentState {
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "idle" => Self::Idle,
            "working" | "busy" | "running" => Self::Working,
            "blocked" | "waiting" => Self::Blocked,
            "done" | "completed" => Self::Done,
            "errored" | "error" => Self::Errored,
            "unknown" => Self::Unknown,
            _ => return None,
        })
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::Idle => "idle",
            Self::Working => "working",
            Self::Blocked => "blocked",
            Self::Done => "done",
            Self::Errored => "errored",
        }
    }
}

/// 為什麼在等人。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlockReason {
    Permission,
    Question,
    Login,
}

impl BlockReason {
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "permission" | "approval" => Self::Permission,
            "question" | "input" => Self::Question,
            "login" | "auth" => Self::Login,
            _ => return None,
        })
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Permission => "permission",
            Self::Question => "question",
            Self::Login => "login",
        }
    }
}

/// 狀態從哪裡來。順序就是優先級（大的優先）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Screen,
    Hook,
    Protocol,
}

impl Source {
    const ALL: [Source; 3] = [Source::Protocol, Source::Hook, Source::Screen];

    fn index(self) -> usize {
        self as usize
    }
}

/// 「3/7」：完成數與總數。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Progress {
    pub done: u32,
    pub total: u32,
}

impl Progress {
    pub fn parse(s: &str) -> Option<Self> {
        let (a, b) = s.split_once('/')?;
        let done = a.trim().parse().ok()?;
        let total = b.trim().parse().ok()?;
        (done <= total).then_some(Self { done, total })
    }
}

impl std::fmt::Display for Progress {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}/{}", self.done, self.total)
    }
}

/// 一則上報。每個欄位都可以缺：只更新給了的。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<AgentState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<BlockReason>,
    /// 在等什麼（「Edit src/auth.ts」）、出了什麼錯、或空閒時的說明。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// 等你允許的是什麼，全文（整條命令、或檔案的完整路徑）。`detail` 是給人看的一行，會截短；
    /// 回答之前拿這個和畫面上的對話框核對。說不清楚是什麼的請求（計劃、其他工具）沒有。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ask: Option<Ask>,
    /// 代理的名字（claude、codex，或程式自己取的）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    /// 代理自己的會話 ID（之後用 `claude --resume` / `codex resume` 接回）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_session: Option<String>,
    /// 正在做的事（「正在執行 cargo test」）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub activity: Option<String>,
    /// 代理所在的 git 分支。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// 代理的工作目錄（接回代理的會話時在這裡執行）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<Progress>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tests: Option<Progress>,
    /// 完成了一次工具呼叫（活動軌跡多一個刻度）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<Step>,
    /// 代理結束了：忘掉它上報過的一切，回到畫面判定。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ended: bool,
    /// 這一輪最後的回覆（Stop hook 的 `last_assistant_message`）：交接的結果、交出者的摘要。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// 使用者剛送出的指示（UserPromptSubmit hook 的 `prompt`，只留頭尾幾行）。不記下來，
    /// 只用來找 hook 來自哪個終端：指示會出現在那個終端的畫面上。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
    /// 說話的是哪個子代理（hook 載荷的 `agent_id`）。主代理沒有。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    /// 這則 hook 和「正在等你的請求」的關係。沒有時：狀態說什麼就是什麼，之前的請求都不等了。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waits: Option<Waits>,
    /// 這則取代同一個來源之前說的（沒寫的就是沒有），不是補上去。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub replace: bool,
}

/// 一則 hook 和「正在等你的請求」的關係。代理可以同時做好幾件事（子代理、並行的工具呼叫），
/// 其中一件在等你的時候，別件的 hook 不能把它蓋掉。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Waits {
    /// 這個工具呼叫開始等你（`detail`、`ask` 說是什麼）。
    Opens,
    /// 這個工具呼叫做完了：它的請求（和當時一樣的 `detail`、`ask`）不再等。
    Finishes {
        detail: Option<String>,
        ask: Option<Ask>,
    },
    /// 說話的這個代理（[`Report::origin`]）的請求都不再等：它往下走了、或停了。
    Clears,
    /// 和等著的請求無關。
    Keeps,
}

/// 等你允許的東西，全文。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ask {
    /// 整條命令（可能有好幾行）。
    Command(String),
    /// 要改、要讀的檔案：代理說的完整路徑。
    File(String),
}

impl Ask {
    /// 最長留這麼多字元：更長的命令畫面上也放不下，核對不了，只能前往終端。
    pub const MAX: usize = 4000;

    /// 太長或空白的不留。
    pub fn command(text: &str) -> Option<Self> {
        let text = text.trim();
        (!text.is_empty() && text.chars().count() <= Self::MAX)
            .then(|| Self::Command(text.to_owned()))
    }

    pub fn file(path: &str) -> Option<Self> {
        let path = path.trim();
        (!path.is_empty() && path.chars().count() <= Self::MAX).then(|| Self::File(path.to_owned()))
    }

    pub fn text(&self) -> &str {
        match self {
            Self::Command(t) | Self::File(t) => t,
        }
    }
}

/// 一次工具呼叫的結果。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    Ok,
    Failed,
}

impl Report {
    pub fn state(state: AgentState) -> Self {
        Self {
            state: Some(state),
            ..Self::default()
        }
    }

    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// 一個終端此刻的代理狀態（daemon 仲裁後送給客戶端）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentStatus {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    #[serde(default)]
    pub state: AgentState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<BlockReason>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// 等你允許的是什麼，全文（見 [`Report::ask`]）。沒有就不能代為回答，只能前往終端。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ask: Option<Ask>,
    /// 等你時的請求編號（`plume approve <id>` 要指名它）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request: Option<String>,
    /// 決定這個狀態的來源。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<Source>,
    /// 進入這個狀態的時刻（Unix 毫秒）。
    #[serde(default)]
    pub since: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub activity: Option<String>,
    /// 最後一次活動或工具呼叫的時刻（Unix 毫秒）。
    #[serde(default)]
    pub activity_at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<Progress>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tests: Option<Progress>,
    /// 工具呼叫的次數（活動軌跡）。
    #[serde(default)]
    pub steps: u32,
    /// 連續失敗的工具呼叫數（成功一次就歸零）。
    #[serde(default)]
    pub failures: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_session: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    /// 最近的工具呼叫（活動軌跡：一次一個刻度，最多 [`TRAIL_LEN`] 個，舊的在前）。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub trail: Vec<TrailStep>,
}

impl AgentStatus {
    /// 可以代為回答（側欄「等你」的允許、拒絕，`plume approve`）的請求：是權限請求、知道全文。
    pub fn answerable(&self) -> bool {
        self.state == AgentState::Blocked
            && self.reason == Some(BlockReason::Permission)
            && self.request.is_some()
            && self.ask.is_some()
    }
}

/// 活動軌跡最多記幾個刻度。
pub const TRAIL_LEN: usize = 48;

/// 活動軌跡上的一個刻度。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrailStep {
    /// Unix 毫秒。
    pub at: u64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub failed: bool,
}

/// `dir` 所在的 git 分支（往上找 `.git`；分離的 HEAD 是提交的前 7 碼）。只讀檔案，不跑 git。
pub fn git_branch(dir: &std::path::Path) -> Option<String> {
    let mut d = Some(dir);
    while let Some(cur) = d {
        let git = cur.join(".git");
        // 工作樹（worktree）與子模組的 .git 是檔案：`gitdir: <路徑>`。
        let gitdir = if git.is_file() {
            let t = std::fs::read_to_string(&git).ok()?;
            let p = std::path::PathBuf::from(t.trim().strip_prefix("gitdir:")?.trim());
            if p.is_absolute() { p } else { cur.join(p) }
        } else if git.is_dir() {
            git
        } else {
            d = cur.parent();
            continue;
        };
        let head = std::fs::read_to_string(gitdir.join("HEAD")).ok()?;
        let head = head.trim();
        return Some(match head.strip_prefix("ref: refs/heads/") {
            Some(b) => b.to_owned(),
            None => head.chars().take(7).collect(),
        });
    }
    None
}

impl AgentStatus {
    /// 沒有任何資訊（沒有代理）。
    pub fn is_unknown(&self) -> bool {
        self.state == AgentState::Unknown && self.agent.is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn git_branch_reads_head_files() {
        let root = std::env::temp_dir().join(format!("plume-branch-{}", std::process::id()));
        let repo = root.join("repo");
        let sub = repo.join("src/deep");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::create_dir_all(repo.join(".git")).unwrap();
        std::fs::write(repo.join(".git/HEAD"), "ref: refs/heads/feat/auth\n").unwrap();
        assert_eq!(git_branch(&sub).as_deref(), Some("feat/auth"));
        // 工作樹：.git 是指向別處的檔案；分離的 HEAD 取前 7 碼。
        let wt = root.join("wt");
        let gd = repo.join(".git/worktrees/wt");
        std::fs::create_dir_all(&wt).unwrap();
        std::fs::create_dir_all(&gd).unwrap();
        std::fs::write(wt.join(".git"), format!("gitdir: {}\n", gd.display())).unwrap();
        std::fs::write(gd.join("HEAD"), "0123456789abcdef\n").unwrap();
        assert_eq!(git_branch(&wt).as_deref(), Some("0123456"));
        assert_eq!(git_branch(&root), None);
        let _ = std::fs::remove_dir_all(&root);
    }
}
