//! 廣播（M4-07）的確認：同一句話貼給幾個代理並按 Enter。
//!
//! 浮在終端區上面，和交接單一樣 ⌘↵ 送出、Esc 關閉（共用交接單的按鍵範圍）。送出前就列出收件者
//! （plumed 的 dry run）：誰會收到、誰不送與原因；真的送出時 plumed 再判斷一次，並寫進審計日誌。
#![cfg_attr(not(unix), allow(dead_code))]

use gpui::{
    AnyElement, App, Context, Entity, EventEmitter, FocusHandle, Focusable, SharedString,
    Subscription, Window, div, prelude::*, px,
};
use plume_ipc::BroadcastSpec;
use plume_kit::field::{Field, FieldEvent};
use plume_kit::plume_theme::SHAPE;
use plume_kit::{QuietButton, Segmented, color, heading, panel_shadows};

use crate::handoffs::{Dismiss, KEY_CONTEXT, Send, Sheet};

/// 廣播的收件者，給人確認：「II codex」、會不會送、不送的原因。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recipient {
    pub label: SharedString,
    pub send: bool,
    pub reason: Option<SharedString>,
}

#[derive(Clone, Debug)]
pub enum TuttiEvent {
    /// 列出收件者（dry run）。
    Recipients(BroadcastSpec),
    Send(BroadcastSpec),
    Dismiss,
}

/// 廣播能限定的代理：（顯示的名字、檢測清單的名稱）；第一個是所有的代理。
const TUTTI_AGENTS: [(&str, Option<&str>); 3] = [
    ("所有代理", None),
    ("Claude Code", Some("claude")),
    ("Codex", Some("codex")),
];

/// 廣播的浮層。
pub struct Tutti {
    focus: FocusHandle,
    from: Option<u64>,
    from_label: SharedString,
    text: Entity<Field>,
    agent: usize,
    /// None：還在問 plumed。
    recipients: Option<Vec<Recipient>>,
    sending: bool,
    error: Option<SharedString>,
    _subs: Vec<Subscription>,
}

impl EventEmitter<TuttiEvent> for Tutti {}

impl Focusable for Tutti {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.text.focus_handle(cx)
    }
}

impl Tutti {
    pub fn new(
        from: Option<u64>,
        from_label: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let text = cx.new(|cx| Field::new("要對每個代理說的話", cx));
        let subs =
            vec![
                cx.subscribe_in(&text, window, |this, _, ev: &FieldEvent, _, cx| match ev {
                    FieldEvent::Confirm => this.send(cx),
                    FieldEvent::Cancel => cx.emit(TuttiEvent::Dismiss),
                    FieldEvent::Changed(_) if this.error.take().is_some() => cx.notify(),
                    _ => {}
                }),
            ];
        Self {
            focus: cx.focus_handle(),
            from,
            from_label: from_label.into(),
            text,
            agent: 0,
            recipients: None,
            sending: false,
            error: None,
            _subs: subs,
        }
    }

    pub fn spec(&self, cx: &App, dry_run: bool) -> BroadcastSpec {
        BroadcastSpec {
            from: self.from,
            to: Vec::new(),
            agent: TUTTI_AGENTS[self.agent].1.map(str::to_owned),
            text: self.text.read(cx).text().trim().to_owned(),
            dry_run,
        }
    }

    /// 重新列出收件者（打開時、換了限定的代理時）。
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.recipients = None;
        cx.emit(TuttiEvent::Recipients(self.spec(cx, true)));
        cx.notify();
    }

    pub fn set_recipients(&mut self, list: Result<Vec<Recipient>, String>, cx: &mut Context<Self>) {
        match list {
            Ok(l) => self.recipients = Some(l),
            Err(e) => {
                self.recipients = Some(Vec::new());
                self.error = Some(e.into());
            }
        }
        cx.notify();
    }

    fn send(&mut self, cx: &mut Context<Self>) {
        if self.sending {
            return;
        }
        let spec = self.spec(cx, false);
        self.error = if spec.text.is_empty() {
            Some("要寫內容".into())
        } else if !self
            .recipients
            .as_ref()
            .is_some_and(|l| l.iter().any(|r| r.send))
        {
            Some("沒有會收到的代理".into())
        } else {
            None
        };
        if self.error.is_none() {
            self.sending = true;
            cx.emit(TuttiEvent::Send(spec));
        }
        cx.notify();
    }

    /// 送不出去：留著，寫出原因。
    pub fn failed(&mut self, error: String, cx: &mut Context<Self>) {
        self.sending = false;
        self.error = Some(error.into());
        cx.notify();
    }
}

impl Render for Tutti {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = plume_kit::tokens(cx);
        let c = t.color;
        let this = cx.entity().downgrade();
        let pick = {
            let this = this.clone();
            move |i: usize, _: &mut Window, cx: &mut App| {
                this.update(cx, |s, cx| {
                    if s.agent != i {
                        s.agent = i;
                        s.refresh(cx);
                    }
                })
                .ok();
            }
        };
        let agents =
            Segmented::new("tutti-agent", TUTTI_AGENTS.map(|(l, _)| l), self.agent).on_select(pick);
        let list: AnyElement = match &self.recipients {
            None => div()
                .text_size(px(13.0))
                .text_color(color(c.ink_soft))
                .child("找收件者…")
                .into_any_element(),
            Some(l) if l.is_empty() => div()
                .text_size(px(13.0))
                .text_color(color(c.ink_soft))
                .child("沒有其他開著代理的終端")
                .into_any_element(),
            Some(l) => div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .children(l.iter().map(|r| {
                    div()
                        .flex()
                        .items_baseline()
                        .gap(px(10.0))
                        .text_size(px(13.0))
                        .child(
                            div()
                                .w(px(110.0))
                                .flex_none()
                                .text_color(color(if r.send { c.ink_body } else { c.ink_soft }))
                                .child(r.label.clone()),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_color(color(if r.send { c.voice_a } else { c.ink_soft }))
                                .child(match &r.reason {
                                    _ if r.send => SharedString::from("會收到"),
                                    Some(why) => format!("不送：{why}").into(),
                                    None => "不送".into(),
                                }),
                        )
                }))
                .into_any_element(),
        };
        let count = self
            .recipients
            .as_ref()
            .map(|l| l.iter().filter(|r| r.send).count());
        let (s_this, d_this) = (this.clone(), this.clone());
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
                            .child("貼進每個代理的輸入框並按 Enter；記進審計日誌")
                    }),
            )
            .child(
                QuietButton::new("tutti-cancel", "取消")
                    .ghost()
                    .keys("Esc")
                    .on_click(move |_, _, cx| {
                        d_this.update(cx, |_, cx| cx.emit(TuttiEvent::Dismiss)).ok();
                    }),
            )
            .child(
                QuietButton::new(
                    "tutti-send",
                    match (self.sending, count) {
                        (true, _) => SharedString::from("送出中…"),
                        (false, Some(n)) if n > 0 => format!("送給 {n} 個").into(),
                        _ => "送出".into(),
                    },
                )
                .keys("⌘↵")
                .primary()
                .disabled(self.sending || count == Some(0))
                .on_click(move |_, _, cx| {
                    s_this.update(cx, |s, cx| s.send(cx)).ok();
                }),
            );
        div()
            .id("tutti-sheet")
            .key_context(KEY_CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &Send, _, cx| this.send(cx)))
            .on_action(cx.listener(|_, _: &Dismiss, _, cx| cx.emit(TuttiEvent::Dismiss)))
            .on_mouse_down_out(cx.listener(|_, _, _, cx| cx.emit(TuttiEvent::Dismiss)))
            .w(px(640.0))
            .p(px(18.0))
            .border_1()
            .border_color(color(c.line_control))
            .rounded(px(SHAPE.radius_panel))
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
                    .child(heading(t, "廣播", 18.0))
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(color(c.ink_soft))
                            .child("同一句話告訴幾個代理"),
                    ),
            )
            .child(Sheet::row(
                t,
                "從",
                div()
                    .text_size(px(13.0))
                    .text_color(color(c.ink_body))
                    .child(self.from_label.clone()),
            ))
            .child(Sheet::row(
                t,
                "內容",
                div()
                    .border_1()
                    .border_color(color(c.line_control))
                    .rounded(px(SHAPE.radius_control))
                    .bg(color(c.surface_card))
                    .child(self.text.clone()),
            ))
            .child(Sheet::row(t, "收件", agents))
            .child(
                div()
                    .mt(px(6.0))
                    .ml(px(50.0))
                    .p(px(12.0))
                    .rounded(px(SHAPE.radius_control))
                    .bg(color(c.surface_glass))
                    .child(list),
            )
            .child(footer)
    }
}
