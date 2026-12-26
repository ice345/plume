//! 代理與命令列工具：檢查、動作（讓 Plume 認得代理、連結 `plume`）與顯示那幾列。設定視窗與歡迎設定共用。

use std::path::PathBuf;

use gpui::{AnyElement, ClipboardItem, Context, SharedString, div, prelude::*, px};
use plume_agents::hooks::Agent;
use plume_i18n::t;
use plume_kit::{Button, color};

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

/// 一列的三個部分：狀態（標籤下面那行）、右邊的按鈕、整列寬的補充（要複製的命令）。
pub struct Parts {
    pub state: AnyElement,
    pub action: Option<AnyElement>,
    pub below: Option<AnyElement>,
}

impl Parts {
    /// 放進設定式的一列。
    pub fn row(self, label: impl Into<SharedString>) -> plume_kit::form::Row {
        let mut r = plume_kit::form::Row::new(label).subtitle(self.state);
        if let Some(a) = self.action {
            r = r.control(a);
        }
        if let Some(b) = self.below {
            r = r.below(b);
        }
        r
    }
}

/// 狀態那一行：一般是淡色的字；好的是藍色，錯的是紅色。
fn status(t: &plume_kit::plume_theme::UiTokens, s: String, tone: Tone) -> AnyElement {
    let c = t.color;
    div()
        .min_w_0()
        .text_size(px(13.0))
        .line_height(px(20.0))
        .text_color(color(match tone {
            Tone::Soft => c.ink_soft,
            Tone::Good => c.voice_a,
            Tone::Bad => c.state_error,
        }))
        .child(s)
        .into_any_element()
}

#[derive(Clone, Copy)]
enum Tone {
    Soft,
    Good,
    Bad,
}

/// 複製一段字的按鈕。
fn copy_button(id: impl Into<SharedString>, text: String) -> AnyElement {
    Button::new(id.into(), t!("copy"))
        .small()
        .on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(text.clone())))
        .into_any_element()
}

pub fn agent_parts<V: SetupHost>(
    this: &V,
    a: &crate::setup::AgentSetup,
    cx: &mut Context<V>,
) -> Parts {
    let t = plume_kit::tokens(cx);
    let agent = a.agent;
    let button = |label: String, cx: &mut Context<V>| {
        Button::new(
            SharedString::from(format!("integrate-{}", a.command)),
            label,
        )
        .small()
        .glyph(plume_kit::Glyph::Plus)
        .disabled(this.state_ref().busy)
        .on_click(cx.listener(move |s, _, _, cx| integrate(s, agent, cx)))
        .into_any_element()
    };
    match (&a.exe, &a.status) {
        (None, _) => Parts {
            state: status(t, t!("agent-missing", cmd = a.command), Tone::Soft),
            action: Some(copy_button(
                format!("copy-{}", a.command),
                a.install_hint().to_string(),
            )),
            below: Some(plume_kit::form::code_block(t, a.install_hint()).into_any_element()),
        },
        (Some(_), Err(e)) => Parts {
            state: status(t, e.clone(), Tone::Bad),
            action: None,
            below: None,
        },
        (Some(exe), Ok(st)) if st.current => Parts {
            state: status(
                t,
                format!("{} · {}", t!("agent-known"), crate::workbench::tilde(exe)),
                Tone::Good,
            ),
            action: None,
            below: None,
        },
        (Some(_), Ok(st)) if st.hooks > 0 => Parts {
            state: status(t, t!("agent-hooks-elsewhere"), Tone::Soft),
            action: Some(button(t!("update"), cx)),
            below: None,
        },
        (Some(_), Ok(_)) => Parts {
            state: status(t, t!("agent-unknown"), Tone::Soft),
            action: Some(button(t!("agent-integrate"), cx)),
            below: None,
        },
    }
}

pub fn cli_parts<V: SetupHost>(this: &V, setup: &Setup, cx: &mut Context<V>) -> Parts {
    let t = plume_kit::tokens(cx);
    match &setup.cli {
        CliLink::Linked(p) => Parts {
            state: status(
                t,
                t!("cli-everywhere", path = crate::workbench::tilde(p)),
                Tone::Good,
            ),
            action: None,
            below: None,
        },
        CliLink::Other(p) => Parts {
            state: status(
                t,
                t!("cli-other", path = crate::workbench::tilde(p)),
                Tone::Soft,
            ),
            action: None,
            below: None,
        },
        CliLink::Can(p) => {
            let target = p.clone();
            Parts {
                state: status(
                    t,
                    t!(
                        "cli-only-inside",
                        path = crate::workbench::tilde(p.parent().unwrap_or(p))
                    ),
                    Tone::Soft,
                ),
                action: Some(
                    Button::new("link-cli", t!("cli-link"))
                        .small()
                        .glyph(plume_kit::Glyph::Plus)
                        .disabled(this.state_ref().busy)
                        .on_click(cx.listener(move |s, _, _, cx| link(s, target.clone(), cx)))
                        .into_any_element(),
                ),
                below: None,
            }
        }
        CliLink::Manual(cmd) => Parts {
            state: status(t, t!("cli-manual"), Tone::Soft),
            action: Some(copy_button("copy-cli", cmd.clone())),
            below: Some(plume_kit::form::code_block(t, cmd.clone()).into_any_element()),
        },
    }
}
