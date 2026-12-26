//! 交接（M4-03）：把一段工作交給另一個代理。只有邏輯；送出、監看接手者、存檔在 plumed。
//!
//! ```text
//! Draft ─送出→ Queued ─接手者空下來→ Sent ─接手者開始工作→ Running ─完成→ Done
//!   │            │                     │                        └─出錯、中斷、結束→ Failed
//!   └──────取消──┴─────────────────────┴→ Cancelled
//! Failed / Cancelled ─重試→ Queued（同一張單，attempt + 1）
//! ```
//!
//! - **去重**：同一個交出者、同一個基準提交，把同一件事交給同一個接手者，已經有排隊中、已送出或
//!   進行中的時候，不送第二張。換一個接手者、換一件事都是另一張。
//! - **結果**：接手者完成時，它最後的回覆（hook 的 `last_assistant_message`）寫回交接單。
//! - **權限**：唯讀交接在全文裡寫明不要修改檔案；交給新代理時，plumed 用代理的唯讀模式啟動它。

use std::fmt::Write as _;
use std::path::PathBuf;

use plume_git::{DiffStat, FileChange};
use plume_i18n::{t, tr};
use serde::{Deserialize, Serialize};

pub mod run;
pub use run::{Lane, Run, RunRef, RunSpec, Tests};

pub type Id = u64;

/// 結果與摘要最多留這麼多字元（代理的回覆可能很長）。
pub const MAX_TEXT: usize = 8000;
/// 全文裡最多列幾個變更的檔案。
pub const MAX_FILES: usize = 40;
/// 全文裡的完整 diff 最多幾行。
pub const MAX_DIFF_LINES: usize = 1500;
/// 完整 diff 最多幾個位元組：新開的代理從命令列參數拿到全文，太長的話系統不讓它啟動。
pub const MAX_DIFF_BYTES: usize = 200 * 1024;
/// 一行最多幾個字元（壓縮過的檔案一行可能有幾十萬字）。
const MAX_DIFF_LINE: usize = 2000;

/// `h-3`。
pub fn label(id: Id) -> String {
    format!("h-{id}")
}

/// `h-3` 或 `3` → 3。
pub fn parse_label(s: &str) -> Option<Id> {
    s.strip_prefix("h-").unwrap_or(s).parse().ok()
}

/// 交給誰。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Target {
    /// 已經開著、有代理的終端：接手者空下來時把全文貼進它的輸入框。
    Terminal { session: u64 },
    /// 新開一個終端，在交出者的工作目錄啟動這個代理，全文是它的第一個指示。
    New { agent: String },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Permission {
    /// 只看不改（審閱的預設）。
    #[default]
    ReadOnly,
    Write,
}

/// 全文裡帶多少變更。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiffMode {
    /// 不帶。
    None,
    /// 檔案清單與增刪行數（接手者自己用 git 看細節）。
    #[default]
    Files,
    /// 再加上完整的 diff（最多 [`MAX_DIFF_LINES`] 行）。
    Full,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Draft,
    Queued,
    Sent,
    Running,
    Done,
    Failed,
    Cancelled,
}

impl State {
    /// 還沒結束、也不是草稿：去重只看這些。
    pub fn active(self) -> bool {
        matches!(self, State::Queued | State::Sent | State::Running)
    }

    pub fn finished(self) -> bool {
        matches!(self, State::Done | State::Failed | State::Cancelled)
    }

    pub fn name(self) -> String {
        match self {
            State::Draft => t!("hs-draft"),
            State::Queued => t!("hs-queued"),
            State::Sent => t!("hs-sent"),
            State::Running => t!("hs-running"),
            State::Done => t!("hs-done"),
            State::Failed => t!("hs-failed"),
            State::Cancelled => t!("hs-cancelled"),
        }
    }
}

/// 排隊中的交接在等什麼。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Hold {
    /// 接手者還在做別的事。
    Busy,
    /// 接手者在等你回答。
    Blocked,
    /// 你正在接手者那裡打字：現在貼上會和打到一半的字黏在一起。
    Typing,
    /// 前一張交接還沒做完。
    Earlier,
}

impl Hold {
    pub fn text(self) -> String {
        match self {
            Hold::Busy => t!("hold-busy"),
            Hold::Blocked => t!("hold-blocked"),
            Hold::Typing => t!("hold-typing"),
            Hold::Earlier => t!("hold-earlier"),
        }
    }
}

/// 建立交接單時給的。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Spec {
    /// 交出者的終端（會話 ID）。
    pub from: u64,
    pub to: Target,
    pub task: String,
    #[serde(default)]
    pub acceptance: String,
    /// 帶上交出者最後的回覆。
    #[serde(default = "yes")]
    pub summary: bool,
    /// 從終端選取的輸出。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    #[serde(default)]
    pub diff: DiffMode,
    #[serde(default)]
    pub permission: Permission,
    /// 只建立草稿，不送出。
    #[serde(default)]
    pub draft: bool,
}

fn yes() -> bool {
    true
}

/// 交出者。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sender {
    pub session: u64,
    /// 資料庫裡的終端 ID（跨 daemon 重啟不變）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terminal: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
}

/// 交出時的工作目錄與它的 git 狀態。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Worktree {
    pub root: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// 交出時的提交：結果比對與去重都用它。還沒有提交時是 None。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head: Option<String>,
    pub stat: DiffStat,
    #[serde(default)]
    pub files: Vec<FileChange>,
}

/// 帶給接手者的上下文（建立時就取好，之後不變）。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Context {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    #[serde(default)]
    pub diff: DiffMode,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Handoff {
    pub id: Id,
    pub from: Sender,
    pub to: Target,
    /// 接手的終端（送出以後；交給新代理時是新開的那個）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to_session: Option<u64>,
    /// 在哪裡工作：交出者的工作目錄。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<Worktree>,
    pub task: String,
    #[serde(default)]
    pub acceptance: String,
    #[serde(default)]
    pub context: Context,
    #[serde(default)]
    pub permission: Permission,
    pub state: State,
    /// 還在排隊的原因（還沒看過接手者時沒有）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hold: Option<Hold>,
    /// 接手者最後的回覆。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// 第幾次送（重試加一）。
    #[serde(default = "one")]
    pub attempt: u32,
    /// Unix 毫秒。
    pub created: u64,
    pub updated: u64,
    /// 這一次送出的時刻：接手者在這之後的狀態才算數。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sent_at: Option<u64>,
    /// 並行執行的一個 lane（M4-06）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<RunRef>,
}

fn one() -> u32 {
    1
}

/// 接手者的代理狀態（plumed 從仲裁後的狀態轉過來）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Seen {
    Working,
    /// 等你（權限、問題）：已經開始了。
    Waiting,
    /// 完成了；`message` 是它最後的回覆（hook 有給的話）。
    Done {
        message: Option<String>,
    },
    /// 空閒，但不是停下了這一輪：剛開的會話（Codex 的 SessionStart 在第一個指示送出後才到，
    /// 那時畫面早就在動了）、閒置通知。不改交接。
    Idle,
    /// 這一輪停下來了、沒有完成：被中斷（Esc、拒絕即停），或只看得到畫面、代理停了很久卻沒有
    /// 回報結果（沒有 hook）。`detail` 是原因。
    Stopped {
        detail: Option<String>,
    },
    Error {
        detail: Option<String>,
    },
    /// 沒有代理了（結束了、前景回到 shell）。
    Gone,
}

/// 不能做這個動作。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refused {
    pub state: State,
    pub action: &'static str,
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{}",
            t!(
                "h-refused",
                state = self.state.name(),
                action = tr(self.action, &[])
            )
        )
    }
}

impl std::error::Error for Refused {}

fn clip(s: &str) -> String {
    let s = s.trim();
    match s.char_indices().nth(MAX_TEXT) {
        Some((i, _)) => format!("{}…", &s[..i]),
        None => s.to_owned(),
    }
}

impl Handoff {
    /// 依建立時的要求開一張新的交接單（草稿或排隊中）。
    pub fn new(
        id: Id,
        spec: &Spec,
        from: Sender,
        cwd: Option<PathBuf>,
        worktree: Option<Worktree>,
        summary: Option<String>,
        now: u64,
    ) -> Self {
        let text = |s: &Option<String>| s.as_deref().map(clip).filter(|s| !s.is_empty());
        Self {
            id,
            from,
            to: spec.to.clone(),
            to_session: match spec.to {
                Target::Terminal { session } => Some(session),
                Target::New { .. } => None,
            },
            cwd,
            worktree,
            task: spec.task.trim().to_owned(),
            acceptance: spec.acceptance.trim().to_owned(),
            context: Context {
                summary: if spec.summary { text(&summary) } else { None },
                output: text(&spec.output),
                notes: text(&spec.notes),
                diff: spec.diff,
            },
            permission: spec.permission,
            state: if spec.draft {
                State::Draft
            } else {
                State::Queued
            },
            hold: None,
            result: None,
            error: None,
            attempt: 1,
            created: now,
            updated: now,
            sent_at: None,
            run: None,
        }
    }

    pub fn label(&self) -> String {
        label(self.id)
    }

    pub fn head(&self) -> Option<&str> {
        self.worktree.as_ref().and_then(|w| w.head.as_deref())
    }

    /// 和這張重複的、還在進行的交接（同一個交出者、同一個基準提交，同一件事交給同一個接手者）。
    /// 並行執行的 lane 本來就是同一件事交給幾個代理，不算。
    pub fn duplicate<'a>(&self, others: impl IntoIterator<Item = &'a Handoff>) -> Option<Id> {
        if self.run.is_some() {
            return None;
        }
        others
            .into_iter()
            .find(|o| {
                o.id != self.id
                    && o.run.is_none()
                    && o.state.active()
                    && o.from.session == self.from.session
                    && o.to == self.to
                    && o.task == self.task
                    && o.acceptance == self.acceptance
                    && o.permission == self.permission
                    && o.head() == self.head()
            })
            .map(|o| o.id)
    }

    fn refuse(&self, action: &'static str) -> Refused {
        Refused {
            state: self.state,
            action,
        }
    }

    /// 送出草稿，或重試失敗、取消的交接。
    pub fn queue(&mut self, now: u64) -> Result<(), Refused> {
        match self.state {
            State::Draft => {}
            State::Failed | State::Cancelled => {
                self.attempt += 1;
                self.result = None;
                self.error = None;
                self.sent_at = None;
                if let Target::New { .. } = self.to {
                    self.to_session = None;
                }
            }
            _ => return Err(self.refuse("h-act-send")),
        }
        self.state = State::Queued;
        self.updated = now;
        Ok(())
    }

    /// 草稿、排隊中、已送出（接手者還沒開始）可以取消；進行中要在接手者的終端裡中斷它。
    pub fn cancel(&mut self, now: u64) -> Result<(), Refused> {
        if !matches!(self.state, State::Draft | State::Queued | State::Sent) {
            return Err(self.refuse("h-act-cancel"));
        }
        self.state = State::Cancelled;
        self.hold = None;
        self.updated = now;
        Ok(())
    }

    /// 全文送到了接手的終端。
    pub fn sent(&mut self, session: u64, now: u64) -> Result<(), Refused> {
        if self.state != State::Queued {
            return Err(self.refuse("h-act-send"));
        }
        self.state = State::Sent;
        self.hold = None;
        self.to_session = Some(session);
        self.sent_at = Some(now);
        self.updated = now;
        Ok(())
    }

    /// 還不能送：記下在等什麼。回傳有沒有變。
    pub fn wait_for(&mut self, hold: Hold, now: u64) -> bool {
        if self.state != State::Queued || self.hold == Some(hold) {
            return false;
        }
        self.hold = Some(hold);
        self.updated = now;
        true
    }

    /// 送不出去、接手的終端結束了。已經結束的交接不變。
    pub fn fail(&mut self, error: impl Into<String>, now: u64) -> bool {
        if self.state.finished() || self.state == State::Draft {
            return false;
        }
        self.state = State::Failed;
        self.hold = None;
        self.error = Some(error.into());
        self.updated = now;
        true
    }

    /// 接手者的狀態變了（`since`：進入那個狀態的時刻）。回傳交接單有沒有變。
    pub fn observe(&mut self, seen: &Seen, since: u64, now: u64) -> bool {
        let fresh = self.sent_at.is_some_and(|t| since >= t);
        let before = self.state;
        match (self.state, seen) {
            (State::Sent, Seen::Working | Seen::Waiting) => self.state = State::Running,
            (State::Sent | State::Running, Seen::Done { message }) if fresh => {
                self.state = State::Done;
                self.result = message.as_deref().map(clip).filter(|s| !s.is_empty());
            }
            (State::Sent | State::Running, Seen::Error { detail }) if fresh => {
                self.state = State::Failed;
                self.error = Some(detail.clone().unwrap_or_else(|| t!("h-err-errored")));
            }
            (State::Running, Seen::Stopped { detail }) => {
                self.state = State::Failed;
                self.error = Some(detail.clone().unwrap_or_else(|| t!("h-err-interrupted")));
            }
            (State::Running, Seen::Gone) => {
                self.state = State::Failed;
                self.error = Some(t!("h-err-exited"));
            }
            _ => {}
        }
        if self.state != before {
            self.updated = now;
            true
        } else {
            false
        }
    }

    /// 接手者收到的全文。`diff`：完整的 diff（[`DiffMode::Full`] 時由 plumed 取好）。
    pub fn prompt(&self, diff: Option<&str>) -> String {
        let mut out = String::new();
        let who = match &self.from.agent {
            Some(a) => t!("route-from-agent", id = self.from.session, agent = a),
            None => t!("route-terminal", id = self.from.session),
        };
        match &self.run {
            Some(r) if r.others.is_empty() => {
                let _ = writeln!(
                    out,
                    "{}",
                    t!(
                        "p-head-lane",
                        run = run::run_label(r.id),
                        label = self.label(),
                        who = &who
                    )
                );
            }
            Some(r) => {
                let _ = writeln!(
                    out,
                    "{}",
                    t!(
                        "p-head-lanes",
                        run = run::run_label(r.id),
                        label = self.label(),
                        who = &who,
                        others = r.others.join(&t!("list-sep"))
                    )
                );
            }
            None => {
                let _ = writeln!(out, "{}", t!("p-head", label = self.label(), who = &who));
            }
        }
        let _ = write!(out, "\n## {}\n{}\n", t!("p-task"), self.task);
        if !self.acceptance.is_empty() {
            let _ = write!(out, "\n## {}\n{}\n", t!("p-accept"), self.acceptance);
        }
        if let Some(w) = &self.worktree {
            let _ = write!(out, "\n## {}\n{}\n", t!("p-folder"), w.root.display());
            let base = match (&w.branch, &w.head) {
                (Some(b), Some(h)) if self.run.is_some() => {
                    let h = &h[..h.len().min(7)];
                    t!("p-lane-branch", branch = b, head = h)
                }
                (Some(b), Some(h)) => {
                    let h = &h[..h.len().min(7)];
                    t!("p-branch", branch = b, head = h)
                }
                (None, Some(h)) => {
                    let h = &h[..h.len().min(7)];
                    t!("p-detached", head = h)
                }
                (_, None) => t!("changes-no-commits"),
            };
            let _ = writeln!(out, "{base}");
            if self.context.diff != DiffMode::None {
                if w.files.is_empty() {
                    let _ = writeln!(out, "{}", t!("p-no-changes"));
                } else {
                    let _ = writeln!(out, "{}", t!("p-changes", stat = w.stat.to_string()));
                    for f in w.files.iter().take(MAX_FILES) {
                        let name = match &f.old_path {
                            Some(old) => format!("{old} → {}", f.path),
                            None => f.path.clone(),
                        };
                        let counts = if f.binary {
                            t!("binary")
                        } else {
                            format!("+{} −{}", f.insertions, f.deletions)
                        };
                        let _ = writeln!(
                            out,
                            "- {}",
                            t!(
                                "p-file",
                                status = f.status.name(),
                                name = &name,
                                counts = &counts
                            )
                        );
                    }
                    if w.files.len() > MAX_FILES {
                        let _ = writeln!(
                            out,
                            "- {}",
                            t!("p-more-files", n = w.files.len() - MAX_FILES)
                        );
                    }
                }
            }
        } else if let Some(cwd) = &self.cwd {
            let _ = write!(
                out,
                "\n## {}\n{}\n",
                t!("p-folder"),
                t!("p-not-git", path = cwd.display().to_string())
            );
        }
        if let Some(s) = &self.context.summary {
            let _ = write!(out, "\n## {}\n{s}\n", t!("p-last-reply"));
        }
        if let Some(s) = &self.context.output {
            let _ = write!(out, "\n## {}\n```\n{s}\n```\n", t!("p-output"));
        }
        if let Some(s) = &self.context.notes {
            let _ = write!(out, "\n## {}\n{s}\n", t!("p-notes"));
        }
        if self.context.diff == DiffMode::Full
            && let Some(d) = diff.map(str::trim_end).filter(|d| !d.is_empty())
        {
            let lines: Vec<&str> = d.lines().collect();
            // 改的是 markdown 時內容裡有自己的 ```：圍欄要比它長，不然後面的字會跑到圍欄外面。
            let fence = "`".repeat(longest_ticks(d).max(2) + 1);
            let _ = write!(out, "\n## {}\n{fence}diff\n", t!("p-diff"));
            let (mut shown, mut bytes) = (0, 0);
            for l in lines.iter().take(MAX_DIFF_LINES) {
                bytes += l.len().min(MAX_DIFF_LINE * 4) + 1;
                if bytes > MAX_DIFF_BYTES {
                    break;
                }
                match l.char_indices().nth(MAX_DIFF_LINE) {
                    Some((i, _)) => {
                        let _ = writeln!(out, "{}…", &l[..i]);
                    }
                    None => {
                        let _ = writeln!(out, "{l}");
                    }
                }
                shown += 1;
            }
            let _ = writeln!(out, "{fence}");
            if lines.len() > shown {
                let _ = writeln!(
                    out,
                    "{}",
                    t!("p-diff-truncated", n = shown, total = lines.len())
                );
            }
        }
        let _ = write!(
            out,
            "\n## {}\n{}\n",
            t!("p-permission"),
            match self.permission {
                Permission::ReadOnly => t!("p-read-only"),
                Permission::Write => t!("p-write"),
            }
        );
        let _ = write!(out, "\n{}\n", t!("p-summarize"));
        out
    }
}

/// 最長的一串反引號有幾個。
fn longest_ticks(s: &str) -> usize {
    s.split(|c| c != '`').map(str::len).max().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use plume_git::Status;

    #[test]
    fn a_diff_of_markdown_stays_inside_its_fence() {
        assert_eq!(longest_ticks("a ``` b ` c"), 3);
        let mut h = Handoff::new(1, &spec(false), Sender::default(), None, None, None, 0);
        h.context.diff = DiffMode::Full;
        let text = h.prompt(Some("+```sh\n+ls\n+```\n"));
        assert!(
            text.contains("\n````diff\n+```sh\n+ls\n+```\n````\n"),
            "{text}"
        );
        // 一行很長、加起來很大：都切短，而且說了切短。
        let long = format!("+{}\n", "x".repeat(50_000)).repeat(400);
        let text = h.prompt(Some(&long));
        assert!(text.len() < MAX_DIFF_BYTES + 20_000, "{}", text.len());
        assert!(text.contains("共 400 行"));
    }

    fn spec(draft: bool) -> Spec {
        Spec {
            from: 1,
            to: Target::New {
                agent: "codex".into(),
            },
            task: "審閱 auth 的修改".into(),
            acceptance: "指出會讓測試失敗的地方".into(),
            summary: true,
            output: None,
            notes: None,
            diff: DiffMode::Files,
            permission: Permission::ReadOnly,
            draft,
        }
    }

    fn worktree(head: &str) -> Worktree {
        Worktree {
            root: "/w/app".into(),
            branch: Some("main".into()),
            head: Some(head.into()),
            stat: DiffStat {
                files: 2,
                insertions: 13,
                deletions: 3,
            },
            files: vec![
                FileChange {
                    path: "src/auth.rs".into(),
                    old_path: None,
                    status: Status::Modified,
                    insertions: 12,
                    deletions: 3,
                    binary: false,
                },
                FileChange {
                    path: "src/token.rs".into(),
                    old_path: Some("src/old.rs".into()),
                    status: Status::Renamed,
                    insertions: 1,
                    deletions: 0,
                    binary: false,
                },
            ],
        }
    }

    fn handoff(id: Id, draft: bool) -> Handoff {
        Handoff::new(
            id,
            &spec(draft),
            Sender {
                session: 1,
                terminal: Some(7),
                agent: Some("claude".into()),
            },
            Some("/w/app".into()),
            Some(worktree("1a2b3c4d5e6f")),
            Some("  改好了登入流程。  ".into()),
            100,
        )
    }

    #[test]
    fn a_handoff_runs_from_queue_to_done() {
        let mut h = handoff(3, false);
        assert_eq!(h.state, State::Queued);
        assert_eq!(h.context.summary.as_deref(), Some("改好了登入流程。"));
        h.sent(9, 200).unwrap();
        assert_eq!((h.state, h.to_session), (State::Sent, Some(9)));
        // 送出前的完成（上一輪的）不算。
        let done = Seen::Done {
            message: Some("沒有問題。".into()),
        };
        assert!(!h.observe(&done, 150, 210));
        assert!(!h.observe(&Seen::Idle, 210, 210), "還沒開始的空閒不算中斷");
        assert!(!h.observe(&Seen::Gone, 210, 210), "新代理還沒上報");
        assert!(h.observe(&Seen::Working, 220, 220));
        assert_eq!(h.state, State::Running);
        assert!(!h.observe(&Seen::Waiting, 230, 230), "等你時仍是進行中");
        assert!(h.observe(&done, 240, 240));
        assert_eq!(h.state, State::Done);
        assert_eq!(h.result.as_deref(), Some("沒有問題。"));
        assert_eq!(h.updated, 240);
        assert!(h.cancel(250).is_err());
    }

    #[test]
    fn interruptions_and_errors_fail_and_can_be_retried() {
        let mut h = handoff(1, false);
        h.sent(9, 200).unwrap();
        h.observe(&Seen::Working, 210, 210);
        // 進行中的空閒（新會話的 SessionStart 晚到、閒置通知）不是中斷。
        assert!(!h.observe(&Seen::Idle, 215, 215));
        assert_eq!(h.state, State::Running);
        assert!(h.observe(&Seen::Stopped { detail: None }, 220, 220));
        assert_eq!(h.state, State::Failed);
        assert_eq!(h.error.as_deref(), Some("接手的代理被中斷了"));

        h.queue(300).unwrap();
        assert_eq!(
            (h.state, h.attempt, h.error.clone()),
            (State::Queued, 2, None)
        );
        assert_eq!(h.to_session, None, "交給新代理：重試時再開一個");
        h.sent(10, 310).unwrap();
        let err = Seen::Error {
            detail: Some("測試失敗".into()),
        };
        assert!(!h.observe(&err, 305, 320), "送出前的錯誤不算");
        assert!(h.observe(&err, 315, 320));
        assert_eq!(
            (h.state, h.error.as_deref()),
            (State::Failed, Some("測試失敗"))
        );

        let mut g = handoff(2, false);
        g.sent(9, 200).unwrap();
        g.observe(&Seen::Waiting, 210, 210);
        assert!(g.observe(&Seen::Gone, 220, 220));
        assert_eq!(g.error.as_deref(), Some("接手的代理結束了"));
        assert!(!g.fail("again", 230), "已經結束的不再改");
    }

    #[test]
    fn drafts_queue_and_cancel() {
        let mut h = handoff(1, true);
        assert_eq!(h.state, State::Draft);
        assert!(h.sent(9, 110).is_err(), "草稿要先送出");
        assert!(!h.fail("x", 110), "草稿不會失敗");
        h.queue(120).unwrap();
        assert!(h.queue(130).is_err());
        h.cancel(140).unwrap();
        assert_eq!(h.state, State::Cancelled);
        let e = h.cancel(150).unwrap_err();
        assert_eq!(e.to_string(), "交接已取消，不能取消");
        h.queue(160).unwrap();
        assert_eq!((h.state, h.attempt), (State::Queued, 2));
        h.sent(9, 170).unwrap();
        h.cancel(180).unwrap();
        h.queue(190).unwrap();
        h.sent(9, 200).unwrap();
        h.observe(&Seen::Working, 210, 210);
        assert!(h.cancel(220).is_err(), "進行中要在終端裡中斷");
    }

    #[test]
    fn the_same_work_is_not_handed_off_twice() {
        let a = handoff(1, false);
        let mut b = handoff(2, false);
        assert_eq!(b.duplicate([&a]), Some(1));
        let mut draft = handoff(3, true);
        assert_eq!(b.duplicate([&draft]), None, "草稿不算");
        draft.queue(1).unwrap();
        assert_eq!(b.duplicate([&draft]), Some(3));
        let mut moved = handoff(4, false);
        moved.worktree = Some(worktree("ffff000"));
        assert_eq!(b.duplicate([&moved]), None, "基準提交不同");
        let mut done = handoff(5, false);
        done.sent(9, 1).unwrap();
        done.observe(&Seen::Done { message: None }, 2, 2);
        assert_eq!(b.duplicate([&done]), None, "結束了的不算");
        b.from.session = 2;
        assert_eq!(b.duplicate([&a]), None, "交出者不同");

        // 並行執行的 lane：同一件事交給幾個代理，彼此不算重複，也不擋一般的交接。
        let lane = |id, others: &[&str]| {
            let mut h = handoff(id, false);
            h.run = Some(RunRef {
                id: 4,
                others: others.iter().map(|s| s.to_string()).collect(),
            });
            h
        };
        let (x, y) = (lane(6, &["codex"]), lane(7, &["claude"]));
        assert_eq!(y.duplicate([&x]), None);
        assert_eq!(handoff(8, false).duplicate([&x, &y]), None);
    }

    #[test]
    fn a_lane_knows_it_is_one_of_several() {
        let mut h = handoff(6, false);
        h.permission = Permission::Write;
        h.context.diff = DiffMode::None;
        h.run = Some(RunRef {
            id: 4,
            others: vec!["codex".into(), "claude-2".into()],
        });
        let mut w = worktree("1a2b3c4d5e6f");
        w.branch = Some("plume/p-4-claude".into());
        h.worktree = Some(w);
        let text = h.prompt(None);
        assert!(
            text.starts_with(
                "[Plume 並行執行 p-4 · h-6] 終端 1 的 claude 把同一個任務也交給了 codex、claude-2，"
            ),
            "{text}"
        );
        assert!(
            text.contains("分支 plume/p-4-claude，從提交 1a2b3c4 開出，只給你用。"),
            "{text}"
        );
        assert!(!text.contains("src/auth.rs"), "不列變更：{text}");
        assert!(text.contains("可以修改這個工作目錄裡的檔案"));
    }

    #[test]
    fn the_prompt_says_what_the_agent_needs() {
        let h = handoff(3, false);
        let text = h.prompt(None);
        assert_eq!(
            text,
            "[Plume 交接 h-3] 終端 1 的 claude 把一段工作交給你。

## 任務
審閱 auth 的修改

## 驗收條件
指出會讓測試失敗的地方

## 工作目錄
/w/app
分支 main，基準提交 1a2b3c4（`git diff 1a2b3c4` 是完整的變更）
變更：2 個檔案 · +13 −3
- 修改 src/auth.rs（+12 −3）
- 改名 src/old.rs → src/token.rs（+1 −0）

## 交出者最後的回覆
改好了登入流程。

## 權限
唯讀：只閱讀檔案、執行不會改變檔案的命令；不要修改、建立或刪除檔案。

完成時用幾句話總結結果；這段總結會寫回交接單。
"
        );
        let mut full = h.clone();
        full.context.diff = DiffMode::Full;
        full.permission = Permission::Write;
        let long: String = (0..MAX_DIFF_LINES + 5).map(|i| format!("+{i}\n")).collect();
        let text = full.prompt(Some(&long));
        assert!(text.contains("## 完整的 diff\n```diff\n+0\n+1\n"));
        assert!(text.contains(&format!("+{}\n```", MAX_DIFF_LINES - 1)));
        assert!(text.contains(&format!("共 {} 行", MAX_DIFF_LINES + 5)));
        assert!(text.contains("可以修改這個工作目錄裡的檔案"));
        let mut none = h.clone();
        none.context.diff = DiffMode::None;
        assert!(!none.prompt(None).contains("變更："));
    }

    #[test]
    fn labels_text_limits_and_serde() {
        assert_eq!(label(12), "h-12");
        assert_eq!(parse_label("h-12"), Some(12));
        assert_eq!(parse_label("12"), Some(12));
        assert_eq!(parse_label("q-12"), None);
        let long = "字".repeat(MAX_TEXT + 10);
        let mut h = handoff(1, false);
        h.sent(9, 200).unwrap();
        h.observe(
            &Seen::Done {
                message: Some(long),
            },
            210,
            210,
        );
        assert_eq!(h.result.as_ref().unwrap().chars().count(), MAX_TEXT + 1);
        let json = serde_json::to_string(&h).unwrap();
        assert_eq!(serde_json::from_str::<Handoff>(&json).unwrap(), h);
        let s: Spec =
            serde_json::from_str(r#"{"from":1,"to":{"kind":"terminal","session":2},"task":"x"}"#)
                .unwrap();
        assert!(s.summary && !s.draft);
        assert_eq!(
            (s.diff, s.permission),
            (DiffMode::Files, Permission::ReadOnly)
        );
    }
}
