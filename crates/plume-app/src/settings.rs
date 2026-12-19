//! 設定（M5-02）：⌘, 打開，浮在終端區上面，Esc 關閉。
//!
//! 外觀（光線、終端配色、字級）改了就寫回設定檔（保留註解，見 `plume_config::write`），
//! 再由 Workbench 照設定檔重新載入，和手改設定檔走同一條路。代理（讓 Plume 認得它）與命令列工具
//! 在背景檢查（要問登入 shell 的 PATH），做完再檢查一次。

use std::path::PathBuf;

use gpui::{
    AnyElement, App, ClipboardItem, Context, EventEmitter, FocusHandle, Focusable, SharedString,
    Window, div, prelude::*, px,
};
use plume_agents::hooks::Agent;
use plume_config::{Change, Value};
use plume_i18n::{Lang, t};
use plume_kit::plume_theme::{Light, SHAPE, UiTokens, fonts};
use plume_kit::{QuietButton, Segmented, color, heading, panel_shadows};

use crate::handoffs::{Dismiss, KEY_CONTEXT};
use crate::setup::{CliLink, Setup};

pub enum SettingsEvent {
    /// 設定檔改了：照它重新載入。
    Changed,
    Dismiss,
}

/// 字級的選項。
const SIZES: [f32; 5] = [12.0, 13.0, 14.0, 15.0, 16.0];

pub struct Settings {
    focus: FocusHandle,
    config: plume_config::Config,
    /// None：還在檢查。
    setup: Option<Setup>,
    busy: bool,
    /// 最後一個動作的結果：內容、是不是錯誤。
    note: Option<(SharedString, bool)>,
}

impl EventEmitter<SettingsEvent> for Settings {}

impl Focusable for Settings {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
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

impl Settings {
    pub fn new(config: plume_config::Config, cx: &mut Context<Self>) -> Self {
        let mut s = Self {
            focus: cx.focus_handle(),
            config,
            setup: None,
            busy: false,
            note: None,
        };
        s.recheck(cx);
        s
    }

    /// 重新檢查代理與命令列工具。
    fn recheck(&mut self, cx: &mut Context<Self>) {
        let Some((plume, home, shell)) = context() else {
            self.note = Some((t!("err-own-path-or-home").into(), true));
            return;
        };
        cx.spawn(async move |this, cx| {
            let setup = cx
                .background_spawn(async move { crate::setup::check(&plume, &home, &shell) })
                .await;
            this.update(cx, |s: &mut Settings, cx| {
                s.setup = Some(setup);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// 設定檔重新載入之後（不管是這裡改的還是手改的）。
    pub fn set_config(&mut self, config: plume_config::Config, cx: &mut Context<Self>) {
        self.config = config;
        cx.notify();
    }

    fn write(&mut self, changes: Vec<Change>, cx: &mut Context<Self>) {
        let Some(path) = plume_config::path() else {
            self.note = Some((t!("err-no-config-path").into(), true));
            cx.notify();
            return;
        };
        match plume_config::write(&path, &changes) {
            Ok(()) => {
                self.note = None;
                cx.emit(SettingsEvent::Changed);
            }
            Err(e) => self.note = Some((e.into(), true)),
        }
        cx.notify();
    }

    /// 在背景做一件事，做完寫出結果、重新檢查。
    fn act(
        &mut self,
        job: impl FnOnce() -> Result<String, String> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.note = None;
        cx.spawn(async move |this, cx| {
            let r = cx.background_spawn(async move { job() }).await;
            this.update(cx, |s: &mut Settings, cx| {
                s.busy = false;
                s.note = Some(match r {
                    Ok(m) => (m.into(), false),
                    Err(e) => (e.into(), true),
                });
                s.recheck(cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn integrate(&mut self, agent: Agent, cx: &mut Context<Self>) {
        let Some((plume, home, _)) = context() else {
            return;
        };
        self.act(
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

    fn link(&mut self, target: PathBuf, cx: &mut Context<Self>) {
        let Some((plume, ..)) = context() else {
            return;
        };
        self.act(
            move || {
                crate::setup::link_cli(&plume, &target)?;
                Ok(t!("cli-linked", path = target.display().to_string()))
            },
            cx,
        );
    }

    fn open_config_file(&mut self, cx: &mut Context<Self>) {
        let Some(path) = plume_config::path() else {
            return;
        };
        self.act(
            move || {
                plume_config::ensure(&path)?;
                let ok = std::process::Command::new("/usr/bin/open")
                    .arg("-t")
                    .arg(&path)
                    .status()
                    .is_ok_and(|s| s.success());
                if ok {
                    Ok(t!("config-opened"))
                } else {
                    Err(t!("err-cant-open", path = path.display().to_string()))
                }
            },
            cx,
        );
    }

    fn render_agent(&self, a: &crate::setup::AgentSetup, cx: &mut Context<Self>) -> AnyElement {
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
        let button = |label: String, cx: &mut Context<Self>| {
            QuietButton::new(
                SharedString::from(format!("integrate-{}", a.command)),
                label,
            )
            .disabled(self.busy)
            .on_click(cx.listener(move |s, _, _, cx| s.integrate(agent, cx)))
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
        row(
            t,
            a.label,
            div()
                .flex()
                .items_center()
                .gap(px(10.0))
                .child(div().flex_1().min_w_0().child(state))
                .children(action),
        )
    }

    fn render_cli(&self, setup: &Setup, cx: &mut Context<Self>) -> AnyElement {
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
                        .disabled(self.busy)
                        .on_click(cx.listener(move |s, _, _, cx| s.link(target.clone(), cx)))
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
        row(
            t,
            "plume",
            div()
                .flex()
                .items_center()
                .gap(px(10.0))
                .child(div().flex_1().min_w_0().child(state))
                .children(action),
        )
    }
}

/// 分段選擇選了第 i 個：寫進設定檔。
fn pick(
    cx: &mut Context<Settings>,
    changes: impl Fn(usize) -> Vec<Change> + 'static,
) -> impl Fn(usize, &mut Window, &mut App) + 'static {
    let this = cx.entity().downgrade();
    move |i, _, cx| {
        this.update(cx, |s, cx| s.write(changes(i), cx)).ok();
    }
}

/// 一列：左邊標籤，右邊內容。
fn row(t: &UiTokens, label: impl Into<SharedString>, body: impl IntoElement) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap(px(14.0))
        .min_h(px(38.0))
        .child(
            div()
                .w(px(112.0))
                .flex_none()
                .text_size(px(13.0))
                .text_color(color(t.color.ink_muted))
                .child(label.into()),
        )
        .child(div().flex_1().min_w_0().child(body))
        .into_any_element()
}

/// 區段標題與說明。
fn section(t: &UiTokens, title: String, note: Option<String>) -> AnyElement {
    div()
        .flex()
        .items_baseline()
        .gap(px(10.0))
        .mt(px(14.0))
        .mb(px(2.0))
        .child(heading(t, title, 15.0))
        .children(note.map(|n| {
            div()
                .min_w_0()
                .text_size(px(12.0))
                .text_color(color(t.color.ink_soft))
                .child(n)
        }))
        .into_any_element()
}

impl Render for Settings {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = plume_kit::tokens(cx);
        let c = t.color;
        let light = plume_kit::light(cx);
        let lights = Segmented::new(
            "settings-light",
            [
                t!("light-morning"),
                t!("light-afternoon"),
                t!("light-night"),
                t!("light-auto"),
            ],
            if self.config.ui.auto_light {
                Light::ALL.len()
            } else {
                Light::ALL.iter().position(|l| *l == light).unwrap_or(0)
            },
        )
        .on_select(pick(cx, |i| {
            let name = Light::ALL.get(i).map_or("auto", |l| l.name());
            vec![Change::new("ui", "light", Value::Str(name.to_string()))]
        }));
        let sound = self.config.ui.sound;
        let sounds = Segmented::new("settings-sound", [t!("off"), t!("on")], usize::from(sound))
            .on_select(pick(cx, |i| {
                if i == 1 {
                    crate::sound::preview();
                }
                // 關是預設：拿掉這一項。
                let v = if i == 1 {
                    Value::Bool(true)
                } else {
                    Value::Remove
                };
                vec![Change::new("ui", "sound", v)]
            }));
        let theme = Segmented::new(
            "settings-theme",
            [
                t!("theme-follow"),
                t!("theme-light"),
                t!("theme-afternoon"),
                t!("theme-dark"),
            ],
            match self.config.terminal.theme {
                None => 0,
                Some(plume_config::ThemeName::PlumeLight) => 1,
                Some(plume_config::ThemeName::PlumeAfternoon) => 2,
                Some(plume_config::ThemeName::PlumeDark) => 3,
            },
        )
        .on_select(pick(cx, |i| {
            let v = match i {
                1 => Value::Str("plume-light".into()),
                2 => Value::Str("plume-afternoon".into()),
                3 => Value::Str("plume-dark".into()),
                _ => Value::Remove,
            };
            vec![Change::new("terminal", "theme", v)]
        }));
        // 語言的名稱用那個語言自己的寫法，不跟著介面語言變。
        let languages = Segmented::new(
            "settings-language",
            std::iter::once(t!("language-system"))
                .chain(Lang::ALL.iter().map(|l| l.native_name().to_string())),
            match self.config.ui.language {
                None => 0,
                Some(l) => 1 + Lang::ALL.iter().position(|x| *x == l).unwrap_or(0),
            },
        )
        .on_select(pick(cx, |i| {
            let v = match i.checked_sub(1).and_then(|i| Lang::ALL.get(i)) {
                Some(l) => Value::Str(l.code().into()),
                None => Value::Remove,
            };
            vec![Change::new("ui", "language", v)]
        }));
        let size = self.config.font.size;
        let sizes = Segmented::new(
            "settings-size",
            SIZES.map(|s| format!("{s:.0}")),
            usize::MAX,
        )
        .chosen(SIZES.iter().position(|s| (s - size).abs() < 0.01))
        .on_select(pick(cx, |i| {
            let v = if SIZES[i] == 13.0 {
                Value::Remove
            } else {
                Value::Float(f64::from(SIZES[i]))
            };
            vec![Change::new("font", "size", v)]
        }));

        let agents: Vec<AnyElement> = match &self.setup {
            None => vec![row(
                t,
                "",
                div()
                    .text_size(px(13.0))
                    .text_color(color(c.ink_soft))
                    .child(t!("checking")),
            )],
            Some(s) => {
                let s = s.clone();
                s.agents.iter().map(|a| self.render_agent(a, cx)).collect()
            }
        };
        let cli = self.setup.clone().map(|s| self.render_cli(&s, cx));
        let config_path = plume_config::path()
            .map(|p| crate::workbench::tilde(&p))
            .unwrap_or_default();

        div()
            .id("settings-sheet")
            .key_context(KEY_CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(|_, _: &Dismiss, _, cx| cx.emit(SettingsEvent::Dismiss)))
            .on_mouse_down_out(cx.listener(|_, _, _, cx| cx.emit(SettingsEvent::Dismiss)))
            .w(px(660.0))
            .p(px(20.0))
            .border_1()
            .border_color(color(c.line_control))
            .rounded(px(SHAPE.radius_panel))
            .bg(color(c.surface_card))
            .shadow(panel_shadows(t))
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .justify_between()
                    .child(heading(t, t!("settings-title"), 18.0))
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(color(c.ink_soft))
                            .child(t!("settings-subtitle")),
                    ),
            )
            .child(section(t, t!("section-general"), None))
            .child(row(t, t!("row-language"), div().flex().child(languages)))
            .child(section(t, t!("section-appearance"), None))
            .child(row(t, t!("row-light"), div().flex().child(lights)))
            .child(row(t, t!("row-terminal-theme"), div().flex().child(theme)))
            .child(row(t, t!("row-font-size"), div().flex().child(sizes)))
            .child(row(
                t,
                t!("row-sound"),
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .child(sounds)
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(color(c.ink_soft))
                            .child(t!("sound-note")),
                    ),
            ))
            .child(section(
                t,
                t!("section-agents"),
                Some(t!("section-agents-note")),
            ))
            .children(agents)
            .child(section(t, t!("section-cli"), None))
            .children(cli)
            .child(section(
                t,
                t!("section-config-file"),
                Some(t!("section-config-file-note")),
            ))
            .child(row(
                t,
                t!("row-location"),
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .font_family(fonts::MONO)
                            .text_size(px(12.0))
                            .text_color(color(c.ink_body))
                            .child(config_path),
                    )
                    .child(
                        QuietButton::new("open-config", t!("open"))
                            .disabled(self.busy)
                            .on_click(cx.listener(|s, _, _, cx| s.open_config_file(cx))),
                    ),
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .mt(px(16.0))
                    .child(div().flex_1().min_w_0().text_size(px(13.0)).when_some(
                        self.note.clone(),
                        |d, (n, err)| {
                            d.text_color(color(if err { c.state_error } else { c.voice_a }))
                                .child(n)
                        },
                    ))
                    .child(
                        QuietButton::new("settings-done", t!("done"))
                            .keys("Esc")
                            .primary()
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(SettingsEvent::Dismiss))),
                    ),
            )
    }
}
