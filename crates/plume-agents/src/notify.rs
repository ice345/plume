//! 通知策略（M3-06）：哪些狀態變化要通知、什麼時候送。
//!
//! - 「等你」（新的請求）立即通知，不進合併。
//! - 完成、出錯：2.4 秒內發生的合併成一則（從第一個開始算）。
//! - 同一個請求不重複通知；離開等你之後再進來、換了請求才再通知。
//! - 代理在工作中、等你時不見了（崩潰、被中斷、終端結束）：和完成、出錯一起合併通知。
//!   正常做完（完成、閒著）之後離開不通知。
//!
//! 只有邏輯：送到哪裡（通知中心、Dock）、視窗在前景時要不要送，由呼叫者決定。

use std::collections::HashMap;

use plume_i18n::{Arg, t, tr};

use crate::{AgentState, AgentStatus, BlockReason};

/// 合併視窗。
pub const COALESCE_MS: u64 = 2400;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub title: String,
    pub body: String,
    /// 等你：立即送，Dock 圖示也要跳。
    pub urgent: bool,
    /// 點通知要前往的終端（合併的通知是第一個）。
    pub session: u64,
}

/// `observe` 之後要做的事。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Next {
    Nothing,
    /// 立即送出。
    Now(Notice),
    /// 在這個時刻（Unix 毫秒）呼叫 `flush`。
    FlushAt(u64),
}

#[derive(Debug, Default)]
struct Known {
    state: AgentState,
    request: Option<String>,
    agent: Option<String>,
}

#[derive(Debug, Default)]
pub struct Policy {
    known: HashMap<u64, Known>,
    /// 等著合併的：(終端, 一句話)。
    pending: Vec<(u64, String)>,
    since: Option<u64>,
}

fn name(s: &AgentStatus) -> String {
    s.agent.clone().unwrap_or_else(|| t!("n-agent"))
}

impl Policy {
    /// 一個終端的代理狀態變了（`status` 是仲裁後的新狀態）。
    pub fn observe(&mut self, session: u64, status: &AgentStatus, now: u64) -> Next {
        let k = self.known.entry(session).or_default();
        let was = std::mem::replace(
            k,
            Known {
                state: status.state,
                request: status.request.clone(),
                agent: status.agent.clone(),
            },
        );
        if status.agent.is_none()
            && let Some(agent) = &was.agent
            && matches!(was.state, AgentState::Working | AgentState::Blocked)
        {
            return self.coalesce(session, t!("n-exited-working", agent = agent), now);
        }
        match status.state {
            AgentState::Blocked
                if was.request != status.request || was.state != AgentState::Blocked =>
            {
                let key = match status.reason {
                    Some(BlockReason::Question) => "n-question",
                    Some(BlockReason::Login) => "n-login",
                    _ => "n-permission",
                };
                Next::Now(Notice {
                    title: tr(key, &[("agent", Arg::from(name(status)))]),
                    body: status.detail.clone().unwrap_or_default(),
                    urgent: true,
                    session,
                })
            }
            AgentState::Done | AgentState::Errored if was.state != status.state => {
                let line = match status.state {
                    AgentState::Done => t!("n-done", agent = name(status)),
                    _ => match &status.detail {
                        Some(d) => t!("n-errored-detail", agent = name(status), detail = d),
                        None => t!("n-errored", agent = name(status)),
                    },
                };
                self.coalesce(session, line, now)
            }
            _ => Next::Nothing,
        }
    }

    fn coalesce(&mut self, session: u64, line: String, now: u64) -> Next {
        // 同一個終端在視窗裡只留最新的一句。
        self.pending.retain(|(s, _)| *s != session);
        self.pending.push((session, line));
        let since = *self.since.get_or_insert(now);
        Next::FlushAt(since + COALESCE_MS)
    }

    /// 合併視窗到了：送出合併後的一則（沒有東西或還沒到時間是 None）。
    pub fn flush(&mut self, now: u64) -> Option<Notice> {
        let since = self.since?;
        if now < since + COALESCE_MS {
            return None;
        }
        self.since = None;
        let pending = std::mem::take(&mut self.pending);
        let (session, _) = *pending.first()?;
        Some(match pending.as_slice() {
            [(_, one)] => Notice {
                title: one.clone(),
                body: String::new(),
                urgent: false,
                session,
            },
            many => Notice {
                title: t!("n-many", n = many.len()),
                body: many
                    .iter()
                    .map(|(_, l)| l.as_str())
                    .collect::<Vec<_>>()
                    .join(" · "),
                urgent: false,
                session,
            },
        })
    }

    /// 終端關閉了。
    pub fn forget(&mut self, session: u64) {
        self.known.remove(&session);
        self.pending.retain(|(s, _)| *s != session);
        if self.pending.is_empty() {
            self.since = None;
        }
    }

    /// 在等你的終端數（Dock 徽章）。
    pub fn waiting(&self) -> usize {
        self.known
            .values()
            .filter(|k| k.state == AgentState::Blocked)
            .count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st(
        agent: &str,
        state: AgentState,
        request: Option<&str>,
        detail: Option<&str>,
    ) -> AgentStatus {
        AgentStatus {
            agent: Some(agent.into()),
            state,
            reason: (state == AgentState::Blocked).then_some(BlockReason::Permission),
            request: request.map(Into::into),
            detail: detail.map(Into::into),
            ..AgentStatus::default()
        }
    }

    #[test]
    fn blocked_is_immediate_and_not_repeated() {
        let mut p = Policy::default();
        let b = st(
            "claude",
            AgentState::Blocked,
            Some("q-1"),
            Some("Bash · rm -rf build"),
        );
        let Next::Now(n) = p.observe(1, &b, 0) else {
            panic!("blocked should notify now")
        };
        assert_eq!(n.title, "claude 要你允許");
        assert_eq!(n.body, "Bash · rm -rf build");
        assert!(n.urgent);
        assert_eq!(p.waiting(), 1);
        // 同一個請求再報一次（活動更新等）：不再通知。
        assert_eq!(p.observe(1, &b, 100), Next::Nothing);
        // 換了請求：通知。
        let b2 = st("claude", AgentState::Blocked, Some("q-2"), None);
        assert!(matches!(p.observe(1, &b2, 200), Next::Now(_)));
        // 回答了、之後又被同一個請求編號擋住（不會發生，但不能漏）：離開過就再通知。
        p.observe(1, &st("claude", AgentState::Working, None, None), 300);
        assert_eq!(p.waiting(), 0);
        assert!(matches!(p.observe(1, &b2, 400), Next::Now(_)));
    }

    #[test]
    fn done_and_errors_coalesce_for_2_4_seconds() {
        let mut p = Policy::default();
        assert_eq!(
            p.observe(1, &st("claude", AgentState::Done, None, None), 1000),
            Next::FlushAt(3400)
        );
        // 視窗內的第二個：時刻不變（從第一個開始算）。
        assert_eq!(
            p.observe(
                2,
                &st("codex", AgentState::Errored, None, Some("測試失敗")),
                2000
            ),
            Next::FlushAt(3400)
        );
        assert_eq!(p.flush(3000), None);
        let n = p.flush(3400).unwrap();
        assert_eq!(n.title, "2 個終端有新狀態");
        assert_eq!(n.body, "claude 完成了 · codex 出錯了：測試失敗");
        assert!(!n.urgent);
        assert_eq!(n.session, 1);
        assert_eq!(p.flush(9999), None);
        // 下一個視窗重新開始；只有一個時標題就是那一句。
        p.observe(1, &st("claude", AgentState::Working, None, None), 5000);
        assert_eq!(
            p.observe(1, &st("claude", AgentState::Done, None, None), 6000),
            Next::FlushAt(8400)
        );
        assert_eq!(p.flush(8400).unwrap().title, "claude 完成了");
        // 已經是完成：再報一次不算。
        assert_eq!(
            p.observe(1, &st("claude", AgentState::Done, None, None), 9000),
            Next::Nothing
        );
    }

    #[test]
    fn agents_that_vanish_mid_work_are_reported() {
        let mut p = Policy::default();
        let gone = AgentStatus::default();
        // 工作中不見了（崩潰、被中斷）：通知。
        p.observe(1, &st("claude", AgentState::Working, None, None), 0);
        assert_eq!(p.observe(1, &gone, 100), Next::FlushAt(2500));
        assert_eq!(p.flush(2500).unwrap().title, "claude 在工作中結束了");
        // 等你時不見了：也通知；徽章跟著少一個。
        p.observe(
            2,
            &st("codex", AgentState::Blocked, Some("q-1"), None),
            3000,
        );
        assert_eq!(p.waiting(), 1);
        assert!(matches!(p.observe(2, &gone, 3100), Next::FlushAt(_)));
        assert_eq!(p.waiting(), 0);
        assert_eq!(p.flush(9000).unwrap().title, "codex 在工作中結束了");
        // 做完、閒著之後離開：不通知。
        p.observe(3, &st("claude", AgentState::Done, None, None), 10_000);
        p.flush(20_000);
        assert_eq!(p.observe(3, &gone, 20_100), Next::Nothing);
        p.observe(4, &st("codex", AgentState::Idle, None, None), 20_000);
        assert_eq!(p.observe(4, &gone, 20_100), Next::Nothing);
        // 沒有代理的終端一直沒有代理：不通知。
        assert_eq!(p.observe(5, &gone, 20_200), Next::Nothing);
        assert_eq!(p.observe(5, &gone, 20_300), Next::Nothing);
    }

    #[test]
    fn closed_terminals_are_forgotten() {
        let mut p = Policy::default();
        p.observe(1, &st("claude", AgentState::Blocked, Some("q-1"), None), 0);
        p.observe(2, &st("codex", AgentState::Done, None, None), 0);
        p.forget(1);
        p.forget(2);
        assert_eq!(p.waiting(), 0);
        assert_eq!(p.flush(10_000), None);
    }
}
