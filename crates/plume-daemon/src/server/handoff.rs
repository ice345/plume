//! 交接（M4-03）：開單、去重、等接手者空下來再送、依接手者的狀態推進、寫回結果、存檔。
//!
//! - 交給開著的終端：接手的代理空閒、做完或出錯（停在輸入框）時，把全文用 bracketed paste
//!   貼進它的輸入框，再按 Enter。它在忙（執行中、等你）、已經在接另一張交接、或你正在那裡打字時
//!   繼續排隊，交接單上寫著在等什麼（[`Hold`]）。
//! - 交給新代理：在交出者的工作目錄開一個終端，用檢測清單的 `start`（唯讀時加上 `readonly`）
//!   經登入 shell 啟動它（代理結束後回到 shell），全文是第一個指示。過了一陣子那裡還是只有 shell
//!   （沒裝）就失敗。
//! - 接手者的狀態（仲裁後）推進交接單：開始工作 → 進行中；完成 → 完成，它最後的回覆
//!   （Stop hook 的 `last_assistant_message`）是結果；出錯、被中斷、結束 → 失敗。
//!   代理上報的「空閒」不算中斷（Codex 的 SessionStart 在第一個指示之後才到）；只看得到畫面
//!   （沒有 hook）時，畫面空閒一陣子（預設 20 秒）還沒回報結果才算失敗，原因用畫面上的錯誤訊息。
//! - daemon 重新啟動時，沒結束的交接標成失敗（會話換了，可以重試）；草稿留著。
//!   換成新版（[`super::handover`]）不算：代理一直在跑，交接接著走。

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use anyhow::{Result, anyhow, bail};
use plume_agents::{AgentState, AgentStatus, Source};
use plume_handoff::{
    DiffMode, Handoff, Hold, Permission, Seen, Sender, Spec, State as Step, Target,
};
use plume_i18n::t;
use plume_ipc::{Event, HandoffAction, Response, SpawnRequest};

use super::{Entry, OpenedFor, SHELLS, State, now_ms, sh_quote};

/// 貼上 `len` 個位元組到按 Enter 之間等多久：代理的輸入框要先收完貼上的內容，
/// 附了完整 diff 的交接單比一句話久。
pub(super) fn submit_delay(len: usize) -> Duration {
    Duration::from_millis(300 + (len as u64 / 100).min(2700))
}

/// 這個 daemon 的交接單。
#[derive(Default)]
pub(super) struct Book {
    map: BTreeMap<u64, Handoff>,
    /// 下一張的 ID（從資料庫的最大值加一開始）。
    next: u64,
}

impl Book {
    fn next_id(&self) -> u64 {
        self.next.max(1)
    }

    /// 交接單裡記著的最大的會話 ID（沒有是 0）。
    pub(super) fn last_session(&self) -> u64 {
        self.map
            .values()
            .flat_map(|h| {
                let to = match h.to {
                    Target::Terminal { session } => Some(session),
                    Target::New { .. } => None,
                };
                [Some(h.from.session), h.to_session, to]
            })
            .flatten()
            .max()
            .unwrap_or(0)
    }

    pub(super) fn has_queued(&self) -> bool {
        self.map.values().any(|h| h.state == Step::Queued)
    }

    pub(super) fn get(&self, id: u64) -> Option<&Handoff> {
        self.map.get(&id)
    }

    /// 用下一個 ID 開一張、放進簿子（並行執行的 lane）。
    pub(super) fn insert_new(&mut self, f: impl FnOnce(u64) -> Handoff) -> Handoff {
        let id = self.next_id();
        self.next = id + 1;
        let h = f(id);
        self.map.insert(id, h.clone());
        h
    }
}

fn state_name(s: Step) -> &'static str {
    match s {
        Step::Draft => "draft",
        Step::Queued => "queued",
        Step::Sent => "sent",
        Step::Running => "running",
        Step::Done => "done",
        Step::Failed => "failed",
        Step::Cancelled => "cancelled",
    }
}

/// 貼進終端的文字：拿掉控制字元（ESC 會提早結束 bracketed paste），換行照真的終端送 CR。
pub(super) fn paste_bytes(text: &str) -> Vec<u8> {
    let body: String = text
        .chars()
        .filter_map(|c| match c {
            '\n' => Some('\r'),
            '\t' => Some('\t'),
            c if c.is_control() => None,
            c => Some(c),
        })
        .collect();
    let mut out = b"\x1b[200~".to_vec();
    out.extend_from_slice(body.as_bytes());
    out.extend_from_slice(b"\x1b[201~");
    out
}

impl State {
    /// daemon 啟動時讀回交接單。沒結束的（排隊、已送出、進行中）被這次重啟打斷了：標成失敗。
    /// 換成新版時（`kept`）終端裡的代理都還在跑，交接單照舊。
    pub(super) fn load_handoffs(&self, kept: bool) {
        let Some((rows, last)) = self.read_store("讀取交接", |s| {
            Ok((s.handoffs(self.workspace)?, s.last_handoff_id()?))
        }) else {
            return;
        };
        let now = now_ms();
        let mut failed = Vec::new();
        {
            let mut book = self.handoffs.lock().unwrap();
            book.next = last.max(0) as u64 + 1;
            for (id, body) in rows {
                match serde_json::from_str::<Handoff>(&body) {
                    Ok(mut h) => {
                        if !kept && h.fail(t!("d-handoff-restarted"), now) {
                            failed.push(h.clone());
                        }
                        book.map.insert(h.id, h);
                    }
                    Err(e) => log::warn!("交接 h-{id} 讀不出來：{e}"),
                }
            }
        }
        for h in failed {
            self.save_handoff(&h);
        }
    }

    fn save_handoff(&self, h: &Handoff) {
        match serde_json::to_string(h) {
            Ok(body) => {
                self.with_store("記下交接", |s| {
                    s.save_handoff(self.workspace, h.id as i64, state_name(h.state), &body)
                });
            }
            Err(e) => log::warn!("交接 {} 存不下來：{e}", h.label()),
        }
    }

    /// 存下來、告訴客戶端；它是並行執行的 lane 時，並行執行跟著改。
    pub(super) fn announce(&self, h: &Handoff) {
        if self.stopping.load(Ordering::Relaxed) {
            return;
        }
        self.save_handoff(h);
        log::info!(
            "交接 {}：{}{}",
            h.label(),
            h.state.name(),
            h.error
                .as_deref()
                .map(|e| format!("（{e}）"))
                .unwrap_or_default()
        );
        let _ = self.events.send(Event::Handoff {
            handoff: Box::new(h.clone()),
        });
        self.run_follow(h);
    }

    /// 改一張交接單；`f` 回傳 true（有改）才存檔、通知。
    fn update_handoff(&self, id: u64, f: impl FnOnce(&mut Handoff) -> bool) {
        let h = {
            let mut book = self.handoffs.lock().unwrap();
            let Some(h) = book.map.get_mut(&id) else {
                return;
            };
            if !f(h) {
                return;
            }
            h.clone()
        };
        self.announce(&h);
    }

    /// 依要求組出交接單（阻塞：跑 git）。不放進簿子。
    fn build_handoff(&self, id: u64, spec: &Spec) -> Result<Handoff> {
        if spec.task.trim().is_empty() {
            bail!(t!("err-need-task"));
        }
        let from = self.entry(spec.from)?;
        match &spec.to {
            Target::Terminal { session } => {
                if *session == spec.from {
                    bail!(t!("d-not-to-self"));
                }
                let to = self.entry(*session)?;
                if to.agent.lock().unwrap().arbiter.status().agent.is_none() {
                    bail!(t!("d-no-agent-in", id = *session));
                }
            }
            Target::New { agent } => {
                let startable = self
                    .detector
                    .manifest(agent)
                    .is_some_and(|m| m.start("", false).is_some());
                if !startable {
                    bail!(t!("d-unknown-agent", agent = agent));
                }
            }
        }
        let (agent, summary) = {
            let a = from.agent.lock().unwrap();
            (a.arbiter.status().agent.clone(), a.last_message.clone())
        };
        let cwd = self.session_dir(&from);
        let worktree = match cwd.as_deref().and_then(|d| self.repos.find(d)) {
            Some(repo) => {
                let ch = repo.changes()?;
                Some(plume_handoff::Worktree {
                    root: repo.root().to_path_buf(),
                    branch: ch.head.branch.clone(),
                    head: ch.head.sha.clone(),
                    stat: ch.stat(),
                    files: ch.files,
                })
            }
            None => None,
        };
        let sender = Sender {
            session: spec.from,
            terminal: from.terminal,
            agent,
        };
        Ok(Handoff::new(
            id,
            spec,
            sender,
            cwd,
            worktree,
            summary,
            now_ms(),
        ))
    }

    /// 開一張交接單（阻塞）。已經有同樣的在進行就回那一張。
    pub(super) fn handoff_create(self: &Arc<Self>, spec: Spec) -> Result<Response> {
        let id = self.handoffs.lock().unwrap().next_id();
        let mut h = self.build_handoff(id, &spec)?;
        {
            let mut book = self.handoffs.lock().unwrap();
            if !spec.draft
                && let Some(d) = h.duplicate(book.map.values())
            {
                return Ok(Response::Handoff {
                    handoff: Box::new(book.map[&d].clone()),
                    duplicate: true,
                });
            }
            // 跑 git 的時候別的交接可能用掉了這個 ID。
            h.id = book.next_id();
            book.next = h.id + 1;
            book.map.insert(h.id, h.clone());
        }
        self.announce(&h);
        self.kick();
        Ok(Response::Handoff {
            handoff: Box::new(h),
            duplicate: false,
        })
    }

    /// 接手者會收到的全文（阻塞）。
    pub(super) fn handoff_preview(&self, spec: Spec) -> Result<Response> {
        let id = self.handoffs.lock().unwrap().next_id();
        let h = self.build_handoff(id, &spec)?;
        let diff = self.handoff_diff(&h);
        Ok(Response::Preview {
            text: h.prompt(diff.as_deref()),
        })
    }

    pub(super) fn handoff_list(&self) -> Response {
        Response::Handoffs {
            handoffs: self
                .handoffs
                .lock()
                .unwrap()
                .map
                .values()
                .cloned()
                .collect(),
        }
    }

    pub(super) fn handoff_act(
        self: &Arc<Self>,
        id: u64,
        action: HandoffAction,
    ) -> Result<Response> {
        let now = now_ms();
        let h = {
            let mut book = self.handoffs.lock().unwrap();
            let mut h = book
                .map
                .get(&id)
                .cloned()
                .ok_or_else(|| anyhow!(t!("d-no-handoff", id = id)))?;
            match action {
                HandoffAction::Cancel => h.cancel(now)?,
                HandoffAction::Send | HandoffAction::Retry => {
                    match (action, h.state) {
                        (HandoffAction::Send, Step::Draft) => {}
                        (HandoffAction::Retry, Step::Failed | Step::Cancelled) => {}
                        (HandoffAction::Send, _) => {
                            bail!(t!("d-not-draft", label = h.label()))
                        }
                        _ => bail!(t!(
                            "d-cant-retry",
                            label = h.label(),
                            state = h.state.name()
                        )),
                    }
                    if let Some(d) = h.duplicate(book.map.values()) {
                        return Ok(Response::Handoff {
                            handoff: Box::new(book.map[&d].clone()),
                            duplicate: true,
                        });
                    }
                    h.queue(now)?;
                }
            }
            book.map.insert(id, h.clone());
            h
        };
        self.announce(&h);
        if h.state == Step::Queued {
            self.kick();
        }
        Ok(Response::Handoff {
            handoff: Box::new(h),
            duplicate: false,
        })
    }

    /// 在背景送出排隊中的交接。
    pub(super) fn kick(self: &Arc<Self>) {
        let (state, work) = (self.clone(), self.work());
        tokio::task::spawn_blocking(move || {
            let _work = work;
            state.dispatch()
        });
    }

    /// 把排隊中的交接送出去（阻塞：可能跑 git、等貼上完成）。同時只有一個在送。
    fn dispatch(self: &Arc<Self>) {
        if self.dispatching.swap(true, Ordering::AcqRel) {
            return;
        }
        let queued: Vec<u64> = {
            let book = self.handoffs.lock().unwrap();
            book.map
                .values()
                .filter(|h| h.state == Step::Queued)
                .map(|h| h.id)
                .collect()
        };
        for id in queued {
            // 正要換成新版：剩下的由它送。
            if self.leaving() {
                break;
            }
            if let Err(e) = self.send_handoff(id) {
                self.update_handoff(id, |h| h.fail(format!("{e:#}"), now_ms()));
            }
        }
        self.dispatching.store(false, Ordering::Release);
    }

    /// 完整的 diff（只有要帶的時候）。
    fn handoff_diff(&self, h: &Handoff) -> Option<String> {
        if h.context.diff != DiffMode::Full {
            return None;
        }
        let root = &h.worktree.as_ref()?.root;
        // 拿不到時接手的代理要知道：不然它會以為清單上的檔案沒什麼好看的。
        Some(
            self.repos
                .find(root)?
                .patch()
                .unwrap_or_else(|e| t!("p-diff-failed", e = format!("{e:#}"))),
        )
    }

    /// 送出一張排隊中的交接。接手者在忙就留著（Ok）；送不出去是 Err（交接失敗）。
    fn send_handoff(self: &Arc<Self>, id: u64) -> Result<()> {
        let Some(h) = self.handoffs.lock().unwrap().map.get(&id).cloned() else {
            return Ok(());
        };
        if h.state != Step::Queued {
            return Ok(());
        }
        match &h.to {
            Target::Terminal { session } => self.paste_handoff(&h, *session),
            Target::New { agent } => self.start_handoff(&h, agent),
        }
    }

    /// 交接送出時記進審計日誌（每一次送出：重試也記）。
    fn audit_handoff(&self, h: &Handoff, to: u64) {
        let task: String = h.task.chars().take(2000).collect();
        self.audit(&serde_json::json!({
            "at": now_ms(),
            "action": "handoff",
            "handoff": format!("h-{}", h.id),
            "attempt": h.attempt,
            "from": h.from.session,
            "to": to,
            "agent": match &h.to {
                Target::New { agent } => Some(agent.as_str()),
                Target::Terminal { .. } => None,
            },
            "permission": h.permission,
            "task": task,
        }));
    }

    fn paste_handoff(&self, h: &Handoff, session: u64) -> Result<()> {
        let e = self
            .entry(session)
            .map_err(|_| anyhow!(t!("d-receiver-gone", id = session)))?;
        let st = e.session.status();
        if st.pending || st.exit_code.is_some() {
            bail!(t!("d-receiver-ended", id = session));
        }
        let status = e.agent.lock().unwrap().arbiter.status().clone();
        if status.agent.is_none() {
            bail!(t!("d-receiver-no-agent", id = session));
        }
        let wait = |hold: Hold| {
            self.update_handoff(h.id, |x| x.wait_for(hold, now_ms()));
            Ok(())
        };
        match status.state {
            AgentState::Working => return wait(Hold::Busy),
            AgentState::Blocked => return wait(Hold::Blocked),
            _ => {}
        }
        // 一次只接一張：前一張還沒結束就等。
        let busy = self.handoffs.lock().unwrap().map.values().any(|o| {
            o.id != h.id
                && o.to_session == Some(session)
                && matches!(o.state, Step::Sent | Step::Running)
        });
        if busy {
            return wait(Hold::Earlier);
        }
        // 你在那裡打到一半：貼上會和它黏在一起送出去。
        if e.typing() {
            return wait(Hold::Typing);
        }
        let text = h.prompt(self.handoff_diff(h).as_deref());
        // 先記成已送出（之後的狀態才算數），再貼上；這之間被取消就不送。
        let mut sent = false;
        self.update_handoff(h.id, |x| {
            sent = x.state == Step::Queued && x.sent(session, now_ms()).is_ok();
            sent
        });
        if !sent {
            return Ok(());
        }
        self.audit_handoff(h, session);
        let bytes = paste_bytes(&text);
        let wait = submit_delay(bytes.len());
        e.input(bytes);
        std::thread::sleep(wait);
        e.input(b"\r".to_vec());
        Ok(())
    }

    fn start_handoff(self: &Arc<Self>, h: &Handoff, agent: &str) -> Result<()> {
        let m = self
            .detector
            .manifest(agent)
            .ok_or_else(|| anyhow!(t!("d-unknown-agent", agent = agent)))?;
        let text = h.prompt(self.handoff_diff(h).as_deref());
        let mut argv = m
            .start(&text, h.permission == Permission::ReadOnly)
            .ok_or_else(|| anyhow!(t!("d-unknown-agent", agent = agent)))?;
        if let Some(bin) = self.agent_commands.get(agent) {
            argv[0] = bin.clone();
        }
        // 和交出者的終端用同一種 shell（它不是 shell 時用登入 shell）；代理結束後回到 shell。
        let from = self.entry(h.from.session).ok();
        let shell = from
            .as_ref()
            .and_then(|e| e.launch.program.clone())
            .filter(|p| {
                std::path::Path::new(p)
                    .file_name()
                    .is_some_and(|n| SHELLS.contains(&n.to_string_lossy().as_ref()))
            })
            .unwrap_or_else(|| std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".into()));
        let cmd = argv
            .iter()
            .map(|a| sh_quote(a))
            .collect::<Vec<_>>()
            .join(" ");
        let size = from.as_ref().map(|e| e.session.status().size);
        if self
            .handoffs
            .lock()
            .unwrap()
            .map
            .get(&h.id)
            .map(|x| x.state)
            != Some(Step::Queued)
        {
            return Ok(());
        }
        let req = SpawnRequest {
            args: vec![
                "-l".into(),
                "-c".into(),
                format!("{cmd}; exec {} -l", sh_quote(&shell)),
            ],
            program: Some(shell),
            cwd: h.cwd.clone().filter(|d| d.is_dir()),
            cols: size.map_or(100, |s| s.cols),
            rows: size.map_or(30, |s| s.rows),
            ..Default::default()
        };
        let session = self.spawn_for(
            req,
            Some(OpenedFor {
                from: h.from.session,
                run: h.run.as_ref().map(|r| r.id),
            }),
        )?;
        self.audit_handoff(h, session);
        self.update_handoff(h.id, |x| x.sent(session, now_ms()).is_ok());
        Ok(())
    }

    /// 接手者的代理狀態變了：推進送給它的交接。
    pub(super) fn observe_handoffs(&self, id: u64, e: &Entry, status: &AgentStatus) {
        let seen = match status.state {
            AgentState::Unknown if status.agent.is_none() => Seen::Gone,
            AgentState::Unknown => return,
            // 代理自己說停下了這一輪（Interrupt hook 帶著原因）。
            AgentState::Idle
                if matches!(status.source, Some(Source::Hook | Source::Protocol))
                    && status.detail.is_some() =>
            {
                Seen::Stopped {
                    detail: status.detail.clone(),
                }
            }
            AgentState::Idle => Seen::Idle,
            AgentState::Working => Seen::Working,
            AgentState::Blocked => Seen::Waiting,
            AgentState::Done => Seen::Done {
                message: e.agent.lock().unwrap().last_message.clone(),
            },
            AgentState::Errored => Seen::Error {
                detail: status.detail.clone(),
            },
        };
        let now = now_ms();
        let changed: Vec<Handoff> = {
            let mut book = self.handoffs.lock().unwrap();
            book.map
                .values_mut()
                .filter(|h| {
                    h.to_session == Some(id) && matches!(h.state, Step::Sent | Step::Running)
                })
                .filter_map(|h| h.observe(&seen, status.since, now).then(|| h.clone()))
                .collect()
        };
        for h in changed {
            self.announce(&h);
        }
    }

    /// 送給新代理的交接，過了一陣子終端裡只有 shell：代理沒有啟動起來（沒裝、一開就結束了）。
    pub(super) fn fail_unstarted(&self) {
        let sent: Vec<(u64, u64, String)> = {
            let now = now_ms();
            let book = self.handoffs.lock().unwrap();
            book.map
                .values()
                .filter(|h| h.state == Step::Sent)
                .filter(|h| {
                    h.sent_at
                        .is_some_and(|t| now.saturating_sub(t) >= self.stall.as_millis() as u64)
                })
                .filter_map(|h| match &h.to {
                    Target::New { agent } => Some((h.id, h.to_session?, agent.clone())),
                    Target::Terminal { .. } => None,
                })
                .collect()
        };
        for (id, session, agent) in sent {
            let Ok(e) = self.entry(session) else { continue };
            let st = e.session.status();
            let shell = st.pid.is_some() && st.foreground == st.pid;
            let known = e.agent.lock().unwrap().arbiter.status().agent.is_some();
            if shell && !known {
                self.update_handoff(id, |h| {
                    h.state == Step::Sent
                        && h.fail(t!("d-agent-not-started", agent = agent), now_ms())
                });
            }
        }
    }

    /// 進行中、接手者只看得到畫面而且畫面空閒了一陣子的交接（交接 ID、接手的終端）。
    pub(super) fn stalled_handoffs(&self) -> Vec<(u64, u64)> {
        let running: Vec<(u64, u64)> = self
            .handoffs
            .lock()
            .unwrap()
            .map
            .values()
            .filter(|h| h.state == Step::Running)
            .filter_map(|h| Some((h.id, h.to_session?)))
            .collect();
        let now = now_ms();
        let stall = self.stall.as_millis() as u64;
        running
            .into_iter()
            .filter(|&(_, session)| {
                self.entry(session).is_ok_and(|e| {
                    let a = e.agent.lock().unwrap();
                    let st = a.arbiter.status();
                    st.state == AgentState::Idle
                        && st.source == Some(Source::Screen)
                        && now.saturating_sub(st.since) >= stall
                })
            })
            .collect()
    }

    /// 停住的交接失敗，原因是畫面上最後的錯誤訊息（阻塞：要看畫面）。
    pub(super) fn fail_stalled(&self, stalled: Vec<(u64, u64)>) {
        for (id, session) in stalled {
            let Ok(e) = self.entry(session) else { continue };
            let agent = e.agent.lock().unwrap().arbiter.status().agent.clone();
            let error = agent
                .as_deref()
                .and_then(|a| self.detector.manifest(a))
                .and_then(|m| {
                    let (text, _) = e.session.screen_text(Duration::from_millis(500))?;
                    m.error_in(&text)
                });
            let message = match (error, agent) {
                (Some(err), _) => t!("d-receiver-stopped-err", e = err),
                (None, Some(a)) => t!("d-receiver-stopped-hooks", agent = a),
                (None, None) => t!("d-receiver-stopped"),
            };
            self.update_handoff(id, |h| {
                h.state == Step::Running && h.fail(message, now_ms())
            });
        }
    }

    /// 接手的終端結束了（不是 daemon 結束時）：送給它、或排隊要給它的交接失敗。
    pub(super) fn handoff_target_gone(&self, id: u64) {
        let now = now_ms();
        let failed: Vec<Handoff> = {
            let mut book = self.handoffs.lock().unwrap();
            book.map
                .values_mut()
                .filter(|h| {
                    h.to_session == Some(id) && h.state.active()
                        || h.state == Step::Queued && h.to == Target::Terminal { session: id }
                })
                .filter_map(|h| h.fail(t!("d-receiver-exited"), now).then(|| h.clone()))
                .collect()
        };
        for h in failed {
            self.announce(&h);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pasted_text_cannot_end_the_paste_early() {
        assert_eq!(
            paste_bytes("a\nb\x1b[201~c\td\x07"),
            b"\x1b[200~a\rb[201~c\td\x1b[201~"
        );
    }
}
