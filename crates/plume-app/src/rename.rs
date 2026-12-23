//! 為分頁取名：浮在上面的一張小紙，一個輸入框。留空就回到自動的名稱（終端或工作區的名稱）。

use gpui::{
    App, Context, Entity, EventEmitter, FocusHandle, Focusable, Subscription, Window, div,
    prelude::*, px,
};
use plume_i18n::t;
use plume_kit::field::{Field, FieldEvent};
use plume_kit::{Button, Glyph};

use crate::handoffs::{Dismiss, KEY_CONTEXT, Send, frame, title};

pub enum RenameEvent {
    /// 新的名稱；空的是回到自動。
    Set(String),
    Dismiss,
}

pub struct Rename {
    focus: FocusHandle,
    text: Entity<Field>,
    _sub: Subscription,
}

impl EventEmitter<RenameEvent> for Rename {}

impl Focusable for Rename {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.text.focus_handle(cx)
    }
}

impl Rename {
    /// `automatic`：不取名時的名稱（輸入框空著時淡淡地寫著）。
    pub fn new(
        now: Option<String>,
        automatic: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let text = cx.new(|cx| {
            let mut f = Field::new(automatic, cx);
            if let Some(n) = now {
                f.set_text(n, cx);
            }
            f
        });
        let sub = cx.subscribe_in(&text, window, |this, _, ev: &FieldEvent, _, cx| match ev {
            FieldEvent::Confirm => this.set(cx),
            FieldEvent::Cancel => cx.emit(RenameEvent::Dismiss),
            _ => {}
        });
        Self {
            focus: cx.focus_handle(),
            text,
            _sub: sub,
        }
    }

    fn set(&mut self, cx: &mut Context<Self>) {
        let text = self.text.read(cx).text().trim().to_owned();
        cx.emit(RenameEvent::Set(text));
    }
}

impl Render for Rename {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = plume_kit::tokens(cx);
        frame(t, "rename-sheet")
            .w(px(520.0))
            .key_context(KEY_CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &Send, _, cx| this.set(cx)))
            .on_action(cx.listener(|_, _: &Dismiss, _, cx| cx.emit(RenameEvent::Dismiss)))
            .on_mouse_down_out(cx.listener(|_, _, _, cx| cx.emit(RenameEvent::Dismiss)))
            .child(title(t, t!("rename-tab-title"), t!("rename-tab-note")))
            .child(self.text.clone())
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(24.0))
                    .mt(px(24.0))
                    .child(
                        Button::new("rename-cancel", t!("cancel"))
                            .small()
                            .glyph(Glyph::Close)
                            .keys("Esc")
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(RenameEvent::Dismiss))),
                    )
                    .child(
                        Button::new("rename-set", t!("rename-tab-set"))
                            .keys("↵")
                            .primary()
                            .on_click(cx.listener(|this, _, _, cx| this.set(cx))),
                    ),
            )
    }
}
