//! 主視窗的畫面：標題列、側欄、終端、右欄、底部一條。資料與動作在 `workbench.rs`。
//!
//! 樣子照 bluebird 設計 skill 定案的工具畫面。幾條 Plume 自己的規則：
//! - 終端都是白紙，中間一條淡淡的線。有焦點的：標題藍色、底下兩倍粗的藍線、實心的游標。
//!   玻璃的淡灰綠只給引用的東西（命令、做過的事停在哪裡），不當終端的底。
//! - 粉色只有「等你」：點、膠囊、標題底下的第二條線。按鈕一律藍色。
//! - 能允許的請求一定看得到全文；太長就只能前往（[`preview`]）。
//! - 一個畫面一個實心圓：底部那條的動作。

use super::*;
use plume_agents::Ask;
use plume_kit::{count, form, mono, needs_you, status_mark, status_text, wash};

/// 側欄、右欄原來的寬度（可以拖），標題列與底部一條的高度。
pub(super) const SIDE_W: f32 = 284.0;
/// 側欄收起來時，標題列左邊留給紅綠燈的寬。
const LIGHTS_W: f32 = 92.0;
pub(super) const PANEL_W: f32 = 380.0;
/// 側欄、右欄邊上可以拖的那一條多寬。
const GRIP: f32 = 9.0;
pub const TITLE_H: f32 = 50.0;
const STRIP_H: f32 = 54.0;
/// 頁邊。
const EDGE: f32 = 22.0;
/// 側欄、終端、右欄的標題到底下那條線：三欄的線在同一個高度。
const HEAD_H: f32 = 38.0;
/// 側欄標題上面的留白（標題的字坐在線上）。
const HEAD_TOP: f32 = 7.0;

// ---------- 名稱 ----------

/// 一個終端叫什麼：在做的事，與誰在做。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Name {
    pub title: SharedString,
    pub agent: Option<String>,
}

/// 代理給人看的名字。
pub(super) fn agent_name(agent: &str) -> &str {
    match agent {
        "claude" => "Claude Code",
        "codex" => "Codex",
        a => a,
    }
}

/// 標題：交接給它的任務 > 代理自己設的標題（一句摘要）> 代理的名字；沒有代理時是前景的程式、shell。
/// shell 自己設的標題多半是路徑，回到提示字元時不用。
pub(super) fn title_of(
    task: Option<&str>,
    agent: Option<&str>,
    osc: &str,
    proc: Option<&Proc>,
    folder: &str,
) -> SharedString {
    let osc = without_spinner(osc);
    let Some(agent) = agent else {
        return match proc {
            Some(p) => match p.busy() {
                Some(_) if !osc.is_empty() => osc.to_string().into(),
                Some(program) => program.to_string().into(),
                None => p.program.clone().into(),
            },
            None if !osc.is_empty() => osc.to_string().into(),
            None => t!("terminal").into(),
        };
    };
    if let Some(line) = task.and_then(|t| t.lines().find(|l| !l.trim().is_empty())) {
        return line.trim().to_string().into();
    }
    let says_nothing = osc.is_empty()
        || osc.eq_ignore_ascii_case(agent)
        || osc.eq_ignore_ascii_case(agent_name(agent))
        || osc == folder;
    if says_nothing {
        agent_name(agent).to_string().into()
    } else {
        osc.to_string().into()
    }
}

/// 代理在標題前面放一個轉動的記號（「✳ 」「⠂ 」）：拿掉，狀態由 Plume 自己畫。
fn without_spinner(title: &str) -> &str {
    let title = title.trim();
    let mut chars = title.chars();
    match (chars.next(), chars.next()) {
        (Some(c), Some(' ')) if !c.is_alphanumeric() && !"~/.$".contains(c) => {
            chars.as_str().trim_start()
        }
        _ => title,
    }
}

// ---------- 請求的全文 ----------

/// 請求在畫面上顯示的樣子。`whole`：看得到全部，才可以直接允許。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Preview {
    pub text: String,
    pub whole: bool,
}

const PREVIEW_LINES: usize = 12;
const PREVIEW_CHARS: usize = 600;

pub(super) fn preview(ask: &Ask) -> Preview {
    let full = ask.text();
    let mut text: String = full
        .lines()
        .take(PREVIEW_LINES)
        .collect::<Vec<_>>()
        .join("\n");
    if text.chars().count() > PREVIEW_CHARS {
        text = text.chars().take(PREVIEW_CHARS).collect();
    }
    let whole = full.trim_end().chars().count() == text.trim_end().chars().count();
    if !whole {
        text.push('…');
    }
    Preview { text, whole }
}

/// 等了多久：「剛才」「3 分鐘」「2 小時」。
fn waited(since: u64, now: u64) -> String {
    match now.saturating_sub(since) / 60_000 {
        0 => t!("waited-now"),
        m if m < 60 => t!("waited-min", n = m),
        m => t!("waited-hours", n = m / 60),
    }
}

// ---------- 底部一條 ----------

/// 底部那條說什麼：一次一件，最要緊的先（順序見 [`strip`]）。
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Strip {
    /// 和 plumed 斷線；`Some` 是試了幾次都連不上的原因（可以再試）。
    Lost(Option<SharedString>),
    /// 更新前的舊版 plumed 還在跑。
    OldDaemon(u32),
    /// 終端跑在 Plume 裡（沒有 plumed）。
    LocalOnly(SharedString),
    Storage(SharedString),
    /// 別的終端在等你（會話 ID）。
    Waiting(u64),
    Note(SharedString, bool),
    Config(SharedString),
    /// 焦點的終端還沒用過，有做過的事可以接著做。
    Continue,
    /// 在跑的 plumed 是別的版本：更新之後重新啟動它才會用新的。
    OtherVersion(SharedString),
    Quiet,
}

/// [`Strip`] 要看的東西。
#[derive(Default, Clone)]
pub(super) struct StripFacts {
    pub lost: bool,
    pub lost_why: Option<SharedString>,
    pub old_daemon: Option<u32>,
    pub local: Option<SharedString>,
    pub storage: Option<SharedString>,
    pub waiting: Option<u64>,
    pub note: Option<(SharedString, bool)>,
    pub config: Option<SharedString>,
    pub past: bool,
    pub other_version: Option<SharedString>,
}

pub(super) fn strip(f: StripFacts) -> Strip {
    // 剛做的事的結果（錯誤）比別人在等更先說：它幾秒後就消失，等的人還在側欄最上面。
    let failed = f.note.clone().filter(|(_, error)| *error);
    if f.lost {
        Strip::Lost(f.lost_why)
    } else if let Some(pid) = f.old_daemon {
        Strip::OldDaemon(pid)
    } else if let Some((text, _)) = failed {
        Strip::Note(text, true)
    } else if let Some(s) = f.waiting {
        Strip::Waiting(s)
    } else if let Some(p) = f.storage {
        Strip::Storage(p)
    } else if let Some((text, error)) = f.note {
        Strip::Note(text, error)
    } else if let Some(why) = f.local {
        Strip::LocalOnly(why)
    } else if let Some(c) = f.config {
        Strip::Config(c)
    } else if f.past {
        Strip::Continue
    } else if let Some(v) = f.other_version {
        Strip::OtherVersion(v)
    } else {
        Strip::Quiet
    }
}

impl Workbench {
    pub(super) fn name_of(&self, i: usize, cx: &App) -> Name {
        let Some(p) = self.panes.get(i) else {
            return Name {
                title: t!("terminal").into(),
                agent: None,
            };
        };
        let v = p.read(cx);
        let s = v.session_id().0;
        let agent = self.agents.get(&s).and_then(|a| a.agent.clone());
        let task = self
            .handoffs
            .values()
            .rev()
            // 還在排隊的它還沒收到：手上做的是別的事。
            .find(|h| {
                h.to_session == Some(s)
                    && matches!(
                        h.state,
                        plume_handoff::State::Sent | plume_handoff::State::Running
                    )
            })
            .map(|h| h.task.as_str());
        let folder = self.place_of(Some(s)).0;
        Name {
            title: title_of(
                task,
                agent.as_deref(),
                &v.title,
                self.procs.get(&s),
                &folder,
            ),
            agent,
        }
    }

    fn waiting_panes(&self, cx: &App) -> Vec<(usize, u64, AgentStatus)> {
        let mut out: Vec<_> = self
            .panes
            .iter()
            .enumerate()
            .filter_map(|(i, p)| {
                let s = p.read(cx).session_id().0;
                self.agents
                    .get(&s)
                    .filter(|a| a.state == AgentState::Blocked)
                    .map(|a| (i, s, a.clone()))
            })
            .collect();
        out.sort_by_key(|(_, _, a)| a.since);
        out
    }

    pub(super) fn toggle_side(&mut self, side: Side, cx: &mut Context<Self>) {
        self.side = (self.side != Some(side)).then_some(side);
        cx.notify();
    }

    // ---------- 標題列 ----------

    /// 標題列：左邊是紅綠燈的位置，中間是分頁（兩個以上才有），右邊是右欄的開關與搜尋。
    /// 沒有底色也沒有線；空白處可以拖動視窗。
    pub(super) fn render_title(&self, window: &Window, cx: &mut Context<Self>) -> gpui::Div {
        let t = plume_kit::tokens(cx);
        let c = t.color;
        let changed = self
            .focused_session(cx)
            .and_then(|s| self.git_stats.get(&s))
            .map(|st| st.files as usize)
            .filter(|n| *n > 0);
        // 進行中的交接與並行執行（lane 的交接算在它的並行執行裡）。
        let handing = Some(
            self.handoffs
                .values()
                .filter(|h| h.run.is_none() && h.state.active())
                .count()
                + self
                    .runs
                    .values()
                    .filter(|r| r.lanes.iter().any(|l| l.state.active()))
                    .count(),
        )
        .filter(|n| *n > 0);
        let mut sides = vec![Side::Changes, Side::Handoffs];
        if self.has_welcome() {
            sides.push(Side::Start);
        }
        let selected = self.side.and_then(|s| sides.iter().position(|x| *x == s));
        let wb = cx.entity().downgrade();
        let mut nav = Nav::new("side-nav", selected);
        for s in &sides {
            nav = match s {
                Side::Changes => nav.item(t!("tab-changes"), changed),
                Side::Handoffs => nav.item(t!("tab-handoffs"), handing),
                Side::Start => nav.item(t!("tab-start"), None),
            };
        }
        let nav = nav.on_select(move |i, _, cx| {
            let side = sides[i];
            wb.update(cx, |this, cx| this.toggle_side(side, cx)).ok();
        });
        let still = |d: gpui::Div| {
            // 按在字上不要變成拖動視窗（拖動一開始，放開滑鼠的事件就被系統拿走，點不到）。
            d.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        };
        div()
            .flex()
            .flex_none()
            .items_center()
            .h(px(TITLE_H))
            .pr(px(EDGE))
            .on_mouse_down(MouseButton::Left, |e, window, _| {
                if e.click_count == 2 {
                    window.titlebar_double_click();
                } else {
                    window.start_window_move();
                }
            })
            .child(
                // 紅綠燈的位置；全螢幕時沒有紅綠燈，也留著（底下是側欄）。
                div()
                    .flex_none()
                    .w(px(match (self.side_shown(), window.is_fullscreen()) {
                        (true, _) => self.side_w,
                        (false, false) => LIGHTS_W,
                        (false, true) => EDGE,
                    })),
            )
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .children((self.tabs.len() > 1).then(|| still(self.render_tabs(cx)))),
            )
            .child(
                still(div())
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(24.0))
                    .pl(px(24.0))
                    .child(nav)
                    .child(
                        div()
                            .id("command-bar")
                            .debug_selector(|| "command-bar".into())
                            .flex()
                            .items_center()
                            .gap(px(7.0))
                            .cursor_pointer()
                            .on_click(cx.listener(|wb, _, window, cx| {
                                wb.open_palette(&OpenPalette, window, cx)
                            }))
                            .child(
                                div()
                                    .pt(px(4.0))
                                    .pb(px(3.0))
                                    .border_b_1()
                                    .border_color(gpui::transparent_black())
                                    .hover(move |s| s.border_color(color(c.voice_a)))
                                    .child(
                                        mincho(t!("command-bar"), 14.0, 0.08, c.voice_a)
                                            .line_height(px(20.0)),
                                    ),
                            )
                            .children(hint(cx, "plume::OpenPalette").map(|k| mono(t, k))),
                    ),
            )
    }

    /// 分頁：一排字，現在的那一個底下一條線；有人在等的前面一個粉點。
    fn render_tabs(&self, cx: &mut Context<Self>) -> gpui::Div {
        let t = plume_kit::tokens(cx);
        let mut nav = Nav::new("tabs", Some(self.tab));
        for (i, tab) in self.tabs.iter().enumerate() {
            let sessions = tab.sessions();
            let waiting = sessions.iter().any(|s| {
                self.agents
                    .get(s)
                    .is_some_and(|a| a.state == AgentState::Blocked)
            });
            nav = nav.item(self.tab_name(i, cx), None).waiting(waiting);
        }
        let wb = cx.entity().downgrade();
        div()
            .flex()
            .min_w_0()
            .items_center()
            .gap(px(18.0))
            .child(nav.on_click(move |i, clicks, window, cx| {
                wb.update(cx, |this, cx| {
                    if clicks == 2 {
                        this.rename_tab(i, window, cx)
                    } else {
                        this.select_tab(i, window, cx)
                    }
                })
                .ok();
            }))
            .child(
                div()
                    .id("tab-new")
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .size(px(24.0))
                    .rounded_full()
                    .cursor_pointer()
                    .hover(move |d| d.bg(color(t.color.surface_mist)))
                    .tooltip(|_, cx| plume_kit::tooltip(t!("cmd-new-tab"), cx))
                    .child(plume_kit::glyph(Glyph::Plus, color(t.color.voice_a)))
                    .on_click(cx.listener(|this, _, window, cx| this.new_tab(&NewTab, window, cx))),
            )
    }

    // ---------- 側欄 ----------

    pub(super) fn render_side(&self, cx: &mut Context<Self>) -> impl IntoElement {
        // 工作區：照第一次出現的順序；找不到資料夾的放在最後的「其他」。
        let mut groups: Vec<(Option<std::path::PathBuf>, Vec<usize>)> = Vec::new();
        for i in 0..self.panes.len() {
            let s = self.panes[i].read(cx).session_id().0;
            let key = self.workspace_of(s).map(|p| p.to_path_buf());
            match groups.iter_mut().find(|(k, _)| *k == key) {
                Some((_, v)) => v.push(i),
                None => groups.push((key, vec![i])),
            }
        }
        groups.sort_by_key(|(k, _)| k.is_none());
        let list = div()
            .id("side")
            // 把資料夾拖進側欄：在新分頁打開它。
            .on_drop(
                cx.listener(|this, paths: &gpui::ExternalPaths, window, cx| {
                    for dir in paths.paths().iter().filter(|p| p.is_dir()) {
                        this.open_folder(dir.clone(), window, cx);
                    }
                }),
            )
            .flex()
            .flex_col()
            .size_full()
            .overflow_y_scroll()
            .pl(px(EDGE))
            .pr(px(EDGE))
            .pb(px(20.0))
            .gap(px(20.0))
            .children(self.render_inbox(cx))
            .children(
                groups
                    .into_iter()
                    .map(|(key, panes)| self.render_workspace(key, panes, cx)),
            );
        div()
            .relative()
            .flex_none()
            .w(px(self.side_w))
            .min_h_0()
            .child(list)
            .child(self.edge(Edge::Side, cx).right(px(-(GRIP / 2.0))))
    }

    /// 側欄、右欄的邊：拖曳調寬窄，雙擊回到原來的寬。滑過時才畫一條藍線。
    fn edge(&self, edge: Edge, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let blue = color(plume_kit::tokens(cx).color.voice_a);
        let id = SharedString::from(match edge {
            Edge::Side => "edge-side",
            _ => "edge-panel",
        });
        div()
            .id(id.clone())
            .debug_selector(|| id.to_string())
            .group(id.clone())
            .absolute()
            .top_0()
            .bottom_0()
            .w(px(GRIP))
            .cursor_col_resize()
            .occlude()
            .on_drag(edge, |_, _, _, cx| cx.new(|_| Empty))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                    if ev.click_count == 2 {
                        this.reset_edge(edge);
                        cx.notify();
                    }
                }),
            )
            .child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(px(GRIP / 2.0 - 0.5))
                    .w(px(1.0))
                    .bg(blue)
                    .invisible()
                    .group_hover(id, |s| s.visible()),
            )
    }

    /// 一個工作區：名稱、分支，一條線，底下一列一列的終端。點名稱收起。
    fn render_workspace(
        &self,
        key: Option<std::path::PathBuf>,
        panes: Vec<usize>,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = plume_kit::tokens(cx);
        let c = t.color;
        let name = key
            .as_ref()
            .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
            .unwrap_or_else(|| t!("other"));
        let open = key.as_ref().is_none_or(|k| !self.collapsed.contains(k));
        let mark = self.worst_mark(&panes, cx);
        let branch = panes.iter().find_map(|&i| {
            let s = self.panes[i].read(cx).session_id().0;
            self.git_info.get(&s).and_then(|g| g.branch.clone())
        });
        let id = SharedString::from(format!(
            "ws-{}",
            key.as_ref()
                .map(|k| k.display().to_string())
                .unwrap_or_default()
        ));
        let n = panes.len();
        div()
            .flex()
            .flex_col()
            .child(
                div()
                    .id(id.clone())
                    .flex()
                    .items_baseline()
                    .gap(px(10.0))
                    .h(px(HEAD_H + 1.0))
                    .pt(px(HEAD_TOP))
                    .border_b_1()
                    .border_color(color(c.line_control))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(k) = &key
                            && !this.collapsed.remove(k)
                        {
                            this.collapsed.insert(k.clone());
                        }
                        cx.notify();
                    }))
                    .child(heading(t, name).flex_shrink(1.0))
                    .children(branch.map(|b| mono(t, b).pb(px(3.0)).flex_1().min_w_0()))
                    .when(!open, |d| {
                        d.child(
                            div()
                                .ml_auto()
                                .flex()
                                .flex_none()
                                .items_center()
                                .gap(px(6.0))
                                .when(mark != Mark::Idle, |d| {
                                    d.child(status_mark(
                                        t,
                                        mark,
                                        SharedString::from(format!("{id}-mark")),
                                    ))
                                })
                                .child(count(t, n)),
                        )
                    }),
            )
            .when(open, |d| {
                d.children(panes.into_iter().map(|i| self.side_row(i, cx)))
            })
            .into_any_element()
    }

    /// 側欄的一列：在做的事、狀態；有代理時第二行是誰、正在做什麼，底下的線上是最近十分鐘的工具呼叫。
    /// 現在的那一列：淡藍的底、左邊一條藍線。
    fn side_row(&self, i: usize, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = plume_kit::tokens(cx);
        let c = t.color;
        let v = self.panes[i].read(cx);
        let session = v.session_id().0;
        let agent = self.agents.get(&session);
        let s = pane_status(v, agent, self.procs.get(&session), true);
        let name = self.name_of(i, cx);
        let on = i == self.focused;
        // 第二行：誰，正在做什麼。標題就是代理的名字時不重複。
        let who = name
            .agent
            .as_deref()
            .map(agent_name)
            .filter(|a| *a != name.title.as_ref())
            .map(String::from);
        let below = [who, s.meta.clone().filter(|_| s.mark != Mark::NeedsYou)]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join("　");
        let trail = trail_ticks(agent, now_ms());
        let group = SharedString::from(format!("side-{session}"));
        div()
            .id(("pane-row", i))
            .relative()
            .flex()
            .flex_col()
            .flex_none()
            .justify_center()
            .group(group.clone())
            .min_h(px(42.0))
            .py(px(8.0))
            .border_b_1()
            .border_color(hair(t))
            .cursor_pointer()
            .child(wash(t, group, on))
            .on_click(cx.listener(move |this, _, window, cx| this.focus_pane(i, window, cx)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .text_size(px(14.0))
                            .line_height(px(22.0))
                            .text_color(color(if on { c.voice_a } else { c.ink_body }))
                            .child(name.title),
                    )
                    .children(self.state(i, &s, "side", cx)),
            )
            .when(!below.is_empty(), |d| {
                d.child(
                    div()
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .text_size(px(13.0))
                        .line_height(px(20.0))
                        .text_color(color(c.ink_soft))
                        .child(below),
                )
            })
            .children(trail.into_iter().map(|tk| {
                let (h, ink) = match tk.kind {
                    TickKind::Step => (4.0, c.line_control),
                    TickKind::Failed => (7.0, c.state_error),
                    TickKind::Now => (7.0, c.voice_a),
                };
                div()
                    .absolute()
                    .bottom_0()
                    .left(gpui::relative(tk.pos.clamp(0.0, 1.0)))
                    .ml(px(-1.0))
                    .w(px(1.0))
                    .h(px(h))
                    .bg(color(ink))
            }))
            .into_any_element()
    }

    /// 狀態：記號加一個字；空閒什麼都不寫；等你是粉框的膠囊。
    fn state(&self, i: usize, s: &PaneStatus, place: &str, cx: &App) -> Option<gpui::AnyElement> {
        let t = plume_kit::tokens(cx);
        let session = self.panes[i].read(cx).session_id().0;
        if s.mark == Mark::NeedsYou {
            return Some(needs_you(t, s.word.clone()).into_any_element());
        }
        if s.mark == Mark::Idle && s.word == t!("state-idle") {
            return None;
        }
        Some(
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(6.0))
                .when(s.mark != Mark::Idle, |d| {
                    d.child(status_mark(
                        t,
                        s.mark,
                        SharedString::from(format!("mark-{place}-{session}-{}", s.since)),
                    ))
                })
                .child(status_text(t, s.word.clone(), s.tone))
                .into_any_element(),
        )
    }

    /// 等你：所有等著的請求，等最久的在上面；標題底下是粉色的第二條線。看得到全文的可以直接允許、拒絕，
    /// 點一下就前往。
    fn render_inbox(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let t = plume_kit::tokens(cx);
        let c = t.color;
        let waiting = self.waiting_panes(cx);
        if waiting.is_empty() {
            return None;
        }
        let n = waiting.len();
        let now = now_ms();
        let rows = waiting.into_iter().map(|(i, session, a)| {
            let name = self.name_of(i, cx);
            let shown = a.ask.as_ref().map(preview);
            let request = (a.answerable() && shown.as_ref().is_some_and(|p| p.whole))
                .then(|| a.request.clone())
                .flatten();
            let busy = request.as_ref().is_some_and(|r| self.answering.contains(r));
            let cut = shown.as_ref().is_some_and(|p| !p.whole);
            let group = SharedString::from(format!("waiting-{session}"));
            div()
                .id(("inbox", session))
                .flex()
                .flex_col()
                .relative()
                .group(group.clone())
                .gap(px(8.0))
                .py(px(10.0))
                .border_b_1()
                .border_color(hair(t))
                .cursor_pointer()
                .child(wash(t, group, false))
                .on_click(cx.listener(move |this, _, window, cx| this.focus_pane(i, window, cx)))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(status_mark(
                            t,
                            Mark::NeedsYou,
                            SharedString::from(format!("mark-inbox-{session}-{}", a.since)),
                        ))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .text_size(px(14.0))
                                .line_height(px(22.0))
                                .text_color(color(c.ink_body))
                                .child(name.title),
                        )
                        .child(
                            div()
                                .flex_none()
                                .text_size(px(13.0))
                                .text_color(color(c.ink_soft))
                                .child(waited(a.since, now)),
                        ),
                )
                .child(match shown {
                    // 命令、路徑：一字不漏地引用。
                    Some(p) => form::code_block(t, p.text)
                        .px(px(10.0))
                        .py(px(7.0))
                        .into_any_element(),
                    None => form::note(t, request_text(&a)).into_any_element(),
                })
                .when(cut, |d| d.child(form::note(t, t!("inbox-too-long"))))
                .children(request.map(|req| {
                    let (allow, deny) = (req.clone(), req);
                    div()
                        .flex()
                        .items_center()
                        .gap(px(20.0))
                        .child(
                            Button::new(
                                SharedString::from(format!("inbox-allow-{session}")),
                                t!("prompt-allow"),
                            )
                            .small()
                            .glyph(Glyph::Check)
                            .disabled(busy)
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.answer_request(allow.clone(), true, cx)
                                },
                            )),
                        )
                        .child(
                            Button::new(
                                SharedString::from(format!("inbox-deny-{session}")),
                                t!("prompt-deny"),
                            )
                            .small()
                            .glyph(Glyph::Close)
                            .disabled(busy)
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.answer_request(deny.clone(), false, cx)
                                },
                            )),
                        )
                }))
        });
        let rows: Vec<_> = rows.collect();
        Some(
            div()
                .flex()
                .flex_col()
                .child(
                    div()
                        .flex()
                        .items_baseline()
                        .gap(px(10.0))
                        .h(px(HEAD_H + 1.0))
                        .pt(px(HEAD_TOP))
                        .border_b_1()
                        .border_color(color(c.voice_b))
                        .child(heading(t, t!("inbox")))
                        .child(count(t, n)),
                )
                .children(rows)
                .into_any_element(),
        )
    }

    // ---------- 終端 ----------

    fn render_pane(&self, i: usize, cx: &mut Context<Self>) -> impl IntoElement {
        let t = plume_kit::tokens(cx);
        let c = t.color;
        let pane = self.panes[i].clone();
        let v = pane.read(cx);
        let session = v.session_id().0;
        let focused = i == self.focused;
        let agent = self.agents.get(&session);
        let s = pane_status(v, agent, self.procs.get(&session), false);
        let name = self.name_of(i, cx);
        // 標題列的字是介面的顏色，所以底是介面的紙，不是終端自己的底色。
        let ground = color(c.surface_paper);
        let term_ground = v.ground();
        // 待續、已結束：焦點在這裡時說 Enter 會做什麼。
        let restart = match (v.resumable && focused, resumes(v, agent)) {
            (true, Some(name)) => t!("hint-resume", name = agent_name(name)),
            (true, None) => t!("hint-restart"),
            _ => String::new(),
        };
        let stopped = v.pending || v.exit_code.is_some();
        let repo = self.git_info.get(&session).map(|g| {
            let name = g
                .root
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            match &g.branch {
                Some(b) => format!("{name} · {b}"),
                None => name,
            }
        });
        // 有已知計劃時，底部畫雙線。
        let plan = agent
            .filter(|_| !stopped)
            .and_then(|a| Some((a.plan?, plan_ratio(a.plan)?)));
        let footer = plan.map(|(p, to)| {
            let from = self.plan_from.get(&session).copied().unwrap_or(to);
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(14.0))
                .px(px(14.0))
                .pt(px(4.0))
                .pb(px(8.0))
                .bg(ground)
                .child(
                    plume_kit::two_lines(
                        t,
                        SharedString::from(format!("two-{session}-{}-{}", p.done, p.total)),
                        from,
                        to,
                    )
                    .flex_1()
                    .min_w(px(24.0))
                    .max_w(px(320.0)),
                )
                .child(
                    plume_kit::label(t, t!("plan-progress", done = p.done, total = p.total))
                        .flex_none()
                        .text_size(px(13.0))
                        .text_color(color(c.ink_muted)),
                )
        });
        // 剛開、還沒用過：下面放做過的事。
        let past = self.past_fit(i, cx).map(|fit| self.render_past(fit, cx));
        let t = plume_kit::tokens(cx);
        let group = SharedString::from(format!("pane-{session}"));
        let state = div()
            .ml_auto()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.0))
            .children(self.state(i, &s, "pane", cx))
            .when(stopped && !restart.is_empty(), |d| {
                d.child(
                    div()
                        .text_size(px(13.0))
                        .text_color(color(c.voice_a))
                        .child(restart),
                )
            });
        div()
            .group(group.clone())
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .bg(ground)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, window, cx| this.focus_pane(i, window, cx)),
            )
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(12.0))
                    .h(px(HEAD_H))
                    .px(px(14.0))
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .child(
                        mincho(
                            name.title,
                            15.0,
                            0.08,
                            if focused { c.voice_a } else { c.ink_muted },
                        )
                        .flex_shrink_0()
                        .max_w(gpui::relative(0.62)),
                    )
                    // 倉庫與分支：放不下時先縮它。
                    .children(repo.map(|r| mono(t, r).min_w_0()))
                    .child(state)
                    // 最後畫：蓋在狀態上面。
                    .child(self.pane_tools(i, session, group, ground, cx)),
            )
            .child(rules(t, focused, s.mark == Mark::NeedsYou))
            // 終端自己留邊距：全螢幕的程式（nvim）有自己的底色時，邊距延伸那個顏色，
            // 不會在終端外面留一圈主題的底色。
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .bg(term_ground)
                    .child(pane.cached(StyleRefinement::default().size_full()))
                    .children(past),
            )
            .children(footer)
    }

    /// 滑過終端的標題時出現的四個小按鈕：左右分割、上下分割、放大、關閉。
    fn pane_tools(
        &self,
        i: usize,
        session: u64,
        group: SharedString,
        ground: gpui::Hsla,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = plume_kit::tokens(cx);
        let c = t.color;
        let tool = |id: &'static str, g: Glyph, tip: String| {
            div()
                .id((id, session as usize))
                .flex()
                .items_center()
                .justify_center()
                .size(px(26.0))
                .rounded_full()
                .cursor_pointer()
                .hover(move |d| {
                    d.bg(color(if t.dark {
                        c.surface_mist
                    } else {
                        c.line_strong
                    }))
                })
                .tooltip(move |_, cx| plume_kit::tooltip(tip.clone(), cx))
                .child(plume_kit::glyph(g, color(c.voice_a)))
        };
        let zoom = if self.zoomed {
            Glyph::Unzoom
        } else {
            Glyph::Zoom
        };
        div()
            .absolute()
            .top_0()
            .bottom_0()
            .right(px(8.0))
            .flex()
            .items_center()
            .gap(px(2.0))
            .pl(px(12.0))
            .bg(ground)
            .invisible()
            .group_hover(group, |s| s.visible())
            // 按在按鈕上不要先把焦點換過去再動作（動作自己會處理焦點）。
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                tool("pane-split-right", Glyph::SplitRight, t!("cmd-split-right")).on_click(
                    cx.listener(move |this, _, window, cx| {
                        this.focus_pane(i, window, cx);
                        this.split_focused(Axis::Row, window, cx);
                    }),
                ),
            )
            .child(
                tool("pane-split-down", Glyph::SplitDown, t!("cmd-split-down")).on_click(
                    cx.listener(move |this, _, window, cx| {
                        this.focus_pane(i, window, cx);
                        this.split_focused(Axis::Column, window, cx);
                    }),
                ),
            )
            .child(
                tool("pane-zoom", zoom, t!("cmd-zoom")).on_click(cx.listener(
                    move |this, _, window, cx| {
                        this.focus_pane(i, window, cx);
                        this.zoomed = !this.zoomed;
                        cx.notify();
                    },
                )),
            )
            .child(
                tool("pane-close", Glyph::Close, t!("cmd-close-pane")).on_click(cx.listener(
                    move |this, _, window, cx| {
                        this.focus_pane(i, window, cx);
                        this.close_pane(&ClosePane, window, cx);
                    },
                )),
            )
    }

    /// 終端之間：一條淡淡的線，滑過時變藍。拖曳調整兩邊的比例，雙擊讓這一層平分。
    fn render_split(
        &self,
        axis: Axis,
        path: &[usize],
        index: usize,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = plume_kit::tokens(cx);
        let drag = SplitDrag {
            path: path.to_vec(),
            index,
        };
        let group = SharedString::from(format!("split-{path:?}-{index}"));
        let line = div()
            .absolute()
            .bg(hair(t))
            .group_hover(group.clone(), |s| s.bg(color(t.color.voice_a)));
        let at = path.to_vec();
        let bar = div()
            .id(group.clone())
            .group(group)
            .relative()
            .flex_none()
            .on_drag(drag, |_, _, _, cx| cx.new(|_| Empty))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                    if ev.click_count == 2 {
                        if let Some(split::Node::Split { children, .. }) = this
                            .tabs
                            .get_mut(this.tab)
                            .and_then(|t| t.root.as_mut())
                            .and_then(|r| r.at_mut(&at))
                        {
                            children.iter_mut().for_each(|c| c.0 = 1.0);
                        }
                        cx.notify();
                    }
                }),
            );
        match axis {
            Axis::Column => bar.h(px(SPLIT)).w_full().cursor_row_resize().child(
                line.left_0()
                    .right_0()
                    .top(px(SPLIT / 2.0 - 0.5))
                    .h(px(1.0)),
            ),
            Axis::Row => bar.w(px(SPLIT)).h_full().cursor_col_resize().child(
                line.top_0()
                    .bottom_0()
                    .left(px(SPLIT / 2.0 - 0.5))
                    .w(px(1.0)),
            ),
        }
    }

    /// 畫分割樹的一個節點：葉子是終端，分割是一列（或一欄）子節點，中間隔一條線。
    fn render_node(
        &self,
        node: &split::Node,
        path: &mut Vec<usize>,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let leaf = |el: gpui::AnyElement| {
            div()
                .flex()
                .size_full()
                .min_w_0()
                .min_h_0()
                .child(el)
                .into_any_element()
        };
        match node {
            split::Node::Leaf(s) => match self.index_of(*s) {
                Some(i) => leaf(self.render_pane(i, cx).into_any_element()),
                None => div().into_any_element(),
            },
            split::Node::Split { axis, children } => {
                let here = path.clone();
                let mut d = div()
                    .id(SharedString::from(format!("node-{here:?}")))
                    .flex()
                    .size_full()
                    .min_w_0()
                    .min_h_0()
                    .on_drag_move(
                        cx.listener(move |this, ev, _, cx| this.on_split_drag(&here, ev, cx)),
                    );
                if *axis == Axis::Column {
                    d = d.flex_col();
                }
                for (k, (w, child)) in children.iter().enumerate() {
                    if k > 0 {
                        d = d.child(self.render_split(*axis, path, k - 1, cx));
                    }
                    path.push(k);
                    let cell = div()
                        .flex()
                        .flex_basis(px(0.0))
                        .flex_grow(*w)
                        .min_w_0()
                        .min_h_0()
                        .child(self.render_node(child, path, cx));
                    path.pop();
                    d = d.child(cell);
                }
                d.into_any_element()
            }
        }
    }

    pub(super) fn render_stage(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let body = match (
            self.zoomed,
            self.tabs.get(self.tab).and_then(|t| t.root.as_ref()),
        ) {
            (false, Some(root)) => self.render_node(root, &mut Vec::new(), cx),
            _ => match self.visible().first() {
                Some(&i) => self.render_pane(i, cx).into_any_element(),
                None => div().into_any_element(),
            },
        };
        div()
            .flex()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .pr(px(EDGE))
            .when(!self.side_shown(), |d| d.pl(px(EDGE)))
            .pb(px(10.0))
            .child(body)
    }

    // ---------- 右欄 ----------

    /// 右欄：變更、交接、開始。左邊的線可以拖，調寬窄。
    pub(super) fn render_panel(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        let side = self.side?;
        let t = plume_kit::tokens(cx);
        let wb = cx.entity().downgrade();
        let daemon = !matches!(self.spawner.backend, Backend::Local(_));
        let term = &self.spawner.theme;
        let diff = (side == Side::Changes)
            .then_some(self.changes.open.as_ref())
            .flatten();
        // 視窗窄的時候讓出地方：終端至少留四成。
        let sidebar = if self.side_shown() { self.side_w } else { 0.0 };
        let room = (window.viewport_size().width - px(sidebar)) * 0.6;
        let wide = diff.is_some();
        let width = px(if wide { self.diff_w } else { self.panel_w }).min(room);
        let title = match side {
            Side::Changes => t!("tab-changes"),
            Side::Handoffs => t!("tab-handoffs"),
            Side::Start => t!("tab-start"),
        };
        let body = match side {
            _ if !daemon => form::note(t, t!("inspector-changes-need-daemon")).into_any_element(),
            Side::Start => self.render_welcome(cx)?,
            Side::Changes => match diff {
                Some(o) => crate::changes::render_diff(
                    o,
                    t,
                    term,
                    std::rc::Rc::new(move |_, cx| {
                        wb.update(cx, |this, cx| {
                            this.changes.open = None;
                            cx.notify();
                        })
                        .ok();
                    }),
                ),
                None => crate::changes::render_list(
                    &self.changes,
                    t,
                    term,
                    std::rc::Rc::new(move |i, _, cx| {
                        wb.update(cx, |this, cx| this.open_change(i, cx)).ok();
                    }),
                ),
            },
            Side::Handoffs => {
                let mut list: Vec<&plume_handoff::Handoff> = self.handoffs.values().collect();
                list.reverse();
                let runs: Vec<&plume_handoff::Run> = self.runs.values().rev().collect();
                let (wb_new, wb_act) = (wb.clone(), wb.clone());
                crate::handoffs::render_list(
                    &list,
                    &runs,
                    self.confirm,
                    &|s| self.pane_of(s, cx).map(|i| self.party_label(i, cx)),
                    t,
                    std::rc::Rc::new(move |window, cx| {
                        wb_new
                            .update(cx, |this, cx| {
                                this.open_sheet(crate::handoffs::Prefill::blank(), window, cx)
                            })
                            .ok();
                    }),
                    std::rc::Rc::new(move |id, action, window, cx| {
                        wb_act
                            .update(cx, |this, cx| this.handoff_action(id, action, window, cx))
                            .ok();
                    }),
                    std::rc::Rc::new(move |id, action, window, cx| {
                        wb.update(cx, |this, cx| this.run_action(id, action, window, cx))
                            .ok();
                    }),
                )
            }
        };
        Some(
            div()
                .flex()
                .flex_col()
                .flex_none()
                .relative()
                .w(width)
                .min_h_0()
                .mb(px(10.0))
                .border_l_1()
                .border_color(hair(t))
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .h(px(HEAD_H))
                        .px(px(EDGE))
                        .child(heading(t, title).flex_1())
                        .child(
                            div()
                                .id("panel-close")
                                .debug_selector(|| "panel-close".into())
                                .flex()
                                .items_center()
                                .justify_center()
                                .size(px(26.0))
                                .rounded_full()
                                .cursor_pointer()
                                .hover(move |d| d.bg(color(t.color.surface_mist)))
                                .child(plume_kit::glyph(Glyph::Close, color(t.color.voice_a)))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.side = None;
                                    cx.notify();
                                })),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_h_0()
                        .px(px(EDGE))
                        .child(body),
                )
                .child(self.edge(Edge::Panel, cx).left(px(-(GRIP / 2.0))))
                .into_any_element(),
        )
    }

    // ---------- 底部一條 ----------

    fn strip_facts(&self, cx: &App) -> StripFacts {
        let here = self.focused_session(cx);
        StripFacts {
            lost: self.daemon_lost,
            lost_why: self.daemon_error.clone(),
            old_daemon: self.old_daemon.filter(|_| self.local_reason.is_some()),
            local: self.local_reason.clone(),
            storage: self.storage.clone(),
            // 焦點就在那個終端時，對話框已經在眼前：不用再說一次。
            waiting: self
                .waiting_panes(cx)
                .iter()
                .map(|(_, s, _)| *s)
                .find(|s| Some(*s) != here),
            note: self.prompt_note.as_ref().map(|(n, _, e)| (n.clone(), *e)),
            config: self.config_note.clone(),
            past: self.past_fit(self.focused, cx).is_some(),
            #[cfg(unix)]
            other_version: match &self.spawner.backend {
                super::Backend::Daemon(r) => r.other_version().map(Into::into),
                super::Backend::Local(_) => None,
            },
            #[cfg(not(unix))]
            other_version: None,
        }
    }

    pub(super) fn render_strip(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = plume_kit::tokens(cx);
        let c = t.color;
        let say = |text: SharedString, error: bool| {
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .text_ellipsis()
                .whitespace_nowrap()
                .text_size(px(14.0))
                .text_color(color(if error { c.state_error } else { c.ink_body }))
                .child(text)
                .into_any_element()
        };
        let act = |id: &'static str, label: String| Button::new(id, label).primary().small();
        let now = strip(self.strip_facts(cx));
        let (message, action): (gpui::AnyElement, Option<Button>) = match now {
            Strip::Lost(None) => (say(t!("status-daemon-reconnecting").into(), true), None),
            Strip::Lost(Some(e)) => (
                say(
                    t!("status-daemon-unreachable", e = e.to_string()).into(),
                    true,
                ),
                Some(
                    act("strip-reconnect", t!("strip-retry")).on_click(cx.listener(
                        |this, _, window, cx| {
                            #[cfg(unix)]
                            this.reconnect(window, cx);
                            #[cfg(not(unix))]
                            let _ = (this, window, cx);
                        },
                    )),
                ),
            ),
            Strip::OldDaemon(pid) => (
                say(t!("status-daemon-old").into(), true),
                Some(
                    act("strip-restart", t!("strip-restart")).on_click(cx.listener(
                        move |this, _, window, cx| {
                            #[cfg(unix)]
                            this.ask_restart_daemon(pid, window, cx);
                            #[cfg(not(unix))]
                            let _ = (this, window, cx, pid);
                        },
                    )),
                ),
            ),
            Strip::OtherVersion(v) => (
                say(
                    t!("status-daemon-version", version = v.to_string()).into(),
                    false,
                ),
                Some(
                    act("strip-restart", t!("strip-restart")).on_click(cx.listener(
                        |this, _, window, cx| {
                            #[cfg(unix)]
                            if let super::Backend::Daemon(r) = &this.spawner.backend {
                                let pid = r.daemon_pid();
                                this.ask_restart_daemon(pid, window, cx);
                            }
                            #[cfg(not(unix))]
                            let _ = (this, window, cx);
                        },
                    )),
                ),
            ),
            Strip::LocalOnly(why) => (
                say(t!("status-local-only", why = why.to_string()).into(), true),
                None,
            ),
            Strip::Storage(p) => (say(p, true), None),
            Strip::Note(text, error) => (say(text, error), None),
            Strip::Config(text) => (say(text, true), None),
            Strip::Waiting(session) => {
                let i = self.index_of(session);
                let a = &self.agents[&session];
                let who = i.map_or_else(|| t!("terminal").into(), |i| self.name_of(i, cx).title);
                let what = a
                    .ask
                    .as_ref()
                    .map(|k| k.text().split_whitespace().collect::<Vec<_>>().join(" "))
                    .unwrap_or_else(|| request_text(a));
                let message = div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap(px(14.0))
                    .child(status_mark(
                        t,
                        Mark::NeedsYou,
                        SharedString::from(format!("mark-strip-{session}-{}", a.since)),
                    ))
                    .child(mincho(who, 16.0, 0.12, c.voice_a).max_w(px(360.0)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .text_size(px(13.0))
                            .when(a.ask.is_some(), |d| {
                                d.font_family(fonts::MONO).text_size(px(12.0))
                            })
                            .text_color(color(c.ink_muted))
                            .child(what),
                    )
                    .into_any_element();
                let mut go = act("prompt-go", t!("prompt-go")).on_click(cx.listener(
                    move |this, _, window, cx| {
                        if let Some(i) = this.index_of(session) {
                            this.focus_pane(i, window, cx);
                        }
                    },
                ));
                if let Some(k) = hint(cx, "plume::GoToRequest") {
                    go = go.keys(k);
                }
                (message, Some(go))
            }
            Strip::Continue => {
                let mut go = act("past-continue", t!("past-continue"))
                    .on_click(cx.listener(|this, _, window, cx| this.continue_past(0, window, cx)));
                if let Some(k) = hint(cx, "plume::GoToRequest") {
                    go = go.keys(k);
                }
                (self.past_message(cx), Some(go))
            }
            Strip::Quiet => {
                let running = (0..self.panes.len())
                    .filter(|&i| self.worst_mark(&[i], cx) == Mark::Working)
                    .count();
                (
                    div()
                        .flex_1()
                        .text_size(px(13.0))
                        .text_color(color(c.ink_soft))
                        .when(running > 0, |d| d.child(t!("running-count", n = running)))
                        .into_any_element(),
                    None,
                )
            }
        };
        let mut new = Button::new("new-pane", t!("cmd-new-pane"))
            .small()
            .glyph(Glyph::Plus)
            .on_click(cx.listener(|this, _, window, cx| this.new_pane(&NewPane, window, cx)));
        if let Some(k) = hint(cx, "plume::NewPane") {
            new = new.keys(k);
        }
        let rule = div().flex_none().w_full().h(px(1.0)).bg(hair(t));
        let row = div()
            .flex()
            .flex_none()
            .items_center()
            .h(px(STRIP_H))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .map(|d| {
                        if self.side_shown() {
                            d.w(px(self.side_w))
                        } else {
                            d.pr(px(28.0))
                        }
                    })
                    .pl(px(EDGE))
                    .child(new),
            )
            .child(
                div()
                    .id("strip")
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap(px(24.0))
                    .pr(px(EDGE))
                    .child(message)
                    .children(action),
            );
        div().flex().flex_col().flex_none().child(rule).child(row)
    }
}

/// 終端標題底下的線：焦點是兩倍粗的藍線，其他的一條；有人等你時底下多一條粉色的——第二條線。
fn rules(t: &plume_kit::plume_theme::UiTokens, focused: bool, waiting: bool) -> gpui::Div {
    let c = t.color;
    div()
        .flex()
        .flex_col()
        .flex_none()
        .gap(px(2.0))
        .child(div().w_full().map(|d| {
            if focused {
                d.h(px(2.0)).bg(color(c.voice_a))
            } else {
                d.h(px(1.0)).bg(hair(t))
            }
        }))
        .when(waiting, |d| {
            d.child(div().w_full().h(px(1.0)).bg(color(c.voice_b)))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn proc(program: &str, fg: Option<&str>) -> Proc {
        Proc {
            program: program.into(),
            foreground: fg.map(Into::into),
        }
    }

    #[test]
    fn a_title_says_what_is_being_done() {
        let zsh = proc("zsh", Some("claude"));
        let name = |task, osc| title_of(task, Some("claude"), osc, Some(&zsh), "plume").to_string();
        assert_eq!(name(None, "✳ 修登入頁的錯誤"), "修登入頁的錯誤");
        assert_eq!(name(None, "⠂ Claude Code"), "Claude Code");
        assert_eq!(
            name(None, "⠋ plume"),
            "Claude Code",
            "the folder says nothing"
        );
        assert_eq!(name(None, ""), "Claude Code");
        assert_eq!(name(Some("\n審閱這次變更\n細節"), "✳ x"), "審閱這次變更");
        // 沒有代理：程式的標題、程式名、回到提示字元是 shell（shell 設的標題多半是路徑）。
        let t = |osc, p: &Proc| title_of(Some("舊任務"), None, osc, Some(p), "plume").to_string();
        assert_eq!(
            t("main.rs - NVIM", &proc("zsh", Some("nvim"))),
            "main.rs - NVIM"
        );
        assert_eq!(t("", &proc("zsh", Some("cargo"))), "cargo");
        assert_eq!(t("~/Code/plume", &proc("zsh", Some("zsh"))), "zsh");
        assert_eq!(title_of(None, None, "~ tmp", None, ""), "~ tmp");
    }

    #[test]
    fn only_a_request_shown_whole_can_be_allowed() {
        let short = preview(&Ask::Command("git push origin main".into()));
        assert_eq!(
            (short.text.as_str(), short.whole),
            ("git push origin main", true)
        );
        let lines = (0..PREVIEW_LINES + 1)
            .map(|i| format!("echo {i}"))
            .collect::<Vec<_>>()
            .join("\n");
        let cut = preview(&Ask::Command(lines));
        assert!(!cut.whole && cut.text.ends_with("echo 11…"));
        let long = preview(&Ask::Command("x".repeat(PREVIEW_CHARS + 1)));
        assert!(!long.whole && long.text.chars().count() == PREVIEW_CHARS + 1);
        assert!(preview(&Ask::Command("x".repeat(PREVIEW_CHARS))).whole);
    }

    /// 底部一條一次只說一件：由上到下拿掉最要緊的，看下一件是什麼。
    #[test]
    fn the_strip_says_the_most_urgent_thing() {
        let s = |t: &str| Some(SharedString::from(t.to_string()));
        let mut f = StripFacts {
            lost: true,
            lost_why: None,
            old_daemon: Some(7),
            local: s("local"),
            storage: s("disk"),
            waiting: Some(3),
            note: Some(("failed".into(), true)),
            config: s("typo"),
            past: true,
            other_version: s("0.0.9"),
        };
        assert_eq!(strip(f.clone()), Strip::Lost(None));
        f.lost = false;
        assert_eq!(strip(f.clone()), Strip::OldDaemon(7));
        f.old_daemon = None;
        assert_eq!(strip(f.clone()), Strip::Note("failed".into(), true));
        f.note = Some(("copied".into(), false));
        assert_eq!(strip(f.clone()), Strip::Waiting(3));
        f.waiting = None;
        assert_eq!(strip(f.clone()), Strip::Storage("disk".into()));
        f.storage = None;
        assert_eq!(strip(f.clone()), Strip::Note("copied".into(), false));
        f.note = None;
        assert_eq!(strip(f.clone()), Strip::LocalOnly("local".into()));
        f.local = None;
        assert_eq!(strip(f.clone()), Strip::Config("typo".into()));
        f.config = None;
        assert_eq!(strip(f.clone()), Strip::Continue);
        f.past = false;
        assert_eq!(strip(f.clone()), Strip::OtherVersion("0.0.9".into()));
        f.other_version = None;
        f.past = false;
        assert_eq!(strip(f), Strip::Quiet);
    }
}
