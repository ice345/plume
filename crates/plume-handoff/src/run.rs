//! 並行執行（M4-06）：同一個任務交給幾個代理，各自一個 worktree；做完後比較，採用一個。
//!
//! 每個 lane 是一張交給新代理的交接（狀態機、送出、結果都沿用交接），工作目錄是它自己的
//! worktree（`<倉庫>/.plume/worktrees/p-N-<名稱>`，分支 `plume/p-N-<名稱>`，從交出時的提交開出）。
//! 比較看的是每個 worktree 相對基準提交的所有變更（代理自己提交了也算）、代理回報的測試、用時。
//! 採用：把那個 worktree 相對基準提交的變更套到原本的工作目錄。

use std::fmt::Write as _;
use std::path::PathBuf;

use plume_git::DiffStat;
use plume_i18n::t;
use serde::{Deserialize, Serialize};

use crate::{Id, Sender, State};

/// `p-3`。
pub fn run_label(id: Id) -> String {
    format!("p-{id}")
}

/// `p-3` 或 `3` → 3。
pub fn parse_run_label(s: &str) -> Option<Id> {
    s.strip_prefix("p-").unwrap_or(s).parse().ok()
}

/// 開始一次並行執行時給的。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunSpec {
    /// 在哪個終端的倉庫裡（它的工作目錄）。
    pub from: u64,
    /// 代理（檢測清單的名稱）；同一個代理可以出現兩次。
    pub agents: Vec<String>,
    pub task: String,
    #[serde(default)]
    pub acceptance: String,
    /// 從上一次提交開始，不帶沒提交的變更。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub committed_only: bool,
}

/// lane 的交接單上，關於這次並行執行的部分（接手者的全文用）。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunRef {
    pub id: Id,
    /// 其他 lane 的名稱。
    #[serde(default)]
    pub others: Vec<String>,
}

/// 代理回報的測試。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tests {
    pub passed: u32,
    pub total: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lane {
    /// `claude`、`codex`、`claude-2`。
    pub name: String,
    pub agent: String,
    /// 這個 lane 的交接。
    pub handoff: Id,
    pub worktree: PathBuf,
    pub branch: String,
    /// 跟著交接的狀態。
    pub state: State,
    /// 相對基準提交的變更（lane 結束後量）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stat: Option<DiffStat>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tests: Option<Tests>,
    /// 送出到結束的毫秒數。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub took: Option<u64>,
    /// 接手者最後的回覆。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// 結束後量過了。
    #[serde(default)]
    pub measured: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Run {
    pub id: Id,
    pub from: Sender,
    pub task: String,
    #[serde(default)]
    pub acceptance: String,
    /// 原本的倉庫（採用時套到這裡）。
    pub root: PathBuf,
    /// 基準提交。
    pub base: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    pub lanes: Vec<Lane>,
    /// 採用了第幾個 lane（從 0 起）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adopted: Option<usize>,
    /// worktree 與分支已經清掉了。
    #[serde(default)]
    pub cleaned: bool,
    /// 開始時要讓使用者知道的事（原本的工作目錄有沒提交的變更，lane 裡沒有）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    pub created: u64,
    pub updated: u64,
}

/// 「6 分 12 秒」。
pub fn duration(ms: u64) -> String {
    let s = ms / 1000;
    match (s / 3600, s / 60 % 60, s % 60) {
        (0, 0, s) => t!("duration-s", s = s),
        (0, m, s) => t!("duration-ms", m = m, s = s),
        (h, m, _) => t!("duration-hm", h = h, m = m),
    }
}

/// 同一個代理第二次出現時加上 `-2`。
pub fn lane_names(agents: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for a in agents {
        let n = out
            .iter()
            .filter(|x| x.as_str() == a || x.strip_prefix(&format!("{a}-")).is_some())
            .count();
        out.push(if n == 0 {
            a.clone()
        } else {
            format!("{a}-{}", n + 1)
        });
    }
    out
}

impl Run {
    pub fn label(&self) -> String {
        run_label(self.id)
    }

    /// 每個 lane 都結束了。
    pub fn finished(&self) -> bool {
        self.lanes.iter().all(|l| l.state.finished())
    }

    pub fn lane_of(&self, handoff: Id) -> Option<usize> {
        self.lanes.iter().position(|l| l.handoff == handoff)
    }

    /// 使用者指名的 lane：`1`（從 1 起）或名稱（`codex`、`claude-2`）。
    pub fn pick(&self, s: &str) -> Option<usize> {
        let s = s.trim();
        if let Ok(n) = s.parse::<usize>() {
            return (1..=self.lanes.len()).contains(&n).then(|| n - 1);
        }
        self.lanes.iter().position(|l| l.name == s)
    }

    /// 比較表（給人看）：每個 lane 一列，狀態、測試、變更、用時。
    pub fn compare(&self) -> String {
        let mut out = String::new();
        let base = &self.base[..self.base.len().min(7)];
        let on = self
            .branch
            .as_deref()
            .map(|b| t!("run-branch", branch = b))
            .unwrap_or_default();
        let _ = writeln!(
            out,
            "{} {}　{}{on}",
            self.label(),
            self.task,
            t!("run-base", base = base)
        );
        if let Some(n) = &self.note {
            let _ = writeln!(out, "{}", t!("run-note", note = n));
        }
        let rows: Vec<[String; 6]> = self
            .lanes
            .iter()
            .enumerate()
            .map(|(i, l)| {
                let mark = if self.adopted == Some(i) { "✓" } else { "" };
                [
                    format!("{mark}{}", i + 1),
                    l.name.clone(),
                    l.state.name(),
                    l.tests
                        .map(|t| format!("{}/{}", t.passed, t.total))
                        .unwrap_or_else(|| "—".into()),
                    match &l.stat {
                        Some(s) if s.files == 0 => t!("lane-no-changes"),
                        Some(s) => s.to_string(),
                        None if l.state.finished() => "—".into(),
                        None => "…".into(),
                    },
                    l.took.map(duration).unwrap_or_else(|| "—".into()),
                ]
            })
            .collect();
        let head = [
            String::new(),
            t!("col-agent"),
            t!("col-state"),
            t!("col-tests"),
            t!("col-changes"),
            t!("col-time"),
        ];
        let width = |c: usize| {
            std::iter::once(&head)
                .chain(&rows)
                .map(|r| display_width(&r[c]))
                .max()
                .unwrap_or(0)
        };
        let widths: Vec<usize> = (0..6).map(width).collect();
        for r in std::iter::once(&head).chain(&rows) {
            let mut line = String::new();
            for (c, cell) in r.iter().enumerate() {
                line.push_str(cell);
                if c < 5 {
                    line.push_str(&" ".repeat(widths[c] - display_width(cell) + 2));
                }
            }
            let _ = writeln!(out, "  {}", line.trim_end());
        }
        for (i, l) in self.lanes.iter().enumerate() {
            if let Some(e) = &l.error {
                let _ = writeln!(out, "  {} {}{}{e}", i + 1, l.name, t!("colon"));
            }
        }
        out
    }

    /// lane 的交接改了：跟著改狀態、結果、用時。有改就回傳 true。
    pub fn follow(&mut self, h: &crate::Handoff) -> bool {
        let Some(i) = self.lane_of(h.id) else {
            return false;
        };
        let l = &mut self.lanes[i];
        let took = match (h.state.finished(), h.sent_at) {
            (true, Some(at)) => Some(h.updated.saturating_sub(at)),
            _ => None,
        };
        let new = (h.state, h.result.clone(), h.error.clone(), took);
        if (l.state, l.result.clone(), l.error.clone(), l.took) == new {
            return false;
        }
        (l.state, l.result, l.error, l.took) = new;
        if !l.state.finished() {
            // 重試了：之後再量。
            l.measured = false;
        }
        self.updated = h.updated;
        true
    }
}

/// 中日韓字元算兩格（終端裡的對齊）。
fn display_width(s: &str) -> usize {
    s.chars()
        .map(|c| match c as u32 {
            0x1100..=0x115F
            | 0x2E80..=0xA4CF
            | 0xAC00..=0xD7A3
            | 0xF900..=0xFAFF
            | 0xFE30..=0xFE4F
            | 0xFF00..=0xFF60
            | 0xFFE0..=0xFFE6 => 2,
            _ => 1,
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run() -> Run {
        let lane = |name: &str, h: Id| Lane {
            name: name.into(),
            agent: name.split('-').next().unwrap().into(),
            handoff: h,
            worktree: format!("/r/.plume/worktrees/p-2-{name}").into(),
            branch: format!("plume/p-2-{name}"),
            state: State::Queued,
            stat: None,
            tests: None,
            took: None,
            result: None,
            error: None,
            measured: false,
        };
        Run {
            id: 2,
            from: Sender {
                session: 1,
                terminal: None,
                agent: None,
            },
            task: "實作分頁 API".into(),
            acceptance: String::new(),
            root: "/r".into(),
            base: "1a2b3c4d5e".into(),
            branch: Some("main".into()),
            lanes: vec![lane("claude", 5), lane("codex", 6)],
            adopted: None,
            cleaned: false,
            note: None,
            created: 0,
            updated: 0,
        }
    }

    #[test]
    fn names_labels_and_picking() {
        let names = lane_names(&["claude".into(), "codex".into(), "claude".into()]);
        assert_eq!(names, ["claude", "codex", "claude-2"]);
        assert_eq!(parse_run_label("p-4"), Some(4));
        assert_eq!(parse_run_label("4"), Some(4));
        let r = run();
        assert_eq!(r.pick("2"), Some(1));
        assert_eq!(r.pick("claude"), Some(0));
        assert_eq!(r.pick("3"), None);
        assert_eq!(r.pick("0"), None);
        assert_eq!(duration(372_000), "6 分 12 秒");
        assert_eq!(duration(9_000), "9 秒");
        assert_eq!(duration(3_900_000), "1 小時 5 分");
    }

    #[test]
    fn lanes_follow_their_handoffs_and_compare() {
        let mut r = run();
        assert!(!r.finished());
        let mut h = crate::Handoff::new(
            6,
            &crate::Spec {
                from: 1,
                to: crate::Target::New {
                    agent: "codex".into(),
                },
                task: "實作分頁 API".into(),
                acceptance: String::new(),
                summary: false,
                output: None,
                notes: None,
                diff: crate::DiffMode::None,
                permission: crate::Permission::Write,
                draft: false,
            },
            Sender::default(),
            None,
            None,
            None,
            1_000,
        );
        h.sent(9, 2_000).unwrap();
        assert!(r.follow(&h));
        assert!(!r.follow(&h), "nothing new");
        h.observe(
            &crate::Seen::Done {
                message: Some("做好了".into()),
            },
            3_000,
            246_000,
        );
        assert!(r.follow(&h));
        let l = &mut r.lanes[1];
        assert_eq!((l.state, l.took), (State::Done, Some(244_000)));
        assert_eq!(l.result.as_deref(), Some("做好了"));
        l.stat = Some(DiffStat {
            files: 3,
            insertions: 80,
            deletions: 4,
        });
        l.tests = Some(Tests {
            passed: 16,
            total: 18,
        });
        r.lanes[0].state = State::Failed;
        r.lanes[0].error = Some("接手的代理結束了".into());
        r.adopted = Some(1);
        assert!(r.finished());
        let table = r.compare();
        assert!(
            table.starts_with("p-2 實作分頁 API　基準 1a2b3c4（main）\n"),
            "{table}"
        );
        assert!(table.contains("✓2  codex   完成"), "{table}");
        assert!(
            table.contains("16/18  3 個檔案 · +80 −4  4 分 4 秒"),
            "{table}"
        );
        assert!(table.contains("1 claude：接手的代理結束了"), "{table}");
    }
}
