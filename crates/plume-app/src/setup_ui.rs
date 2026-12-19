//! 代理與命令列工具：檢查、動作（讓 Plume 認得代理、連結 `plume`）與顯示那幾列。設定視窗與歡迎設定共用。

use std::path::PathBuf;

use gpui::{AnyElement, ClipboardItem, Context, SharedString, div, prelude::*, px};
use plume_agents::hooks::Agent;
use plume_i18n::t;
use plume_kit::plume_theme::fonts;
use plume_kit::{QuietButton, color};

use crate::setup::{CliLink, Setup};

/// 檢查的結果與最後一個動作的狀態。
#[derive(Default)]
pub struct SetupState {
    /// None：還在檢查。
    pub setup: Option<Setup>,
    pub busy: bool,
    /// 最後一個動作的結果：內容、是不是錯誤。
    pub note: Option<(SharedString, bool)>,
}

/// 用這些列的畫面（設定視窗、歡迎設定）。
pub trait SetupHost: Sized + 'static {
    fn state(&mut self) -> &mut SetupState;
    fn state_ref(&self) -> &SetupState;
    /// 做完一個動作（已經開始重新檢查）。
    fn acted(&mut self, _cx: &mut Context<Self>) {}
}

/// 這個 plume、家目錄、使用者的 shell。
pub fn context() -> Option<(PathBuf, PathBuf, PathBuf)> {
    let plume = std::env::current_exe().ok()?;
    let home = PathBuf::from(std::env::var_os("HOME")?);
    let shell = std::env::var_os("SHELL")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| PathBuf::from("/bin/zsh"));
    Some((plume, home, shell))
}

/// 重新檢查代理與命令列工具。
pub fn recheck<V: SetupHost>(this: &mut V, cx: &mut Context<V>) {
    let Some((plume, home, shell)) = context() else {
        this.state().note = Some((t!("err-own-path-or-home").into(), true));
        return;
    };
    cx.spawn(async move |view, cx| {
        let setup = cx
            .background_spawn(async move { crate::setup::check(&plume, &home, &shell) })
            .await;
        view.update(cx, |s: &mut V, cx| {
            s.state().setup = Some(setup);
            cx.notify();
        })
        .ok();
    })
    .detach();
}

/// 在背景做一件事，做完寫出結果、重新檢查。
pub fn act<V: SetupHost>(
    this: &mut V,
    job: impl FnOnce() -> Result<String, String> + Send + 'static,
    cx: &mut Context<V>,
) {
    if this.state_ref().busy {
        return;
    }
    this.state().busy = true;
    this.state().note = None;
    cx.spawn(async move |view, cx| {
        let r = cx.background_spawn(async move { job() }).await;
        view.update(cx, |s: &mut V, cx| {
            s.state().busy = false;
            s.state().note = Some(match r {
                Ok(m) => (m.into(), false),
                Err(e) => (e.into(), true),
            });
            recheck(s, cx);
            s.acted(cx);
            cx.notify();
        })
        .ok();
    })
    .detach();
    cx.notify();
}

pub fn integrate<V: SetupHost>(this: &mut V, agent: Agent, cx: &mut Context<V>) {
    let Some((plume, home, _)) = context() else {
        return;
    };
    act(
        this,
        move || {
            let mut m = crate::setup::integrate(agent, &plume, &home)?;
            if agent == Agent::Codex {
                m = t!("hooks-codex-trust", m = m);
            }
            Ok(m)
        },
        cx,
    );
}

pub fn link<V: SetupHost>(this: &mut V, target: PathBuf, cx: &mut Context<V>) {
    let Some((plume, ..)) = context() else {
        return;
    };
    act(
        this,
        move || {
            crate::setup::link_cli(&plume, &target)?;
            Ok(t!("cli-linked", path = target.display().to_string()))
        },
        cx,
    );
}

pub fn render_agent<V: SetupHost>(
    this: &V,
    a: &crate::setup::AgentSetup,
    cx: &mut Context<V>,
) -> AnyElement {
    let t = plume_kit::tokens(cx);
    let c = t.color;
    let soft = |s: String| {
        div()
            .min_w_0()
            .text_size(px(13.0))
            .text_color(color(c.ink_soft))
            .child(s)
    };
    let agent = a.agent;
    let button = |label: String, cx: &mut Context<V>| {
        QuietButton::new(
            SharedString::from(format!("integrate-{}", a.command)),
            label,
        )
        .disabled(this.state_ref().busy)
        .on_click(cx.listener(move |s, _, _, cx| integrate(s, agent, cx)))
    };
    let (state, action): (AnyElement, Option<AnyElement>) = match (&a.exe, &a.status) {
        (None, _) => (
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(soft(t!("agent-missing", cmd = a.command)))
                .child(
                    div()
                        .font_family(fonts::MONO)
                        .text_size(px(12.0))
                        .text_color(color(c.ink_body))
                        .child(a.install_hint()),
                )
                .into_any_element(),
            Some({
                let hint = a.install_hint();
                QuietButton::new(
                    SharedString::from(format!("copy-{}", a.command)),
                    t!("copy"),
                )
                .ghost()
                .on_click(move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(hint.into()))
                })
                .into_any_element()
            }),
        ),
        (Some(_), Err(e)) => (
            div()
                .text_size(px(13.0))
                .text_color(color(c.state_error))
                .child(e.clone())
                .into_any_element(),
            None,
        ),
        (Some(exe), Ok(st)) if st.current => (
            div()
                .flex()
                .flex_col()
                .min_w_0()
                .child(
                    div()
                        .text_size(px(13.0))
                        .text_color(color(c.voice_a))
                        .child(t!("agent-known")),
                )
                .child(soft(crate::workbench::tilde(exe)))
                .into_any_element(),
            None,
        ),
        (Some(_), Ok(st)) if st.hooks > 0 => (
            soft(t!("agent-hooks-elsewhere")).into_any_element(),
            Some(button(t!("update"), cx).into_any_element()),
        ),
        (Some(_), Ok(_)) => (
            soft(t!("agent-unknown")).into_any_element(),
            Some(button(t!("agent-integrate"), cx).into_any_element()),
        ),
    };
    div()
        .flex()
        .items_center()
        .gap(px(10.0))
        .child(div().flex_1().min_w_0().child(state))
        .children(action)
        .into_any_element()
}

pub fn render_cli<V: SetupHost>(this: &V, setup: &Setup, cx: &mut Context<V>) -> AnyElement {
    let t = plume_kit::tokens(cx);
    let c = t.color;
    let soft = |s: String| {
        div()
            .min_w_0()
            .text_size(px(13.0))
            .text_color(color(c.ink_soft))
            .child(s)
    };
    let (state, action): (AnyElement, Option<AnyElement>) = match &setup.cli {
        CliLink::Linked(p) => (
            soft(t!("cli-everywhere", path = crate::workbench::tilde(p))).into_any_element(),
            None,
        ),
        CliLink::Other(p) => (
            soft(t!("cli-other", path = crate::workbench::tilde(p))).into_any_element(),
            None,
        ),
        CliLink::Can(p) => {
            let target = p.clone();
            (
                soft(t!("cli-only-inside")).into_any_element(),
                Some(
                    QuietButton::new(
                        "link-cli",
                        t!(
                            "cli-link-to",
                            path = crate::workbench::tilde(p.parent().unwrap_or(p))
                        ),
                    )
                    .disabled(this.state_ref().busy)
                    .on_click(cx.listener(move |s, _, _, cx| link(s, target.clone(), cx)))
                    .into_any_element(),
                ),
            )
        }
        CliLink::Manual(cmd) => {
            let copy = cmd.clone();
            (
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(soft(t!("cli-manual")))
                    .child(
                        div()
                            .font_family(fonts::MONO)
                            .text_size(px(12.0))
                            .text_color(color(c.ink_body))
                            .child(cmd.clone()),
                    )
                    .into_any_element(),
                Some(
                    QuietButton::new("copy-cli", t!("copy"))
                        .ghost()
                        .on_click(move |_, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()))
                        })
                        .into_any_element(),
                ),
            )
        }
    };
    div()
        .flex()
        .items_center()
        .gap(px(10.0))
        .child(div().flex_1().min_w_0().child(state))
        .children(action)
        .into_any_element()
}
