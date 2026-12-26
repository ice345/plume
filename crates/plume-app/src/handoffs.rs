//! 交接單（M4-04）：浮在終端區上面的交接單，與右欄的「交接」。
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
    AnyElement, App, Context, Entity, EventEmitter, FocusHandle, Focusable, SharedString,
    Subscription, Window, actions, div, prelude::*, px,
};
use plume_handoff::{DiffMode, Handoff, Permission, Run, RunSpec, Spec, State, Target};
use plume_i18n::t;
use plume_kit::field::{Field, FieldEvent};
use plume_kit::plume_theme::UiTokens;
use plume_kit::{Button, Choices, Glyph, Tone, color, form, hair, mono, page_title};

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

/// 權限實際上靠什麼：開新的代理時是啟動參數，開著的終端只是在交接裡寫明，Plume 改不了它的權限。
pub fn permission_line(target: &Target, permission: Permission) -> String {
    match (permission, target) {
        (Permission::Write, _) => t!("perm-line-write"),
        (_, Target::Terminal { .. }) => t!("perm-line-open"),
        (_, Target::New { agent }) if agent == "codex" => t!("perm-line-codex"),
        (_, Target::New { .. }) => t!("perm-line-claude"),
    }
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
    /// 交出者的工作目錄有沒提交的變更：並行執行時多問一句要不要帶上。
    pub dirty: bool,
    /// 並行執行從上一次提交開始，不帶沒提交的變更。
    committed_only: bool,
    /// 這台電腦上沒找到的代理（檢測清單的名稱）。還沒檢查完時是空的。
    missing: Vec<&'static str>,
    /// 打開時就填好的任務與驗收：和現在不一樣就是使用者打過字了。
    prefilled: (String, String),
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
                    // 任務欄按 Enter、Tab 到驗收欄。
                    FieldEvent::Confirm | FieldEvent::Next | FieldEvent::Previous => {
                        window.focus(&this.accept.focus_handle(cx), cx)
                    }
                    FieldEvent::Cancel => cx.emit(SheetEvent::Dismiss),
                    FieldEvent::Changed(_) => this.stale(cx),
                    _ => {}
                }
            }),
            cx.subscribe_in(
                &accept,
                window,
                |this, _, ev: &FieldEvent, window, cx| match ev {
                    FieldEvent::Confirm => this.send(cx),
                    FieldEvent::Next | FieldEvent::Previous => {
                        window.focus(&this.task.focus_handle(cx), cx)
                    }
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
            committed_only: false,
            missing: Vec::new(),
            prefilled: (prefill.task, prefill.accept),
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

    /// 檢查完了哪些代理沒裝：標出來；並行執行先不選它們。
    pub fn set_missing(&mut self, missing: Vec<&'static str>, cx: &mut Context<Self>) {
        if let Some(picked) = &mut self.parallel {
            for ((_, name), on) in PARALLEL_AGENTS.iter().zip(picked) {
                *on &= !missing.contains(name);
            }
        }
        self.missing = missing;
        cx.notify();
    }

    /// 選了一個沒裝的代理：它的名稱。
    fn picked_missing(&self) -> Option<&'static str> {
        let picked = |name: &str| match &self.parallel {
            Some(on) => PARALLEL_AGENTS
                .iter()
                .zip(on)
                .any(|((_, n), on)| *on && *n == name),
            None => self
                .choices
                .get(self.choice)
                .is_some_and(|c| matches!(&c.target, Target::New { agent } if agent == name)),
        };
        self.missing.iter().copied().find(|m| picked(m))
    }

    /// 使用者打過字：點到外面不要關掉，字會不見。
    fn edited(&self, cx: &App) -> bool {
        self.task.read(cx).text() != self.prefilled.0
            || self.accept.read(cx).text() != self.prefilled.1
    }

    fn label_of(&self, label: &str, agent: Option<&str>) -> SharedString {
        if agent.is_some_and(|a| self.missing.contains(&a)) {
            t!("agent-not-installed", agent = label).into()
        } else {
            label.to_owned().into()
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
            committed_only: self.dirty && self.committed_only,
        })
    }

    fn send(&mut self, cx: &mut Context<Self>) {
        if self.sending {
            return;
        }
        if let Some(spec) = self.run_spec(cx) {
            self.error = if spec.agents.is_empty() {
                Some(t!("err-pick-agent").into())
            } else if let Some(m) = self.picked_missing() {
                Some(t!("err-agent-missing", agent = m).into())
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
        if let Some(m) = self.picked_missing() {
            self.error = Some(t!("err-agent-missing", agent = m).into());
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
            .gap(px(18.0))
            .min_h(px(44.0))
            .child(plume_kit::label(t, label).w(px(LABEL_W)).flex_none())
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
        let to = Choices::new(
            "handoff-to",
            self.choices.iter().map(|c| {
                let new = match &c.target {
                    Target::New { agent } => Some(agent.as_str()),
                    Target::Terminal { .. } => None,
                };
                self.label_of(&c.label, new)
            }),
            self.choice,
        )
        .on_select(set(Rc::new(|s, i| s.choice = i)));
        let parallel = self.parallel.is_some();
        // 並行執行：代理可以選好幾個，點一下切換。
        let lanes = self.parallel.as_ref().map(|picked| {
            Choices::new(
                "parallel-agents",
                PARALLEL_AGENTS.map(|(label, name)| self.label_of(label, Some(name))),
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
        let start = (parallel && self.dirty).then(|| {
            Choices::new(
                "parallel-start",
                [t!("start-as-is"), t!("start-committed")],
                usize::from(self.committed_only),
            )
            .on_select(set(Rc::new(|s, i| s.committed_only = i == 1)))
        });
        let diff = Choices::new(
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
        let summary = Choices::new(
            "handoff-summary",
            [t!("summary-include"), t!("summary-skip")],
            if self.summary { 0 } else { 1 },
        )
        .on_select(set(Rc::new(|s, i| s.summary = i == 0)));
        let permission = Choices::new(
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
        let enforced = self
            .choices
            .get(self.choice)
            .map(|c| permission_line(&c.target, self.permission));
        let preview = self.preview.clone().map(|text| {
            form::code_block(t, text)
                .id("handoff-preview")
                .mt(px(14.0))
                .max_h(px(260.0))
                .overflow_y_scroll()
        });
        let (p_this, s_this, d_this) = (this.clone(), this.clone(), this.clone());
        let footer = div()
            .flex()
            .items_center()
            .gap(px(24.0))
            .mt(px(24.0))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(13.0))
                    .line_height(px(20.0))
                    .when_some(self.error.clone(), |d, e| {
                        d.text_color(color(c.state_error)).child(e)
                    })
                    .when(self.error.is_none(), |d| {
                        d.text_color(color(c.ink_soft)).child(if parallel {
                            t!("note-parallel")
                        } else {
                            t!("note-handoff")
                        })
                    }),
            )
            .when(!parallel, |d| {
                d.child(
                    Button::new(
                        "handoff-preview-btn",
                        if self.previewing {
                            t!("previewing")
                        } else {
                            t!("preview")
                        },
                    )
                    .quiet()
                    .on_click(move |_, _, cx| {
                        p_this.update(cx, |s, cx| s.preview(cx)).ok();
                    }),
                )
            })
            .child(
                Button::new("handoff-cancel", t!("cancel"))
                    .small()
                    .glyph(plume_kit::Glyph::Close)
                    .keys("Esc")
                    .on_click(move |_, _, cx| {
                        d_this.update(cx, |_, cx| cx.emit(SheetEvent::Dismiss)).ok();
                    }),
            )
            .child(
                Button::new(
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
        frame(t, "handoff-sheet")
            .key_context(KEY_CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &Send, _, cx| this.send(cx)))
            .on_action(cx.listener(|_, _: &Dismiss, _, cx| cx.emit(SheetEvent::Dismiss)))
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                if !this.edited(cx) {
                    cx.emit(SheetEvent::Dismiss)
                }
            }))
            .child(if parallel {
                title(t, t!("title-parallel"), t!("subtitle-parallel"))
            } else {
                title(t, t!("title-handoff"), t!("subtitle-handoff"))
            })
            .child(Self::row(
                t,
                t!("row-from"),
                div()
                    .text_size(px(14.0))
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
            .child(Self::row(t, t!("row-task"), self.task.clone()))
            .child(Self::row(t, t!("row-accept"), self.accept.clone()))
            .children(start.map(|s| Self::row(t, t!("row-start"), s)))
            .when(!parallel, |d| {
                d.child(Self::row(
                    t,
                    t!("row-include"),
                    div().flex().flex_col().child(diff).child(summary),
                ))
                .child(Self::row(
                    t,
                    t!("row-permission"),
                    div()
                        .flex()
                        .flex_col()
                        .child(permission)
                        .children(enforced.map(|line| form::note(t, line))),
                ))
            })
            .children(preview)
            .child(footer)
    }
}

/// 交接單、廣播左邊那一欄的寬度。
pub(crate) const LABEL_W: f32 = 76.0;

/// 交接單與廣播共用的紙。
pub(crate) fn frame(t: &UiTokens, id: &'static str) -> gpui::Stateful<gpui::Div> {
    plume_kit::sheet(t)
        .id(id)
        .flex()
        .flex_col()
        .w(px(680.0))
        .px(px(36.0))
        .pt(px(30.0))
        .pb(px(26.0))
}

/// 紙上的標題與一行說明。
pub(crate) fn title(t: &UiTokens, text: String, sub: String) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .mb(px(16.0))
        .child(page_title(t, text))
        .child(form::note(t, sub))
}

/// 交接單上的狀態（顏色跟側欄一樣：進行中是藍，失敗是錯誤色）。
fn tone(s: State) -> Tone {
    match s {
        State::Running | State::Sent => Tone::Now,
        State::Failed => Tone::Error,
        _ => Tone::Quiet,
    }
}

/// 還開著的終端現在叫什麼（和側欄同一個名稱）；關掉了是 None。
pub type Who<'a> = &'a dyn Fn(u64) -> Option<String>;

/// 「修登入頁 · Claude Code → 新的 codex · 唯讀 · 5 個檔案 · +20 −5」。關掉的終端只剩編號。
pub fn route(h: &Handoff, who: Who) -> String {
    let from = who(h.from.session).unwrap_or_else(|| match &h.from.agent {
        Some(a) => t!("route-from-agent", id = h.from.session, agent = a),
        None => t!("route-terminal", id = h.from.session),
    });
    let to = match (&h.to, h.to_session) {
        (Target::Terminal { session }, _) => {
            who(*session).unwrap_or_else(|| t!("route-terminal", id = *session))
        }
        (Target::New { agent }, Some(s)) => {
            who(s).unwrap_or_else(|| t!("route-new-in", agent = agent, id = s))
        }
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
    /// 採用這個 lane：先說會改哪裡，確定了才套上去。
    Adopt(usize),
    ConfirmAdopt(usize),
    /// 把採用的變更拿掉。
    Undo,
    /// 取消還沒開始的 lane。
    Cancel(usize),
    /// 清掉 worktree 與分支（還沒採用任何一個時先問一次）。
    Clean,
    /// 確定清掉（還沒採用）。
    ConfirmClean,
    /// 不清了、先不採用。
    Never,
}

/// 並行執行的卡片上正在問的事。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Confirm {
    Clean(u64),
    Adopt(u64, usize),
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

/// 一筆記錄（交接、並行執行）的開頭：任務一行，下面是編號、狀態、從誰到誰。
fn record(
    t: &UiTokens,
    task: &str,
    label: String,
    status: gpui::Div,
    extra: Option<String>,
    route: String,
) -> gpui::Div {
    let c = t.color;
    div()
        .flex()
        .flex_col()
        .child(
            div()
                .flex()
                .items_baseline()
                .gap(px(12.0))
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
                        .child(task.lines().next().unwrap_or("").to_owned()),
                )
                .child(status),
        )
        .child(
            div()
                .flex()
                .items_start()
                .gap(px(8.0))
                .child(mono(t, label).flex_none().line_height(px(20.0)))
                .children(extra.map(|e| form::note(t, e).flex_none()))
                .child(form::note(t, route).flex_1().min_w_0()),
        )
}

/// 代理說的話、出錯的原因：引用，放在玻璃上。
fn quote(t: &UiTokens, text: String, ink: plume_kit::plume_theme::Rgb) -> gpui::Div {
    div()
        .mt(px(8.0))
        .px(px(12.0))
        .py(px(8.0))
        .bg(color(t.color.surface_glass))
        .text_size(px(13.0))
        .line_height(px(20.0))
        .text_color(color(ink))
        .child(text)
}

/// 一次並行執行：每個 lane 一列，可以前往、採用；做完後清掉 worktree。
fn render_run(
    r: &Run,
    handoffs: &[&Handoff],
    confirm: Option<Confirm>,
    who: Who,
    t: &UiTokens,
    on_run: &OnRun,
) -> impl IntoElement {
    let c = t.color;
    let id = r.id;
    let button = |a: RunCardAction, key: String, label: String| {
        let on_run = on_run.clone();
        Button::new(SharedString::from(format!("run-{id}-{key}")), label)
            .small()
            .on_click(move |_, w, cx| on_run(id, a, w, cx))
    };
    let (status, status_tone) = run_status(r);
    let base = &r.base[..r.base.len().min(7)];
    let from = who(r.from.session).unwrap_or_else(|| t!("route-terminal", id = r.from.session));
    let mut meta = t!("run-meta", from = from, base = base);
    if let Some(b) = &r.branch {
        meta.push_str(&t!("run-branch", branch = b));
    }
    // 問一句：說明在上，做與不做在下。
    let ask =
        |text: String, warn: bool, yes: Button| {
            div()
                .mt(px(8.0))
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(form::note(t, text).when(warn, |d| d.text_color(color(c.state_error))))
                .child(
                    div().flex().gap(px(20.0)).child(yes).child(
                        button(RunCardAction::Never, "never".into(), t!("clean-keep")).quiet(),
                    ),
                )
        };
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
        // 正在問要不要採用這個：按鈕在下面那一問裡，不要有兩個。
        let asking = confirm == Some(Confirm::Adopt(id, i));
        if can_adopt && !asking {
            actions.push(
                button(RunCardAction::Adopt(i), format!("adopt-{i}"), t!("adopt"))
                    .glyph(Glyph::Check),
            );
        }
        if matches!(l.state, State::Queued | State::Sent) {
            actions.push(
                button(
                    RunCardAction::Cancel(i),
                    format!("cancel-{i}"),
                    t!("cancel"),
                )
                .glyph(Glyph::Close),
            );
        }
        if to_session.and_then(who).is_some() {
            actions.push(button(RunCardAction::Go(i), format!("go-{i}"), t!("prompt-go")).quiet());
        }
        div()
            .flex()
            .flex_col()
            .py(px(8.0))
            .border_t_1()
            .border_color(hair(t))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .min_h(px(28.0))
                    .child(
                        div()
                            .text_size(px(14.0))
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
            .child(form::note(t, lane_meta(l)))
            .when(asking, |d| {
                let text = t!(
                    "adopt-confirm",
                    stat = l
                        .stat
                        .as_ref()
                        .map(|s| s.to_string())
                        .unwrap_or_else(|| t!("lane-changes-unknown")),
                    root = crate::workbench::tilde(&r.root)
                );
                d.child(ask(
                    text,
                    false,
                    button(
                        RunCardAction::ConfirmAdopt(i),
                        format!("adopt-yes-{i}"),
                        t!("adopt"),
                    )
                    .glyph(Glyph::Check),
                ))
            })
            .children(l.error.clone().map(|e| quote(t, e, c.state_error)))
            .children(
                l.result
                    .clone()
                    .map(|res| quote(t, clip_lines(&res, 3), c.ink_body)),
            )
    });
    let footer = if r.cleaned || !r.finished() {
        None
    } else if confirm == Some(Confirm::Clean(id)) {
        Some(ask(
            t!("clean-warning"),
            true,
            button(
                RunCardAction::ConfirmClean,
                "confirm".into(),
                t!("clean-confirm"),
            )
            .glyph(Glyph::Close),
        ))
    } else {
        Some(
            div()
                .mt(px(6.0))
                .flex()
                .gap(px(20.0))
                .child(button(RunCardAction::Clean, "clean".into(), t!("clean-worktrees")).quiet())
                .when(r.adopted.is_some(), |d| {
                    d.child(button(RunCardAction::Undo, "undo".into(), t!("adopt-undo")).quiet())
                }),
        )
    };
    div()
        .id(("run-card", id))
        .py(px(14.0))
        .border_b_1()
        .border_color(color(c.line_control))
        .child(record(
            t,
            &r.task,
            r.label(),
            plume_kit::status_text(t, status, status_tone),
            Some(t!("title-parallel")),
            meta,
        ))
        // 「原本的工作目錄有沒提交的變更」：採用或清掉之後就不用再提醒。
        .children(
            r.note
                .clone()
                .filter(|_| r.adopted.is_none() && !r.cleaned)
                .map(|n| form::note(t, t!("run-note", note = n))),
        )
        .child(div().mt(px(10.0)).flex().flex_col().children(lanes))
        .children(footer)
}

/// 右欄「交接」：並行執行在上面，其餘的交接新的在上面（lane 的交接只在並行執行裡出現）。
#[allow(clippy::too_many_arguments)]
pub fn render_list(
    all: &[&Handoff],
    runs: &[&Run],
    confirm: Option<Confirm>,
    who: Who,
    t: &UiTokens,
    on_new: OnNew,
    on_action: OnAction,
    on_run: OnRun,
) -> AnyElement {
    let c = t.color;
    let list: Vec<&Handoff> = all.iter().copied().filter(|h| h.run.is_none()).collect();
    let empty = list.is_empty() && runs.is_empty();
    let cards = list.iter().map(|h| {
        let id = h.id;
        let act = |a: CardAction, label: String| {
            let on_action = on_action.clone();
            Button::new(SharedString::from(format!("handoff-{id}-{a:?}")), label)
                .small()
                .on_click(move |_, w, cx| on_action(id, a, w, cx))
        };
        let mut actions = Vec::new();
        match h.state {
            State::Draft => actions.push(act(CardAction::Send, t!("send"))),
            State::Queued | State::Sent => {
                actions.push(act(CardAction::Cancel, t!("cancel")).glyph(Glyph::Close))
            }
            State::Failed | State::Cancelled => actions.push(act(CardAction::Retry, t!("retry"))),
            _ => {}
        }
        // 關掉了的終端沒有地方可以去。
        if h.to_session.and_then(who).is_some() && h.state != State::Draft {
            actions.push(act(CardAction::Go, t!("prompt-go")).quiet());
        }
        div()
            .id(("handoff-card", id))
            .py(px(12.0))
            .border_b_1()
            .border_color(hair(t))
            .child(record(
                t,
                &h.task,
                h.label(),
                plume_kit::status_text(t, h.state.name(), tone(h.state)),
                (h.attempt > 1).then(|| t!("attempt", n = h.attempt)),
                route(h, who),
            ))
            .children(
                h.hold
                    .filter(|_| h.state == State::Queued)
                    .map(|hold| form::note(t, hold.text()).mt(px(6.0))),
            )
            .children(
                h.result
                    .clone()
                    .map(|r| quote(t, clip_lines(&r, 8), c.ink_body)),
            )
            .children(h.error.clone().map(|e| quote(t, e, c.state_error)))
            .when(!actions.is_empty(), |d| {
                d.child(
                    div()
                        .mt(px(8.0))
                        .flex()
                        .items_center()
                        .gap(px(20.0))
                        .children(actions),
                )
            })
    });
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .child(
            div().flex().flex_none().pb(px(12.0)).child(
                Button::new("handoff-new", t!("handoff-new"))
                    .small()
                    .glyph(Glyph::Plus)
                    .keys("⌘⇧H")
                    .on_click(move |_, w, cx| on_new(w, cx)),
            ),
        )
        .child(
            div()
                .id("handoff-list")
                .flex()
                .flex_col()
                .flex_1()
                .overflow_y_scroll()
                .border_t_1()
                .border_color(color(c.line_control))
                .children(
                    runs.iter()
                        .map(|r| render_run(r, all, confirm, who, t, &on_run)),
                )
                .children(cards)
                .when(empty, |d| {
                    d.child(form::note(t, t!("handoffs-empty-long")).pt(px(14.0)))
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
            route(&h, &|_| None),
            "終端 1 的 claude → 新的 codex（終端 4） · 唯讀 · 2 個檔案 · +13 −3"
        );
        // 還開著的用畫面上的名稱，不用編號。
        assert_eq!(
            route(&h, &|s| (s == 1).then(|| "修登入頁 · Claude Code".into())),
            "修登入頁 · Claude Code → 新的 codex（終端 4） · 唯讀 · 2 個檔案 · +13 −3"
        );
        assert_eq!(clip_lines("a\nb\nc", 2), "a\nb\n…");
        assert_eq!(clip_lines("a\nb", 2), "a\nb");
    }

    #[test]
    fn read_only_says_what_holds_it() {
        let new = |a: &str| Target::New { agent: a.into() };
        let line = |t: &Target| permission_line(t, Permission::ReadOnly);
        assert!(line(&new("codex")).contains("沙盒"));
        assert!(line(&new("claude")).contains("編輯工具"));
        // 開著的終端：Plume 管不到它的權限，不能說得像管得到。
        assert!(line(&Target::Terminal { session: 1 }).contains("不變"));
        assert_eq!(
            permission_line(&new("codex"), Permission::Write),
            permission_line(&Target::Terminal { session: 1 }, Permission::Write)
        );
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
