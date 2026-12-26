//! 廣播（M4-07）：同一句話貼給幾個終端裡的代理並按 Enter。
//!
//! - 收件者：指名的終端，或和發的人同一個專案（同一個倉庫，含它的 worktree）裡有代理的終端，
//!   明說了才送到其他專案（可以只限某個代理）；不送給發的人自己。
//! - 不送：沒有代理的終端（貼進 shell 會被當成命令執行）、在等你回答的代理（貼上會回答對話框）、
//!   已經結束或待續的終端。在工作的代理照送：Claude Code 與 Codex 會把它排在這一輪之後。
//! - 人呼叫時 CLI 先用 `dry_run` 列出收件者確認；每次真的送出都寫進審計日誌。

use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Result, bail};
use plume_agents::AgentState;
use plume_i18n::t;
use plume_ipc::{BroadcastSpec, Delivery, Response};

use super::handoff::{paste_bytes, submit_delay};
use super::{Entry, State, now_ms};

/// 廣播的一句話最多幾個字元。
const MAX_TEXT: usize = 8000;

impl State {
    /// 終端在哪個專案：倉庫共用的 `.git`（各個 worktree 相同），不在倉庫裡時是它的資料夾。
    fn project_of(&self, e: &Entry) -> Option<PathBuf> {
        let dir = self.session_dir(e)?;
        Some(match self.repos.find(&dir) {
            Some(r) => r.common_dir().to_path_buf(),
            None => dir,
        })
    }

    /// 廣播（阻塞：貼上後等一下再按 Enter）。
    pub(super) fn broadcast(self: &Arc<Self>, spec: BroadcastSpec) -> Result<Response> {
        let text = spec.text.trim();
        // 只看收件者（GUI 在寫內容之前就列出來）時可以還沒有內容。
        if text.is_empty() && !spec.dry_run {
            bail!(t!("tutti-need-text"));
        }
        if text.chars().count() > MAX_TEXT {
            bail!(t!("d-tutti-too-long", n = MAX_TEXT));
        }
        let all = spec.to.is_empty();
        let ids: Vec<u64> = if all {
            let mut ids: Vec<u64> = self.sessions.lock().unwrap().keys().copied().collect();
            ids.sort_unstable();
            ids
        } else {
            spec.to.clone()
        };
        // 同時開著幾個專案時，「等 main rebase 完」不該貼給另一個專案的代理。
        let here = spec
            .from
            .filter(|_| all && !spec.everywhere)
            .and_then(|id| self.entry(id).ok())
            .and_then(|e| self.project_of(&e));
        let mut deliveries = Vec::new();
        let mut targets = Vec::new();
        for id in ids {
            if Some(id) == spec.from {
                continue;
            }
            let e = match self.entry(id) {
                Ok(e) => e,
                Err(_) if all => continue,
                Err(_) => bail!(t!("d-no-terminal", id = id)),
            };
            let status = e.agent.lock().unwrap().arbiter.status().clone();
            let other_agent = spec
                .agent
                .as_deref()
                .is_some_and(|a| status.agent.as_deref() != Some(a));
            // 「所有的」只列出有代理（而且是指定的那個代理）的終端。
            if all && (status.agent.is_none() || other_agent) {
                continue;
            }
            if let Some(here) = &here
                && self.project_of(&e).as_ref() != Some(here)
            {
                continue;
            }
            let st = e.session.status();
            let reason = if st.pending {
                Some(t!("d-skip-pending"))
            } else if st.exit_code.is_some() {
                Some(t!("d-skip-ended"))
            } else if status.agent.is_none() {
                Some(t!("d-skip-no-agent"))
            } else if other_agent {
                Some(t!(
                    "d-skip-other-agent",
                    agent = spec.agent.as_deref().unwrap_or_default()
                ))
            } else if status.state == AgentState::Blocked {
                Some(t!("d-skip-blocked"))
            } else if e.typing() {
                Some(t!("d-skip-typing"))
            } else {
                None
            };
            if reason.is_none() {
                targets.push(e);
            }
            deliveries.push(Delivery {
                session: id,
                agent: status.agent.clone(),
                state: status.state,
                send: reason.is_none(),
                reason,
            });
        }
        if spec.dry_run || targets.is_empty() {
            return Ok(Response::Broadcast { deliveries });
        }
        let from = spec.from.map(|id| {
            let agent = self
                .entry(id)
                .ok()
                .and_then(|e| e.agent.lock().unwrap().arbiter.status().agent.clone());
            match agent {
                Some(a) => t!("route-from-agent", id = id, agent = a),
                None => t!("route-terminal", id = id),
            }
        });
        let message = match &from {
            Some(f) => format!("[{} · {f}] {text}", t!("d-tutti-tag")),
            None => format!("[{}] {text}", t!("d-tutti-tag")),
        };
        let bytes = paste_bytes(&message);
        for e in &targets {
            e.input(bytes.clone());
        }
        std::thread::sleep(submit_delay(bytes.len()));
        for e in &targets {
            e.input(b"\r".to_vec());
        }
        let clipped: String = text.chars().take(2000).collect();
        self.audit(&serde_json::json!({
            "at": now_ms(),
            "action": "broadcast",
            "from": spec.from,
            "text": clipped,
            "sent": deliveries.iter().filter(|d| d.send).map(|d| d.session).collect::<Vec<_>>(),
            "skipped": deliveries
                .iter()
                .filter(|d| !d.send)
                .map(|d| serde_json::json!({ "session": d.session, "reason": d.reason }))
                .collect::<Vec<_>>(),
        }));
        log::info!(
            "廣播：送給 {} 個終端",
            deliveries.iter().filter(|d| d.send).count()
        );
        Ok(Response::Broadcast { deliveries })
    }
}
