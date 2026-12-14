//! 無介面的性能基準（M1-08），CI 每次都跑，退步就失敗。
//!
//! 量三件事，負載都是 `scripts/flood.py` 那種輸出（16 色、真彩、粗體、256 色背景、CJK、自動換行）：
//!
//! - **解析吞吐**：引擎吃位元組的速度（MB/s）。
//! - **一幀的走訪**：每吃 64KB 就更新一次渲染狀態、走遍所有格子（取樣式與字），
//!   也就是終端視圖每幀在 CPU 上的工作、少了字形排版（p50、p99，毫秒）。
//! - **整條管線**（Unix）：PTY → 會話（權威引擎、序號、佇列）→ 客戶端解碼並套用 → 檢查點比對。
//!
//! 用法：`cargo run --release -p plume-session --example bench -- [--mb 32] [--check]`
//! `--check` 時任何一項低於下限就以 1 結束；有 `GITHUB_STEP_SUMMARY` 就把表格寫進去。

use std::time::Instant;

use plume_proto::GridSize;
use plume_vt::{GhosttyEngine, VtEngine};

/// 門檻：開發機（M 系列 MacBook Air）上是解析 365 MB/s、走訪 p99 0.13 ms、管線 182 MB/s。
/// CI 機器慢、會抖，門檻放寬約四倍（走訪放寬約八倍），只抓明顯的退步。
const FLOOR_PARSE_MBPS: f64 = 80.0;
const CEIL_FRAME_P99_MS: f64 = 1.0;
#[cfg(unix)]
const FLOOR_PIPELINE_MBPS: f64 = 40.0;

const GRID: GridSize = GridSize {
    cols: 200,
    rows: 50,
};
const CHUNK: usize = 64 * 1024;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let check = args.iter().any(|a| a == "--check");
    let mb: usize = args
        .iter()
        .position(|a| a == "--mb")
        .and_then(|i| args.get(i + 1))
        .and_then(|v| v.parse().ok())
        .unwrap_or(32);
    let data = workload(mb * 1024 * 1024);
    let mut rows: Vec<(&str, String, String, bool)> = Vec::new();

    // 解析吞吐：跑三次取中位數。
    let mut runs: Vec<f64> = (0..3).map(|_| parse_mbps(&data)).collect();
    runs.sort_by(f64::total_cmp);
    let parse = runs[1];
    rows.push((
        "解析吞吐",
        format!("{parse:.1} MB/s"),
        format!("≥ {FLOOR_PARSE_MBPS} MB/s"),
        parse >= FLOOR_PARSE_MBPS,
    ));

    let (p50, p99) = frame_walk(&data);
    rows.push(("一幀的走訪 p50", format!("{p50:.3} ms"), "—".into(), true));
    rows.push((
        "一幀的走訪 p99",
        format!("{p99:.3} ms"),
        format!("≤ {CEIL_FRAME_P99_MS} ms"),
        p99 <= CEIL_FRAME_P99_MS,
    ));

    #[cfg(unix)]
    {
        let p = pipeline(&data);
        rows.push((
            "整條管線",
            format!("{:.1} MB/s", p.mbps),
            format!("≥ {FLOOR_PIPELINE_MBPS} MB/s"),
            p.mbps >= FLOOR_PIPELINE_MBPS,
        ));
        rows.push((
            "檢查點",
            format!("{} 通過 / {} 不符", p.checks_ok, p.checks_failed),
            "不符 = 0".into(),
            p.checks_failed == 0,
        ));
        println!(
            "BENCH pipeline_mbps={:.1} checks_ok={} checks_failed={} resets={}",
            p.mbps, p.checks_ok, p.checks_failed, p.resets
        );
    }
    println!("BENCH parse_mbps={parse:.1} frame_p50_ms={p50:.3} frame_p99_ms={p99:.3} mb={mb}");

    let ok = rows.iter().all(|r| r.3);
    if let Ok(path) = std::env::var("GITHUB_STEP_SUMMARY") {
        let mut md = format!(
            "### 性能基準（{mb} MB、{}×{}）\n\n| 項目 | 結果 | 門檻 | |\n|---|---|---|---|\n",
            GRID.cols, GRID.rows
        );
        for (name, value, limit, pass) in &rows {
            let mark = if *pass { "✓" } else { "✗" };
            md.push_str(&format!("| {name} | {value} | {limit} | {mark} |\n"));
        }
        use std::io::Write;
        if let Ok(mut f) = std::fs::OpenOptions::new().append(true).open(path) {
            let _ = f.write_all(md.as_bytes());
        }
    }
    if check && !ok {
        for (name, value, limit, pass) in &rows {
            if !pass {
                eprintln!("退步：{name} {value}（門檻 {limit}）");
            }
        }
        std::process::exit(1);
    }
}

/// 和 `scripts/flood.py` 同樣的 512 行，重複到 `bytes` 為止。
fn workload(bytes: usize) -> Vec<u8> {
    let words = [
        "plume",
        "終端",
        "代理",
        "worktree",
        "交接",
        "feat/auth",
        "pnpm test",
        "通過",
        "失敗",
        "等你",
        "リズ",
        "青い鳥",
    ];
    let mut block = String::new();
    for i in 0..512usize {
        block.push_str(&format!("{i:04} "));
        for j in 0..10usize {
            let w = words[(i * 7 + j * 3) % words.len()];
            let part = match (i + j) % 6 {
                0 => format!("\x1b[3{}m{w}\x1b[0m", (i + j) % 8),
                1 => format!(
                    "\x1b[38;2;{};{};{}m{w}\x1b[0m",
                    (i * 13) % 256,
                    (j * 29) % 256,
                    (i * j) % 256
                ),
                2 => format!("\x1b[1m{w}\x1b[22m"),
                3 => format!("\x1b[48;5;{}m{w}\x1b[49m", (i + j) % 256),
                _ => w.to_string(),
            };
            if j > 0 {
                block.push(' ');
            }
            block.push_str(&part);
        }
        block.push_str("\r\n");
    }
    let block = block.into_bytes();
    let mut out = Vec::with_capacity(bytes + block.len());
    while out.len() < bytes {
        out.extend_from_slice(&block);
    }
    out
}

fn parse_mbps(data: &[u8]) -> f64 {
    let mut e = GhosttyEngine::new(GRID, plume_vt::DEFAULT_SCROLLBACK_LINES).unwrap();
    let started = Instant::now();
    for chunk in data.chunks(CHUNK) {
        e.feed(chunk);
        e.take_responses();
    }
    data.len() as f64 / 1e6 / started.elapsed().as_secs_f64()
}

/// 每吃一塊就走訪一次整個畫面，回傳走訪時間的 p50、p99（毫秒）。
fn frame_walk(data: &[u8]) -> (f64, f64) {
    let mut e = GhosttyEngine::new(GRID, plume_vt::DEFAULT_SCROLLBACK_LINES).unwrap();
    let mut times = Vec::new();
    let mut sink = 0usize;
    for chunk in data.chunks(CHUNK) {
        e.feed(chunk);
        e.take_responses();
        let started = Instant::now();
        let (snapshot, rows, cells) = e.render().unwrap();
        let mut it = rows.update(&snapshot).unwrap();
        while let Some(row) = it.next() {
            if let Ok(mut c) = cells.update(row) {
                while let Some(cell) = c.next() {
                    let style = cell.style().unwrap_or_default();
                    sink += style.bold as usize;
                    sink += cell.graphemes().map(|g| g.len()).unwrap_or(0);
                }
            }
        }
        times.push(started.elapsed());
    }
    std::hint::black_box(sink);
    times.sort();
    let at = |q: f64| {
        let i = ((times.len() as f64 - 1.0) * q).round() as usize;
        times[i].as_secs_f64() * 1000.0
    };
    (at(0.5), at(0.99))
}

#[cfg(unix)]
struct Pipeline {
    mbps: f64,
    checks_ok: u64,
    checks_failed: u64,
    resets: u64,
}

/// 用真的 PTY 跑 `cat`，客戶端照 GUI 的方式解碼、套用、比對檢查點。
#[cfg(unix)]
fn pipeline(data: &[u8]) -> Pipeline {
    use plume_proto::{FramePayload, Receiver, SessionId, Verdict, codec};
    use plume_pty::Spawn;
    use std::time::Duration;

    let dir = std::env::temp_dir().join(format!("plume-bench-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("flood.txt");
    std::fs::write(&file, data).unwrap();
    // 給 GUI 檢查點同樣的時間，結束後讓最後一個檢查點送出來。
    let spec = Spawn::new("/bin/sh")
        .arg("-c")
        .arg(format!("cat '{}'; sleep 0.4", file.display()));
    let opts = plume_session::Options::default();
    let scrollback = opts.scrollback_lines;
    let started = Instant::now();
    let (h, join) = plume_session::spawn(SessionId(1), spec, GRID, opts).unwrap();

    let watchdog = Instant::now();
    let mut rx = Receiver::new();
    let mut dec = codec::Decoder::new();
    let mut engine: Option<GhosttyEngine> = None;
    let (mut ok, mut failed, mut resets) = (0, 0, 0);
    // 最後一次收到輸出（或替代它的快照）的時間：之後只剩檢查點與結束。
    let mut last_output = Duration::ZERO;
    'outer: while let Ok(batch) = h.wire.recv_blocking() {
        assert!(
            watchdog.elapsed() < Duration::from_secs(120),
            "pipeline stalled"
        );
        dec.push(&batch);
        while let Some(f) = dec.next_frame().unwrap() {
            match rx.accept(&f) {
                Verdict::Reset => {
                    if let FramePayload::Snapshot { vt, .. } = &f.payload {
                        engine = Some(GhosttyEngine::restore(vt, scrollback).unwrap());
                        resets += 1;
                        last_output = started.elapsed();
                    }
                }
                Verdict::Apply => {
                    let Some(e) = engine.as_mut() else { continue };
                    match &f.payload {
                        FramePayload::Output(b) => {
                            e.feed(b);
                            e.take_responses();
                            last_output = started.elapsed();
                        }
                        FramePayload::Resize(s) => e.resize(*s).unwrap(),
                        FramePayload::Exit(_) => break 'outer,
                        _ => {}
                    }
                }
                Verdict::Check => {
                    if let (FramePayload::Checkpoint { grid_hash }, Some(e)) =
                        (&f.payload, engine.as_mut())
                    {
                        if e.grid_hash().unwrap() == *grid_hash {
                            ok += 1;
                        } else {
                            failed += 1;
                        }
                    }
                }
                Verdict::Stale | Verdict::Resync | Verdict::Waiting => {}
            }
        }
    }
    drop(h);
    let _ = join.join();
    let _ = std::fs::remove_dir_all(&dir);
    Pipeline {
        mbps: data.len() as f64 / 1e6 / last_output.as_secs_f64().max(1e-3),
        checks_ok: ok,
        checks_failed: failed,
        resets,
    }
}
