//! 交接單（M4-04）：浮在終端區上面的交接單，與詳情欄的「交接」分頁。
//!
//! 交接單：從哪個終端（焦點的那個）、交給誰（開著的代理，或在這裡的工作目錄開新的 Claude Code / Codex）、
//! 任務、驗收條件、帶上什麼、權限。「預覽全文」向 plumed 要接手者會收到的全文；「送出」開單，
//! 接手者空下來時 plumed 才送。⌘↵ 送出，Esc 關閉。交接單不取代下面的終端，也不搶走它的輸出。
//!
//! 「交接」分頁：新的在上面；每張寫出狀態、任務、從誰到誰、結果（粉色的引文線）或錯誤，
//! 依狀態可以前往接手的終端、取消、重試、送出草稿。
//!
//! 交接經 plumed：Windows 的 daemon 在 M2-07，在那之前這裡用不到。
#![cfg_attr(not(unix), allow(dead_code))]

use std::rc::Rc;

use gpui::{
    AnyElement, App, Context, Entity, EventEmitter, FocusHandle, Focusable, FontWeight,
    SharedString, Subscription, Window, actions, div, prelude::*, px,
};
use plume_handoff::{DiffMode, Handoff, Permission, Spec, State, Target};
use plume_kit::field::{Field, FieldEvent};
use plume_kit::plume_theme::{SHAPE, UiTokens, fonts};
use plume_kit::{QuietButton, Segmented, Tone, color, hair, heading, panel_shadows};

actions!(handoff, [Send, Dismiss]);

pub const KEY_CONTEXT: &str = "HandoffSheet";

/// 接手者的選項：開著的代理，或新的。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    pub label: SharedString,
    pub target: Target,
}

#[derive(Clone, Debug)]
pub enum SheetEvent {
    Preview(Spec),
    Send(Spec),
    Dismiss,
}

pub struct Sheet {
    focus: FocusHandle,
    from: u64,
    /// 「I 終端 · claude · 5 個檔案 · +20 −5」。
    from_label: SharedString,
    choices: Vec<Choice>,
    choice: usize,
    task: Entity<Field>,
    accept: Entity<Field>,
    permission: Permission,
    diff: DiffMode,
    summary: bool,
    preview: Option<SharedString>,
    previewing: bool,
    sending: bool,
    error: Option<SharedString>,
    _subs: Vec<Subscription>,
}

impl EventEmitter<SheetEvent> for Sheet {}

impl Focusable for Sheet {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        // 打開時游標在任務欄。
        self.task.focus_handle(cx)
    }
}

/// 打開交接單時預先填好的內容。
pub struct Prefill {
    pub task: String,
    pub accept: String,
    pub permission: Permission,
}

impl Prefill {
    /// 「交給另一個代理審閱」：唯讀。
    pub fn review() -> Self {
        Self {
            task: "審閱這個工作目錄相對基準提交的變更".into(),
            accept: "列出錯誤、遺漏的測試與風險，各附檔案與行號；沒有問題就說沒有".into(),
            permission: Permission::ReadOnly,
        }
    }

    pub fn blank() -> Self {
        Self {
            task: String::new(),
            accept: String::new(),
            permission: Permission::ReadOnly,
        }
    }
}

impl Sheet {
    pub fn new(
        from: u64,
        from_label: impl Into<SharedString>,
        choices: Vec<Choice>,
        choice: usize,
        prefill: Prefill,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let task = cx.new(|cx| {
            let mut f = Field::new("要接手者做什麼", cx);
            if !prefill.task.is_empty() {
                f.set_text(prefill.task.clone(), cx);
            }
            f
        });
        let accept = cx.new(|cx| {
            let mut f = Field::new("怎樣算做完（可以不寫）", cx);
            if !prefill.accept.is_empty() {
                f.set_text(prefill.accept.clone(), cx);
            }
            f
        });
        let subs = vec![
            cx.subscribe_in(&task, window, |this, _, ev: &FieldEvent, window, cx| {
                match ev {
                    // 任務欄按 Enter 到驗收欄。
                    FieldEvent::Confirm => window.focus(&this.accept.focus_handle(cx), cx),
                    FieldEvent::Cancel => cx.emit(SheetEvent::Dismiss),
                    FieldEvent::Changed(_) => this.stale(cx),
                    _ => {}
                }
            }),
            cx.subscribe_in(
                &accept,
                window,
                |this, _, ev: &FieldEvent, _, cx| match ev {
                    FieldEvent::Confirm => this.send(cx),
                    FieldEvent::Cancel => cx.emit(SheetEvent::Dismiss),
                    FieldEvent::Changed(_) => this.stale(cx),
                    _ => {}
                },
            ),
        ];
        Self {
            focus: cx.focus_handle(),
            from,
            from_label: from_label.into(),
            choices,
            choice,
            task,
            accept,
            permission: prefill.permission,
            diff: DiffMode::Files,
            summary: true,
            preview: None,
            previewing: false,
            sending: false,
            error: None,
            _subs: subs,
        }
    }

    pub fn spec(&self, cx: &App) -> Option<Spec> {
        let to = self.choices.get(self.choice)?.target.clone();
        Some(Spec {
            from: self.from,
            to,
            task: self.task.read(cx).text().trim().to_owned(),
            acceptance: self.accept.read(cx).text().trim().to_owned(),
            summary: self.summary,
            output: None,
            notes: None,
            diff: self.diff,
            permission: self.permission,
            draft: false,
        })
    }

    /// 內容改了：之前的預覽不再是接手者會收到的。
    fn stale(&mut self, cx: &mut Context<Self>) {
        if self.preview.take().is_some() {
            cx.notify();
        }
    }

    pub fn preview(&mut self, cx: &mut Context<Self>) {
        if let Some(spec) = self.valid(cx) {
            self.previewing = true;
            cx.emit(SheetEvent::Preview(spec));
            cx.notify();
        }
    }

    fn send(&mut self, cx: &mut Context<Self>) {
        if self.sending {
            return;
        }
        if let Some(spec) = self.valid(cx) {
            self.sending = true;
            cx.emit(SheetEvent::Send(spec));
            cx.notify();
        }
    }

    fn valid(&mut self, cx: &mut Context<Self>) -> Option<Spec> {
        let spec = self.spec(cx)?;
        if spec.task.is_empty() {
            self.error = Some("要寫任務".into());
            cx.notify();
            return None;
        }
        self.error = None;
        Some(spec)
    }

    pub fn set_preview(&mut self, text: Result<String, String>, cx: &mut Context<Self>) {
        self.previewing = false;
        match text {
            Ok(t) => self.preview = Some(t.into()),
            Err(e) => self.error = Some(e.into()),
        }
        cx.notify();
    }

    /// 送不出去（plumed 拒絕了）：留著交接單，寫出原因。
    pub fn failed(&mut self, error: String, cx: &mut Context<Self>) {
        self.sending = false;
        self.error = Some(error.into());
        cx.notify();
    }

    fn row(t: &UiTokens, label: &'static str, body: impl IntoElement) -> impl IntoElement {
        div()
            .flex()
            .items_center()
            .gap(px(14.0))
            .min_h(px(34.0))
            .child(
                div()
                    .w(px(36.0))
                    .flex_none()
                    .text_size(px(13.0))
                    .text_color(color(t.color.ink_soft))
                    .child(label),
            )
            .child(div().flex_1().min_w_0().child(body))
    }
}

impl Render for Sheet {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = plume_kit::tokens(cx);
        let c = t.color;
        let this = cx.entity().downgrade();
        let set = |f: Setter| {
            let this = this.clone();
            move |i: usize, _: &mut Window, cx: &mut App| {
                let f = f.clone();
                this.update(cx, |s, cx| {
                    f(s, i);
                    s.stale(cx);
                    cx.notify();
                })
                .ok();
            }
        };
        let to = Segmented::new(
            "handoff-to",
            self.choices.iter().map(|c| c.label.clone()),
            self.choice,
        )
        .on_select(set(Rc::new(|s, i| s.choice = i)));
        let diff = Segmented::new(
            "handoff-diff",
            ["不帶變更", "檔案清單", "完整 diff"],
            match self.diff {
                DiffMode::None => 0,
                DiffMode::Files => 1,
                DiffMode::Full => 2,
            },
        )
        .on_select(set(Rc::new(|s, i| {
            s.diff = [DiffMode::None, DiffMode::Files, DiffMode::Full][i.min(2)]
        })));
        let summary = Segmented::new(
            "handoff-summary",
            ["帶上最後的回覆", "不帶"],
            if self.summary { 0 } else { 1 },
        )
        .on_select(set(Rc::new(|s, i| s.summary = i == 0)));
        let permission = Segmented::new(
            "handoff-permission",
            ["唯讀", "可以修改檔案"],
            match self.permission {
                Permission::ReadOnly => 0,
                Permission::Write => 1,
            },
        )
        .on_select(set(Rc::new(|s, i| {
            s.permission = if i == 0 {
                Permission::ReadOnly
            } else {
                Permission::Write
            }
        })));
        let field = |f: &Entity<Field>| {
            div()
                .border_1()
                .border_color(color(c.line_control))
                .rounded(px(SHAPE.radius_control))
                .bg(color(c.surface_card))
                .child(f.clone())
        };
        let preview = self.preview.clone().map(|text| {
            div()
                .id("handoff-preview")
                .mt(px(10.0))
                .max_h(px(260.0))
                .overflow_y_scroll()
                .p(px(12.0))
                .rounded(px(SHAPE.radius_control))
                .border_1()
                .border_color(hair(t))
                .bg(color(c.surface_glass))
                .font_family(fonts::MONO)
                .text_size(px(12.0))
                .line_height(px(18.0))
                .text_color(color(c.ink_body))
                .child(text)
        });
        let (p_this, s_this, d_this) = (this.clone(), this.clone(), this.clone());
        let footer = div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .mt(px(14.0))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(13.0))
                    .when_some(self.error.clone(), |d, e| {
                        d.text_color(color(c.state_error)).child(e)
                    })
                    .when(self.error.is_none(), |d| {
                        d.text_color(color(c.ink_soft))
                            .child("接手者空下來時才送；做完時它的回覆寫回交接單")
                    }),
            )
            .child(
                QuietButton::new(
                    "handoff-preview-btn",
                    if self.previewing {
                        "預覽中…"
                    } else {
                        "預覽全文"
                    },
                )
                .ghost()
                .on_click(move |_, _, cx| {
                    p_this.update(cx, |s, cx| s.preview(cx)).ok();
                }),
            )
            .child(
                QuietButton::new("handoff-cancel", "取消")
                    .ghost()
                    .keys("Esc")
                    .on_click(move |_, _, cx| {
                        d_this.update(cx, |_, cx| cx.emit(SheetEvent::Dismiss)).ok();
                    }),
            )
            .child(
                QuietButton::new(
                    "handoff-send",
                    if self.sending {
                        "送出中…"
                    } else {
                        "送出"
                    },
                )
                .keys("⌘↵")
                .disabled(self.sending)
                .on_click(move |_, _, cx| {
                    s_this.update(cx, |s, cx| s.send(cx)).ok();
                }),
            );
        div()
            .id("handoff-sheet")
            .key_context(KEY_CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &Send, _, cx| this.send(cx)))
            .on_action(cx.listener(|_, _: &Dismiss, _, cx| cx.emit(SheetEvent::Dismiss)))
            .on_mouse_down_out(cx.listener(|_, _, _, cx| cx.emit(SheetEvent::Dismiss)))
            .w(px(640.0))
            .p(px(18.0))
            .border_1()
            .border_color(color(c.line_control))
            .rounded(px(SHAPE.radius_panel))
            // 不透明的底：GPUI 裡半透明的底（即使 0.98）會讓後面終端的字明顯透出來。
            .bg(color(c.surface_card))
            .shadow(panel_shadows(t))
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .justify_between()
                    .mb(px(8.0))
                    .child(heading(t, "交接單", 18.0))
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(color(c.ink_soft))
                            .child("交給另一個代理，不用複製貼上"),
                    ),
            )
            .child(Self::row(
                t,
                "從",
                div()
                    .text_size(px(13.0))
                    .text_color(color(c.ink_body))
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .text_ellipsis()
                    .child(self.from_label.clone()),
            ))
            .child(Self::row(t, "交給", to))
            .child(Self::row(t, "任務", field(&self.task)))
            .child(Self::row(t, "驗收", field(&self.accept)))
            .child(Self::row(
                t,
                "帶上",
                div().flex().gap(px(8.0)).child(diff).child(summary),
            ))
            .child(Self::row(t, "權限", permission))
            .children(preview)
            .child(footer)
    }
}

/// 交接單上的狀態（顏色跟側欄一樣：進行中是藍，失敗是錯誤色）。
fn tone(s: State) -> Tone {
    match s {
        State::Running | State::Sent => Tone::Now,
        State::Failed => Tone::Error,
        _ => Tone::Quiet,
    }
}

/// 「終端 1 的 claude → 新的 codex（終端 4）· 唯讀 · 5 個檔案 · +20 −5」。
pub fn route(h: &Handoff) -> String {
    let from = match &h.from.agent {
        Some(a) => format!("終端 {} 的 {a}", h.from.session),
        None => format!("終端 {}", h.from.session),
    };
    let to = match (&h.to, h.to_session) {
        (Target::Terminal { session }, _) => format!("終端 {session}"),
        (Target::New { agent }, Some(s)) => format!("新的 {agent}（終端 {s}）"),
        (Target::New { agent }, None) => format!("新的 {agent}"),
    };
    let mut parts = vec![format!("{from} → {to}")];
    parts.push(
        match h.permission {
            Permission::ReadOnly => "唯讀",
            Permission::Write => "可以修改",
        }
        .into(),
    );
    if let Some(w) = &h.worktree {
        parts.push(w.stat.to_string());
    }
    parts.join(" · ")
}

/// 交接卡片上的動作。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardAction {
    /// 前往接手的終端。
    Go,
    Send,
    Cancel,
    Retry,
}

type OnAction = Rc<dyn Fn(u64, CardAction, &mut Window, &mut App)>;
pub type OnNew = Rc<dyn Fn(&mut Window, &mut App)>;
type Setter = Rc<dyn Fn(&mut Sheet, usize)>;

/// 「交接」分頁：新的在上面。
pub fn render_list(
    list: &[&Handoff],
    t: &UiTokens,
    on_new: OnNew,
    on_action: OnAction,
) -> AnyElement {
    let c = t.color;
    let head = div()
        .flex()
        .items_center()
        .justify_between()
        .px(px(16.0))
        .py(px(10.0))
        .border_b_1()
        .border_color(hair(t))
        .child(
            div()
                .text_size(px(13.0))
                .text_color(color(c.ink_soft))
                .child(if list.is_empty() {
                    "還沒有交接".to_string()
                } else {
                    format!("{} 張交接單", list.len())
                }),
        )
        .child(
            QuietButton::new("handoff-new", "交接…")
                .keys("⌘⇧H")
                .on_click(move |_, w, cx| on_new(w, cx)),
        );
    let cards = list.iter().map(|h| {
        let id = h.id;
        let act = |a: CardAction, label: &'static str, primary: bool| {
            let on_action = on_action.clone();
            let b = QuietButton::new(SharedString::from(format!("handoff-{id}-{label}")), label);
            let b = if primary { b } else { b.ghost() };
            b.on_click(move |_, w, cx| on_action(id, a, w, cx))
        };
        let mut actions = Vec::new();
        if h.to_session.is_some() && !matches!(h.state, State::Draft | State::Queued) {
            actions.push(act(CardAction::Go, "前往", false));
        }
        match h.state {
            State::Draft => actions.push(act(CardAction::Send, "送出", true)),
            State::Queued | State::Sent => actions.push(act(CardAction::Cancel, "取消", false)),
            State::Failed | State::Cancelled => actions.push(act(CardAction::Retry, "重試", false)),
            _ => {}
        }
        let quote = |text: String, line: gpui::Hsla, ink: gpui::Hsla| {
            div()
                .mt(px(8.0))
                .pl(px(10.0))
                .border_l_2()
                .border_color(line)
                .text_size(px(13.0))
                .line_height(px(20.0))
                .text_color(ink)
                .child(text)
        };
        let attempt = (h.attempt > 1).then(|| format!("第 {} 次", h.attempt));
        div()
            .id(("handoff-card", id))
            .px(px(16.0))
            .py(px(12.0))
            .border_b_1()
            .border_color(hair(t))
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap(px(8.0))
                    .child(
                        div()
                            .font_family(fonts::MONO)
                            .text_size(px(12.0))
                            .text_color(color(c.ink_soft))
                            .child(h.label()),
                    )
                    .child(plume_kit::status_text(t, h.state.name(), tone(h.state)))
                    .children(attempt.map(|a| {
                        div()
                            .text_size(px(12.0))
                            .text_color(color(c.ink_soft))
                            .child(a)
                    })),
            )
            .child(
                div()
                    .mt(px(4.0))
                    .text_size(px(14.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(color(c.ink_body))
                    .child(h.task.lines().next().unwrap_or("").to_owned()),
            )
            .child(
                div()
                    .mt(px(2.0))
                    .text_size(px(12.0))
                    .text_color(color(c.ink_soft))
                    .child(route(h)),
            )
            // 結果是接手者的話：粉色的引文線（粉只用在計劃線、引文、待續）。
            .children(
                h.result
                    .clone()
                    .map(|r| quote(clip_lines(&r, 8), color(c.voice_b), color(c.ink_body))),
            )
            .children(
                h.error
                    .clone()
                    .map(|e| quote(e, color(c.state_error), color(c.state_error))),
            )
            .when(!actions.is_empty(), |d| {
                d.child(div().mt(px(10.0)).flex().gap(px(8.0)).children(actions))
            })
    });
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .child(head)
        .child(
            div()
                .id("handoff-list")
                .flex()
                .flex_col()
                .flex_1()
                .overflow_y_scroll()
                .children(cards)
                .when(list.is_empty(), |d| {
                    d.child(
                        div()
                            .p(px(16.0))
                            .text_size(px(13.0))
                            .line_height(px(20.0))
                            .text_color(color(c.ink_soft))
                            .child("把一段工作交給另一個代理時，交接單會放在這裡：排隊、進行、做完時它的回覆。"),
                    )
                }),
        )
        .into_any_element()
}

/// 最多幾行，太長的加「…」。
fn clip_lines(text: &str, n: usize) -> String {
    let lines: Vec<&str> = text.lines().collect();
    if lines.len() <= n {
        return text.to_owned();
    }
    format!("{}\n…", lines[..n].join("\n"))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn routes_and_clipping() {
        let h: Handoff = serde_json::from_value(serde_json::json!({
            "id": 3,
            "from": {"session": 1, "agent": "claude"},
            "to": {"kind": "new", "agent": "codex"},
            "to_session": 4,
            "task": "審閱",
            "state": "running",
            "created": 0,
            "updated": 0,
            "worktree": {"root": "/w", "stat": {"files": 2, "insertions": 13, "deletions": 3}}
        }))
        .unwrap();
        assert_eq!(
            route(&h),
            "終端 1 的 claude → 新的 codex（終端 4） · 唯讀 · 2 個檔案 · +13 −3"
        );
        assert_eq!(clip_lines("a\nb\nc", 2), "a\nb\n…");
        assert_eq!(clip_lines("a\nb", 2), "a\nb");
    }
}
