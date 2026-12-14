//! Plume M0 探針：多面板終端，加上量測模式。
//!
//! ```text
//! plume                          # 一個面板，登入 shell
//! plume --panes 8                # 8 個面板
//! plume --dark                   # 終端用 Plume Dark
//! plume --cmd 'cat big.txt'      # 每個面板先跑這個指令（之後回到 shell）
//! plume --bench 10               # 跑 10 秒，每秒印出聚焦面板的幀數與繪製時間，結束時印摘要後退出
//! ```

use std::time::{Duration, Instant};

use gpui::{
    App, AppContext, Bounds, Context, Entity, FocusHandle, Focusable, KeyBinding, MouseButton,
    Render, SharedString, StyleRefinement, Window, WindowBounds, WindowOptions, actions, div,
    prelude::*, px, rgb, size,
};
use gpui_platform::application;
use plume_proto::{GridSize, SessionId};
use plume_pty::Spawn;
use plume_term_view::{TerminalStyle, TerminalTheme, TerminalView, ViewStats};

actions!(plume, [Quit, NextPane, PrevPane]);

#[derive(Debug, Clone)]
struct Args {
    panes: usize,
    dark: bool,
    cmd: Option<String>,
    bench: Option<u64>,
    /// 量測打字延遲：焦點面板跑 shell，每 50ms 自動輸入一個字元（其他面板跑 --cmd）。
    typing: bool,
}

fn parse_args() -> Args {
    let mut a = Args {
        panes: 1,
        dark: false,
        cmd: None,
        bench: None,
        typing: false,
    };
    let mut it = std::env::args().skip(1);
    while let Some(x) = it.next() {
        match x.as_str() {
            "--panes" => {
                a.panes = it
                    .next()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(1)
                    .clamp(1, 16)
            }
            "--dark" => a.dark = true,
            "--cmd" => a.cmd = it.next(),
            "--bench" => a.bench = it.next().and_then(|v| v.parse().ok()),
            "--type" => a.typing = true,
            "-h" | "--help" => {
                eprintln!(
                    "usage: plume [--panes N] [--dark] [--cmd CMD] [--bench SECONDS [--type]]"
                );
                std::process::exit(0);
            }
            other => eprintln!("plume: ignoring unknown argument {other}"),
        }
    }
    a
}

fn spawn_spec(cmd: &Option<String>) -> Spawn {
    let spec = match cmd {
        #[cfg(unix)]
        Some(c) => {
            let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".into());
            Spawn::new(shell.clone())
                .arg("-c")
                .arg(format!("{c}; exec {shell} -l"))
        }
        #[cfg(windows)]
        Some(c) => Spawn::new("cmd.exe").arg("/k").arg(c),
        None => Spawn::login_shell(),
    };
    match std::env::current_dir() {
        Ok(dir) => spec.cwd(dir),
        Err(_) => spec,
    }
}

struct Workbench {
    panes: Vec<Entity<TerminalView>>,
    focused: usize,
    focus: FocusHandle,
    started: Instant,
    last_tick: Instant,
    last: ViewStats,
    bench: Option<Duration>,
    samples: Vec<(f64, f64)>,
    /// 視窗畫了幾幀（Workbench 每幀都會 render；面板是快取的，沒變就不重畫）。
    frames: u64,
    last_frames: u64,
}

impl Workbench {
    fn focus_pane(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let before = self.focused;
        self.focused = i % self.panes.len();
        let h = self.panes[self.focused].read(cx).focus_handle(cx);
        window.focus(&h, cx);
        // 面板是快取的：游標要在實心與空心之間切換，得通知兩邊重畫。
        for j in [before, self.focused] {
            self.panes[j].update(cx, |_, cx| cx.notify());
        }
        cx.notify();
    }

    fn next_pane(&mut self, _: &NextPane, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_pane(self.focused + 1, window, cx);
    }

    fn prev_pane(&mut self, _: &PrevPane, window: &mut Window, cx: &mut Context<Self>) {
        let n = self.panes.len();
        self.focus_pane(self.focused + n - 1, window, cx);
    }

    /// 每秒一次：印出聚焦面板的幀數與繪製時間；量測模式到時結束。
    fn tick(&mut self, cx: &mut Context<Self>) {
        let now = Instant::now();
        let dt = now.duration_since(self.last_tick).as_secs_f64();
        if dt < 1.0 {
            return;
        }
        self.last_tick = now;
        let s = self.panes[self.focused].read(cx).stats.clone();
        let painted = s.frames_painted - self.last.frames_painted;
        let paint = (s.paint_time - self.last.paint_time).as_secs_f64() * 1000.0;
        let fps = (self.frames - self.last_frames) as f64 / dt;
        self.last_frames = self.frames;
        let avg = if painted > 0 {
            paint / painted as f64
        } else {
            0.0
        };
        let mb = (s.bytes - self.last.bytes) as f64 / dt / 1e6;
        if self.bench.is_some() {
            eprintln!(
                "t={:>4.1}s  window fps {:>6.1}  focused pane paint avg {:>5.2}ms max {:>5.2}ms  in {:>6.2} MB/s  checks ok {} failed {}  resets {}",
                self.started.elapsed().as_secs_f64(),
                fps,
                avg,
                s.max_paint.as_secs_f64() * 1000.0,
                mb,
                s.checks_ok,
                s.checks_failed,
                s.resets
            );
            self.samples.push((fps, avg));
        }
        self.last = s;
        if let Some(limit) = self.bench
            && self.started.elapsed() >= limit
        {
            let (mut failed, mut ok, mut resets, mut healed) = (0, 0, 0, 0);
            let (mut busy_time, mut bytes) = (Duration::ZERO, 0u64);
            for p in &self.panes {
                let s = &p.read(cx).stats;
                busy_time += s.parse_time + s.paint_time;
                bytes += s.bytes;
                failed += s.checks_failed;
                healed += s.healed_after_resize;
                ok += s.checks_ok;
                resets += s.resets;
            }
            let busy: Vec<&(f64, f64)> = self.samples.iter().skip(1).collect();
            let mean_fps = busy.iter().map(|s| s.0).sum::<f64>() / busy.len().max(1) as f64;
            let min_fps = busy.iter().map(|s| s.0).fold(f64::INFINITY, f64::min);
            let focused = &self.panes[self.focused].read(cx).stats;
            let echo = |p| {
                focused
                    .echo_percentile(p)
                    .map(|v| format!("{v:.2}"))
                    .unwrap_or_else(|| "-".into())
            };
            let elapsed = self.started.elapsed().as_secs_f64();
            let apply = |p| {
                plume_term_view::percentile_ms(&focused.echo_apply_latency, p)
                    .map(|v| format!("{v:.2}"))
                    .unwrap_or_else(|| "-".into())
            };
            eprintln!(
                "BENCH main_thread_busy={:.1}% wire_in={:.1}MB/s echo_apply_p50_ms={} echo_apply_p99_ms={}",
                busy_time.as_secs_f64() / elapsed * 100.0,
                bytes as f64 / elapsed / 1e6,
                apply(0.5),
                apply(0.99)
            );
            eprintln!(
                "BENCH panes={} mean_fps={:.1} min_fps={:.1} echo_n={} echo_p50_ms={} echo_p99_ms={} checks_ok={} healed_after_resize={} checks_failed={} resets={}",
                self.panes.len(),
                mean_fps,
                if min_fps.is_finite() { min_fps } else { 0.0 },
                focused.echo_latency.len(),
                echo(0.5),
                echo(0.99),
                ok,
                healed,
                failed,
                resets
            );
            cx.quit();
        }
    }
}

impl Render for Workbench {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.frames += 1;
        self.tick(cx);
        if self.bench.is_some() {
            window.request_animation_frame();
        }
        let n = self.panes.len();
        let cols = (n as f64).sqrt().ceil() as usize;
        let rows = n.div_ceil(cols);
        let hair = rgb(0xd5dde8);
        let ink2 = rgb(0x536378);
        let blue = rgb(0x165dad);

        let mut grid = div().flex().flex_col().size_full().gap(px(1.0)).bg(hair);
        for r in 0..rows {
            let mut row = div().flex().flex_row().flex_1().gap(px(1.0));
            for c in 0..cols {
                let i = r * cols + c;
                if i >= n {
                    row = row.child(div().flex_1());
                    continue;
                }
                let pane = self.panes[i].clone();
                let (title, exit) = {
                    let v = pane.read(cx);
                    (v.title.clone(), v.exit_code)
                };
                let label: SharedString = match exit {
                    Some(code) => format!("{} · 已結束 {code}", roman(i + 1)).into(),
                    None if title.is_empty() => roman(i + 1).into(),
                    None => format!("{} · {title}", roman(i + 1)).into(),
                };
                let focused = i == self.focused;
                row = row.child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .bg(rgb(0xfafcff))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, window, cx| this.focus_pane(i, window, cx)),
                        )
                        .child(
                            div()
                                .h(px(24.0))
                                .px(px(10.0))
                                .flex()
                                .items_center()
                                .text_size(px(12.0))
                                .text_color(if focused { blue } else { ink2 })
                                .border_b_1()
                                .border_color(hair)
                                .child(label),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_h_0()
                                .child(pane.cached(StyleRefinement::default().size_full())),
                        ),
                );
            }
            grid = grid.child(row);
        }
        div()
            .size_full()
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::next_pane))
            .on_action(cx.listener(Self::prev_pane))
            .child(grid)
    }
}

fn roman(n: usize) -> String {
    const R: [&str; 16] = [
        "I", "II", "III", "IV", "V", "VI", "VII", "VIII", "IX", "X", "XI", "XII", "XIII", "XIV",
        "XV", "XVI",
    ];
    R.get(n - 1)
        .map(|s| s.to_string())
        .unwrap_or_else(|| n.to_string())
}

/// 把 GPUI 的警告與錯誤印到 stderr（`PLUME_LOG=debug` 看更多）。
struct StderrLog(log::LevelFilter);

impl log::Log for StderrLog {
    fn enabled(&self, m: &log::Metadata) -> bool {
        m.level() <= self.0
    }
    fn log(&self, r: &log::Record) {
        if self.enabled(r.metadata()) {
            eprintln!("[{} {}] {}", r.level(), r.target(), r.args());
        }
    }
    fn flush(&self) {}
}

pub fn init_log() {
    let level = std::env::var("PLUME_LOG")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(log::LevelFilter::Warn);
    if log::set_boxed_logger(Box::new(StderrLog(level))).is_ok() {
        log::set_max_level(level);
    }
}

/// 預設鍵位：(按鍵, 動作名稱)。`terminal::` 開頭的動作只在終端裡有效。
/// 設定檔的 `[keys]` 可以覆蓋（同一個按鍵）、新增，或用空字串取消。
const DEFAULT_KEYS: &[(&str, &str)] = &[
    ("cmd-q", "plume::Quit"),
    ("cmd-]", "plume::NextPane"),
    ("cmd-[", "plume::PrevPane"),
    ("cmd-c", "terminal::Copy"),
    ("cmd-v", "terminal::Paste"),
    ("cmd-a", "terminal::SelectAll"),
];

/// 合併預設與使用者的鍵位並綁定；回傳寫錯的項目。
fn bind_keys(cx: &mut App, user: &std::collections::BTreeMap<String, String>) -> Vec<String> {
    let mut map: std::collections::BTreeMap<String, String> = DEFAULT_KEYS
        .iter()
        .map(|(k, a)| (k.to_string(), a.to_string()))
        .collect();
    map.extend(user.iter().map(|(k, a)| (k.clone(), a.clone())));
    let terminal = std::rc::Rc::new(
        gpui::KeyBindingContextPredicate::parse(plume_term_view::KEY_CONTEXT)
            .expect("valid key context"),
    );
    let mut warnings = Vec::new();
    let mut bindings = Vec::new();
    for (keys, name) in map {
        if name.is_empty() {
            continue; // 取消這個預設鍵位
        }
        let Ok(action) = cx.build_action(&name, None) else {
            warnings.push(format!("[keys] \"{keys}\"：不認得的動作 {name}"));
            continue;
        };
        let context = name.starts_with("terminal::").then(|| terminal.clone());
        match KeyBinding::load(&keys, action, context, false, None, cx) {
            Ok(b) => bindings.push(b),
            Err(e) => warnings.push(format!("[keys] \"{keys}\"：按鍵寫法不對（{e}）")),
        }
    }
    cx.bind_keys(bindings);
    warnings
}

fn main() {
    init_log();
    let args = parse_args();
    let loaded = plume_config::load();
    application().run(move |cx: &mut App| {
        let config = loaded.config.clone();
        for w in loaded.warnings.iter().chain(&bind_keys(cx, &config.keys)) {
            log::warn!("設定：{w}");
        }
        cx.on_action(|_: &Quit, cx| cx.quit());

        let bounds = Bounds::centered(None, size(px(1280.0), px(820.0)), cx);
        let args2 = args.clone();
        let opened = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            },
            move |window, cx| {
                let theme = if args2.dark
                    || config.terminal_theme() == plume_config::ThemeName::PlumeDark
                {
                    TerminalTheme::plume_dark()
                } else {
                    TerminalTheme::plume_light()
                };
                let style = TerminalStyle {
                    font_family: config.font.family.clone(),
                    font_size: config.font.size,
                    line_height: config.font.line_height,
                    fallback: config.font.fallback.clone(),
                    scrollback: config.terminal.scrollback,
                };
                let session_options = plume_session::Options {
                    scrollback_lines: config.terminal.scrollback,
                    ..Default::default()
                };
                let mut panes = Vec::new();
                for i in 0..args2.panes {
                    let (handle, _join) = plume_session::spawn(
                        SessionId(i as u64 + 1),
                        spawn_spec(if args2.typing && i == 0 {
                            &None
                        } else {
                            &args2.cmd
                        }),
                        GridSize::new(80, 24),
                        session_options.clone(),
                    )
                    .expect("spawn session");
                    let theme = theme.clone();
                    panes.push(cx.new(|cx| TerminalView::new(handle, theme, &style, cx)));
                }
                let first = panes[0].read(cx).focus_handle(cx);
                window.focus(&first, cx);
                let typing = args2.typing && args2.bench.is_some();
                let bench = args2.bench;
                cx.new(|cx| {
                    if let Some(secs) = bench {
                        // 保險：螢幕鎖定時視窗不重繪、量測不會前進；到時一定結束。
                        cx.spawn(async move |_, cx| {
                            cx.background_executor()
                                .timer(Duration::from_secs(secs + 3))
                                .await;
                            eprintln!("BENCH aborted: no frames were drawn (screen locked or window hidden?)");
                            cx.update(|cx| cx.quit());
                        })
                        .detach();
                    }
                    if typing {
                        // 等 shell 起來，再交替輸入 x 與退格，量測回顯延遲。
                        cx.spawn(async move |this, cx| {
                            cx.background_executor()
                                .timer(Duration::from_millis(1500))
                                .await;
                            let mut n = 0u64;
                            loop {
                                cx.background_executor()
                                    .timer(Duration::from_millis(50))
                                    .await;
                                let key: &[u8] = if n.is_multiple_of(2) { b"x" } else { b"\x7f" };
                                n += 1;
                                let alive = this.update(cx, |wb: &mut Workbench, cx| {
                                    let pane = wb.panes[wb.focused].clone();
                                    pane.update(cx, |v, _| v.inject_input(key));
                                });
                                if alive.is_err() {
                                    break;
                                }
                            }
                        })
                        .detach();
                    }
                    Workbench {
                        panes,
                        focused: 0,
                        focus: cx.focus_handle(),
                        started: Instant::now(),
                        last_tick: Instant::now(),
                        last: ViewStats::default(),
                        bench: args2.bench.map(Duration::from_secs),
                        samples: Vec::new(),
                        frames: 0,
                        last_frames: 0,
                    }
                })
            },
        );
        cx.spawn(async move |cx| {
            if let Err(e) = opened.await {
                eprintln!("plume: cannot open window: {e:#}");
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
        cx.activate(true);
    });
}
