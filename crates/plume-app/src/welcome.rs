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

use gpui::{AnyElement, App, SharedString, Window, div, prelude::*, px};
use plume_agents::hooks::Agent;
use plume_kit::plume_theme::{UiTokens, fonts};
use plume_kit::{QuietButton, color, heading, numeral};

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
        format!("{s} 秒")
    } else {
        format!("{} 分 {} 秒", s / 60, s % 60)
    }
}

/// 一步：序號（完成時是勾）、標題、內容。
fn step(
    t: &UiTokens,
    n: &'static str,
    title: &'static str,
    done: bool,
    body: impl IntoElement,
) -> AnyElement {
    let c = t.color;
    div()
        .flex()
        .gap(px(10.0))
        .child(div().w(px(22.0)).flex_none().pt(px(1.0)).child(if done {
            div()
                .text_size(px(15.0))
                .text_color(color(c.voice_a))
                .child("✓")
        } else {
            numeral(t, n, 15.0)
        }))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .gap(px(6.0))
                .child(
                    div()
                        .text_size(px(14.0))
                        .text_color(color(if done { c.ink_soft } else { c.ink_body }))
                        .child(title),
                )
                .child(body),
        )
        .into_any_element()
}

fn text(t: &UiTokens, s: impl Into<SharedString>) -> gpui::Div {
    div()
        .text_size(px(13.0))
        .line_height(px(19.0))
        .text_color(color(t.color.ink_soft))
        .child(s.into())
}

pub fn render(
    g: &Guide,
    f: &Facts,
    review_keys: Option<String>,
    t: &UiTokens,
    on: OnAct,
) -> AnyElement {
    let c = t.color;
    let button = |id: &'static str, label: &'static str, act: Act, enabled: bool| {
        let on = on.clone();
        QuietButton::new(id, label)
            .disabled(!enabled || g.busy)
            .on_click(move |_, w, cx| on(act, w, cx))
    };

    // 一、代理
    let agents: AnyElement = match &g.setup {
        None => text(t, "檢查中…").into_any_element(),
        Some(s) => div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .children(s.agents.iter().map(|a| {
                let state: AnyElement = match (&a.exe, &a.status) {
                    (None, _) => div()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(text(t, "沒有找到。安裝："))
                        .child(
                            div()
                                .font_family(fonts::MONO)
                                .text_size(px(11.0))
                                .text_color(color(c.ink_body))
                                .child(a.install_hint()),
                        )
                        .into_any_element(),
                    (Some(_), _) if a.ready() => div()
                        .text_size(px(13.0))
                        .text_color(color(c.voice_a))
                        .child("已認得")
                        .into_any_element(),
                    (Some(_), Err(e)) => div()
                        .text_size(px(13.0))
                        .text_color(color(c.state_error))
                        .child(e.clone())
                        .into_any_element(),
                    (Some(_), Ok(_)) => button(
                        match a.agent {
                            Agent::Claude => "welcome-claude",
                            Agent::Codex => "welcome-codex",
                        },
                        "讓 Plume 認得它",
                        Act::Integrate(a.agent),
                        true,
                    )
                    .into_any_element(),
                };
                div()
                    .flex()
                    .items_start()
                    .gap(px(8.0))
                    .child(
                        div()
                            .w(px(84.0))
                            .flex_none()
                            .pt(px(if a.exe.is_some() && !a.ready() {
                                6.0
                            } else {
                                0.0
                            }))
                            .text_size(px(13.0))
                            .text_color(color(c.ink_muted))
                            .child(a.label),
                    )
                    .child(div().flex().flex_1().min_w_0().child(state))
            }))
            .into_any_element(),
    };
    let s1 = step(
        t,
        "I",
        "讓 Plume 認得你的代理",
        g.agents_ready(),
        div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(text(t, "認得之後，代理等你、做完、出錯時 Plume 立即知道。"))
            .child(agents),
    );

    // 二、專案
    let s2 = step(
        t,
        "II",
        "選一個專案",
        g.git,
        div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(
                div()
                    .font_family(fonts::MONO)
                    .text_size(px(12.0))
                    .text_color(color(c.ink_body))
                    .child(crate::workbench::tilde(&g.project)),
            )
            .child(text(
                t,
                if g.git {
                    "git 倉庫：交接會帶上代理改了什麼。"
                } else {
                    "不是 git 倉庫：也能交接，但不會帶上變更。建議選一個倉庫。"
                },
            ))
            .child(div().flex().child(button(
                "welcome-folder",
                "換一個資料夾…",
                Act::Folder,
                true,
            ))),
    );

    // 三、兩個代理
    let pair = g.pair();
    let names = match pair.as_slice() {
        [a, b] if a.agent == b.agent => format!("兩個 {}", a.label),
        [a, b] => format!("{} 與 {}", a.label, b.label),
        _ => "兩個代理".into(),
    };
    let s3 = step(
        t,
        "III",
        "並排打開兩個代理",
        f.agents_running >= 2,
        div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(text(
                t,
                format!("在這個專案開{names}，各在一個終端裡。一個寫，另一個審閱。"),
            ))
            // 打開了就不再顯示（再按一次會多開兩個）。
            .when(f.agents_running < 2, |d| {
                d.child(div().flex().child(button(
                    "welcome-open",
                    "並排打開",
                    Act::OpenAgents,
                    !pair.is_empty(),
                )))
            }),
    );

    // 四、交接
    let s4 = step(
        t,
        "IV",
        "第一次交接",
        f.handoff_done,
        div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(text(
                t,
                "請第一個代理做一件小事，例如「在 README 加一段安裝說明」。它做完後，交給另一個代理審閱：",
            ))
            .when(!f.handoff_done, |d| {
                d.child(div().flex().child(button(
                    "welcome-review",
                    "交給另一個代理審閱",
                    Act::Review,
                    f.agents_running >= 2,
                )))
            })
            .child(text(
                t,
                match &review_keys {
                    Some(k) => format!("自己寫交接單：{k}，或命令面板的「交接…」。審閱結果會貼回第一個代理。"),
                    None => "自己寫交接單：命令面板的「交接…」。審閱結果會貼回第一個代理。".into(),
                },
            )),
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
                    .text_size(px(14.0))
                    .text_color(color(c.voice_a))
                    .child(format!("完成了，用了 {}", minutes(d))),
            )
            .child(text(
                t,
                "之後：⌘K 是所有命令；並行執行讓幾個代理各做一次再比較；⌘, 是設定。",
            ))
            .child(div().flex().child({
                let on = on.clone();
                QuietButton::new("welcome-close", "關掉引導")
                    .on_click(move |_, w, cx| on(Act::Close, w, cx))
            }))
            .into_any_element(),
        None => div().into_any_element(),
    };
    let footer = div().flex().child({
        let on = on.clone();
        QuietButton::new("welcome-skip", "略過引導")
            .ghost()
            .on_click(move |_, w, cx| on(Act::Close, w, cx))
    });

    div()
        .id("welcome")
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .gap(px(18.0))
        .p(px(16.0))
        .overflow_y_scroll()
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(heading(t, "開始使用", 17.0))
                .child(text(t, "跑起兩個代理、完成第一次交接，大約 5 分鐘。")),
        )
        // 完成了：放在最上面（不必捲動就看得到）。
        .when(g.finished.is_some(), |d| d.child(finish))
        .child(s1)
        .child(s2)
        .child(s3)
        .child(s4)
        .children(g.note.clone().map(|(n, err)| {
            div()
                .text_size(px(13.0))
                .line_height(px(19.0))
                .text_color(color(if err { c.state_error } else { c.voice_a }))
                .child(n)
        }))
        .when(g.finished.is_none(), |d| d.child(footer))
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
