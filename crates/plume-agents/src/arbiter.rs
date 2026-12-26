//! 狀態仲裁：協議 > hook > 畫面。
//!
//! 每個來源記著自己最後說的狀態（與說的時刻、狀態最後一次改變的時刻）。優先級高的來源說了算，
//! 除非它**過時**而較低的來源在那之後看到了不一樣的東西：
//!
//! - 任何狀態 90 秒（[`STALE_MS`]）沒有更新：較低來源之後改變的判定接手。例如舊版代理沒有
//!   「中斷」的 hook，按 Esc 之後 hook 一直說「執行中」，畫面看到輸入框就改判空閒。
//! - 「等你」2 秒（[`CONFIRM_MS`]）之後，畫面改判為「執行中」就接手：使用者在終端裡回答了，
//!   代理在工具跑完之前不會再觸發 hook。
//!
//! 較低來源的判定必須是在高來源最後一次上報**之後**改變的，所以畫面一直顯示的舊文字
//! 不會蓋掉新的 hook。「已完成」與「空閒」視為一致（已完成只是還沒被看過的空閒），
//! 已完成只在被看過（[`Arbiter::seen`]）或代理開始新的一輪時改變。
//! 一個來源說「不知道」等於沒有意見。
//!
//! hook 說得出是哪個工具呼叫在等你（[`Waits::Opens`]），可以同時有好幾個（子代理、並行的工具呼叫）：
//! 每個記一筆，編號不變，直到它自己做完或它的代理往下走。狀態顯示其中一個：最新的，
//! 或畫面上的對話框問的那一個（[`Arbiter::show_wait`]）。

use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};

use crate::{
    AgentState, AgentStatus, Ask, BlockReason, Report, Source, Step, TRAIL_LEN, TrailStep, Waits,
};

/// 高優先級的判定多久沒更新就算過時。
pub const STALE_MS: u64 = 90_000;
/// 「等你」多久之後可以被畫面上的「執行中」取代。
pub const CONFIRM_MS: u64 = 2_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Slot {
    state: AgentState,
    reason: Option<BlockReason>,
    detail: Option<String>,
    ask: Option<Ask>,
    /// 最後一次上報（含心跳）。
    at: u64,
    /// 狀態最後一次改變。
    changed: u64,
    /// 這是 [`Arbiter::waits`] 裡的哪一筆：（請求編號、開始等的時刻）。
    wait: Option<(String, u64)>,
}

/// 一個在等你的工具呼叫。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Wait {
    origin: Option<String>,
    reason: BlockReason,
    detail: Option<String>,
    ask: Option<Ask>,
    /// 請求編號。
    id: String,
    since: u64,
    /// 在畫面上看到過它的對話框。
    seen: bool,
}

impl Slot {
    fn same(
        &self,
        state: AgentState,
        reason: Option<BlockReason>,
        detail: &Option<String>,
        ask: &Option<Ask>,
    ) -> bool {
        // 等你的是「哪一個請求」：內容不同就是新的請求（截短的一行一樣、全文不同也是）。
        self.state == state
            && self.reason == reason
            && (state != AgentState::Blocked
                || ((detail.is_none() || &self.detail == detail)
                    && (ask.is_none() || &self.ask == ask)))
    }
}

/// 一個終端的仲裁器。時間一律由呼叫者給（Unix 毫秒），方便測試。
/// 可以存成 JSON：plumed 換成新版時整個帶過去。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Arbiter {
    slots: [Option<Slot>; 3],
    /// hook 說在等你的工具呼叫，顯示的那個在最前面。
    waits: Vec<Wait>,
    status: AgentStatus,
}

fn compatible(a: AgentState, b: AgentState) -> bool {
    use AgentState::*;
    a == b || matches!((a, b), (Done, Idle) | (Idle, Done))
}

/// 較高來源 `hi` 是否該讓給較低來源 `lo`。
fn yields(hi: &Slot, lo: &Slot, now: u64) -> bool {
    if lo.changed <= hi.at || compatible(hi.state, lo.state) {
        return false;
    }
    let age = now.saturating_sub(hi.at);
    age >= STALE_MS
        || (hi.state == AgentState::Blocked && lo.state == AgentState::Working && age >= CONFIRM_MS)
}

impl Arbiter {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn status(&self) -> &AgentStatus {
        &self.status
    }

    /// 套用一則上報；回傳仲裁後的狀態有沒有變。`ids` 用來編等你的請求（全 daemon 共用）。
    pub fn apply(&mut self, source: Source, r: &Report, now: u64, ids: &AtomicU64) -> bool {
        let before = self.status.clone();
        if r.ended {
            // 協議說的作廢了，hook 還在說話：代理沒有走。
            if source == Source::Protocol && self.slots[Source::Hook.index()].is_some() {
                self.slots[Source::Protocol.index()] = None;
            } else {
                self.forget_agent();
            }
        }
        let st = &mut self.status;
        if r.replace {
            st.activity = None;
            st.plan = None;
            // 狀態一樣、內容不一樣，也是新的一則。
            if let Some(s) = &mut self.slots[source.index()]
                && (Some(s.state), s.reason, &s.detail) != (r.state, r.reason, &r.detail)
            {
                s.detail = r.detail.clone();
            }
        }
        if let Some(a) = &r.agent {
            st.agent = Some(a.clone());
        }
        if let Some(s) = &r.agent_session {
            st.agent_session = Some(s.clone());
        }
        if let Some(b) = &r.branch {
            st.branch = Some(b.clone());
        }
        if let Some(c) = &r.cwd {
            st.cwd = Some(c.clone());
        }
        if let Some(a) = &r.activity {
            st.activity = Some(a.clone());
            st.activity_at = now;
        }
        if r.plan.is_some() {
            st.plan = r.plan;
        }
        if r.tests.is_some() {
            st.tests = r.tests;
        }
        if let Some(step) = r.step {
            st.steps = st.steps.saturating_add(1);
            st.activity_at = now;
            st.failures = match step {
                Step::Ok => 0,
                Step::Failed => st.failures.saturating_add(1),
            };
            if st.trail.len() >= TRAIL_LEN {
                st.trail.remove(0);
            }
            st.trail.push(TrailStep {
                at: now,
                failed: step == Step::Failed,
            });
        }

        if source == Source::Hook && r.state.is_some() && self.track(r, now, ids) {
            self.resolve(now, ids);
            return self.status != before;
        }
        let slot = &mut self.slots[source.index()];
        match r.state {
            Some(state) => {
                let reason = match state {
                    AgentState::Blocked => Some(r.reason.unwrap_or(BlockReason::Permission)),
                    _ => None,
                };
                // 已完成還沒被看過：「空閒」不蓋掉它（例如完成 60 秒後代理的閒置通知）。
                let state = match (state, slot.as_ref().map(|s| s.state)) {
                    (AgentState::Idle, Some(AgentState::Done)) => AgentState::Done,
                    _ => state,
                };
                match slot {
                    Some(s) if s.same(state, reason, &r.detail, &r.ask) => {
                        s.at = now;
                        if r.detail.is_some() {
                            s.detail = r.detail.clone();
                        }
                        if r.ask.is_some() {
                            s.ask = r.ask.clone();
                        }
                    }
                    _ => {
                        *slot = Some(Slot {
                            state,
                            reason,
                            detail: r.detail.clone(),
                            ask: r.ask.clone().filter(|_| state == AgentState::Blocked),
                            at: now,
                            changed: now,
                            wait: None,
                        })
                    }
                }
            }
            // 只有資訊、沒有狀態：當作心跳。等你的不算：那可能是別的子代理說的。
            None => {
                if let Some(s) = slot
                    && s.wait.is_none()
                {
                    s.at = now;
                }
            }
        }
        self.resolve(now, ids);
        self.status != before
    }

    /// 記下 hook 說的「誰在等、誰不等了」。還有請求在等時，hook 的判定就是它（回 true）；
    /// 沒有時照一般的規則，狀態說什麼就是什麼。
    fn track(&mut self, r: &Report, now: u64, ids: &AtomicU64) -> bool {
        match &r.waits {
            Some(Waits::Opens) => {
                let known = self
                    .waits
                    .iter()
                    .any(|w| w.origin == r.origin && w.detail == r.detail && w.ask == r.ask);
                if !known {
                    let id = format!("q-{}", ids.fetch_add(1, Ordering::Relaxed));
                    // 前面那個的對話框就在畫面上：新的排在它後面，不搶。
                    let at = usize::from(self.waits.first().is_some_and(|w| w.seen));
                    self.waits.insert(
                        at,
                        Wait {
                            origin: r.origin.clone(),
                            reason: r.reason.unwrap_or(BlockReason::Permission),
                            detail: r.detail.clone(),
                            ask: r.ask.clone(),
                            id,
                            since: now,
                            seen: false,
                        },
                    );
                }
            }
            Some(Waits::Finishes { detail, ask }) => {
                let done = |w: &Wait| w.detail == *detail && w.ask == *ask;
                let i = self
                    .waits
                    .iter()
                    .position(|w| w.origin == r.origin && done(w))
                    .or_else(|| self.waits.iter().position(done));
                if let Some(i) = i {
                    self.waits.remove(i);
                }
            }
            Some(Waits::Clears) => self.waits.retain(|w| w.origin != r.origin),
            Some(Waits::Keeps) => {}
            None => self.waits.clear(),
        }
        self.front_wait(now)
    }

    /// 最前面的那個請求就是 hook 的判定。沒有請求在等時回 false。
    fn front_wait(&mut self, now: u64) -> bool {
        let Some(w) = self.waits.first() else {
            return false;
        };
        let slot = &mut self.slots[Source::Hook.index()];
        // 已經是它了：不更新時刻，畫面在這之後看到的（你在終端裡回答了）才算數。
        if slot
            .as_ref()
            .and_then(|s| s.wait.as_ref())
            .is_none_or(|(id, _)| *id != w.id)
        {
            *slot = Some(Slot {
                state: AgentState::Blocked,
                reason: Some(w.reason),
                detail: w.detail.clone(),
                ask: w.ask.clone(),
                at: now,
                changed: now,
                wait: Some((w.id.clone(), w.since)),
            });
        }
        true
    }

    /// 有幾個請求在等。
    pub fn waiting(&self) -> usize {
        self.waits.len()
    }

    /// 畫面上的對話框問的是哪一個：把它換到前面。`is` 認得出它；都認不出來就不變。
    pub fn show_wait(
        &mut self,
        is: impl Fn(BlockReason, Option<&Ask>) -> bool,
        now: u64,
        ids: &AtomicU64,
    ) -> bool {
        let Some(i) = self.waits.iter().position(|w| is(w.reason, w.ask.as_ref())) else {
            return false;
        };
        let before = self.status.clone();
        let mut w = self.waits.remove(i);
        w.seen = true;
        self.waits.insert(0, w);
        self.front_wait(now);
        self.resolve(now, ids);
        self.status != before
    }

    /// 這個請求還在等的話，等它時的狀態（顯示的可能是別的請求）。
    pub fn request(&self, id: &str) -> Option<AgentStatus> {
        let shown = self.status.request.as_deref() == Some(id);
        if shown && self.status.state == AgentState::Blocked {
            return Some(self.status.clone());
        }
        let w = self.waits.iter().find(|w| w.id == id)?;
        Some(AgentStatus {
            state: AgentState::Blocked,
            reason: Some(w.reason),
            detail: w.detail.clone(),
            ask: w.ask.clone(),
            request: Some(w.id.clone()),
            since: w.since,
            ..self.status.clone()
        })
    }

    /// 這個請求回答了（對話框不見了）：換下一個在等的；沒有了就是允許的那個在執行，
    /// 或（拒絕時）看畫面怎麼說。不必等它的 hook：工具可能要跑很久。
    pub fn answered(&mut self, request: &str, allow: bool, now: u64, ids: &AtomicU64) -> bool {
        let Some(i) = self.waits.iter().position(|w| w.id == request) else {
            return false;
        };
        let before = self.status.clone();
        self.waits.remove(i);
        if !self.front_wait(now) {
            self.slots[Source::Hook.index()] = if allow {
                Some(Slot {
                    state: AgentState::Working,
                    reason: None,
                    detail: None,
                    ask: None,
                    at: now,
                    changed: now,
                    wait: None,
                })
            } else {
                None
            };
        }
        self.resolve(now, ids);
        self.status != before
    }

    /// 畫面來源此刻的判定（沒有、或「不知道」時是 None）。
    pub fn screen_state(&self) -> Option<AgentState> {
        self.slots[Source::Screen.index()]
            .as_ref()
            .map(|s| s.state)
            .filter(|s| *s != AgentState::Unknown)
    }

    /// 時間過去了：重新仲裁（過時的判定讓位）。
    pub fn tick(&mut self, now: u64, ids: &AtomicU64) -> bool {
        let before = self.status.clone();
        self.resolve(now, ids);
        self.status != before
    }

    /// 使用者看過這個終端了：已完成變成空閒。
    pub fn seen(&mut self, now: u64, ids: &AtomicU64) -> bool {
        if self.status.state != AgentState::Done {
            return false;
        }
        for s in self.slots.iter_mut().flatten() {
            if s.state == AgentState::Done {
                s.state = AgentState::Idle;
            }
        }
        self.tick(now, ids)
    }

    /// 代理不在了（結束、或終端回到 shell）：忘掉它上報過的一切，只剩畫面判定。
    pub fn agent_left(&mut self, now: u64, ids: &AtomicU64) -> bool {
        let before = self.status.clone();
        self.forget_agent();
        self.resolve(now, ids);
        self.status != before
    }

    /// 終端重新開始或程式結束：連畫面判定也忘掉。
    pub fn reset(&mut self) -> bool {
        let changed = self.status != AgentStatus::default();
        *self = Self::default();
        changed
    }

    fn forget_agent(&mut self) {
        self.slots[Source::Protocol.index()] = None;
        self.slots[Source::Hook.index()] = None;
        self.waits.clear();
        let st = &mut self.status;
        st.agent = None;
        st.agent_session = None;
        st.branch = None;
        st.cwd = None;
        st.activity = None;
        st.activity_at = 0;
        st.plan = None;
        st.tests = None;
        st.steps = 0;
        st.trail.clear();
        st.failures = 0;
    }

    fn resolve(&mut self, now: u64, ids: &AtomicU64) {
        let mut pick: Option<(Source, &Slot)> = None;
        for src in Source::ALL {
            let Some(s) = &self.slots[src.index()] else {
                continue;
            };
            if s.state == AgentState::Unknown {
                continue;
            }
            pick = match pick {
                None => Some((src, s)),
                Some((_, hi)) if yields(hi, s, now) => Some((src, s)),
                keep => keep,
            };
        }
        let (state, reason, detail, ask, source, wait) = match pick {
            Some((src, s)) => (
                s.state,
                s.reason,
                s.detail.clone(),
                s.ask.clone(),
                Some(src),
                s.wait.clone(),
            ),
            None => (AgentState::Unknown, None, None, None, None, None),
        };
        // 畫面說已經不在等了：記著的請求都是舊的。
        if source == Some(Source::Screen) && state != AgentState::Blocked {
            self.waits.clear();
        }
        let st = &mut self.status;
        let same_request =
            st.state == state && st.reason == reason && st.detail == detail && st.ask == ask;
        if let Some((_, since)) = &wait {
            st.since = *since;
        } else if st.state != state || (state == AgentState::Blocked && !same_request) {
            st.since = now;
        }
        st.request = match (state, wait) {
            (_, Some((id, _))) => Some(id),
            (AgentState::Blocked, None) if same_request && st.request.is_some() => {
                st.request.take()
            }
            (AgentState::Blocked, None) => {
                Some(format!("q-{}", ids.fetch_add(1, Ordering::Relaxed)))
            }
            _ => None,
        };
        st.state = state;
        st.reason = reason;
        st.detail = detail;
        st.ask = ask;
        st.source = source;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use AgentState::*;

    struct T {
        a: Arbiter,
        ids: AtomicU64,
    }

    impl T {
        fn new() -> Self {
            Self {
                a: Arbiter::new(),
                ids: AtomicU64::new(1),
            }
        }
        fn say(&mut self, src: Source, state: AgentState, at: u64) -> &AgentStatus {
            self.a.apply(src, &Report::state(state), at, &self.ids);
            self.a.status()
        }
        fn block(&mut self, src: Source, detail: &str, at: u64) -> &AgentStatus {
            let r = Report {
                state: Some(Blocked),
                detail: Some(detail.into()),
                ..Report::default()
            };
            self.a.apply(src, &r, at, &self.ids);
            self.a.status()
        }
        fn at(&mut self, now: u64) -> AgentState {
            self.a.tick(now, &self.ids);
            self.a.status().state
        }
    }

    use Source::{Hook, Protocol, Screen};

    #[test]
    fn priority_protocol_then_hook_then_screen() {
        let mut t = T::new();
        assert_eq!(t.say(Screen, Idle, 0).state, Idle);
        assert_eq!(t.say(Hook, Working, 10).state, Working);
        assert_eq!(t.a.status().source, Some(Hook));
        assert_eq!(t.say(Protocol, Blocked, 20).state, Blocked);
        // 較低來源在幾秒內說的不算。
        assert_eq!(t.say(Hook, Working, 30).state, Blocked);
        assert_eq!(t.say(Screen, Idle, 40).state, Blocked);
    }

    #[test]
    fn stale_signals_yield_only_to_newer_screen_changes() {
        let mut t = T::new();
        t.say(Screen, Working, 0);
        t.say(Hook, Working, 1_000);
        // 長時間的建置：hook 很久沒說話，畫面一直是執行中 → 仍是執行中。
        assert_eq!(t.at(200_000), Working);
        // 舊版代理按 Esc 沒有 hook：畫面改判空閒，hook 過時了才接手。
        t.say(Screen, Idle, 200_500);
        assert_eq!(t.a.status().state, Idle);
        assert_eq!(t.a.status().source, Some(Screen));

        let mut t = T::new();
        t.say(Hook, Working, 0);
        t.say(Screen, Idle, 5_000);
        assert_eq!(t.at(60_000), Working, "hook 還新鮮");
        assert_eq!(t.at(STALE_MS), Idle, "hook 過時，畫面在它之後改變過");
        // 畫面的判定早於 hook 的最後一次上報：不接手。
        let mut t = T::new();
        t.say(Screen, Idle, 0);
        t.say(Hook, Working, 1_000);
        assert_eq!(t.at(500_000), Working);
    }

    #[test]
    fn answering_in_the_terminal_clears_blocked() {
        let mut t = T::new();
        t.say(Screen, Working, 0);
        let s = t.block(Hook, "Bash · cargo build", 1_000);
        assert_eq!((s.state, s.request.as_deref()), (Blocked, Some("q-1")));
        // 畫面還顯示同一段文字（沒有改變）：維持等你。
        assert_eq!(t.at(30_000), Blocked);
        // 畫面先認出對話框，再看到執行中：使用者按了允許。
        t.block(Screen, "Do you want to proceed?", 1_200);
        assert_eq!(t.say(Screen, Working, 1_500).state, Blocked, "不到 2 秒");
        let mut t2 = T::new();
        t2.block(Hook, "x", 0);
        assert_eq!(t2.say(Screen, Working, 2_500).state, Working);
        assert_eq!(t2.a.status().request, None);
        // 畫面改判空閒不會讓等你提早結束（可能只是認錯了），要等過時。
        let mut t3 = T::new();
        t3.block(Hook, "x", 0);
        assert_eq!(t3.say(Screen, Idle, 3_000).state, Blocked);
    }

    #[test]
    fn each_request_gets_its_own_id() {
        let mut t = T::new();
        assert_eq!(
            t.block(Hook, "Edit a.rs", 0).request.as_deref(),
            Some("q-1")
        );
        // 同一個請求再報一次（例如 6 秒後的通知）：編號不變，since 不變。
        let r = Report {
            state: Some(Blocked),
            ..Report::default()
        };
        t.a.apply(Hook, &r, 6_000, &t.ids);
        assert_eq!(t.a.status().request.as_deref(), Some("q-1"));
        assert_eq!(t.a.status().since, 0);
        assert_eq!(
            t.block(Hook, "Edit b.rs", 7_000).request.as_deref(),
            Some("q-2")
        );
        assert_eq!(t.a.status().since, 7_000);
        t.say(Hook, Working, 8_000);
        assert_eq!(
            t.block(Hook, "Edit b.rs", 9_000).request.as_deref(),
            Some("q-3")
        );
    }

    fn call(origin: Option<&str>, state: AgentState, waits: Waits, cmd: Option<&str>) -> Report {
        Report {
            state: Some(state),
            origin: origin.map(str::to_owned),
            detail: cmd.map(|c| format!("Bash · {c}")),
            ask: cmd.and_then(Ask::command),
            waits: Some(waits),
            ..Report::default()
        }
    }
    fn done(origin: Option<&str>, cmd: &str) -> Report {
        Report {
            step: Some(Step::Ok),
            ..call(
                origin,
                Working,
                Waits::Finishes {
                    detail: Some(format!("Bash · {cmd}")),
                    ask: Ask::command(cmd),
                },
                None,
            )
        }
    }

    #[test]
    fn work_elsewhere_does_not_hide_a_request() {
        let mut t = T::new();
        let mut say = |r: &Report, at: u64| {
            t.a.apply(Hook, r, at, &t.ids);
            let s = t.a.status();
            (s.state, s.request.clone().unwrap_or_default())
        };
        let q = |n: u32| (Blocked, format!("q-{n}"));
        assert_eq!(
            say(&call(Some("a"), Blocked, Waits::Opens, Some("git push")), 0),
            q(1)
        );
        // 別的子代理開始、做完工具、停下來，主代理說做完了：a 還在等。
        assert_eq!(
            say(&call(Some("b"), Working, Waits::Keeps, None), 100),
            q(1)
        );
        assert_eq!(say(&done(Some("b"), "ls"), 200), q(1));
        assert_eq!(
            say(&call(Some("b"), Working, Waits::Clears, None), 300),
            q(1)
        );
        assert_eq!(say(&call(None, Done, Waits::Clears, None), 400), q(1));
        // 6 秒後的通知沒說是什麼：還是同一個。
        assert_eq!(say(&call(None, Blocked, Waits::Keeps, None), 6_000), q(1));
        // 又一個請求；同一個再報一次不算新的。
        assert_eq!(
            say(&call(Some("b"), Blocked, Waits::Opens, Some("rm x")), 7_000),
            q(2)
        );
        assert_eq!(
            say(&call(Some("b"), Blocked, Waits::Opens, Some("rm x")), 7_100),
            q(2)
        );
        assert_eq!(t.a.waiting(), 2);
        // 畫面上問的是 git push：換成它，編號與開始等的時刻都是原來的。
        let push = Ask::command("git push").unwrap();
        assert!(t.a.show_wait(|_, a| a == Some(&push), 7_200, &t.ids));
        assert_eq!(
            (t.a.status().request.as_deref(), t.a.status().since),
            (Some("q-1"), 0)
        );
        assert!(!t.a.show_wait(|_, _| false, 7_300, &t.ids));
        // 它的對話框就在畫面上：再來一個也不搶，但兩個都找得到。
        t.a.apply(
            Hook,
            &call(Some("c"), Blocked, Waits::Opens, Some("make")),
            7_400,
            &t.ids,
        );
        assert_eq!(t.a.status().request.as_deref(), Some("q-1"));
        assert_eq!(t.a.request("q-3").unwrap().ask, Ask::command("make"));
        assert!(t.a.request("q-9").is_none());
        t.a.apply(Hook, &done(Some("c"), "make"), 7_500, &t.ids);
        // 回答了它：換下一個。那個也做完了才是執行中。
        assert!(t.a.answered("q-1", true, 8_000, &t.ids));
        assert_eq!(
            (t.a.status().request.as_deref(), t.a.status().since),
            (Some("q-2"), 7_000)
        );
        t.a.apply(Hook, &done(Some("b"), "rm x"), 9_000, &t.ids);
        assert_eq!((t.a.status().state, t.a.waiting()), (Working, 0));
        assert!(!t.a.answered("q-2", true, 9_100, &t.ids));
    }

    #[test]
    fn requests_end_with_the_turn_the_agent_or_on_the_screen() {
        let ask = || call(None, Blocked, Waits::Opens, Some("git push"));
        // 使用者送出新的指示、按了 Esc（沒有說明關係的狀態）：都不等了。
        let mut t = T::new();
        t.a.apply(Hook, &ask(), 0, &t.ids);
        assert_eq!(t.say(Hook, Working, 10).state, Working);
        assert_eq!(t.a.waiting(), 0);
        // 代理自己往下走了。
        t.a.apply(Hook, &ask(), 20, &t.ids);
        t.a.apply(Hook, &call(None, Done, Waits::Clears, None), 30, &t.ids);
        assert_eq!(t.a.status().state, Done);
        // 在終端裡回答了：畫面看到執行中。別的 hook 說話不會讓它變回等你。
        t.a.apply(Hook, &ask(), 40, &t.ids);
        t.say(Screen, Working, 1_000);
        t.a.apply(
            Hook,
            &call(Some("b"), Working, Waits::Keeps, None),
            1_500,
            &t.ids,
        );
        assert_eq!(t.at(2_100), Working);
        assert_eq!(t.a.waiting(), 0);
        t.a.apply(
            Hook,
            &call(Some("b"), Working, Waits::Keeps, None),
            2_200,
            &t.ids,
        );
        assert_eq!(t.a.status().source, Some(Hook));
        // 拒絕了最後一個：看畫面怎麼說。
        t.a.apply(Hook, &ask(), 3_000, &t.ids);
        t.say(Screen, Idle, 3_100);
        let id = t.a.status().request.clone().unwrap();
        assert!(t.a.answered(&id, false, 3_200, &t.ids));
        assert_eq!(
            (t.a.status().state, t.a.status().source),
            (Idle, Some(Screen))
        );
    }

    #[test]
    fn done_stays_until_seen() {
        let mut t = T::new();
        t.say(Hook, Working, 0);
        assert_eq!(t.say(Hook, Done, 1_000).state, Done);
        // 60 秒後的閒置通知、畫面上的輸入框：都不蓋掉已完成。
        assert_eq!(t.say(Hook, Idle, 61_000).state, Done);
        assert_eq!(t.say(Screen, Idle, 62_000).state, Done);
        assert_eq!(t.at(1_000_000), Done);
        assert!(t.a.seen(1_000_001, &t.ids));
        assert_eq!(t.a.status().state, Idle);
        assert!(!t.a.seen(1_000_002, &t.ids));
        // 新的一輪。
        assert_eq!(t.say(Hook, Working, 1_000_003).state, Working);
    }

    #[test]
    fn info_merges_and_agent_left_forgets_it() {
        let mut t = T::new();
        t.say(Screen, Idle, 0);
        let r = Report {
            state: Some(Working),
            agent: Some("claude".into()),
            agent_session: Some("abc".into()),
            activity: Some("正在執行 cargo test".into()),
            plan: Some(crate::Progress { done: 1, total: 3 }),
            step: Some(Step::Failed),
            ..Report::default()
        };
        t.a.apply(Hook, &r, 10, &t.ids);
        let fail = Report {
            step: Some(Step::Failed),
            ..Report::default()
        };
        t.a.apply(Hook, &fail, 20, &t.ids);
        let s = t.a.status().clone();
        assert_eq!(s.agent.as_deref(), Some("claude"));
        assert_eq!((s.steps, s.failures, s.activity_at), (2, 2, 20));
        assert_eq!(s.plan.map(|p| p.to_string()).as_deref(), Some("1/3"));
        let ok = Report {
            step: Some(Step::Ok),
            ..Report::default()
        };
        t.a.apply(Hook, &ok, 30, &t.ids);
        assert_eq!(t.a.status().failures, 0);
        let trail: Vec<(u64, bool)> =
            t.a.status()
                .trail
                .iter()
                .map(|s| (s.at, s.failed))
                .collect();
        assert_eq!(trail, [(10, true), (20, true), (30, false)]);
        // 代理結束（SessionEnd 或回到 shell）：只剩畫面判定。
        let end = Report {
            ended: true,
            ..Report::default()
        };
        assert!(t.a.apply(Hook, &end, 40, &t.ids));
        let s = t.a.status();
        assert_eq!(
            (s.state, s.source, s.agent.as_deref(), s.steps),
            (Idle, Some(Screen), None, 0)
        );
        assert!(s.trail.is_empty());
        assert!(t.a.reset());
        assert!(t.a.status().is_unknown());
    }

    #[test]
    fn the_trail_keeps_the_latest_steps() {
        let mut t = T::new();
        let ok = Report {
            step: Some(Step::Ok),
            ..Report::default()
        };
        for i in 0..100 {
            t.a.apply(Hook, &ok, i, &t.ids);
        }
        let trail = &t.a.status().trail;
        assert_eq!(trail.len(), TRAIL_LEN);
        assert_eq!(
            (trail[0].at, trail.last().unwrap().at),
            (100 - TRAIL_LEN as u64, 99)
        );
    }

    #[test]
    fn unknown_is_no_opinion() {
        let mut t = T::new();
        t.say(Hook, Working, 0);
        assert_eq!(t.say(Screen, Unknown, 200_000).state, Working);
        let mut t = T::new();
        assert_eq!(t.say(Screen, Unknown, 0).state, Unknown);
        assert_eq!(t.a.status().source, None);
    }
}
