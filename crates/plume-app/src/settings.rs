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
            self.note = Some(("找不到 plume 自己的路徑或家目錄".into(), true));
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
            self.note = Some(("找不到設定檔的位置".into(), true));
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
                    m.push_str("。下次啟動 Codex 時它會問要不要信任這些 hook：選信任");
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
                Ok(format!(
                    "已連結到 {}：其他終端機也能用 plume",
                    target.display()
                ))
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
                    Ok("在文字編輯器裡打開了設定檔；存檔後一秒內套用".into())
                } else {
                    Err(format!("打不開 {}", path.display()))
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
        let button = |label: &'static str, cx: &mut Context<Self>| {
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
                    .child(soft(format!("沒有找到 {}。安裝：", a.command)))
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
                    QuietButton::new(SharedString::from(format!("copy-{}", a.command)), "複製")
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
                            .child("已認得"),
                    )
                    .child(soft(crate::workbench::tilde(exe)))
                    .into_any_element(),
                None,
            ),
            (Some(_), Ok(st)) if st.hooks > 0 => (
                soft("hook 指向另一個 plume（搬過家或換成了 App）".into()).into_any_element(),
                Some(button("更新", cx).into_any_element()),
            ),
            (Some(_), Ok(_)) => (
                soft("還沒認得：Plume 看不到它在等你、做完了".into()).into_any_element(),
                Some(button("讓 Plume 認得它", cx).into_any_element()),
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
                soft(format!(
                    "其他終端機也能用 plume（{}）",
                    crate::workbench::tilde(p)
                ))
                .into_any_element(),
                None,
            ),
            CliLink::Other(p) => (
                soft(format!(
                    "PATH 裡的 plume 是另一個（{}）；Plume 的終端裡用的是這一個",
                    crate::workbench::tilde(p)
                ))
                .into_any_element(),
                None,
            ),
            CliLink::Can(p) => {
                let target = p.clone();
                (
                    soft("Plume 的終端裡可以用 plume；其他終端機還找不到它".into())
                        .into_any_element(),
                    Some(
                        QuietButton::new(
                            "link-cli",
                            format!(
                                "連結到 {}",
                                crate::workbench::tilde(p.parent().unwrap_or(p))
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
                        .child(soft(
                            "其他終端機還找不到 plume。在終端機裡跑（要輸入密碼）：".into(),
                        ))
                        .child(
                            div()
                                .font_family(fonts::MONO)
                                .text_size(px(12.0))
                                .text_color(color(c.ink_body))
                                .child(cmd.clone()),
                        )
                        .into_any_element(),
                    Some(
                        QuietButton::new("copy-cli", "複製")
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
fn row(t: &UiTokens, label: &'static str, body: impl IntoElement) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap(px(14.0))
        .min_h(px(38.0))
        .child(
            div()
                .w(px(86.0))
                .flex_none()
                .text_size(px(13.0))
                .text_color(color(t.color.ink_muted))
                .child(label),
        )
        .child(div().flex_1().min_w_0().child(body))
        .into_any_element()
}

/// 區段標題與說明。
fn section(t: &UiTokens, title: &'static str, note: Option<&'static str>) -> AnyElement {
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
            ["晨", "午後", "夜", "自動"],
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
        let sounds = Segmented::new("settings-sound", ["關", "開"], usize::from(sound)).on_select(
            pick(cx, |i| {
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
            }),
        );
        let theme = Segmented::new(
            "settings-theme",
            ["跟著光線", "淺色", "午後", "深色"],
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
                    .child("檢查中…"),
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
                    .child(heading(t, "設定", 18.0))
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(color(c.ink_soft))
                            .child("改了立即套用，也寫進設定檔"),
                    ),
            )
            .child(section(t, "外觀", None))
            .child(row(t, "介面光線", div().flex().child(lights)))
            .child(row(t, "終端配色", div().flex().child(theme)))
            .child(row(t, "字級", div().flex().child(sizes)))
            .child(row(
                t,
                "聲音",
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .child(sounds)
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(color(c.ink_soft))
                            .child("等你時輕叩，交接做完時合上；每 10 秒最多兩聲"),
                    ),
            ))
            .child(section(
                t,
                "代理",
                Some("認得之後，代理等你、做完、出錯時 Plume 立即知道（在它的設定檔加上 hook）"),
            ))
            .children(agents)
            .child(section(t, "命令列", None))
            .children(cli)
            .child(section(
                t,
                "設定檔",
                Some("字體、行高、連字、鍵位等更多設定"),
            ))
            .child(row(
                t,
                "位置",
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
                        QuietButton::new("open-config", "打開")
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
                        QuietButton::new("settings-done", "完成")
                            .keys("Esc")
                            .primary()
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(SettingsEvent::Dismiss))),
                    ),
            )
    }
}
