//! 首次啟動引導（M5-02）：右欄的「開始」，不擋終端。
//!
//! 四步，每一步看實際的狀態打勾（不是按過按鈕就算）；打了就留著，之後關掉代理也不會退回去：
//! 1. 讓 Plume 認得代理（hook）——至少認得一個；
//! 2. 選一個專案——是 git 倉庫（交接會帶上變更；不是也能交接）；
//! 3. 並排打開兩個代理——有兩個終端裡偵測到代理；
//! 4. 第一次交接——有一張交接做完了。
//!
//! 都完成就記下看過了（下次不再出現）並寫出用了多久；M5 的驗收是 5 分鐘內。

use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{AnyElement, App, SharedString, Window, div, prelude::*, px};
use plume_agents::hooks::Agent;
use plume_i18n::t;
use plume_kit::plume_theme::UiTokens;
use plume_kit::{Button, color, form, mincho};

use crate::setup::Setup;

/// 引導的狀態。
pub struct Guide {
    /// None：還在檢查。
    pub setup: Option<Setup>,
    pub project: PathBuf,
    /// 專案在 git 倉庫裡（換資料夾時算一次）。
    pub git: bool,
    /// 引導開始前最大的交接 ID：之前的交接不算第一次交接。
    pub first_handoff: u64,
    pub started: Instant,
    /// 四步都完成時用了多久。
    pub finished: Option<Duration>,
    pub busy: bool,
    pub note: Option<(SharedString, bool)>,
    /// 打了勾的步驟。
    done: [bool; 4],
}

impl Guide {
    pub fn new(project: PathBuf, first_handoff: u64) -> Self {
        Self {
            setup: None,
            git: crate::setup::in_git_repo(&project),
            project,
            first_handoff,
            started: Instant::now(),
            finished: None,
            busy: false,
            note: None,
            done: [false; 4],
        }
    }

    pub fn set_project(&mut self, project: PathBuf) {
        self.git = crate::setup::in_git_repo(&project);
        self.project = project;
    }

    /// 照現在看到的打勾；有新的回 true。選專案不一定要是倉庫：往下走了就算選好了。
    pub fn update(&mut self, f: &Facts) -> bool {
        let running = f.agents_running >= 2;
        let now = [
            self.agents_ready(),
            self.git || running || f.handoff_done,
            running,
            f.handoff_done,
        ];
        let before = self.done;
        for (d, n) in self.done.iter_mut().zip(now) {
            *d |= n;
        }
        self.done != before
    }

    /// 四步都打勾了。
    pub fn complete(&self) -> bool {
        self.done.iter().all(|d| *d)
    }

    /// 第一步：至少有一個代理裝了、Plume 也認得。
    pub fn agents_ready(&self) -> bool {
        self.setup
            .as_ref()
            .is_some_and(|s| s.agents.iter().any(|a| a.exe.is_some() && a.ready()))
    }

    /// 要並排打開的兩個代理：Claude Code 與 Codex；只裝了一個就開兩個它。
    pub fn pair(&self) -> Vec<&crate::setup::AgentSetup> {
        let Some(s) = &self.setup else {
            return Vec::new();
        };
        let found: Vec<_> = s.agents.iter().filter(|a| a.exe.is_some()).collect();
        match found.as_slice() {
            [] => Vec::new(),
            [one] => vec![*one, *one],
            many => many[..2].to_vec(),
        }
    }
}

/// 從 Workbench 看到的事實。
pub struct Facts {
    /// 偵測到代理的終端數。
    pub agents_running: usize,
    /// 引導開始後有交接做完了。
    pub handoff_done: bool,
}

/// 引導裡的按鈕。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    Integrate(Agent),
    Folder,
    OpenAgents,
    Review,
    Close,
}

pub type OnAct = Rc<dyn Fn(Act, &mut Window, &mut App)>;

fn minutes(d: Duration) -> String {
    let s = d.as_secs();
    if s < 60 {
        t!("duration-s", s = s)
    } else {
        t!("duration-ms", m = s / 60, s = s % 60)
    }
}

/// 一步的狀態。
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mark {
    Done,
    /// 第一個還沒完成的：現在要做的。
    Current,
    Later,
}

/// 一步：左邊是圓圈（完成時打勾）與連到下一步的細線，右邊是標題與內容。
/// 完成的一步收成一行摘要。
fn step(
    t: &UiTokens,
    n: usize,
    title: String,
    mark: Mark,
    last: bool,
    body: AnyElement,
) -> AnyElement {
    let c = t.color;
    // 做完：實心圓打勾；現在：藍色的環；之後：淡的環。裡面是第幾步。
    let circle = match mark {
        Mark::Done => plume_kit::ring(t, true, true).size(px(22.0)),
        _ => {
            let now = mark == Mark::Current;
            div()
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(px(22.0))
                .rounded_full()
                .border_1()
                .border_color(color(if now { c.voice_a } else { c.line_control }))
                .child(
                    plume_kit::numeral(t, n.to_string(), 12.0).text_color(color(if now {
                        c.voice_a
                    } else {
                        c.ink_soft
                    })),
                )
        }
    };
    div()
        .flex()
        .gap(px(14.0))
        .child(circle)
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .gap(px(8.0))
                .pb(px(if last { 0.0 } else { 24.0 }))
                .child(
                    mincho(
                        title,
                        15.0,
                        0.1,
                        if mark == Mark::Later {
                            c.ink_muted
                        } else {
                            c.voice_a
                        },
                    )
                    .line_height(px(22.0)),
                )
                .child(body),
        )
        .into_any_element()
}

fn text(t: &UiTokens, s: impl Into<SharedString>) -> gpui::Div {
    form::note(t, s)
}

/// 路徑、命令：等寬字，太長就截斷。
fn path(t: &UiTokens, s: impl Into<SharedString>) -> gpui::Div {
    plume_kit::mono(t, s).max_w_full()
}

/// 把文字裡的家目錄換成 ~（引導的提示裡會出現設定檔的路徑）。
fn tilde_in(s: &str) -> String {
    match std::env::var("HOME") {
        Ok(home) if home.len() > 1 => s.replace(&format!("{home}/"), "~/"),
        _ => s.to_string(),
    }
}

pub fn render(
    g: &Guide,
    f: &Facts,
    review_keys: Option<String>,
    t: &UiTokens,
    on: OnAct,
) -> AnyElement {
    let c = t.color;
    let done = g.done;
    // 現在要做的：第一個沒打勾的（第二步不是倉庫也能往下走，所以跳過它）。
    let current = [0, 2, 3].into_iter().find(|&i| !done[i]);
    let mark = |i: usize| {
        if done[i] {
            Mark::Done
        } else if Some(i) == current {
            Mark::Current
        } else {
            Mark::Later
        }
    };
    let button = |id: &'static str, label: String, act: Act, enabled: bool| {
        let on = on.clone();
        Button::new(id, label)
            .small()
            .disabled(!enabled || g.busy)
            .on_click(move |_, w, cx| on(act, w, cx))
    };

    // 一、代理
    let agents: AnyElement = match &g.setup {
        None => text(t, t!("checking")).into_any_element(),
        Some(s) => div()
            .flex()
            .flex_col()
            .border_t_1()
            .border_color(color(c.line_control))
            .children(s.agents.iter().map(|a| {
                let state: AnyElement = match (&a.exe, &a.status) {
                    (None, _) => div()
                        .flex()
                        .flex_col()
                        .items_end()
                        .gap(px(3.0))
                        .child(text(t, t!("not-found")))
                        .into_any_element(),
                    (Some(_), _) if a.ready() => text(t, format!("✓ {}", t!("agent-known")))
                        .text_color(color(c.voice_a))
                        .into_any_element(),
                    (Some(_), Err(e)) => text(t, e.clone())
                        .text_color(color(c.state_error))
                        .into_any_element(),
                    (Some(_), Ok(_)) => button(
                        match a.agent {
                            Agent::Claude => "welcome-claude",
                            Agent::Codex => "welcome-codex",
                        },
                        t!("welcome-integrate"),
                        Act::Integrate(a.agent),
                        true,
                    )
                    .into_any_element(),
                };
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .py(px(8.0))
                    .border_b_1()
                    .border_color(plume_kit::hair(t))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .min_h(px(24.0))
                            .child(
                                div()
                                    .flex_1()
                                    .text_size(px(14.0))
                                    .text_color(color(c.ink_body))
                                    .child(a.label),
                            )
                            .child(state),
                    )
                    .when(a.exe.is_none(), |d| d.child(path(t, a.install_hint())))
            }))
            .into_any_element(),
    };
    let s1 = step(
        t,
        1,
        t!("welcome-step-agents"),
        mark(0),
        false,
        div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .when(!done[0], |d| d.child(text(t, t!("welcome-agents-why"))))
            .child(agents)
            .into_any_element(),
    );

    // 二、專案
    let s2 = step(
        t,
        2,
        t!("welcome-step-project"),
        mark(1),
        false,
        div()
            .flex()
            .flex_col()
            .items_start()
            .gap(px(6.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .max_w_full()
                    .child(
                        path(t, crate::workbench::tilde(&g.project))
                            .flex_shrink(1.0)
                            .min_w_0(),
                    )
                    .child({
                        let on = on.clone();
                        Button::new("welcome-folder", t!("welcome-change-folder"))
                            .small()
                            .quiet()
                            .disabled(g.busy)
                            .on_click(move |_, w, cx| on(Act::Folder, w, cx))
                    }),
            )
            .child(text(
                t,
                if g.git {
                    t!("welcome-git")
                } else {
                    t!("welcome-not-git")
                },
            ))
            .into_any_element(),
    );

    // 三、兩個代理
    let pair = g.pair();
    let names = match pair.as_slice() {
        [a, b] if a.agent == b.agent => t!("welcome-two-same", agent = a.label),
        [a, b] => t!("welcome-two", a = a.label, b = b.label),
        _ => t!("welcome-two-agents"),
    };
    let s3 = step(
        t,
        3,
        t!("welcome-step-open"),
        mark(2),
        false,
        div()
            .flex()
            .flex_col()
            .items_start()
            .gap(px(8.0))
            .child(text(
                t,
                if done[2] {
                    t!("welcome-both-running")
                } else {
                    t!("welcome-open-how", names = names)
                },
            ))
            // 打開了就不再顯示（再按一次會多開兩個）。
            .when(!done[2], |d| {
                d.child(button(
                    "welcome-open",
                    t!("welcome-open"),
                    Act::OpenAgents,
                    !pair.is_empty(),
                ))
            })
            .into_any_element(),
    );

    // 四、交接
    let s4 = step(
        t,
        4,
        t!("welcome-step-handoff"),
        mark(3),
        true,
        div()
            .flex()
            .flex_col()
            .items_start()
            .gap(px(8.0))
            .child(text(
                t,
                if done[3] {
                    t!("welcome-handoff-done")
                } else {
                    t!("welcome-handoff-how")
                },
            ))
            .when(!done[3], |d| {
                d.child(button(
                    "welcome-review",
                    t!("cmd-review"),
                    Act::Review,
                    f.agents_running >= 2,
                ))
                .child(text(
                    t,
                    match &review_keys {
                        Some(k) => t!("welcome-own-handoff-keys", keys = k),
                        None => t!("welcome-own-handoff"),
                    },
                ))
            })
            .into_any_element(),
    );

    let finish: AnyElement = match g.finished {
        Some(d) => div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(mincho(
                t!("welcome-finished", time = minutes(d)),
                15.0,
                0.1,
                c.voice_a,
            ))
            .child(text(t, t!("welcome-next")))
            .child(div().flex().child({
                let on = on.clone();
                Button::new("welcome-close", t!("welcome-close"))
                    .small()
                    .on_click(move |_, w, cx| on(Act::Close, w, cx))
            }))
            .into_any_element(),
        None => div().into_any_element(),
    };
    let finished = done.iter().filter(|d| **d).count();
    let ratio = finished as f32 / done.len() as f32;

    div()
        .id("welcome")
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .gap(px(24.0))
        .pb(px(16.0))
        .overflow_y_scroll()
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(
                    div()
                        .flex()
                        .items_start()
                        .gap(px(16.0))
                        .child(text(t, t!("welcome-subtitle")).flex_1().min_w_0())
                        // 放在最上面：不想看的人不必捲到底才找得到。
                        .when(g.finished.is_none(), |d| {
                            let on = on.clone();
                            d.child(
                                Button::new("welcome-skip", t!("welcome-skip"))
                                    .small()
                                    .quiet()
                                    .on_click(move |_, w, cx| on(Act::Close, w, cx)),
                            )
                        }),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(14.0))
                        .child(
                            plume_kit::two_lines(
                                t,
                                SharedString::from(format!("welcome-two-{finished}")),
                                ratio,
                                ratio,
                            )
                            .flex_1(),
                        )
                        .child(plume_kit::numeral(
                            t,
                            format!("{finished} / {}", done.len()),
                            13.0,
                        )),
                ),
        )
        // 完成了：放在最上面（不必捲動就看得到）。
        .when(g.finished.is_some(), |d| d.child(finish))
        .child(
            div()
                .flex()
                .flex_col()
                .child(s1)
                .child(s2)
                .child(s3)
                .child(s4),
        )
        .children(g.note.clone().map(|(n, err)| {
            text(t, tilde_in(&n)).text_color(color(if err { c.state_error } else { c.voice_a }))
        }))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::setup::{AgentSetup, CliLink};
    use plume_agents::integrate::Status;

    fn agent(agent: Agent, found: bool, current: bool) -> AgentSetup {
        AgentSetup {
            agent,
            command: if agent == Agent::Claude {
                "claude"
            } else {
                "codex"
            },
            label: if agent == Agent::Claude {
                "Claude Code"
            } else {
                "Codex"
            },
            exe: found.then(|| PathBuf::from("/bin/x")),
            on_path: true,
            status: Ok(Status {
                hooks: if current { 9 } else { 0 },
                skill: current,
                current,
            }),
        }
    }

    fn guide(agents: Vec<AgentSetup>) -> Guide {
        let mut g = Guide::new(PathBuf::from("/tmp"), 0);
        g.setup = Some(Setup {
            plume: PathBuf::from("/bin/plume"),
            agents,
            cli: CliLink::Manual(String::new()),
        });
        g
    }

    #[test]
    fn steps_follow_the_real_state() {
        // 什麼都沒裝：第一步沒完成，沒有可以打開的代理。
        let g = guide(vec![
            agent(Agent::Claude, false, false),
            agent(Agent::Codex, false, false),
        ]);
        assert!(!g.agents_ready());
        assert!(g.pair().is_empty());
        // 只裝了 Codex、認得了：第一步完成，並排打開兩個 Codex。
        let g = guide(vec![
            agent(Agent::Claude, false, false),
            agent(Agent::Codex, true, true),
        ]);
        assert!(g.agents_ready());
        assert_eq!(
            g.pair().iter().map(|a| a.command).collect::<Vec<_>>(),
            ["codex", "codex"]
        );
        // 兩個都裝了，都還沒認得：第一步沒完成；打開 Claude 與 Codex。
        let g = guide(vec![
            agent(Agent::Claude, true, false),
            agent(Agent::Codex, true, false),
        ]);
        assert!(!g.agents_ready());
        assert_eq!(
            g.pair().iter().map(|a| a.command).collect::<Vec<_>>(),
            ["claude", "codex"]
        );
        assert_eq!(minutes(Duration::from_secs(192)), "3 分 12 秒");
        // 兩個都裝了、只認得一個：可以往下走。
        assert!(
            guide(vec![
                agent(Agent::Claude, true, false),
                agent(Agent::Codex, true, true),
            ])
            .agents_ready()
        );
        // 完成：認得、兩個代理在跑、交接做完。打過的勾留著：做完交接時代理可能已經關了。
        let facts = |agents_running, handoff_done| Facts {
            agents_running,
            handoff_done,
        };
        let mut g = guide(vec![
            agent(Agent::Claude, true, true),
            agent(Agent::Codex, true, true),
        ]);
        g.git = false;
        assert!(g.update(&facts(1, false)));
        assert_eq!(g.done, [true, false, false, false]);
        assert!(g.update(&facts(2, false)));
        assert_eq!(g.done, [true, true, true, false]);
        assert!(!g.update(&facts(0, false)) && !g.complete());
        assert!(g.update(&facts(1, true)) && g.complete());
    }
}
