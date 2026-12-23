//! 交接單（M4-04）：浮在終端區上面的交接單，與詳情欄的「交接」分頁。
//!
//! 交接單：從哪個終端（焦點的那個）、交給誰（開著的代理，或在這裡的工作目錄開新的 Claude Code / Codex）、
//! 任務、驗收條件、帶上什麼、權限。「預覽全文」向 plumed 要接手者會收到的全文；「送出」開單，
//! 接手者空下來時 plumed 才送。⌘↵ 送出，Esc 關閉。交接單不取代下面的終端，也不搶走它的輸出。
//!
//! 同一張單也用來開始並行執行（M4-06）：勾選幾個代理，每個在自己的 worktree 做同一個任務。
//!
//! 「交接」分頁：新的在上面。並行執行在最上面，每個 lane 一列（狀態、測試、變更、用時），
//! 可以前往、採用一個、清掉 worktree；lane 的交接不再另外列出。其餘每張交接寫出狀態、任務、
//! 從誰到誰、結果（粉色的引文線）或錯誤，依狀態可以前往接手的終端、取消、重試、送出草稿。
//!
//! 交接經 plumed：Windows 的 daemon 在 M2-07，在那之前這裡用不到。
#![cfg_attr(not(unix), allow(dead_code))]

use std::rc::Rc;

use gpui::{
    AnyElement, App, Context, Entity, EventEmitter, FocusHandle, Focusable, FontWeight,
    SharedString, Subscription, Window, actions, div, prelude::*, px,
};
use plume_handoff::{DiffMode, Handoff, Permission, Run, RunSpec, Spec, State, Target};
use plume_i18n::t;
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
    /// 並行執行模式的「開始」。
    Parallel(RunSpec),
    Dismiss,
}

/// 並行執行能選的代理：（顯示的名字、檢測清單的名稱）。
pub const PARALLEL_AGENTS: [(&str, &str); 2] = [("Claude Code", "claude"), ("Codex", "codex")];

pub struct Sheet {
    focus: FocusHandle,
    from: u64,
    /// 「I 終端 · claude · 5 個檔案 · +20 −5」。
    from_label: SharedString,
    choices: Vec<Choice>,
    choice: usize,
    /// 並行執行模式：勾選了哪幾個代理（[`PARALLEL_AGENTS`] 的順序）。None 是交接。
    parallel: Option<Vec<bool>>,
    /// 交出者的工作目錄有沒提交的變更（並行執行的 worktree 不會包含它們）。
    pub dirty: bool,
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
    /// 並行執行（不是交接）。
    pub parallel: bool,
}

impl Prefill {
    /// 「交給另一個代理審閱」：唯讀。
    pub fn review() -> Self {
        Self {
            task: t!("review-task"),
            accept: t!("review-accept"),
            permission: Permission::ReadOnly,
            parallel: false,
        }
    }

    pub fn blank() -> Self {
        Self {
            task: String::new(),
            accept: String::new(),
            permission: Permission::ReadOnly,
            parallel: false,
        }
    }

    /// 並行執行：預設兩個代理都選。
    pub fn parallel() -> Self {
        Self {
            task: String::new(),
            accept: String::new(),
            permission: Permission::Write,
            parallel: true,
        }
    }
}

impl Sheet {
    /// 任務與驗收兩個輸入框（視窗測試找它們在畫面上的位置）。
    #[cfg(all(test, target_os = "macos"))]
    pub fn field_ids(&self) -> Vec<u64> {
        [&self.task, &self.accept]
            .map(|f| f.entity_id().as_u64())
            .to_vec()
    }

    pub fn new(
        from: u64,
        from_label: impl Into<SharedString>,
        choices: Vec<Choice>,
        choice: usize,
        prefill: Prefill,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let hint = if prefill.parallel {
            t!("hint-task-parallel")
        } else {
            t!("hint-task")
        };
        let task = cx.new(|cx| {
            let mut f = Field::new(hint, cx);
            if !prefill.task.is_empty() {
                f.set_text(prefill.task.clone(), cx);
            }
            f
        });
        let accept = cx.new(|cx| {
            let mut f = Field::new(t!("hint-accept"), cx);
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
            parallel: prefill.parallel.then(|| vec![true; PARALLEL_AGENTS.len()]),
            dirty: false,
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

    /// 並行執行模式時的內容：至少一個代理、要寫任務。
    pub fn run_spec(&self, cx: &App) -> Option<RunSpec> {
        let picked = self.parallel.as_ref()?;
        Some(RunSpec {
            from: self.from,
            agents: PARALLEL_AGENTS
                .iter()
                .zip(picked)
                .filter(|(_, on)| **on)
                .map(|((_, name), _)| (*name).to_owned())
                .collect(),
            task: self.task.read(cx).text().trim().to_owned(),
            acceptance: self.accept.read(cx).text().trim().to_owned(),
        })
    }

    fn send(&mut self, cx: &mut Context<Self>) {
        if self.sending {
            return;
        }
        if let Some(spec) = self.run_spec(cx) {
            self.error = if spec.agents.is_empty() {
                Some(t!("err-pick-agent").into())
            } else if spec.task.is_empty() {
                Some(t!("err-need-task").into())
            } else {
                None
            };
            if self.error.is_none() {
                self.sending = true;
                cx.emit(SheetEvent::Parallel(spec));
            }
            cx.notify();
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
            self.error = Some(t!("err-need-task").into());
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

    pub(crate) fn row(
        t: &UiTokens,
        label: impl Into<SharedString>,
        body: impl IntoElement,
    ) -> impl IntoElement {
        let label = label.into();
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
        let parallel = self.parallel.is_some();
        // 並行執行：代理可以選好幾個，點一下切換。
        let lanes = self.parallel.as_ref().map(|picked| {
            Segmented::new(
                "parallel-agents",
                PARALLEL_AGENTS.map(|(label, _)| label),
                0,
            )
            .chosen(
                picked
                    .iter()
                    .enumerate()
                    .filter(|(_, on)| **on)
                    .map(|(i, _)| i),
            )
            .on_select(set(Rc::new(|s, i| {
                if let Some(on) = s.parallel.as_mut().and_then(|p| p.get_mut(i)) {
                    *on = !*on;
                }
            })))
        });
        let diff = Segmented::new(
            "handoff-diff",
            [t!("diff-none"), t!("diff-files"), t!("diff-full")],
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
            [t!("summary-include"), t!("summary-skip")],
            if self.summary { 0 } else { 1 },
        )
        .on_select(set(Rc::new(|s, i| s.summary = i == 0)));
        let permission = Segmented::new(
            "handoff-permission",
            [t!("perm-read-only"), t!("perm-write-files")],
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
                            .child(match (parallel, self.dirty) {
                                (true, true) => t!("note-dirty"),
                                (true, false) => t!("note-parallel"),
                                _ => t!("note-handoff"),
                            })
                    }),
            )
            .when(!parallel, |d| {
                d.child(
                    QuietButton::new(
                        "handoff-preview-btn",
                        if self.previewing {
                            t!("previewing")
                        } else {
                            t!("preview")
                        },
                    )
                    .ghost()
                    .on_click(move |_, _, cx| {
                        p_this.update(cx, |s, cx| s.preview(cx)).ok();
                    }),
                )
            })
            .child(
                QuietButton::new("handoff-cancel", t!("cancel"))
                    .ghost()
                    .keys("Esc")
                    .on_click(move |_, _, cx| {
                        d_this.update(cx, |_, cx| cx.emit(SheetEvent::Dismiss)).ok();
                    }),
            )
            .child(
                QuietButton::new(
                    "handoff-send",
                    match (self.sending, parallel) {
                        (true, true) => t!("opening-worktrees"),
                        (true, false) => t!("sending"),
                        (false, true) => t!("start"),
                        (false, false) => t!("send"),
                    },
                )
                .keys("⌘↵")
                .primary()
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
                    .child(heading(
                        t,
                        if parallel {
                            t!("title-parallel")
                        } else {
                            t!("title-handoff")
                        },
                        18.0,
                    ))
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(color(c.ink_soft))
                            .child(if parallel {
                                t!("subtitle-parallel")
                            } else {
                                t!("subtitle-handoff")
                            }),
                    ),
            )
            .child(Self::row(
                t,
                t!("row-from"),
                div()
                    .text_size(px(13.0))
                    .text_color(color(c.ink_body))
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .text_ellipsis()
                    .child(self.from_label.clone()),
            ))
            .map(|d| match lanes {
                Some(lanes) => d.child(Self::row(t, t!("row-agents"), lanes)),
                None => d.child(Self::row(t, t!("row-to"), to)),
            })
            .child(Self::row(t, t!("row-task"), field(&self.task)))
            .child(Self::row(t, t!("row-accept"), field(&self.accept)))
            .when(!parallel, |d| {
                d.child(Self::row(
                    t,
                    t!("row-include"),
                    div().flex().gap(px(8.0)).child(diff).child(summary),
                ))
                .child(Self::row(t, t!("row-permission"), permission))
            })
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
        Some(a) => t!("route-from-agent", id = h.from.session, agent = a),
        None => t!("route-terminal", id = h.from.session),
    };
    let to = match (&h.to, h.to_session) {
        (Target::Terminal { session }, _) => t!("route-terminal", id = *session),
        (Target::New { agent }, Some(s)) => t!("route-new-in", agent = agent, id = s),
        (Target::New { agent }, None) => t!("new-agent", agent = agent),
    };
    let mut parts = vec![format!("{from} → {to}")];
    parts.push(match h.permission {
        Permission::ReadOnly => t!("perm-read-only"),
        Permission::Write => t!("perm-write"),
    });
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

/// 並行執行卡片上的動作。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunCardAction {
    /// 前往這個 lane 的終端。
    Go(usize),
    /// 採用這個 lane。
    Adopt(usize),
    /// 清掉 worktree 與分支（還沒採用任何一個時先問一次）。
    Clean,
    /// 確定清掉（還沒採用）。
    ConfirmClean,
    /// 不清了。
    KeepClean,
}

type OnAction = Rc<dyn Fn(u64, CardAction, &mut Window, &mut App)>;
type OnRun = Rc<dyn Fn(u64, RunCardAction, &mut Window, &mut App)>;
pub type OnNew = Rc<dyn Fn(&mut Window, &mut App)>;
type Setter = Rc<dyn Fn(&mut Sheet, usize)>;

/// 並行執行的狀態：清掉了、採用了哪個、還在做、做完了。
fn run_status(r: &Run) -> (String, Tone) {
    if r.cleaned {
        (t!("run-cleaned"), Tone::Quiet)
    } else if let Some(l) = r.adopted.and_then(|i| r.lanes.get(i)) {
        (t!("run-adopted-lane", lane = &l.name), Tone::Quiet)
    } else if r.lanes.iter().any(|l| l.state.active()) {
        (t!("run-active"), Tone::Now)
    } else {
        (t!("run-pick-one"), Tone::Now)
    }
}

/// lane 的測試、變更、用時：「測試 3/3 · 2 個檔案 · +13 −3 · 6 分 12 秒」。
pub fn lane_meta(l: &plume_handoff::Lane) -> String {
    let mut parts = Vec::new();
    if let Some(t) = l.tests {
        parts.push(t!("lane-tests", passed = t.passed, total = t.total));
    }
    parts.push(match &l.stat {
        Some(s) if s.files == 0 => t!("lane-no-changes"),
        Some(s) => s.to_string(),
        None if l.state.finished() => t!("lane-changes-unknown"),
        None => t!("lane-working"),
    });
    if let Some(ms) = l.took {
        parts.push(plume_handoff::run::duration(ms));
    }
    parts.join(" · ")
}

/// 一次並行執行：每個 lane 一列，可以前往、採用；做完後清掉 worktree。
fn render_run(
    r: &Run,
    handoffs: &[&Handoff],
    confirm_clean: bool,
    t: &UiTokens,
    on_run: &OnRun,
) -> impl IntoElement {
    let c = t.color;
    let id = r.id;
    let button = |a: RunCardAction, key: String, label: String, primary: bool| {
        let on_run = on_run.clone();
        let b = QuietButton::new(SharedString::from(format!("run-{id}-{key}")), label);
        let b = if primary { b } else { b.ghost() };
        b.on_click(move |_, w, cx| on_run(id, a, w, cx))
    };
    let (status, status_tone) = run_status(r);
    let base = &r.base[..r.base.len().min(7)];
    let mut meta = t!("run-meta", id = r.from.session, base = base);
    if let Some(b) = &r.branch {
        meta.push_str(&t!("run-branch", branch = b));
    }
    let lanes = r.lanes.iter().enumerate().map(|(i, l)| {
        let to_session = handoffs
            .iter()
            .find(|h| h.id == l.handoff)
            .and_then(|h| h.to_session);
        let adopted = r.adopted == Some(i);
        let can_adopt = r.adopted.is_none()
            && !r.cleaned
            && l.state.finished()
            && l.stat.as_ref().is_none_or(|s| s.files > 0);
        let mut actions = Vec::new();
        if to_session.is_some() && !matches!(l.state, State::Queued) {
            actions.push(button(
                RunCardAction::Go(i),
                format!("go-{i}"),
                t!("prompt-go"),
                false,
            ));
        }
        if can_adopt {
            actions.push(button(
                RunCardAction::Adopt(i),
                format!("adopt-{i}"),
                t!("adopt"),
                true,
            ));
        }
        div()
            .flex()
            .flex_col()
            .gap(px(2.0))
            .when(i > 0, |d| d.pt(px(8.0)).border_t_1().border_color(hair(t)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .min_h(px(30.0))
                    .child(
                        div()
                            .text_size(px(13.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(color(if adopted { c.voice_a } else { c.ink_body }))
                            .child(if adopted {
                                format!("✓ {}", l.name)
                            } else {
                                l.name.clone()
                            }),
                    )
                    .child(plume_kit::status_text(t, l.state.name(), tone(l.state)))
                    .child(div().flex_1())
                    .children(actions),
            )
            .child(
                div()
                    .text_size(px(12.0))
                    .text_color(color(c.ink_soft))
                    .child(lane_meta(l)),
            )
            .children(l.error.clone().map(|e| {
                div()
                    .text_size(px(12.0))
                    .line_height(px(18.0))
                    .text_color(color(c.state_error))
                    .child(e)
            }))
            .children(l.result.clone().map(|res| {
                div()
                    .mt(px(4.0))
                    .pl(px(8.0))
                    .border_l_2()
                    .border_color(color(c.voice_a_sky))
                    .text_size(px(12.0))
                    .line_height(px(18.0))
                    .text_color(color(c.ink_body))
                    .child(clip_lines(&res, 3))
            }))
    });
    let footer = if r.cleaned || !r.finished() {
        None
    } else if confirm_clean {
        Some(
            div()
                .mt(px(10.0))
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(
                    div()
                        .text_size(px(12.0))
                        .line_height(px(18.0))
                        .text_color(color(c.state_error))
                        .child(t!("clean-warning")),
                )
                .child(
                    div()
                        .flex()
                        .gap(px(8.0))
                        .child(button(
                            RunCardAction::ConfirmClean,
                            "confirm".into(),
                            t!("clean-confirm"),
                            true,
                        ))
                        .child(button(
                            RunCardAction::KeepClean,
                            "keep".into(),
                            t!("clean-keep"),
                            false,
                        )),
                ),
        )
    } else {
        Some(div().mt(px(10.0)).flex().child(button(
            RunCardAction::Clean,
            "clean".into(),
            t!("clean-worktrees"),
            false,
        )))
    };
    div()
        .id(("run-card", id))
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
                        .child(r.label()),
                )
                .child(plume_kit::status_text(t, status, status_tone))
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(color(c.ink_soft))
                        .child(t!("title-parallel")),
                ),
        )
        .child(
            div()
                .mt(px(4.0))
                .text_size(px(14.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(color(c.ink_body))
                .child(r.task.lines().next().unwrap_or("").to_owned()),
        )
        .child(
            div()
                .mt(px(2.0))
                .text_size(px(12.0))
                .text_color(color(c.ink_soft))
                .child(meta),
        )
        // 「原本的工作目錄有沒提交的變更」：採用或清掉之後就不用再提醒。
        .children(
            r.note
                .clone()
                .filter(|_| r.adopted.is_none() && !r.cleaned)
                .map(|n| {
                    div()
                        .mt(px(2.0))
                        .text_size(px(12.0))
                        .line_height(px(18.0))
                        .text_color(color(c.ink_soft))
                        .child(t!("run-note", note = n))
                }),
        )
        .child(
            div()
                .mt(px(8.0))
                .px(px(10.0))
                .py(px(8.0))
                .rounded(px(SHAPE.radius_control))
                .bg(color(c.surface_glass))
                .flex()
                .flex_col()
                .gap(px(6.0))
                .children(lanes),
        )
        .children(footer)
}

/// 「交接」分頁：並行執行在上面，其餘的交接新的在上面（lane 的交接只在並行執行裡出現）。
#[allow(clippy::too_many_arguments)]
pub fn render_list(
    all: &[&Handoff],
    runs: &[&Run],
    confirm_clean: Option<u64>,
    t: &UiTokens,
    on_new: OnNew,
    on_action: OnAction,
    on_run: OnRun,
) -> AnyElement {
    let c = t.color;
    let list: Vec<&Handoff> = all.iter().copied().filter(|h| h.run.is_none()).collect();
    let mut summary = Vec::new();
    if !list.is_empty() {
        summary.push(t!("handoff-count", n = list.len()));
    }
    if !runs.is_empty() {
        summary.push(t!("run-count", n = runs.len()));
    }
    let empty = summary.is_empty();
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
                .child(if empty {
                    t!("inspector-handoffs-none")
                } else {
                    summary.join(" · ")
                }),
        )
        .child(
            QuietButton::new("handoff-new", t!("cmd-handoff"))
                .keys("⌘⇧H")
                .on_click(move |_, w, cx| on_new(w, cx)),
        );
    let cards = list.iter().map(|h| {
        let id = h.id;
        let act = |a: CardAction, label: String, primary: bool| {
            let on_action = on_action.clone();
            let b = QuietButton::new(SharedString::from(format!("handoff-{id}-{a:?}")), label);
            let b = if primary { b } else { b.ghost() };
            b.on_click(move |_, w, cx| on_action(id, a, w, cx))
        };
        let mut actions = Vec::new();
        if h.to_session.is_some() && !matches!(h.state, State::Draft | State::Queued) {
            actions.push(act(CardAction::Go, t!("prompt-go"), false));
        }
        match h.state {
            State::Draft => actions.push(act(CardAction::Send, t!("send"), true)),
            State::Queued | State::Sent => {
                actions.push(act(CardAction::Cancel, t!("cancel"), false))
            }
            State::Failed | State::Cancelled => {
                actions.push(act(CardAction::Retry, t!("retry"), false))
            }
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
        let attempt = (h.attempt > 1).then(|| t!("attempt", n = h.attempt));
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
            // 結果是接手者的話：天藍的引文線（粉色只代表「需要你」）。
            .children(
                h.result
                    .clone()
                    .map(|r| quote(clip_lines(&r, 8), color(c.voice_a_sky), color(c.ink_body))),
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
                .children(
                    runs.iter()
                        .map(|r| render_run(r, all, confirm_clean == Some(r.id), t, &on_run)),
                )
                .children(cards)
                .when(empty, |d| {
                    d.child(
                        div()
                            .p(px(16.0))
                            .text_size(px(13.0))
                            .line_height(px(20.0))
                            .text_color(color(c.ink_soft))
                            .child(t!("handoffs-empty-long")),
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

    #[test]
    fn runs_say_what_to_do_next() {
        let mut r: Run = serde_json::from_value(serde_json::json!({
            "id": 2,
            "from": {"session": 1},
            "task": "實作分頁 API",
            "root": "/r",
            "base": "1a2b3c4d5e",
            "lanes": [
                {"name": "claude", "agent": "claude", "handoff": 5, "worktree": "/w/a",
                 "branch": "plume/p-2-claude", "state": "done",
                 "stat": {"files": 2, "insertions": 13, "deletions": 3},
                 "tests": {"passed": 3, "total": 3}, "took": 372000},
                {"name": "codex", "agent": "codex", "handoff": 6, "worktree": "/w/b",
                 "branch": "plume/p-2-codex", "state": "running"}
            ],
            "created": 0,
            "updated": 0
        }))
        .unwrap();
        assert_eq!(
            lane_meta(&r.lanes[0]),
            "測試 3/3 · 2 個檔案 · +13 −3 · 6 分 12 秒"
        );
        assert_eq!(lane_meta(&r.lanes[1]), "還在做");
        assert_eq!(run_status(&r).0, "進行中");
        r.lanes[1].state = State::Failed;
        assert_eq!(lane_meta(&r.lanes[1]), "變更不明");
        assert_eq!(run_status(&r).0, "做完了，選一個採用");
        r.adopted = Some(0);
        assert_eq!(run_status(&r).0, "採用了 claude");
        r.cleaned = true;
        assert_eq!(run_status(&r).0, "已清掉");
    }
}
