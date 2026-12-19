//! 首次啟動引導（M5-02）：詳情欄的「開始」分頁，不擋終端。
//!
//! 四步，每一步看實際的狀態打勾（不是按過按鈕就算）：
//! 1. 讓 Plume 認得代理（hook）——找到的代理都認得了；
//! 2. 選一個專案——是 git 倉庫（交接會帶上變更；不是也能交接）；
//! 3. 並排打開兩個代理——有兩個終端裡偵測到代理；
//! 4. 第一次交接——有一張交接做完了。
//!
//! 都完成就記下看過了（下次不再出現）並寫出用了多久；M5 的驗收是 5 分鐘內。

use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{AnyElement, App, FontWeight, SharedString, Window, div, prelude::*, px};
use plume_agents::hooks::Agent;
use plume_i18n::t;
use plume_kit::plume_theme::{UiTokens, fonts};
use plume_kit::{QuietButton, color};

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
        }
    }

    pub fn set_project(&mut self, project: PathBuf) {
        self.git = crate::setup::in_git_repo(&project);
        self.project = project;
    }

    /// 四步都完成了（專案不一定要是倉庫）。
    pub fn complete(&self, f: &Facts) -> bool {
        self.agents_ready() && f.agents_running >= 2 && f.handoff_done
    }

    /// 第一步：至少找到一個代理，找到的都認得了。
    pub fn agents_ready(&self) -> bool {
        self.setup.as_ref().is_some_and(|s| {
            s.agents.iter().any(|a| a.exe.is_some())
                && s.agents
                    .iter()
                    .filter(|a| a.exe.is_some())
                    .all(|a| a.ready())
        })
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
    let circle = div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(22.0))
        .rounded_full()
        .text_size(px(12.0))
        .font_weight(FontWeight::SEMIBOLD)
        .map(|d| match mark {
            Mark::Done => d
                .bg(color(c.voice_a))
                .text_color(color(c.surface_card))
                .child("✓"),
            Mark::Current => d
                .border_2()
                .border_color(color(c.voice_a))
                .text_color(color(c.voice_a))
                .child(n.to_string()),
            Mark::Later => d
                .border_1()
                .border_color(color(c.line_strong))
                .text_color(color(c.ink_soft))
                .child(n.to_string()),
        });
    div()
        .flex()
        .gap(px(12.0))
        .child(
            div()
                .flex()
                .flex_col()
                .items_center()
                .flex_none()
                .child(circle)
                .when(!last, |d| {
                    d.child(
                        div()
                            .w(px(1.0))
                            .flex_1()
                            .min_h(px(12.0))
                            .my(px(4.0))
                            .bg(color(if mark == Mark::Done {
                                c.voice_a_sky
                            } else {
                                c.line_hair
                            })),
                    )
                }),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .gap(px(6.0))
                .pt(px(2.0))
                .pb(px(if last { 0.0 } else { 18.0 }))
                .child(
                    div()
                        .text_size(px(13.0))
                        .font_weight(if mark == Mark::Current {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::MEDIUM
                        })
                        .text_color(color(match mark {
                            Mark::Done => c.ink_muted,
                            Mark::Current => c.ink_body,
                            Mark::Later => c.ink_muted,
                        }))
                        .child(title),
                )
                .child(body),
        )
        .into_any_element()
}

fn text(t: &UiTokens, s: impl Into<SharedString>) -> gpui::Div {
    div()
        .text_size(px(12.5))
        .line_height(px(18.0))
        .text_color(color(t.color.ink_soft))
        .child(s.into())
}

/// 等寬的小塊：路徑、命令。
fn chip(t: &UiTokens, s: impl Into<SharedString>) -> gpui::Div {
    div()
        .flex_none()
        .max_w_full()
        .px(px(7.0))
        .py(px(3.0))
        .rounded(px(5.0))
        .bg(color(t.color.surface_mist))
        .font_family(fonts::MONO)
        .text_size(px(11.0))
        .text_color(color(t.color.ink_body))
        .overflow_hidden()
        .text_ellipsis()
        .whitespace_nowrap()
        .child(s.into())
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
    let done = [
        g.agents_ready(),
        g.git,
        f.agents_running >= 2,
        f.handoff_done,
    ];
    // 現在要做的：第一個沒完成的（第二步不是倉庫也能往下走，所以跳過它）。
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
    let button = |id: &'static str, label: String, act: Act, enabled: bool, i: usize| {
        let on = on.clone();
        let b = QuietButton::new(id, label)
            .small()
            .disabled(!enabled || g.busy)
            .on_click(move |_, w, cx| on(act, w, cx));
        if Some(i) == current && enabled {
            b.primary()
        } else {
            b
        }
    };

    // 一、代理
    let agents: AnyElement = match &g.setup {
        None => text(t, t!("checking")).into_any_element(),
        Some(s) => div()
            .flex()
            .flex_col()
            .rounded(px(8.0))
            .border_1()
            .border_color(color(c.line_hair))
            .children(s.agents.iter().enumerate().map(|(k, a)| {
                let state: AnyElement = match (&a.exe, &a.status) {
                    (None, _) => div()
                        .flex()
                        .flex_col()
                        .items_end()
                        .gap(px(3.0))
                        .child(text(t, t!("not-found")))
                        .into_any_element(),
                    (Some(_), _) if a.ready() => div()
                        .text_size(px(12.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(color(c.voice_a))
                        .child(format!("✓ {}", t!("agent-known")))
                        .into_any_element(),
                    (Some(_), Err(e)) => div()
                        .text_size(px(12.0))
                        .text_color(color(c.state_error))
                        .child(e.clone())
                        .into_any_element(),
                    (Some(_), Ok(_)) => button(
                        match a.agent {
                            Agent::Claude => "welcome-claude",
                            Agent::Codex => "welcome-codex",
                        },
                        t!("welcome-integrate"),
                        Act::Integrate(a.agent),
                        true,
                        0,
                    )
                    .into_any_element(),
                };
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .px(px(10.0))
                    .py(px(7.0))
                    .when(k > 0, |d| d.border_t_1().border_color(color(c.line_hair)))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .min_h(px(24.0))
                            .child(
                                div()
                                    .flex_1()
                                    .text_size(px(13.0))
                                    .text_color(color(c.ink_body))
                                    .child(a.label),
                            )
                            .child(state),
                    )
                    .when(a.exe.is_none(), |d| d.child(chip(t, a.install_hint())))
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
        if g.git { Mark::Done } else { Mark::Later },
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
                        chip(t, crate::workbench::tilde(&g.project))
                            .flex_shrink(1.0)
                            .min_w_0(),
                    )
                    .child({
                        let on = on.clone();
                        QuietButton::new("welcome-folder", t!("welcome-change-folder"))
                            .small()
                            .ghost()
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
            .when(f.agents_running < 2, |d| {
                d.child(button(
                    "welcome-open",
                    t!("welcome-open"),
                    Act::OpenAgents,
                    !pair.is_empty(),
                    2,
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
                    3,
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
            .p(px(12.0))
            .rounded(px(8.0))
            .bg(color(c.voice_a_wash))
            .child(
                div()
                    .text_size(px(13.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(color(c.voice_a))
                    .child(t!("welcome-finished", time = minutes(d))),
            )
            .child(text(t, t!("welcome-next")))
            .child(div().flex().child({
                let on = on.clone();
                QuietButton::new("welcome-close", t!("welcome-close"))
                    .small()
                    .on_click(move |_, w, cx| on(Act::Close, w, cx))
            }))
            .into_any_element(),
        None => div().into_any_element(),
    };
    let finished = done.iter().filter(|d| **d).count();

    div()
        .id("welcome")
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .gap(px(18.0))
        .px(px(18.0))
        .pt(px(18.0))
        .pb(px(16.0))
        .overflow_y_scroll()
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(
                    div()
                        .flex()
                        .items_baseline()
                        .child(plume_kit::title(t, t!("welcome-title"), 15.0))
                        .child(
                            div()
                                .ml_auto()
                                .text_size(px(12.0))
                                .text_color(color(c.ink_soft))
                                .child(format!("{finished} / 4")),
                        ),
                )
                .child(text(t, t!("welcome-subtitle")))
                .child(
                    div()
                        .flex()
                        .gap(px(4.0))
                        .mt(px(4.0))
                        .children(done.iter().map(|d| {
                            div().flex_1().h(px(3.0)).rounded(px(2.0)).bg(color(if *d {
                                c.voice_a
                            } else {
                                c.surface_mist
                            }))
                        })),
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
            div()
                .flex()
                .gap(px(8.0))
                .px(px(10.0))
                .py(px(8.0))
                .rounded(px(8.0))
                .bg(color(c.surface_glass))
                .text_size(px(12.0))
                .line_height(px(17.0))
                .text_color(color(if err { c.state_error } else { c.ink_muted }))
                .child(
                    div()
                        .flex_none()
                        .text_color(color(if err { c.state_error } else { c.voice_a }))
                        .child(if err { "!" } else { "✓" }),
                )
                .child(div().flex_1().min_w_0().child(tilde_in(&n)))
        }))
        .when(g.finished.is_none(), |d| {
            d.child(div().flex().child({
                let on = on.clone();
                QuietButton::new("welcome-skip", t!("welcome-skip"))
                    .small()
                    .ghost()
                    .on_click(move |_, w, cx| on(Act::Close, w, cx))
            }))
        })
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
        // 兩個都裝了，Claude 還沒認得：第一步沒完成；打開 Claude 與 Codex。
        let g = guide(vec![
            agent(Agent::Claude, true, false),
            agent(Agent::Codex, true, true),
        ]);
        assert!(!g.agents_ready());
        assert_eq!(
            g.pair().iter().map(|a| a.command).collect::<Vec<_>>(),
            ["claude", "codex"]
        );
        assert_eq!(minutes(Duration::from_secs(192)), "3 分 12 秒");
        // 完成：認得、兩個代理在跑、交接做完。
        let facts = |agents_running, handoff_done| Facts {
            agents_running,
            handoff_done,
        };
        let g = guide(vec![
            agent(Agent::Claude, true, true),
            agent(Agent::Codex, true, true),
        ]);
        assert!(!g.complete(&facts(1, true)));
        assert!(!g.complete(&facts(2, false)));
        assert!(g.complete(&facts(2, true)));
    }
}
