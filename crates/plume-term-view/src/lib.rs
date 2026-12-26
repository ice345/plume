//! GPUI 終端視圖。
//!
//! [`TerminalView`] 是一個 GPUI entity：持有本地（客戶端）引擎與接收端狀態機，從會話的
//! wire 通道收幀、套用、通知重繪；把鍵盤與輸入法的文字送回會話。[`TerminalElement`]
//! 負責把 libghostty 的 render state 畫成網格。

mod keys;
mod sprite;
mod theme;

use std::ops::Range;
use std::time::{Duration, Instant};

use gpui::{
    App, Bounds, ClipboardItem, Context, Element, ElementId, ElementInputHandler, Entity,
    EntityInputHandler, EventEmitter, ExternalPaths, FocusHandle, Focusable, Font, FontStyle,
    FontWeight, GlobalElementId, Hsla, InspectorElementId, IntoElement, KeyDownEvent, LayoutId,
    Modifiers, ModifiersChangedEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    Pixels, Point, Render, ScrollDelta, ScrollEvent, ShapedLine, SharedString, Size,
    StrikethroughStyle, Style, Subscription, TextRun, TouchPhase, UTF16Selection, UnderlineStyle,
    Window, actions, div, fill, point, prelude::*, px, relative, size,
};
use plume_kit::{Field, FieldEvent, Glyph};
use plume_proto::{ClientMessage, FramePayload, GridSize, Receiver, Verdict, codec};
use plume_session::SessionHandle;
use plume_vt::libghostty_vt::{
    color::Rgb,
    key,
    mode::Mode,
    mouse,
    screen::{CellWide, Screen},
    style::{StyleColor, Underline},
    terminal::{CursorStyle, ScrollViewport, Terminal},
};
use plume_vt::{FindStatus, GhosttyEngine, LinkSpan, PasteOutcome, SelectUnit, VtEngine};

pub use theme::TerminalTheme;

actions!(
    terminal,
    [
        /// 複製選取的文字。
        Copy,
        /// 打開搜尋列（含 scrollback）。
        Find,
        /// 貼上剪貼簿的文字（依 bracketed paste 模式編碼）。
        Paste,
        /// 選取整個畫面與 scrollback。
        SelectAll,
        /// 下一個搜尋結果（往舊的）。
        FindNext,
        /// 上一個搜尋結果（往新的）。
        FindPrevious,
        /// 清掉回滾，畫面留著。
        ClearScrollback,
        ScrollPageUp,
        ScrollPageDown,
        ScrollToTop,
        ScrollToBottom,
        /// 跳到上一個、下一個命令的提示列（殼層要會送 OSC 133）。
        PreviousPrompt,
        NextPrompt
    ]
);

actions!(
    find,
    [
        /// 搜尋列裡的 ⇧Enter：往新的。
        Newer
    ]
);

/// 搜尋列的鍵位範圍：⇧Enter 在終端裡要送給程式，只有在搜尋列裡才是「上一個」。
pub const FIND_CONTEXT: &str = "TerminalFind";

/// 搜尋列：輸入框、它的事件訂閱、目前的查詢與結果。
struct FindBar {
    field: Entity<Field>,
    _subscription: Subscription,
    query: String,
    status: FindStatus,
}

/// 鍵位用的 context 名稱：`KeyBinding::new("cmd-c", Copy, Some(KEY_CONTEXT))`。
pub const KEY_CONTEXT: &str = "Terminal";

/// 拖曳選取到面板外面時，多久捲一次。
const AUTOSCROLL: Duration = Duration::from_millis(40);

/// 可能直接執行命令的貼上，要在這段時間內再按一次 ⌘V 才送出。
const PASTE_CONFIRM_WINDOW: Duration = Duration::from_secs(4);

impl Drop for TerminalView {
    /// 關掉 wire：接收工作手上也有一份，單純丟掉不會讓通道關閉。會話看到通道關了就結束子進程。
    fn drop(&mut self) {
        self.session.wire.close();
        self.session.control.detach();
    }
}

/// 字體、行高與 scrollback：來自設定檔。
#[derive(Debug, Clone, PartialEq)]
pub struct TerminalStyle {
    pub font_family: String,
    /// 點數。
    pub font_size: f32,
    /// 行高是字級的幾倍。
    pub line_height: f32,
    /// 主字體缺字時依序找的字體（例如 Nerd Font 的圖示）。
    pub fallback: Vec<String>,
    /// 從快照還原時保留的 scrollback 行數（要和 daemon 端一致）。
    pub scrollback: usize,
    /// 連字（calt、liga）。
    pub ligatures: bool,
    /// Option 當 Alt 送給程式；關掉時 Option 打出來的是字元（ø、é…）。
    pub option_as_alt: bool,
    /// 程式可以寫剪貼簿（OSC 52）。
    pub clipboard_write: bool,
}

impl Default for TerminalStyle {
    fn default() -> Self {
        Self {
            font_family: "Menlo".into(),
            font_size: 13.0,
            line_height: 1.2,
            fallback: [
                "Symbols Nerd Font Mono",
                "Hack Nerd Font Mono",
                "JetBrainsMono Nerd Font Mono",
                "MesloLGS NF",
                "PingFang TC",
                "Hiragino Sans",
                "Microsoft JhengHei",
            ]
            .map(String::from)
            .to_vec(),
            scrollback: plume_vt::DEFAULT_SCROLLBACK_LINES,
            ligatures: true,
            option_as_alt: true,
            clipboard_write: true,
        }
    }
}

impl TerminalStyle {
    fn font(&self) -> Font {
        Font {
            fallbacks: (!self.fallback.is_empty())
                .then(|| gpui::FontFallbacks::from_fonts(self.fallback.clone())),
            features: if self.ligatures {
                gpui::FontFeatures::default()
            } else {
                gpui::FontFeatures(std::sync::Arc::new(vec![
                    ("calt".into(), 0),
                    ("liga".into(), 0),
                ]))
            },
            ..gpui::font(SharedString::from(self.font_family.clone()))
        }
    }
}

/// 給狀態列與 `--bench` 的統計。
#[derive(Debug, Clone, Default)]
pub struct ViewStats {
    pub frames_painted: u64,
    pub paint_time: Duration,
    pub max_paint: Duration,
    pub checks_ok: u64,
    /// 沒有 resize 卻對不上：真正的分歧（應為 0）。
    pub checks_failed: u64,
    /// resize 之後對不上、靠快照修好（libghostty 快照還原後的 reflow 邊角情況）。
    pub healed_after_resize: u64,
    pub resets: u64,
    pub bytes: u64,
    /// 輸入到回顯上屏的延遲：送出輸入 → 收到之後的第一段輸出 → 那一幀畫完。
    pub echo_latency: Vec<Duration>,
    /// 輸入到回顯套用進客戶端引擎的延遲（不含等下一次 vsync）。
    pub echo_apply_latency: Vec<Duration>,
    /// 主執行緒花在收幀、解析上的時間（不含繪製）。
    pub parse_time: Duration,
}

/// 百分位數（毫秒）。
pub fn percentile_ms(samples: &[Duration], p: f64) -> Option<f64> {
    if samples.is_empty() {
        return None;
    }
    let mut v: Vec<f64> = samples.iter().map(|d| d.as_secs_f64() * 1000.0).collect();
    v.sort_by(f64::total_cmp);
    let i = ((v.len() - 1) as f64 * p).round() as usize;
    Some(v[i])
}

impl ViewStats {
    /// 回顯延遲的百分位數（毫秒）。
    pub fn echo_percentile(&self, p: f64) -> Option<f64> {
        percentile_ms(&self.echo_latency, p)
    }
}

/// 終端面板通知外層（工作台）的事。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TerminalEvent {
    /// 在待續或已結束的面板按了 Enter：請 daemon 用原來的程式重新開始。
    Resume,
    /// 按了右鍵（程式沒有要滑鼠時）：在視窗的這個位置打開選單。
    Menu(Point<Pixels>),
}

impl EventEmitter<TerminalEvent> for TerminalView {}

pub struct TerminalView {
    session: SessionHandle,
    engine: Option<GhosttyEngine>,
    receiver: Receiver,
    decoder: codec::Decoder,
    encoder: key::Encoder<'static>,
    mouse: mouse::Encoder<'static>,
    focus: FocusHandle,
    theme: TerminalTheme,
    font: Font,
    font_size: Pixels,
    /// 行高是字級的幾倍。
    line_height_ratio: f32,
    /// 網格和面板邊緣的距離（左右、上下）。全螢幕的程式有自己的底色時，邊距延伸那個顏色。
    /// 只是看著：底色用 [`TerminalTheme::glass`]。
    glass: bool,
    padding: Size<Pixels>,
    scrollback: usize,
    requested: Option<GridSize>,
    marked: Option<String>,
    cursor_bounds: Option<Bounds<Pixels>>,
    composing: Option<Bounds<Pixels>>,
    /// 上次畫在哪裡。
    area: Option<Bounds<Pixels>>,
    pub stats: ViewStats,
    pub exit_code: Option<i32>,
    /// daemon 重啟前還在跑的終端：畫面還原了，程式還沒重新開始。
    pub pending: bool,
    /// 會話在 daemon 裡：待續或已結束時按 Enter 可以重新開始。
    pub resumable: bool,
    /// 有輸入送進來過（打字、貼上、滑鼠）。剛開、還沒用過的 shell 可以直接收掉。
    pub touched: bool,
    pub title: SharedString,
    /// 最近一次網格不一致的描述（M0 診斷）。
    pub last_divergence: Option<String>,
    /// 量測中的輸入：(送出時間, 是否已收到之後的輸出)。
    pending_echo: Option<(Instant, bool)>,
    /// 上次檢查點通過之後套用過 resize。
    resized_since_check: bool,
    /// 網格左上角與格子大小（視窗座標），prepaint 時更新，滑鼠換算格子用。
    grid_origin: Point<Pixels>,
    cell_size: Size<Pixels>,
    option_as_alt: bool,
    clipboard_write: bool,
    /// 觸控板一次只動幾個像素：不滿一行的先記著。
    scroll_rest: f32,
    /// 選取的錨點（整個緩衝區的欄, 列）與單位。放開滑鼠後留著給 Shift 點擊延伸。
    selecting: Option<((u16, u32), SelectUnit)>,
    /// 正在拖曳選取：滑鼠現在的位置。
    drag: Option<Point<Pixels>>,
    /// 按著 ⌥ 開始拖曳：選一塊矩形。
    rect: bool,
    /// 拖到面板外面，正在自己捲。
    autoscrolling: bool,
    /// 按著 ⌘ 時滑鼠在哪一格，那裡的連結畫底線。
    hover: Option<(u16, u16)>,
    link: Option<LinkSpan>,
    /// 等待確認的貼上。
    pending_paste: Option<(String, Instant)>,
    /// 畫在終端底部的短暫提示。
    notice: Option<SharedString>,
    /// 搜尋列（打開時）。
    find: Option<FindBar>,
    /// 不是焦點的面板：輸出照樣立刻解析，畫面最多每 `BACKGROUND_FRAME` 更新一次。
    active: bool,
    last_paint_request: Instant,
    paint_scheduled: bool,
}

/// 非焦點面板的畫面更新間隔（20fps）。
const BACKGROUND_FRAME: Duration = Duration::from_millis(50);

impl TerminalView {
    pub fn new(
        session: SessionHandle,
        theme: TerminalTheme,
        style: &TerminalStyle,
        cx: &mut Context<Self>,
    ) -> Self {
        let wire = session.wire.clone();
        cx.spawn(async move |this, cx| {
            while let Ok(first) = wire.recv().await {
                let mut batch = vec![first];
                while let Ok(more) = wire.try_recv() {
                    batch.push(more);
                }
                let alive = this
                    .update(cx, |view, cx| {
                        for chunk in &batch {
                            view.decoder.push(chunk);
                            view.stats.bytes += chunk.len() as u64;
                        }
                        view.drain_frames();
                        if let Some(text) = view.engine.as_mut().and_then(|e| e.take_clipboard()) {
                            cx.write_to_clipboard(ClipboardItem::new_string(text));
                        }
                        view.request_paint(cx);
                    })
                    .is_ok();
                if !alive {
                    break;
                }
            }
        })
        .detach();

        let view = Self {
            session,
            engine: None,
            receiver: Receiver::new(),
            decoder: codec::Decoder::new(),
            encoder: key::Encoder::new().expect("key encoder"),
            mouse: mouse::Encoder::new().expect("mouse encoder"),
            focus: cx.focus_handle(),
            theme,
            font: style.font(),
            font_size: px(style.font_size),
            line_height_ratio: style.line_height,
            glass: false,
            padding: size(px(14.0), px(10.0)),
            scrollback: style.scrollback,
            requested: None,
            marked: None,
            cursor_bounds: None,
            composing: None,
            area: None,
            stats: ViewStats::default(),
            exit_code: None,
            pending: false,
            resumable: false,
            touched: false,
            title: SharedString::default(),
            last_divergence: None,
            pending_echo: None,
            resized_since_check: false,
            grid_origin: Point::default(),
            cell_size: size(px(8.0), px(17.0)),
            option_as_alt: style.option_as_alt,
            clipboard_write: style.clipboard_write,
            scroll_rest: 0.0,
            selecting: None,
            drag: None,
            rect: false,
            autoscrolling: false,
            hover: None,
            link: None,
            pending_paste: None,
            notice: None,
            find: None,
            active: true,
            last_paint_request: Instant::now(),
            paint_scheduled: false,
        };
        // plumed 用這份配色回答程式的查詢（nvim 靠 OSC 11 決定 background）。
        view.send(ClientMessage::Colors(view.theme.term_colors()));
        view
    }

    /// 焦點面板每批輸出都重畫；其他面板合併成最多每 50ms 一次。
    fn request_paint(&mut self, cx: &mut Context<Self>) {
        if self.active {
            self.last_paint_request = Instant::now();
            cx.notify();
            return;
        }
        if self.paint_scheduled {
            return;
        }
        let since = self.last_paint_request.elapsed();
        if since >= BACKGROUND_FRAME {
            self.last_paint_request = Instant::now();
            cx.notify();
            return;
        }
        self.paint_scheduled = true;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(BACKGROUND_FRAME.saturating_sub(since))
                .await;
            let _ = this.update(cx, |view, cx| {
                view.paint_scheduled = false;
                view.last_paint_request = Instant::now();
                cx.notify();
            });
        })
        .detach();
    }

    /// 是不是工作台的焦點面板（決定畫面更新頻率）。
    pub fn set_active(&mut self, active: bool) {
        self.active = active;
    }

    /// 面板多大、游標底下還空著多高（還沒畫過是 None）。剛開的 shell 下面要放東西時用。
    pub fn room(&self) -> Option<(Size<Pixels>, Pixels)> {
        let area = self.area?;
        Some((area.size, area.bottom() - self.cursor_bounds?.bottom()))
    }

    pub fn session_id(&self) -> plume_proto::SessionId {
        self.session.id
    }

    pub fn theme(&self) -> &TerminalTheme {
        &self.theme
    }

    /// 換字體、字級、行高（設定檔重新載入時）。格子大小變了，下次繪製會自動 resize。
    pub fn set_style(&mut self, style: &TerminalStyle, cx: &mut Context<Self>) {
        self.font = style.font();
        self.font_size = px(style.font_size);
        self.line_height_ratio = style.line_height;
        self.option_as_alt = style.option_as_alt;
        self.clipboard_write = style.clipboard_write;
        if let Some(e) = self.engine.as_mut() {
            let _ = e.accept_clipboard(style.clipboard_write);
        }
        cx.notify();
    }

    pub fn set_theme(&mut self, theme: TerminalTheme, cx: &mut Context<Self>) {
        self.theme = theme;
        let colors = self.theme.term_colors();
        if let Some(e) = self.engine.as_mut() {
            let _ = e.set_colors(&colors);
            e.take_responses();
        }
        self.send(ClientMessage::Colors(colors));
        cx.notify();
    }

    /// 只是看著（焦點在別的終端）：底色換成玻璃。
    pub fn set_glass(&mut self, glass: bool, cx: &mut Context<Self>) {
        if self.glass != glass {
            self.glass = glass;
            cx.notify();
        }
    }

    /// 現在的底色。
    pub fn ground(&self) -> Hsla {
        if self.glass {
            self.theme.glass
        } else {
            self.theme.background
        }
    }

    fn send(&self, msg: ClientMessage) {
        let _ = self.session.control.send(msg);
    }

    fn drain_frames(&mut self) {
        let started = Instant::now();
        self.drain_frames_inner();
        self.stats.parse_time += started.elapsed();
    }

    fn drain_frames_inner(&mut self) {
        loop {
            let frame = match self.decoder.next_frame() {
                Ok(Some(f)) => f,
                Ok(None) => break,
                Err(_) => {
                    // 串流壞了：丟掉緩衝，請 daemon 重新同步。
                    self.decoder = codec::Decoder::new();
                    self.receiver = Receiver::new();
                    self.send(ClientMessage::Resync);
                    break;
                }
            };
            match self.receiver.accept(&frame) {
                Verdict::Apply => {
                    let Some(engine) = self.engine.as_mut() else {
                        continue;
                    };
                    match &frame.payload {
                        FramePayload::Output(bytes) => {
                            if let Some((sent, seen)) = self.pending_echo.as_mut()
                                && !*seen
                            {
                                *seen = true;
                                self.stats.echo_apply_latency.push(sent.elapsed());
                            }
                            engine.feed(bytes);
                            // 查詢回應只由 daemon 端的權威引擎寫回 PTY。
                            engine.take_responses();
                        }
                        FramePayload::Resize(s) => {
                            // 選取是 tracked pin，會讓這一端的 reflow 和 daemon 不同；resize 時清掉。
                            let _ = engine.clear_selection();
                            self.selecting = None;
                            self.drag = None;
                            let _ = engine.resize(*s);
                            self.resized_since_check = true;
                        }
                        FramePayload::Exit(code) => self.exit_code = Some(*code),
                        _ => {}
                    }
                }
                Verdict::Reset => {
                    let FramePayload::Snapshot { vt, .. } = &frame.payload else {
                        continue;
                    };
                    match GhosttyEngine::restore(vt, self.scrollback) {
                        Ok(mut e) => {
                            let _ = e.set_colors(&self.theme.term_colors());
                            let _ = e.accept_clipboard(self.clipboard_write);
                            e.take_responses();
                            self.engine = Some(e);
                            // 錨點是舊引擎的列數。
                            self.selecting = None;
                            self.drag = None;
                            self.refind();
                            self.stats.resets += 1;
                            self.resized_since_check = false;
                        }
                        Err(_) => self.send(ClientMessage::Resync),
                    }
                }
                Verdict::Check => {
                    let FramePayload::Checkpoint { grid_hash } = frame.payload else {
                        continue;
                    };
                    let Some(engine) = self.engine.as_mut() else {
                        continue;
                    };
                    // 使用者往上捲時作用區不在畫面上，跳過這次比對。
                    let active = engine.terminal().viewport_active().unwrap_or(true);
                    if !active {
                        continue;
                    }
                    match engine.grid_hash() {
                        Ok(h) if h == grid_hash => {
                            self.stats.checks_ok += 1;
                            self.resized_since_check = false;
                        }
                        _ => {
                            if std::mem::take(&mut self.resized_since_check) {
                                self.stats.healed_after_resize += 1;
                            } else {
                                self.stats.checks_failed += 1;
                            }
                            self.last_divergence = Some(format!("seq {}", frame.sequence));
                            if std::env::var_os("PLUME_DEBUG_CHECKS").is_some()
                                && let Ok(dump) = engine.grid_dump()
                            {
                                eprintln!(
                                    "[check gui s{} seq {} FAILED]\n{}",
                                    frame.session_id.0,
                                    frame.sequence,
                                    dump.join("\n")
                                );
                            }
                            self.receiver.diverged();
                            self.send(ClientMessage::Resync);
                        }
                    }
                }
                Verdict::Resync => self.send(ClientMessage::Resync),
                Verdict::Stale | Verdict::Waiting => {}
            }
        }
        if let Some(engine) = self.engine.as_ref()
            && let Ok(t) = engine.terminal().title()
        {
            self.title = SharedString::from(String::from_utf8_lossy(t).into_owned());
        }
    }

    fn on_key_down(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // 焦點在搜尋列（子元素）時，按鍵也會經過這裡：只處理終端自己持有焦點的時候。
        if !self.focus.is_focused(window) {
            return;
        }
        let k = &ev.keystroke;
        if self.marked.is_some() || !keys::terminal_handles(k, self.option_as_alt) {
            return; // 文字交給輸入處理器（含輸入法）
        }
        // 沒有程式在跑（待續或已結束）：Enter 重新開始，其他按鍵沒有對象。
        if self.resumable && (self.pending || self.exit_code.is_some()) {
            if k.key == "enter" && !k.modifiers.modified() {
                cx.emit(TerminalEvent::Resume);
                cx.stop_propagation();
            }
            return;
        }
        let Some(engine) = self.engine.as_mut() else {
            return;
        };
        let key = keys::named_key(&k.key).unwrap_or_else(|| {
            k.key
                .chars()
                .next()
                .map(keys::char_key)
                .unwrap_or(key::Key::Unidentified)
        });
        let Ok(mut event) = key::Event::new() else {
            return;
        };
        event
            .set_action(if ev.is_held {
                key::Action::Repeat
            } else {
                key::Action::Press
            })
            .set_key(key)
            .set_mods(keys::mods(k));
        if let Some(c) = k.key.chars().next()
            && k.key.chars().count() == 1
        {
            event.set_unshifted_codepoint(c);
        }
        if let Some(text) = &k.key_char
            && !k.modifiers.control
        {
            event.set_utf8(Some(text.clone()));
        }
        self.encoder.set_options_from_terminal(engine.terminal());
        let mut out = Vec::new();
        if self.encoder.encode_to_vec(&event, &mut out).is_ok() && !out.is_empty() {
            let _ = engine
                .terminal_mut()
                .scroll_viewport(ScrollViewport::Bottom);
            self.send_input(out);
            cx.stop_propagation();
            cx.notify();
        }
    }

    fn on_scroll(&mut self, ev: &ScrollEvent, _window: &mut Window, cx: &mut Context<Self>) {
        let line = self.line_height();
        if ev.touch_phase == TouchPhase::Started {
            self.scroll_rest = 0.0;
        }
        let lines = scroll_lines(&mut self.scroll_rest, &ev.delta, line);
        if lines == 0 {
            return;
        }
        // 程式開了滑鼠回報：滾輪是第 4、5 鍵，一行一次。
        let button = if lines < 0 {
            mouse::Button::Four
        } else {
            mouse::Button::Five
        };
        let mut reported = false;
        for _ in 0..lines.unsigned_abs().min(10) {
            reported |= self.report_mouse(
                mouse::Action::Press,
                Some(button),
                ev.position,
                &ev.modifiers,
                false,
            );
        }
        if reported {
            return;
        }
        // 替代畫面沒有回滾：沒要滑鼠的程式（less、man）收到的是方向鍵（mode 1007）。
        if let Some(t) = self.engine.as_ref().map(|e| e.terminal())
            && t.active_screen().ok() == Some(Screen::Alternate)
        {
            if t.mode(Mode::ALT_SCROLL).unwrap_or(false) {
                let key = if lines < 0 {
                    key::Key::ArrowUp
                } else {
                    key::Key::ArrowDown
                };
                if let Some(one) = self.encode_key(key) {
                    let n = lines.unsigned_abs().min(50);
                    self.touched = true;
                    self.send(ClientMessage::Input(one.repeat(n)));
                }
            }
            return;
        }
        self.scroll(ScrollViewport::Delta(lines), cx);
    }

    fn scroll(&mut self, to: ScrollViewport, cx: &mut Context<Self>) {
        if let Some(engine) = self.engine.as_mut() {
            let _ = engine.terminal_mut().scroll_viewport(to);
            cx.notify();
        }
    }

    /// 沒有修飾鍵的按鍵，照程式現在的模式編碼。
    fn encode_key(&mut self, key: key::Key) -> Option<Vec<u8>> {
        let mut event = key::Event::new().ok()?;
        event.set_action(key::Action::Press).set_key(key);
        self.encoder
            .set_options_from_terminal(self.engine.as_ref()?.terminal());
        let mut out = Vec::new();
        self.encoder.encode_to_vec(&event, &mut out).ok()?;
        (!out.is_empty()).then_some(out)
    }

    fn page(&self) -> isize {
        self.engine
            .as_ref()
            .map_or(1, |e| isize::from(e.size().rows as i16 - 1).max(1))
    }

    /// 清掉回滾：請 plumed 清（每個客戶端都會收到），這裡跟著它的輸出一起清。
    fn clear_scrollback(&mut self, _: &ClearScrollback, _: &mut Window, cx: &mut Context<Self>) {
        self.send(ClientMessage::ClearScrollback);
        self.scroll(ScrollViewport::Bottom, cx);
    }

    fn commit_text(&mut self, text: &str, cx: &mut Context<Self>) {
        if text.is_empty() {
            return;
        }
        if let Some(engine) = self.engine.as_mut() {
            let _ = engine
                .terminal_mut()
                .scroll_viewport(ScrollViewport::Bottom);
        }
        self.send_input(text.as_bytes().to_vec());
        cx.notify();
    }

    fn line_height(&self) -> Pixels {
        (self.font_size * self.line_height_ratio).round()
    }

    /// 視窗座標 → 視口的（欄, 列），夾在網格內。
    fn cell_at(&self, pos: Point<Pixels>) -> Option<(u16, u16)> {
        let grid = self.engine.as_ref()?.size();
        let rel = pos - self.grid_origin;
        let col = (rel.x / self.cell_size.width).floor().max(0.0) as u16;
        let row = (rel.y / self.cell_size.height).floor().max(0.0) as u16;
        Some((
            col.min(grid.cols.saturating_sub(1)),
            row.min(grid.rows.saturating_sub(1)),
        ))
    }

    /// 程式開了滑鼠回報（vim、htop…）時，把事件編碼後送給它，回傳 true 表示已交給程式。
    /// 按住 Shift 時不回報，留給終端自己選取。
    fn report_mouse(
        &mut self,
        action: mouse::Action,
        button: Option<mouse::Button>,
        pos: Point<Pixels>,
        modifiers: &Modifiers,
        any_pressed: bool,
    ) -> bool {
        if modifiers.shift {
            return false;
        }
        let Some(engine) = self.engine.as_ref() else {
            return false;
        };
        if !engine.terminal().is_mouse_tracking().unwrap_or(false) {
            return false;
        }
        let grid = engine.size();
        let rel = pos - self.grid_origin;
        let at = (rel.x / self.cell_size.width, rel.y / self.cell_size.height);
        let cell_px = (
            self.cell_size.width / px(1.0),
            self.cell_size.height / px(1.0),
        );
        if let Some(out) = encode_mouse(
            &mut self.mouse,
            engine.terminal(),
            grid,
            at,
            cell_px,
            MouseInput {
                action,
                button,
                mods: keys::mods_of(modifiers),
                any_pressed,
            },
        ) {
            self.touched = true;
            self.send(ClientMessage::Input(out));
        }
        true
    }

    fn on_mouse_down(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        // ⌘ 點擊連結：OSC 8 超連結或輸出裡的網址。
        if ev.modifiers.platform
            && ev.button == MouseButton::Left
            && let Some(at) = self.cell_at(ev.position)
            && let Some(url) = self
                .engine
                .as_ref()
                .and_then(|e| e.link_at(at).ok().flatten())
        {
            cx.open_url(&url);
            return;
        }
        if self.report_mouse(
            mouse::Action::Press,
            Some(mouse_button(ev.button)),
            ev.position,
            &ev.modifiers,
            true,
        ) {
            return;
        }
        if ev.button == MouseButton::Right {
            cx.emit(TerminalEvent::Menu(ev.position));
            return;
        }
        if ev.button != MouseButton::Left {
            return;
        }
        let Some(at) = self.cell_at(ev.position) else {
            return;
        };
        let unit = match ev.click_count {
            0 | 1 => SelectUnit::Cell,
            2 => SelectUnit::Word,
            _ => SelectUnit::Line,
        };
        let Some(engine) = self.engine.as_mut() else {
            return;
        };
        let at = (at.0, engine.screen_row(at.1));
        // Shift 點擊：從原本的錨點延伸。
        let anchor = match self.selecting {
            Some((anchor, _)) if ev.modifiers.shift => anchor,
            _ => at,
        };
        self.selecting = Some((anchor, unit));
        self.rect = ev.modifiers.alt && unit == SelectUnit::Cell;
        self.drag = Some(ev.position);
        let _ = match unit {
            // 單擊只放下錨點，拖曳才開始選。
            SelectUnit::Cell if !ev.modifiers.shift => engine.clear_selection(),
            _ => engine.select(anchor, at, unit, self.rect),
        };
        cx.notify();
    }

    fn on_mouse_move(&mut self, ev: &MouseMoveEvent, _window: &mut Window, cx: &mut Context<Self>) {
        self.set_hover(ev.modifiers.platform.then_some(ev.position), cx);
        if self.drag.is_none()
            && self.report_mouse(
                mouse::Action::Motion,
                ev.pressed_button.map(mouse_button),
                ev.position,
                &ev.modifiers,
                ev.pressed_button.is_some(),
            )
        {
            return;
        }
        if ev.pressed_button == Some(MouseButton::Left) {
            self.drag_to(ev.position, cx);
        } else {
            self.drag = None;
        }
    }

    /// 選取拖到這裡。在面板外面時夾在邊上，並開始自己捲。
    fn drag_to(&mut self, pos: Point<Pixels>, cx: &mut Context<Self>) {
        if self.drag.is_none() {
            return;
        }
        self.drag = Some(pos);
        self.select_to(pos, cx);
        self.autoscroll(cx);
    }

    fn select_to(&mut self, pos: Point<Pixels>, cx: &mut Context<Self>) {
        let (Some((anchor, unit)), Some((col, row))) = (self.selecting, self.cell_at(pos)) else {
            return;
        };
        let Some(engine) = self.engine.as_mut() else {
            return;
        };
        let head = (col, engine.screen_row(row));
        // 點一下時手抖了一點：還在同一格就不算拖曳。
        if unit == SelectUnit::Cell && head == anchor && !engine.has_selection() {
            return;
        }
        let _ = engine.select(anchor, head, unit, self.rect);
        cx.notify();
    }

    /// 拖曳中、滑鼠在面板的上面或下面：一直捲，離得越遠越快。
    fn autoscroll(&mut self, cx: &mut Context<Self>) {
        if self.autoscrolling || self.outside().is_none() {
            return;
        }
        self.autoscrolling = true;
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(AUTOSCROLL).await;
                let more = this.update(cx, |view, cx| {
                    let (Some(lines), Some(pos)) = (view.outside(), view.drag) else {
                        view.autoscrolling = false;
                        return false;
                    };
                    view.scroll(ScrollViewport::Delta(lines), cx);
                    view.select_to(pos, cx);
                    true
                });
                if !matches!(more, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }

    /// 拖曳的滑鼠超出面板上緣（負的）或下緣幾行；在裡面或沒在拖曳時是 None。
    fn outside(&self) -> Option<isize> {
        let (pos, area) = (self.drag?, self.area?);
        let over = if pos.y < area.top() {
            pos.y - area.top()
        } else if pos.y > area.bottom() {
            pos.y - area.bottom()
        } else {
            return None;
        };
        let lines = (over / self.line_height()).clamp(-8.0, 8.0);
        Some(if lines < 0.0 {
            lines.floor() as isize
        } else {
            lines.ceil() as isize
        })
    }

    /// 按著 ⌘ 的滑鼠在哪裡（None：沒按著 ⌘，或不在這個面板裡）。
    fn set_hover(&mut self, pos: Option<Point<Pixels>>, cx: &mut Context<Self>) {
        let at = pos.and_then(|p| self.cell_at(p));
        if self.hover != at {
            self.hover = at;
            cx.notify();
        }
    }

    fn on_modifiers(
        &mut self,
        ev: &ModifiersChangedEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pos = window.mouse_position();
        let here = self.area.is_some_and(|a| a.contains(&pos));
        self.set_hover((ev.modifiers.platform && here).then_some(pos), cx);
    }

    fn on_mouse_up(&mut self, ev: &MouseUpEvent, _window: &mut Window, _cx: &mut Context<Self>) {
        // 錨點留著給 Shift 點擊延伸；選取本身留在引擎裡。
        if self.drag.take().is_some() {
            return;
        }
        self.report_mouse(
            mouse::Action::Release,
            Some(mouse_button(ev.button)),
            ev.position,
            &ev.modifiers,
            false,
        );
    }

    /// 視口第（欄, 列）格的中間在視窗的哪裡（測試用）。
    pub fn cell_center(&self, (col, row): (f32, f32)) -> Point<Pixels> {
        self.grid_origin
            + point(
                self.cell_size.width * (col + 0.5),
                self.cell_size.height * (row + 0.5),
            )
    }

    /// 上次畫的組字在哪裡（沒在組字是 None；測試用）。
    pub fn composing_at(&self) -> Option<Bounds<Pixels>> {
        self.composing
    }

    /// 往上捲著，沒有跟著最新的輸出。
    pub fn scrolled_back(&self) -> bool {
        self.engine
            .as_ref()
            .is_some_and(|e| e.scrolled_back().is_some())
    }

    pub fn has_selection(&self) -> bool {
        self.engine.as_ref().is_some_and(|e| e.has_selection())
    }

    /// 視窗座標底下的連結（右鍵選單用）。
    pub fn link_under(&self, pos: Point<Pixels>) -> Option<String> {
        let at = self.cell_at(pos)?;
        self.engine.as_ref()?.link_at(at).ok().flatten()
    }

    fn copy(&mut self, _: &Copy, _window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = self
            .engine
            .as_ref()
            .and_then(|e| e.selection_text().ok().flatten())
            .filter(|t| !t.is_empty())
        {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    fn select_all(&mut self, _: &SelectAll, _window: &mut Window, cx: &mut Context<Self>) {
        if let Some(engine) = self.engine.as_mut() {
            let _ = engine.select_all();
            cx.notify();
        }
    }

    fn paste(&mut self, _: &Paste, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()) else {
            return;
        };
        // 4 秒內對同一段文字再按一次 ⌘V，就是確認。
        let confirmed = matches!(
            &self.pending_paste,
            Some((t, at)) if *t == text && at.elapsed() < PASTE_CONFIRM_WINDOW
        );
        let Some(engine) = self.engine.as_mut() else {
            return;
        };
        match engine.paste(&text, confirmed) {
            Ok(PasteOutcome::Bytes(bytes)) => {
                self.pending_paste = None;
                self.notice = None;
                let _ = engine.clear_selection();
                let _ = engine
                    .terminal_mut()
                    .scroll_viewport(ScrollViewport::Bottom);
                if !bytes.is_empty() {
                    self.send_input(bytes);
                }
            }
            Ok(PasteOutcome::NeedsConfirmation) => {
                self.pending_paste = Some((text, Instant::now()));
                self.show_notice(plume_i18n::t!("paste-confirm"), cx);
            }
            Err(e) => log::warn!("paste: {e:#}"),
        }
        cx.notify();
    }

    fn drop_paths(&mut self, paths: &ExternalPaths, window: &mut Window, cx: &mut Context<Self>) {
        let text = drop_text(paths.paths());
        if text.is_empty() {
            return;
        }
        window.focus(&self.focus, cx);
        let Some(engine) = self.engine.as_mut() else {
            return;
        };
        // 路徑裡不會有換行（drop_text 跳脫掉了），不必確認。
        if let Ok(PasteOutcome::Bytes(bytes)) = engine.paste(&text, true) {
            let _ = engine
                .terminal_mut()
                .scroll_viewport(ScrollViewport::Bottom);
            if !bytes.is_empty() {
                self.send_input(bytes);
            }
        }
        cx.notify();
    }

    fn show_notice(&mut self, text: String, cx: &mut Context<Self>) {
        let text = SharedString::from(text);
        self.notice = Some(text.clone());
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PASTE_CONFIRM_WINDOW).await;
            let _ = this.update(cx, |view, cx| {
                if view.notice.as_ref() == Some(&text) {
                    view.notice = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// 送出輸入並開始量測回顯延遲（量測中的上一筆若還沒回顯就放棄）。
    fn send_input(&mut self, bytes: Vec<u8>) {
        self.touched = true;
        self.pending_echo = Some((Instant::now(), false));
        self.send(ClientMessage::Input(bytes));
    }

    /// 量測用：像使用者打字一樣送出位元組（`plume --bench --type`）。
    pub fn inject_input(&mut self, bytes: &[u8]) {
        self.send_input(bytes.to_vec());
    }
}

/// 這次滾動是幾行（往上是負的）。不滿一行的留在 `rest` 裡和下一次一起算；
/// 滑鼠滾輪慢慢轉時一格可能不到一行，至少算一行。
fn scroll_lines(rest: &mut f32, delta: &ScrollDelta, line: Pixels) -> isize {
    let moved = match delta {
        ScrollDelta::Pixels(d) => d.y / line,
        ScrollDelta::Lines(d) if d.y != 0.0 && d.y.abs() < 1.0 => d.y.signum(),
        ScrollDelta::Lines(d) => d.y,
    };
    // 換方向：剩下的不要拖住它。
    if moved * *rest < 0.0 {
        *rest = 0.0;
    }
    *rest += moved;
    let whole = rest.trunc();
    *rest -= whole;
    -(whole as isize)
}

struct MouseInput {
    action: mouse::Action,
    button: Option<mouse::Button>,
    mods: key::Mods,
    any_pressed: bool,
}

/// 把滑鼠事件編碼成要送給程式的位元組。`at` 是以格為單位的位置（可帶小數），
/// `cell_px` 是格子的像素大小。沒有東西要送時回傳 `None`。
///
/// 編碼器的格子大小只收整數像素；位置按「第幾格」換算到整數格寬上，欄列才不會往右下漂移。
fn encode_mouse(
    encoder: &mut mouse::Encoder<'static>,
    terminal: &Terminal<'static>,
    grid: GridSize,
    at: (f32, f32),
    cell_px: (f32, f32),
    input: MouseInput,
) -> Option<Vec<u8>> {
    let (cw, ch) = (cell_px.0.round().max(1.0), cell_px.1.round().max(1.0));
    encoder
        .set_options_from_terminal(terminal)
        .set_any_button_pressed(input.any_pressed)
        .set_track_last_cell(true);
    encoder
        .set_size(mouse::EncoderSize {
            screen_width: (cw * grid.cols as f32) as u32,
            screen_height: (ch * grid.rows as f32) as u32,
            cell_width: cw as u32,
            cell_height: ch as u32,
            padding_top: 0,
            padding_bottom: 0,
            padding_right: 0,
            padding_left: 0,
        })
        .ok()?;
    let mut event = mouse::Event::new().ok()?;
    event
        .set_action(input.action)
        .set_button(input.button)
        .set_mods(input.mods)
        .set_position(mouse::Position {
            x: at.0.max(0.0) * cw,
            y: at.1.max(0.0) * ch,
        });
    let mut out = Vec::new();
    encoder.encode_to_vec(&event, &mut out).ok()?;
    (!out.is_empty()).then_some(out)
}

fn mouse_button(b: MouseButton) -> mouse::Button {
    match b {
        MouseButton::Left => mouse::Button::Left,
        MouseButton::Right => mouse::Button::Right,
        MouseButton::Middle => mouse::Button::Middle,
        MouseButton::Navigate(_) => mouse::Button::Unknown,
    }
}

impl TerminalView {
    fn open_find(&mut self, _: &Find, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(bar) = &self.find {
            window.focus(&bar.field.focus_handle(cx), cx);
            return;
        }
        let field = cx.new(|cx| Field::new(plume_i18n::t!("find-hint"), cx));
        let sub = cx.subscribe_in(&field, window, Self::on_find_field);
        window.focus(&field.focus_handle(cx), cx);
        self.find = Some(FindBar {
            field,
            _subscription: sub,
            query: String::new(),
            status: FindStatus::default(),
        });
        cx.notify();
    }

    fn on_find_field(
        &mut self,
        _: &Entity<Field>,
        ev: &FieldEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(ev, FieldEvent::Cancel) {
            self.close_find(window, cx);
            return;
        }
        let (Some(engine), Some(bar)) = (self.engine.as_mut(), self.find.as_mut()) else {
            return;
        };
        let status = match ev {
            FieldEvent::Changed(q) => {
                bar.query = q.clone();
                engine.find(q)
            }
            // Enter 與 ↑ 往舊的（往上），↓ 往新的。
            FieldEvent::Confirm | FieldEvent::Up => engine.find_step(true),
            FieldEvent::Down => engine.find_step(false),
            FieldEvent::Cancel => return,
        };
        if let Ok(s) = status {
            bar.status = s;
        }
        cx.notify();
    }

    fn find_step(&mut self, older: bool, cx: &mut Context<Self>) {
        let (Some(engine), Some(bar)) = (self.engine.as_mut(), self.find.as_mut()) else {
            return;
        };
        if let Ok(s) = engine.find_step(older) {
            bar.status = s;
        }
        cx.notify();
    }

    fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.find.take().is_some() {
            if let Some(e) = self.engine.as_mut() {
                let _ = e.find("");
                let _ = e.terminal_mut().scroll_viewport(ScrollViewport::Bottom);
            }
            window.focus(&self.focus, cx);
            cx.notify();
        }
    }

    /// 快照重建引擎後，搜尋跟著舊引擎消失：用同樣的字再找一次。
    fn refind(&mut self) {
        if let (Some(bar), Some(engine)) = (self.find.as_mut(), self.engine.as_mut())
            && !bar.query.is_empty()
            && let Ok(s) = engine.find(&bar.query)
        {
            bar.status = s;
        }
    }

    fn render_find_bar(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let bar = self.find.as_ref()?;
        let (field, status) = (&bar.field, &bar.status);
        let t = plume_kit::tokens(cx);
        let c = t.color;
        let text = match (status.total, status.current) {
            (0, _) => plume_i18n::t!("find-none"),
            (n, Some(k)) => format!("{k} / {n}"),
            (n, None) => plume_i18n::t!("find-count", n = n),
        };
        let button = |id: &'static str, g: Glyph, tip: String| {
            div()
                .id(id)
                .size(px(24.0))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(|s| s.bg(plume_kit::color(c.voice_a_wash)))
                .child(plume_kit::glyph(g, plume_kit::color(c.ink_soft)))
                .tooltip(move |_, cx| plume_kit::tooltip(tip.clone(), cx))
        };
        Some(
            plume_kit::sheet(t)
                .key_context(FIND_CONTEXT)
                .on_action(cx.listener(|v, _: &Newer, _, cx| v.find_step(false, cx)))
                .absolute()
                .top(px(10.0))
                .right(px(14.0))
                .w(px(380.0))
                .flex()
                .items_center()
                .gap(px(12.0))
                .px(px(14.0))
                .pt(px(6.0))
                .pb(px(10.0))
                .font_family(plume_kit::plume_theme::fonts::SANS)
                // 點搜尋列不要讓終端開始選取、搶走焦點。
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(div().flex_1().min_w_0().child(field.clone()))
                .child(
                    div()
                        .flex_none()
                        .text_size(px(13.0))
                        .text_color(plume_kit::color(c.ink_soft))
                        .child(text),
                )
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .mr(px(-6.0))
                        .child(
                            button("find-older", Glyph::Up, plume_i18n::t!("find-older"))
                                .on_click(cx.listener(|v, _, _, cx| v.find_step(true, cx))),
                        )
                        .child(
                            button("find-newer", Glyph::Down, plume_i18n::t!("find-newer"))
                                .on_click(cx.listener(|v, _, _, cx| v.find_step(false, cx))),
                        )
                        .child(
                            button("find-close", Glyph::Close, plume_i18n::t!("find-close"))
                                .on_click(cx.listener(|v, _, window, cx| v.close_find(window, cx))),
                        ),
                ),
        )
    }
}

impl TerminalView {
    /// 往上捲著的時候：右邊一小段位置，右下角一個回到底部的按鈕（寫著下面還有幾行）。
    fn render_scrolled(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let (top, total, len) = self.engine.as_ref()?.scrolled_back()?;
        let t = plume_kit::tokens(cx);
        let c = t.color;
        let total = total.max(1) as f32;
        let below = total as u64 - (top + len).min(total as u64);
        Some(
            div()
                .absolute()
                .inset_0()
                .child(
                    div()
                        .absolute()
                        .right(px(2.0))
                        .top(relative(top as f32 / total))
                        .h(relative(len as f32 / total))
                        .min_h(px(24.0))
                        .w(px(3.0))
                        .bg(plume_kit::color(c.line_control)),
                )
                .child(
                    plume_kit::sheet(t)
                        .id("to-bottom")
                        .absolute()
                        .right(px(14.0))
                        .bottom(px(10.0))
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .px(px(12.0))
                        .h(px(28.0))
                        .font_family(plume_kit::plume_theme::fonts::SANS)
                        .text_size(px(13.0))
                        .text_color(plume_kit::color(c.ink_body))
                        .cursor_pointer()
                        .hover(|s| s.border_color(plume_kit::color(c.voice_a)))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(|v, _, window, cx| {
                            window.focus(&v.focus, cx);
                            v.scroll(ScrollViewport::Bottom, cx);
                        }))
                        .child(plume_i18n::t!("scrolled-below", n = below))
                        .child(plume_kit::glyph(Glyph::Down, plume_kit::color(c.ink_soft))),
                ),
        )
    }
}

impl Focusable for TerminalView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// 拖進來的路徑：shell 的特殊字元用反斜線跳脫，以空白隔開，最後留一個空白（接著打字）。
fn drop_text(paths: &[std::path::PathBuf]) -> String {
    let mut out = String::new();
    for p in paths {
        let s = p.to_string_lossy();
        for ch in s.chars() {
            match ch {
                '\n' | '\r' => out.push('?'),
                ' ' | '\t' | '\'' | '"' | '\\' | '$' | '`' | '!' | '*' | '?' | '#' | '&' | ';'
                | '|' | '<' | '>' | '(' | ')' | '[' | ']' | '{' | '}' | '~' | '^' => {
                    out.push('\\');
                    out.push(ch);
                }
                c => out.push(c),
            }
        }
        out.push(' ');
    }
    out
}

impl Render for TerminalView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // 輸出會捲動：每次畫的時候重新看滑鼠底下是什麼。
        self.link = self
            .hover
            .and_then(|at| self.engine.as_ref()?.link_span(at).ok().flatten());
        let tracking = self
            .engine
            .as_ref()
            .is_some_and(|e| e.terminal().is_mouse_tracking().unwrap_or(false));
        div()
            .size_full()
            .cursor(match (&self.link, tracking) {
                (Some(_), _) => gpui::CursorStyle::PointingHand,
                (None, true) => gpui::CursorStyle::Arrow,
                (None, false) => gpui::CursorStyle::IBeam,
            })
            .relative()
            .bg(self.ground())
            .key_context(KEY_CONTEXT)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key_down))
            .on_scroll(cx.listener(Self::on_scroll))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::on_mouse_down))
            .on_mouse_down(MouseButton::Middle, cx.listener(Self::on_mouse_down))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|v, _: &MouseUpEvent, _, _| v.drag = None),
            )
            .on_modifiers_changed(cx.listener(Self::on_modifiers))
            .on_mouse_up(MouseButton::Right, cx.listener(Self::on_mouse_up))
            .on_mouse_up(MouseButton::Middle, cx.listener(Self::on_mouse_up))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::open_find))
            .on_action(cx.listener(|v, _: &FindNext, _, cx| v.find_step(true, cx)))
            .on_action(cx.listener(|v, _: &FindPrevious, _, cx| v.find_step(false, cx)))
            .on_action(cx.listener(Self::clear_scrollback))
            .on_action(cx.listener(|v, _: &ScrollPageUp, _, cx| {
                v.scroll(ScrollViewport::Delta(-v.page()), cx)
            }))
            .on_action(cx.listener(|v, _: &ScrollPageDown, _, cx| {
                v.scroll(ScrollViewport::Delta(v.page()), cx)
            }))
            .on_action(cx.listener(|v, _: &ScrollToTop, _, cx| v.scroll(ScrollViewport::Top, cx)))
            .on_action(
                cx.listener(|v, _: &ScrollToBottom, _, cx| v.scroll(ScrollViewport::Bottom, cx)),
            )
            .on_action(cx.listener(|v, _: &PreviousPrompt, _, cx| {
                v.scroll(ScrollViewport::DeltaPrompt(-1), cx)
            }))
            .on_action(
                cx.listener(|v, _: &NextPrompt, _, cx| {
                    v.scroll(ScrollViewport::DeltaPrompt(1), cx)
                }),
            )
            // 從 Finder 拖進來的檔案：插入跳脫過的路徑（代理會把圖片路徑當附件）。
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                this.drop_paths(paths, window, cx)
            }))
            .child(TerminalElement { view: cx.entity() })
            .children(self.render_scrolled(cx))
            .children(self.render_find_bar(cx))
            .children(self.notice.clone().map(|text| {
                let t = plume_kit::tokens(cx);
                plume_kit::sheet(t)
                    .absolute()
                    .left(px(14.0))
                    .right(px(14.0))
                    .bottom(px(10.0))
                    .px(px(14.0))
                    .py(px(8.0))
                    .font_family(plume_kit::plume_theme::fonts::SANS)
                    .text_size(px(13.0))
                    .text_color(plume_kit::color(t.color.ink_body))
                    .child(text)
            }))
    }
}

impl EntityInputHandler for TerminalView {
    fn text_for_range(
        &mut self,
        _range: Range<usize>,
        _actual: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        None
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: 0..0,
            reversed: false,
        })
    }

    fn set_selected_text_range(&mut self, _: Range<usize>, _: &mut Window, _: &mut Context<Self>) {}

    fn text_length_utf16(
        &mut self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        Some(0)
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        self.marked.as_ref().map(|m| 0..m.encode_utf16().count())
    }

    fn unmark_text(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        _range: Option<Range<usize>>,
        text: &str,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.marked = None;
        self.commit_text(text, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _range: Option<Range<usize>>,
        text: &str,
        _selected: Option<Range<usize>>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.marked = (!text.is_empty()).then(|| text.to_string());
        // 往上捲著的時候開始組字：回到底下，不然看不到自己在打什麼。
        if self.marked.is_some()
            && let Some(engine) = self.engine.as_mut()
        {
            let _ = engine
                .terminal_mut()
                .scroll_viewport(ScrollViewport::Bottom);
        }
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        _range: Range<usize>,
        _element_bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        self.cursor_bounds
    }

    fn selection_bounds_for_range(
        &mut self,
        range: Range<usize>,
        element_bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Bounds<Pixels>> {
        self.bounds_for_range(range, element_bounds, window, cx)
            .into_iter()
            .collect()
    }

    fn character_index_for_point(
        &mut self,
        _point: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
}

/// 一個格子在繪製時需要的資料。
struct CellPaint {
    text: String,
    fg: Hsla,
    bg: Option<Hsla>,
    bold: bool,
    italic: bool,
    underline: Option<UnderlineStyle>,
    strike: bool,
    wide: bool,
    spacer: bool,
    /// 自己畫（框線、方塊、Powerline），不交給字型。
    sprite: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum CursorShape {
    Block,
    Hollow,
    Bar,
    Underline,
}

pub struct TerminalElement {
    view: Entity<TerminalView>,
}

pub struct Prepainted {
    /// 終端的背景（程式可以用 OSC 11 換掉）。
    background: Hsla,
    backgrounds: Vec<(Bounds<Pixels>, Hsla)>,
    sprites: Vec<(sprite::Shape, Hsla)>,
    lines: Vec<(Point<Pixels>, ShapedLine)>,
    cursor: Option<(Bounds<Pixels>, Hsla, CursorShape)>,
    marked: Option<(Point<Pixels>, ShapedLine, Bounds<Pixels>)>,
    /// 按著 ⌘ 滑過的連結底下的線。
    links: Vec<(Bounds<Pixels>, Hsla)>,
    line_height: Pixels,
    started: Instant,
}

/// 兩個顏色是同一個 8 位元 RGB（引擎給的和主題的，經過換算後最後一位可能不同）。
fn close(a: Hsla, b: Hsla) -> bool {
    let (a, b) = (gpui::Rgba::from(a), gpui::Rgba::from(b));
    [a.r - b.r, a.g - b.g, a.b - b.b]
        .iter()
        .all(|d| d.abs() < 0.6 / 255.0)
}

fn rgb_to_hsla(c: Rgb) -> Hsla {
    gpui::Rgba {
        r: c.r as f32 / 255.0,
        g: c.g as f32 / 255.0,
        b: c.b as f32 / 255.0,
        a: 1.0,
    }
    .into()
}

/// 一列的邊緣：整列都有自己的底色（nvim 之類全螢幕的程式）時，邊距延伸這個顏色。
struct RowEdge {
    extend: bool,
    first: Option<Hsla>,
    last: Option<Hsla>,
}

impl RowEdge {
    fn of(cells: &[CellPaint]) -> Self {
        // 和 Ghostty 的 window-padding-color = extend 一樣：有一格是預設底色（例如 shell 提示列
        // 後面的空白）、或有 Powerline 符號時不延伸。
        let extend = !cells.is_empty()
            && cells.iter().all(|c| c.bg.is_some())
            && !cells
                .iter()
                .any(|c| c.text.chars().next().is_some_and(sprite::is_powerline));
        Self {
            extend,
            first: cells.first().and_then(|c| c.bg),
            last: cells.last().and_then(|c| c.bg),
        }
    }
}

/// 對齊裝置像素。
fn device(v: Pixels, scale: f32) -> Pixels {
    px((v.as_f32() * scale).round() / scale)
}

impl Element for TerminalElement {
    type RequestLayoutState = ();
    type PrepaintState = Prepainted;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = relative(1.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _rl: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let started = Instant::now();
        let scale = window.scale_factor();
        self.view.update(cx, |view, vcx| {
            let ts = window.text_system();
            let font_id = ts.resolve_font(&view.font);
            // 格子對齊裝置像素：相鄰格子的底色、框線之間才不會有半透明的縫。
            let cell_w = device(
                ts.advance(font_id, view.font_size, 'm')
                    .map(|s| s.width)
                    .unwrap_or(px(8.0)),
                scale,
            );
            let line_height = view.line_height();
            let padding = view.padding;
            let inner = Size {
                width: bounds.size.width - padding.width * 2.0,
                height: bounds.size.height - padding.height * 2.0,
            };
            let cols = ((inner.width / cell_w).floor() as u16).max(2);
            let rows = ((inner.height / line_height).floor() as u16).max(1);
            let want = GridSize::new(cols, rows);
            if view.requested != Some(want) {
                view.requested = Some(want);
                view.send(ClientMessage::Resize(want));
            }

            let origin = point(
                device(bounds.origin.x + padding.width, scale),
                device(bounds.origin.y + padding.height, scale),
            );
            view.grid_origin = origin;
            view.cell_size = size(cell_w, line_height);
            let theme = view.theme.clone();
            let metrics = sprite::Metrics::new(view.font_size.as_f32(), scale);
            let focused = view.focus.is_focused(window);
            let mut out = Prepainted {
                background: if view.glass {
                    theme.glass
                } else {
                    theme.background
                },
                backgrounds: Vec::new(),
                sprites: Vec::new(),
                lines: Vec::new(),
                cursor: None,
                marked: None,
                links: Vec::new(),
                line_height,
                started,
            };
            view.composing = None;
            let Some(engine) = view.engine.as_mut() else {
                return out;
            };
            // 搜尋的高亮：一般的用淡黃，目前這一個用選取色。
            let hits = engine.find_highlights().unwrap_or_default();
            let mut hit_bg = theme.ansi[3];
            hit_bg.a = 0.3;
            // 用引擎自己的那份渲染狀態（見 GhosttyEngine::render）。
            let Ok((snapshot, rows, cells)) = engine.render() else {
                return out;
            };
            // 顏色都由引擎解析：調色盤、預設前景與背景是 Plume 的主題（set_colors），
            // 程式用 OSC 4/10/11 改過的也算在內。
            let colors = snapshot.colors().ok();
            let default_fg = colors
                .as_ref()
                .map_or(theme.foreground, |c| rgb_to_hsla(c.foreground));
            let mut default_bg = colors
                .as_ref()
                .map_or(theme.background, |c| rgb_to_hsla(c.background));
            // 沒有焦點的終端換成玻璃的底。程式自己改了底色（OSC 11）就照它的。
            if view.glass && close(default_bg, theme.background) {
                default_bg = theme.glass;
            }
            out.background = default_bg;
            let cursor_color = colors
                .as_ref()
                .and_then(|c| c.cursor)
                .map_or(theme.cursor, rgb_to_hsla);
            let palette = colors.as_ref().map(|c| c.palette);
            let resolve = |c: StyleColor| -> Option<Hsla> {
                match c {
                    StyleColor::None => None,
                    StyleColor::Rgb(rgb) => Some(rgb_to_hsla(rgb)),
                    StyleColor::Palette(i) => palette.map(|p| rgb_to_hsla(p[i.0 as usize])),
                }
            };

            // 游標：形狀照程式的要求（DECSCUSR：nvim 插入模式是直線），不是焦點時是空心框。
            // 程式把游標藏起來（代理的介面自己畫一個）時只是不畫：位置還在，輸入法要靠它。
            let place = snapshot
                .cursor()
                .ok()
                .and_then(|c| Some((c.viewport?, c.visual_style, c.visible)));
            let cursor = place.filter(|p| p.2).map(|(vp, style, _)| (vp, style));
            let cursor_shape = cursor.map(|(_, style)| match (focused, style) {
                (false, _) => CursorShape::Hollow,
                (true, CursorStyle::Bar) => CursorShape::Bar,
                (true, CursorStyle::Underline) => CursorShape::Underline,
                (true, CursorStyle::BlockHollow) => CursorShape::Hollow,
                (true, _) => CursorShape::Block,
            });
            let block_at = cursor
                .filter(|_| cursor_shape == Some(CursorShape::Block))
                .map(|(vp, _)| (vp.x as usize, vp.y as usize));
            let mut cursor_wide = false;

            let Ok(mut row_iter) = rows.update(&snapshot) else {
                return out;
            };
            let mut y = 0usize;
            let mut edges: Vec<RowEdge> = Vec::with_capacity(want.rows as usize);
            let mut first_runs: Vec<(Pixels, Pixels, Hsla)> = Vec::new();
            let mut last_runs: Vec<(Pixels, Pixels, Hsla)> = Vec::new();
            let mut row_cells: Vec<CellPaint> = Vec::with_capacity(cols as usize);
            while let Some(row) = row_iter.next() {
                row_cells.clear();
                let selected = row.selection().ok().flatten();
                if let Ok(mut it) = cells.update(row) {
                    while let Some(cell) = it.next() {
                        let style = cell.style().unwrap_or_default();
                        let wide = cell.raw_cell().and_then(|c| c.wide()).ok();
                        let mut fg = cell
                            .fg_color()
                            .ok()
                            .flatten()
                            .map_or(default_fg, rgb_to_hsla);
                        // 清除時帶的底色（BCE）也在這裡：nvim 清到行尾時靠它。
                        let mut bg = cell.bg_color().ok().flatten().map(rgb_to_hsla);
                        if style.inverse {
                            let b = bg.unwrap_or(default_bg);
                            bg = Some(fg);
                            fg = b;
                        }
                        if style.faint {
                            fg.a *= 0.6;
                        }
                        let mut text: String =
                            cell.graphemes().unwrap_or_default().into_iter().collect();
                        if style.invisible {
                            text.clear();
                        }
                        let x = row_cells.len();
                        let is_wide = matches!(wide, Some(CellWide::Wide));
                        if block_at == Some((x, y)) {
                            // 方塊游標底下的字用背景色，才看得見。
                            fg = default_bg;
                            cursor_wide = is_wide;
                        }
                        let underline = match style.underline {
                            Underline::None => None,
                            u => Some(UnderlineStyle {
                                color: Some(resolve(style.underline_color).unwrap_or(fg)),
                                thickness: px(1.0),
                                wavy: u == Underline::Curly,
                            }),
                        };
                        let mut chars = text.chars();
                        let sprite = matches!((chars.next(), chars.next()), (Some(c), None) if sprite::is_sprite(c));
                        row_cells.push(CellPaint {
                            text,
                            fg,
                            bg,
                            bold: style.bold,
                            italic: style.italic,
                            underline,
                            strike: style.strikethrough,
                            wide: is_wide,
                            spacer: matches!(
                                wide,
                                Some(CellWide::SpacerTail | CellWide::SpacerHead)
                            ),
                            sprite,
                        });
                    }
                }
                edges.push(RowEdge::of(&row_cells));
                for h in hits.iter().filter(|h| h.row as usize == y) {
                    let end = (h.end as usize).min(row_cells.len().saturating_sub(1));
                    for c in row_cells.iter_mut().take(end + 1).skip(h.start as usize) {
                        c.bg = Some(if h.current { theme.selection } else { hit_bg });
                    }
                }
                if let Some(sel) = selected {
                    let end = (sel.end_x as usize).min(row_cells.len().saturating_sub(1));
                    for c in row_cells
                        .iter_mut()
                        .take(end + 1)
                        .skip(sel.start_x as usize)
                    {
                        c.bg = Some(theme.selection);
                    }
                }
                let row_y = origin.y + line_height * y as f32;
                let first_bg = out.backgrounds.len();
                paint_row(
                    &row_cells,
                    origin.x,
                    row_y,
                    cell_w,
                    line_height,
                    view.font_size,
                    &view.font,
                    metrics,
                    window,
                    &mut out,
                );
                // 第一列與最後一列的底色段落：上下邊距延伸時用。
                let runs = out.backgrounds[first_bg..]
                    .iter()
                    .map(|(b, c)| (b.origin.x, b.origin.x + b.size.width, *c));
                if y == 0 {
                    first_runs = runs.collect();
                } else {
                    last_runs = runs.collect();
                }
                y += 1;
            }
            if y == 1 {
                last_runs = first_runs.clone();
            }
            // 全螢幕的程式（大部分的列都整列有底色）：它的主要底色當成整個面板的背景，
            // 狀態列之類不延伸的列，邊距也是這個顏色，不會露出一截終端的預設底色。
            if let Some(main) = screen_background(&edges) {
                out.background = main;
            }
            extend_padding(
                &edges,
                &first_runs,
                &last_runs,
                bounds,
                origin,
                size(cell_w * cols as f32, line_height),
                &mut out.backgrounds,
            );

            for &(row, a, z) in view.link.iter().flat_map(|l| &l.cells) {
                let thin = px(metrics.light.max(1.0));
                let at = point(
                    origin.x + cell_w * f32::from(a),
                    origin.y + line_height * (f32::from(row) + 1.0) - thin * 2.0,
                );
                let w = cell_w * f32::from(z.saturating_sub(a) + 1);
                out.links
                    .push((Bounds::new(at, size(w, thin)), theme.cursor));
            }

            if let Some((vp, ..)) = place {
                let x = origin.x + cell_w * vp.x as f32;
                let yy = origin.y + line_height * vp.y as f32;
                let cb = Bounds::new(point(x, yy), size(cell_w, line_height));
                // 還沒用過的 shell：工作台照 `room` 在下面放東西，位置變了要讓它重畫一次。
                if !view.touched && (view.cursor_bounds != Some(cb) || view.area != Some(bounds)) {
                    let this = vcx.entity();
                    vcx.defer(move |cx| this.update(cx, |_, cx| cx.notify()));
                }
                view.area = Some(bounds);
                view.cursor_bounds = Some(cb);
                let w = if cursor_wide { cell_w * 2.0 } else { cell_w };
                let thin = px(metrics.light.max(1.0)) * 2.0;
                out.cursor = cursor_shape.map(|shape| {
                    let b = match shape {
                        CursorShape::Bar => Bounds::new(point(x, yy), size(thin, line_height)),
                        CursorShape::Underline => Bounds::new(
                            point(x, yy + line_height - thin),
                            size(w, thin),
                        ),
                        CursorShape::Block | CursorShape::Hollow => {
                            Bounds::new(point(x, yy), size(w, line_height))
                        }
                    };
                    (b, cursor_color, shape)
                });
                if let Some(m) = view.marked.as_ref() {
                    let run = TextRun {
                        len: m.len(),
                        font: view.font.clone(),
                        color: default_fg,
                        background_color: None,
                        underline: Some(UnderlineStyle {
                            color: Some(cursor_color),
                            thickness: px(1.5),
                            wavy: false,
                        }),
                        strikethrough: None,
                    };
                    let line = window.text_system().shape_line(
                        SharedString::from(m.clone()),
                        view.font_size,
                        &[run],
                        None,
                    );
                    let w = line.width;
                    // 靠右邊組字時往左讓，不要畫到面板外面。
                    let right = origin.x + cell_w * cols as f32;
                    let x = x.min(right - w).max(origin.x);
                    let bg = Bounds::new(point(x, yy), size(w.max(cell_w), line_height));
                    view.composing = Some(bg);
                    out.marked = Some((point(x, yy), line, bg));
                }
            }
            out
        })
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _rl: &mut Self::RequestLayoutState,
        pre: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus = self.view.read(cx).focus.clone();
        window.handle_input(
            &focus,
            ElementInputHandler::new(bounds, self.view.clone()),
            cx,
        );
        window.paint_quad(fill(bounds, pre.background));
        for (b, c) in pre.backgrounds.drain(..) {
            window.paint_quad(fill(b, c));
        }
        let cursor = pre.cursor.filter(|_| pre.marked.is_none());
        if let Some((b, color, CursorShape::Block)) = cursor {
            window.paint_quad(fill(b, color));
        }
        for (shape, color) in pre.sprites.drain(..) {
            match shape {
                sprite::Shape::Rect(b, alpha) => window.paint_quad(fill(b, color.opacity(alpha))),
                sprite::Shape::Path(path) => window.paint_path(path, color),
            }
        }
        for (at, line) in pre.lines.drain(..) {
            let _ = line.paint(at, pre.line_height, gpui::TextAlign::Left, None, window, cx);
        }
        for (b, color) in pre.links.drain(..) {
            window.paint_quad(fill(b, color));
        }
        // 拖曳選取時滑鼠到了面板外面：這裡還要知道它在哪（元素自己只收得到裡面的）。
        if self.view.read(cx).drag.is_some() {
            let view = self.view.downgrade();
            window.on_mouse_event(move |ev: &MouseMoveEvent, phase, _, cx| {
                if phase.bubble() && !bounds.contains(&ev.position) {
                    let _ = view.update(cx, |v, cx| {
                        if ev.pressed_button == Some(MouseButton::Left) {
                            v.drag_to(ev.position, cx);
                        } else {
                            v.drag = None;
                        }
                    });
                }
            });
        }
        match cursor {
            Some((b, color, CursorShape::Hollow)) => {
                window.paint_quad(gpui::outline(b, color, gpui::BorderStyle::Solid));
            }
            Some((b, color, CursorShape::Bar | CursorShape::Underline)) => {
                window.paint_quad(fill(b, color));
            }
            _ => {}
        }
        if let Some((at, line, bg)) = pre.marked.take() {
            window.paint_quad(fill(bg, pre.background));
            let _ = line.paint(at, pre.line_height, gpui::TextAlign::Left, None, window, cx);
        }
        let spent = pre.started.elapsed();
        self.view.update(cx, |v, _| {
            v.stats.frames_painted += 1;
            v.stats.paint_time += spent;
            v.stats.max_paint = v.stats.max_paint.max(spent);
            if let Some((sent, true)) = v.pending_echo {
                v.stats.echo_latency.push(sent.elapsed());
                v.pending_echo = None;
            }
        });
    }
}

/// 一半以上的列整列有底色時，最常見的那個（列頭的顏色）。
fn screen_background(edges: &[RowEdge]) -> Option<Hsla> {
    let mut counts: Vec<(Hsla, usize)> = Vec::new();
    for c in edges.iter().filter(|e| e.extend).filter_map(|e| e.first) {
        match counts.iter_mut().find(|(k, _)| *k == c) {
            Some((_, n)) => *n += 1,
            None => counts.push((c, 1)),
        }
    }
    let (color, n) = counts.into_iter().max_by_key(|(_, n)| *n)?;
    (n * 2 >= edges.len()).then_some(color)
}

/// 網格外的邊距：整列都有自己底色的列（nvim、less 之類），左右邊距延伸那一列兩端的
/// 顏色；第一列與最後一列也延伸到上下邊距。其他地方是終端的背景。
fn extend_padding(
    edges: &[RowEdge],
    first_runs: &[(Pixels, Pixels, Hsla)],
    last_runs: &[(Pixels, Pixels, Hsla)],
    bounds: Bounds<Pixels>,
    origin: Point<Pixels>,
    cell_row: Size<Pixels>,
    out: &mut Vec<(Bounds<Pixels>, Hsla)>,
) {
    let (left, right) = (bounds.origin.x, bounds.origin.x + bounds.size.width);
    let grid_right = origin.x + cell_row.width;
    let line_height = cell_row.height;
    let mut push = |x0: Pixels, y0: Pixels, x1: Pixels, y1: Pixels, c: Hsla| {
        if x1 > x0 && y1 > y0 {
            out.push((Bounds::new(point(x0, y0), size(x1 - x0, y1 - y0)), c));
        }
    };
    for (y, e) in edges.iter().enumerate() {
        if !e.extend {
            continue;
        }
        let top = origin.y + line_height * y as f32;
        let bottom = top + line_height;
        if let Some(c) = e.first {
            push(left, top, origin.x, bottom, c);
        }
        if let Some(c) = e.last {
            push(grid_right, top, right, bottom, c);
        }
    }
    let ends = [
        (edges.first(), first_runs, bounds.origin.y, origin.y),
        (
            edges.last(),
            last_runs,
            origin.y + line_height * edges.len() as f32,
            bounds.origin.y + bounds.size.height,
        ),
    ];
    for (edge, runs, y0, y1) in ends {
        if !edge.is_some_and(|e| e.extend) {
            continue;
        }
        for &(x0, x1, c) in runs {
            // 兩端的段落連到左右邊距。
            let x0 = if x0 <= origin.x { left } else { x0 };
            let x1 = if x1 >= grid_right { right } else { x1 };
            push(x0, y0, x1, y1, c);
        }
    }
}

/// 把一列格子拆成「同樣式、同寬度」的段落，各自以固定字寬排版，保證對齊網格。
#[allow(clippy::too_many_arguments)]
fn paint_row(
    cells: &[CellPaint],
    x0: Pixels,
    y: Pixels,
    cell_w: Pixels,
    line_height: Pixels,
    font_size: Pixels,
    base_font: &Font,
    metrics: sprite::Metrics,
    window: &mut Window,
    out: &mut Prepainted,
) {
    // 背景：相鄰同色合併。
    let mut i = 0;
    while i < cells.len() {
        if let Some(bg) = cells[i].bg {
            let start = i;
            while i + 1 < cells.len() && cells[i + 1].bg == Some(bg) {
                i += 1;
            }
            let x = x0 + cell_w * start as f32;
            let w = cell_w * (i - start + 1) as f32;
            out.backgrounds
                .push((Bounds::new(point(x, y), size(w, line_height)), bg));
        }
        i += 1;
    }

    // 自己畫的字元。
    let mut shapes = Vec::new();
    for (x, c) in cells.iter().enumerate().filter(|(_, c)| c.sprite) {
        let Some(ch) = c.text.chars().next() else {
            continue;
        };
        let cell = Bounds::new(point(x0 + cell_w * x as f32, y), size(cell_w, line_height));
        shapes.clear();
        if sprite::draw(ch, cell, metrics, &mut shapes) {
            out.sprites.extend(shapes.drain(..).map(|s| (s, c.fg)));
        }
    }

    // 文字：去掉行尾空格。
    let last = cells
        .iter()
        .rposition(|c| !c.sprite && (!c.text.trim().is_empty() || c.underline.is_some()));
    let Some(last) = last else { return };
    let mut i = 0;
    while i <= last {
        if cells[i].spacer {
            i += 1;
            continue;
        }
        let start = i;
        let wide = cells[i].wide;
        let mut text = String::new();
        let mut runs: Vec<TextRun> = Vec::new();
        while i <= last && !cells[i].spacer && cells[i].wide == wide {
            let c = &cells[i];
            let piece = if c.text.is_empty() || c.sprite {
                " "
            } else {
                c.text.as_str()
            };
            let font = Font {
                weight: if c.bold {
                    FontWeight::BOLD
                } else {
                    FontWeight::NORMAL
                },
                style: if c.italic {
                    FontStyle::Italic
                } else {
                    FontStyle::Normal
                },
                ..base_font.clone()
            };
            let strike = c.strike.then_some(StrikethroughStyle {
                color: Some(c.fg),
                thickness: px(1.0),
            });
            match runs.last_mut() {
                Some(r)
                    if r.font == font
                        && r.color == c.fg
                        && r.underline == c.underline
                        && r.strikethrough == strike =>
                {
                    r.len += piece.len();
                }
                _ => runs.push(TextRun {
                    len: piece.len(),
                    font,
                    color: c.fg,
                    background_color: None,
                    underline: c.underline,
                    strikethrough: strike,
                }),
            }
            text.push_str(piece);
            i += if wide { 2 } else { 1 };
        }
        if text.trim().is_empty() && runs.iter().all(|r| r.underline.is_none()) {
            continue;
        }
        let force = if wide { cell_w * 2.0 } else { cell_w };
        let line = window.text_system().shape_line(
            SharedString::from(text),
            font_size,
            &runs,
            Some(force),
        );
        out.lines.push((point(x0 + cell_w * start as f32, y), line));
    }
}

#[cfg(test)]
mod drop_tests {
    use super::drop_text;
    use std::path::PathBuf;

    #[test]
    fn dropped_paths_are_escaped() {
        let p = [
            PathBuf::from("/tmp/a b/截圖 (1).png"),
            PathBuf::from("/tmp/x'y$z"),
        ];
        assert_eq!(
            drop_text(&p),
            "/tmp/a\\ b/截圖\\ \\(1\\).png /tmp/x\\'y\\$z "
        );
        assert_eq!(drop_text(&[PathBuf::from("/tmp/a\nb")]), "/tmp/a?b ");
        assert_eq!(drop_text(&[]), "");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tracking_terminal() -> GhosttyEngine {
        let mut e = GhosttyEngine::new(GridSize::new(80, 24), 100).unwrap();
        e.feed(b"\x1b[?1002h\x1b[?1006h"); // 按鍵與拖曳回報、SGR 格式
        e
    }

    fn press(button: mouse::Button) -> MouseInput {
        MouseInput {
            action: mouse::Action::Press,
            button: Some(button),
            mods: key::Mods::empty(),
            any_pressed: true,
        }
    }

    #[test]
    fn mouse_reports_the_cell_under_the_pointer() {
        let e = tracking_terminal();
        let mut enc = mouse::Encoder::new().unwrap();
        // 格寬 7.8 px：第 70 欄的中間，整數格寬下不能漂到別欄。
        let out = encode_mouse(
            &mut enc,
            e.terminal(),
            e.size(),
            (70.5, 9.5),
            (7.8, 17.0),
            press(mouse::Button::Left),
        );
        assert_eq!(out.as_deref(), Some(&b"\x1b[<0;71;10M"[..]));
    }

    #[test]
    fn wheel_is_buttons_four_and_five() {
        let e = tracking_terminal();
        let mut enc = mouse::Encoder::new().unwrap();
        let up = encode_mouse(
            &mut enc,
            e.terminal(),
            e.size(),
            (0.5, 0.5),
            (8.0, 17.0),
            press(mouse::Button::Four),
        );
        assert_eq!(up.as_deref(), Some(&b"\x1b[<64;1;1M"[..]));
    }

    #[test]
    fn small_trackpad_moves_add_up() {
        let mut rest = 0.0;
        let line = px(20.0);
        let mut go =
            |y: f32| scroll_lines(&mut rest, &ScrollDelta::Pixels(point(px(0.0), px(y))), line);
        // 每次 6 px：第四次才滿一行，剩下的繼續留著。
        assert_eq!([go(6.0), go(6.0), go(6.0), go(6.0)], [0, 0, 0, -1]);
        assert_eq!(go(16.0), -1);
        // 換方向時不用先還掉剩下的。
        assert_eq!(go(-20.0), 1);
        assert_eq!(go(-50.0), 2);
        // 滾輪一格至少一行。
        let mut rest = 0.0;
        let wheel = |y| ScrollDelta::Lines(point(0.0, y));
        assert_eq!(scroll_lines(&mut rest, &wheel(0.1), line), -1);
        assert_eq!(scroll_lines(&mut rest, &wheel(-3.0), line), 3);
        assert_eq!(scroll_lines(&mut rest, &wheel(0.0), line), 0);
    }

    #[test]
    fn nothing_is_sent_without_mouse_tracking() {
        let e = GhosttyEngine::new(GridSize::new(80, 24), 100).unwrap();
        assert!(!e.terminal().is_mouse_tracking().unwrap());
        let mut enc = mouse::Encoder::new().unwrap();
        let out = encode_mouse(
            &mut enc,
            e.terminal(),
            e.size(),
            (3.0, 3.0),
            (8.0, 17.0),
            press(mouse::Button::Left),
        );
        assert_eq!(out, None);
    }
}
