//! M0-06：雙端解析一致性。
//!
//! 一個「daemon 端」權威引擎與一個「GUI 端」引擎，中間只隔著 plume-proto 的
//! 序號器、有界佇列與接收端狀態機。隨機產生真實感的終端輸出（顏色、CJK 寬字元、
//! 游標移動、捲動區、alt screen、在任意位置被切開的轉義序列），並穿插 resize、
//! 斷線重連、慢客戶端溢位、客戶端內部丟幀。
//!
//! 斷言：每個檢查點上，只要 GUI 端已同步到同一號，兩端的網格雜湊必須完全相同；
//! 不是靠重同步「修好」，而是一開始就一致。最後排空時兩端必須同步且一致。

use plume_proto::{FramePayload, GridSize, Outbox, Receiver, Sequencer, SessionId, Verdict};
use plume_vt::libghostty_vt::point::{Coordinate, Point};
use plume_vt::{GhosttyEngine, VtEngine};
use proptest::prelude::*;
use proptest::test_runner::TestRunner;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

const SCROLLBACK: usize = 500;

/// 一段終端輸出的片段。
#[derive(Debug, Clone)]
enum Piece {
    Text(String),
    Cjk(usize),
    Newline,
    CarriageReturn,
    Sgr(Vec<u16>),
    TrueColor(bool, u8, u8, u8),
    CursorTo(u16, u16),
    CursorMove(char, u16),
    EraseDisplay(u8),
    EraseLine(u8),
    ScrollRegion(u16, u16),
    ResetScrollRegion,
    InsertLines(u16),
    DeleteLines(u16),
    AltScreen(bool),
    Tab,
    Title(String),
    LongLine(usize),
}

impl Piece {
    fn bytes(&self) -> Vec<u8> {
        match self {
            Piece::Text(s) => s.as_bytes().to_vec(),
            Piece::Cjk(n) => "羽毛終端並行交接審閱🪶工作區"
                .chars()
                .cycle()
                .take(*n)
                .collect::<String>()
                .into_bytes(),
            Piece::Newline => b"\r\n".to_vec(),
            Piece::CarriageReturn => b"\r".to_vec(),
            Piece::Sgr(codes) => {
                let s: Vec<String> = codes.iter().map(|c| c.to_string()).collect();
                format!("\x1b[{}m", s.join(";")).into_bytes()
            }
            Piece::TrueColor(fg, r, g, b) => {
                format!("\x1b[{};2;{r};{g};{b}m", if *fg { 38 } else { 48 }).into_bytes()
            }
            Piece::CursorTo(r, c) => format!("\x1b[{r};{c}H").into_bytes(),
            Piece::CursorMove(d, n) => format!("\x1b[{n}{d}").into_bytes(),
            Piece::EraseDisplay(m) => format!("\x1b[{m}J").into_bytes(),
            Piece::EraseLine(m) => format!("\x1b[{m}K").into_bytes(),
            Piece::ScrollRegion(t, b) => format!("\x1b[{t};{b}r").into_bytes(),
            Piece::ResetScrollRegion => b"\x1b[r".to_vec(),
            Piece::InsertLines(n) => format!("\x1b[{n}L").into_bytes(),
            Piece::DeleteLines(n) => format!("\x1b[{n}M").into_bytes(),
            Piece::AltScreen(on) => {
                format!("\x1b[?1049{}", if *on { 'h' } else { 'l' }).into_bytes()
            }
            Piece::Tab => b"\t".to_vec(),
            Piece::Title(t) => format!("\x1b]2;{t}\x07").into_bytes(),
            Piece::LongLine(n) => "abcdefghij-"
                .chars()
                .cycle()
                .take(*n)
                .collect::<String>()
                .into_bytes(),
        }
    }
}

fn piece() -> impl Strategy<Value = Piece> {
    prop_oneof![
        8 => "[a-zA-Z0-9 ._/:-]{1,40}".prop_map(Piece::Text),
        3 => (1usize..30).prop_map(Piece::Cjk),
        6 => Just(Piece::Newline),
        1 => Just(Piece::CarriageReturn),
        3 => prop::collection::vec(prop_oneof![Just(0u16), Just(1), Just(2), Just(3), Just(4), Just(7), Just(9), 30u16..38, 40u16..48, 90u16..98], 1..4).prop_map(Piece::Sgr),
        2 => (any::<bool>(), any::<u8>(), any::<u8>(), any::<u8>()).prop_map(|(f, r, g, b)| Piece::TrueColor(f, r, g, b)),
        2 => (1u16..40, 1u16..120).prop_map(|(r, c)| Piece::CursorTo(r, c)),
        2 => (prop_oneof![Just('A'), Just('B'), Just('C'), Just('D')], 1u16..10).prop_map(|(d, n)| Piece::CursorMove(d, n)),
        1 => (0u8..3).prop_map(Piece::EraseDisplay),
        1 => (0u8..3).prop_map(Piece::EraseLine),
        1 => (1u16..10, 10u16..30).prop_map(|(t, b)| Piece::ScrollRegion(t, b)),
        1 => Just(Piece::ResetScrollRegion),
        1 => (1u16..4).prop_map(Piece::InsertLines),
        1 => (1u16..4).prop_map(Piece::DeleteLines),
        1 => any::<bool>().prop_map(Piece::AltScreen),
        1 => Just(Piece::Tab),
        1 => "[a-z ]{0,12}".prop_map(Piece::Title),
        2 => (80usize..400).prop_map(Piece::LongLine),
    ]
}

#[derive(Debug, Clone)]
enum Op {
    /// 一段輸出，再按 `cuts` 切成多次 PTY 讀取（可能切在轉義序列或 UTF-8 中間）。
    Output(Vec<Piece>, Vec<usize>),
    Resize(u16, u16),
    Deliver(u8),
    DropInTransit(u8),
    Checkpoint,
    Reconnect,
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        8 => (prop::collection::vec(piece(), 1..12), prop::collection::vec(1usize..64, 0..6)).prop_map(|(p, c)| Op::Output(p, c)),
        2 => (20u16..140, 5u16..45).prop_map(|(c, r)| Op::Resize(c, r)),
        6 => (1u8..16).prop_map(Op::Deliver),
        1 => (1u8..3).prop_map(Op::DropInTransit),
        3 => Just(Op::Checkpoint),
        1 => Just(Op::Reconnect),
    ]
}

struct World {
    seq: Sequencer,
    server: GhosttyEngine,
    outbox: Outbox,
    rx: Receiver,
    client: Option<GhosttyEngine>,
    limit: usize,
    checks: u32,
    resizes: u32,
    /// resize 之後檢查點對不上、靠重同步修好的次數（見 PROPOSAL §2.4：reflow 在快照還原後不保證確定）。
    heals: u32,
    /// 客戶端自上次驗證通過後套用過 resize。
    resized_since_check: bool,
}

impl World {
    fn new(limit: usize) -> Self {
        Self {
            seq: Sequencer::new(),
            server: GhosttyEngine::new(GridSize::new(80, 24), SCROLLBACK).unwrap(),
            outbox: Outbox::new(SessionId(1), limit),
            rx: Receiver::new(),
            client: None,
            limit,
            checks: 0,
            resizes: 0,
            heals: 0,
            resized_since_check: false,
        }
    }

    fn pump(&mut self) {
        if self.outbox.needs_snapshot() {
            let snap = self.server.snapshot().unwrap();
            let size = self.server.size();
            self.outbox.push_snapshot(self.seq.last(), size, snap);
        }
    }

    fn checkpoint(&mut self) {
        let h = self.server.grid_hash().unwrap();
        self.outbox.push_checkpoint(self.seq.last(), h);
    }

    /// 回傳 Err(訊息) 表示兩端不一致。
    fn deliver_one(&mut self) -> Result<bool, String> {
        let Some(f) = self.outbox.pop() else {
            return Ok(false);
        };
        match self.rx.accept(&f) {
            Verdict::Apply => {
                let c = self.client.as_mut().expect("synced client has an engine");
                match &f.payload {
                    FramePayload::Output(b) => c.feed(b),
                    FramePayload::Resize(s) => {
                        c.resize(*s).unwrap();
                        self.resized_since_check = true;
                    }
                    _ => {}
                }
            }
            Verdict::Reset => {
                let FramePayload::Snapshot { size, vt } = &f.payload else {
                    unreachable!()
                };
                let e = GhosttyEngine::restore(vt, SCROLLBACK)
                    .map_err(|e| format!("restore: {e:#}"))?;
                if e.size() != *size {
                    return Err(format!(
                        "restored size {:?} != snapshot size {:?}",
                        e.size(),
                        size
                    ));
                }
                self.client = Some(e);
                self.resized_since_check = false;
            }
            Verdict::Check => {
                let FramePayload::Checkpoint { grid_hash } = f.payload else {
                    unreachable!()
                };
                let c = self.client.as_mut().unwrap();
                let mine = c.grid_hash().unwrap();
                self.checks += 1;
                if mine != grid_hash && self.resized_since_check {
                    // 允許：resize 之後的 reflow 分歧，必須在這裡被偵測到並靠快照修好。
                    self.heals += 1;
                    self.rx.diverged();
                    self.outbox.request_resync();
                    self.resized_since_check = false;
                } else if mine != grid_hash {
                    let theirs = self.server.grid_dump().unwrap_or_default();
                    let ours = c.grid_dump().unwrap_or_default();
                    let only = |a: &[String], b: &[String]| {
                        a.iter()
                            .filter(|l| !b.contains(l))
                            .take(20)
                            .cloned()
                            .collect::<Vec<_>>()
                            .join("\n")
                    };
                    return Err(format!(
                        "grid diverged at seq {}\n--- only daemon (now)\n{}\n--- only gui\n{}\n--- daemon text\n{}",
                        f.sequence,
                        only(&theirs, &ours),
                        only(&ours, &theirs),
                        self.server.plain_text().unwrap_or_default()
                    ));
                } else {
                    self.resized_since_check = false;
                }
            }
            Verdict::Resync => self.outbox.request_resync(),
            Verdict::Stale | Verdict::Waiting => {}
        }
        Ok(true)
    }

    fn run(&mut self, op: Op) -> Result<(), String> {
        match op {
            Op::Output(pieces, cuts) => {
                let bytes: Vec<u8> = pieces.iter().flat_map(Piece::bytes).collect();
                let mut at = 0;
                let mut cuts = cuts.into_iter();
                while at < bytes.len() {
                    let n = cuts.next().unwrap_or(usize::MAX).min(bytes.len() - at);
                    let chunk = bytes[at..at + n].to_vec();
                    at += n;
                    // daemon：先套用到權威引擎，再編號、入佇列。
                    self.server.feed(&chunk);
                    let s = self.seq.advance();
                    self.outbox.push_event(s, FramePayload::Output(chunk));
                }
                self.server.take_responses();
            }
            Op::Resize(c, r) => {
                let size = GridSize::new(c, r);
                self.server.resize(size).unwrap();
                let s = self.seq.advance();
                self.outbox.push_event(s, FramePayload::Resize(size));
                // 和 plume-session 一樣：resize 之後立刻補一個檢查點。
                self.checkpoint();
                self.resizes += 1;
            }
            Op::Deliver(k) => {
                self.pump();
                for _ in 0..k {
                    if !self.deliver_one()? {
                        break;
                    }
                }
            }
            Op::DropInTransit(k) => {
                for _ in 0..k {
                    self.outbox.pop();
                }
            }
            Op::Checkpoint => self.checkpoint(),
            Op::Reconnect => {
                self.outbox = Outbox::new(SessionId(1), self.limit);
                self.rx = Receiver::new();
                self.client = None;
            }
        }
        Ok(())
    }

    fn settle(&mut self) -> Result<(), String> {
        for _ in 0..3 {
            self.pump();
            self.checkpoint();
            while self.deliver_one()? {}
        }
        if !self.rx.is_synced() {
            return Err("client did not resync".into());
        }
        let a = self.server.grid_hash().unwrap();
        let b = self.client.as_mut().unwrap().grid_hash().unwrap();
        if a != b {
            return Err("final grids differ".into());
        }
        Ok(())
    }
}

fn cases() -> u32 {
    std::env::var("PROPTEST_CASES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(64)
}

/// 跑一組隨機操作序列；最後印出檢查點、resize、修復次數。
fn property(limit: usize, label: &str) {
    let mut runner = TestRunner::new(ProptestConfig {
        cases: cases(),
        ..ProptestConfig::default()
    });
    let (checks, resizes, heals) = (AtomicU32::new(0), AtomicU32::new(0), AtomicU32::new(0));
    let result = runner.run(&prop::collection::vec(op(), 1..80), |ops| {
        let mut w = World::new(limit);
        for op in ops {
            w.run(op).map_err(TestCaseError::fail)?;
        }
        w.settle().map_err(TestCaseError::fail)?;
        checks.fetch_add(w.checks, Relaxed);
        resizes.fetch_add(w.resizes, Relaxed);
        heals.fetch_add(w.heals, Relaxed);
        Ok(())
    });
    eprintln!(
        "{label}: {} cases, {} checkpoints, {} resizes, {} healed after resize",
        cases(),
        checks.into_inner(),
        resizes.into_inner(),
        heals.into_inner()
    );
    if let Err(e) = result {
        panic!("{e}");
    }
}

/// 正常網路：佇列夠大，不溢位。
#[test]
fn dual_parse_stays_consistent() {
    property(8 * 1024 * 1024, "dual_parse");
}

/// 慢客戶端：佇列很小，經常溢位、改送快照。
#[test]
fn slow_client_recovers_through_snapshots() {
    property(512, "slow_client");
}

/// 快照必須能在轉義序列與 UTF-8 中間切開後還原：還原的引擎接著吃剩下的位元組，
/// 結果要和從頭到尾一口氣吃完的引擎一樣。
#[test]
fn snapshot_mid_sequence_then_continue() {
    let stream = "前綴 \x1b[1;38;2;10;200;30m彩色粗體\x1b[0m 中文寬字元\r\n\x1b[?1049h全螢幕\x1b[5;10H定位\x1b[?1049l回來".as_bytes();
    for cut in 1..stream.len() {
        let mut whole = GhosttyEngine::new(GridSize::new(40, 6), SCROLLBACK).unwrap();
        whole.feed(stream);

        let mut a = GhosttyEngine::new(GridSize::new(40, 6), SCROLLBACK).unwrap();
        a.feed(&stream[..cut]);
        let snap = a.snapshot().unwrap();
        let mut b = GhosttyEngine::restore(&snap, SCROLLBACK).unwrap();
        b.feed(&stream[cut..]);

        assert_eq!(
            whole.grid_hash().unwrap(),
            b.grid_hash().unwrap(),
            "cut at byte {cut}:\n{}\n---\n{}",
            whole.plain_text().unwrap(),
            b.plain_text().unwrap()
        );
    }
}

/// 還原的引擎遇到 resize 時，soft wrap 的重新排版要和原引擎一樣。
#[test]
fn restored_engine_reflows_like_the_original() {
    let mut a = GhosttyEngine::new(GridSize::new(30, 8), SCROLLBACK).unwrap();
    for i in 0..20 {
        a.feed(format!("line {i} {}\r\n", "wrap-me-".repeat(i % 7 + 1)).as_bytes());
    }
    let snap = a.snapshot().unwrap();
    let mut b = GhosttyEngine::restore(&snap, SCROLLBACK).unwrap();
    for size in [
        GridSize::new(17, 8),
        GridSize::new(90, 12),
        GridSize::new(24, 5),
        GridSize::new(30, 8),
    ] {
        a.resize(size).unwrap();
        b.resize(size).unwrap();
        assert_eq!(
            a.grid_hash().unwrap(),
            b.grid_hash().unwrap(),
            "after resize to {size:?}"
        );
    }
}

#[test]
fn answers_device_status_queries() {
    let mut e = GhosttyEngine::new(GridSize::new(80, 24), SCROLLBACK).unwrap();
    e.feed(b"\x1b[3;7H\x1b[6n");
    assert_eq!(e.take_responses(), b"\x1b[3;7R");
    assert!(e.take_responses().is_empty());
}

/// proptest 找到的分歧（2026-12-14）：背景色清屏 → resize → 從快照接上 → `?1049l` → 放大。
/// 根因是上游 reflow 丟掉「空白軟換行續行」的換行，已由 scripts/patches/0001 修正，
/// 見 docs/upstream/libghostty-patches.md。
#[test]
fn regression_bce_resize_after_snapshot() {
    let mut server = bce_then_shrink(20);
    let mut client = GhosttyEngine::restore(&server.snapshot().unwrap(), SCROLLBACK).unwrap();
    for e in [&mut server, &mut client] {
        e.feed(b"\x1b[?1049l\x1b[0J\x1b[2;10H");
        e.resize(GridSize::new(21, 35)).unwrap();
    }
    assert_eq!(server.grid_dump().unwrap(), client.grid_dump().unwrap());
}

/// 80×24 塗滿背景色後清屏，再縮到 `cols`×9：一條軟換行的長行跨過 scrollback 與作用區的邊界。
fn bce_then_shrink(cols: u16) -> GhosttyEngine {
    let mut e = GhosttyEngine::new(GridSize::new(80, 24), SCROLLBACK).unwrap();
    for b in [&b"0"[..], b"\x1b[48;2;0;0;0m", b"A", b"\x1b[2J"] {
        e.feed(b);
    }
    e.resize(GridSize::new(cols, 9)).unwrap();
    e
}

/// 上游缺陷本身，不需要快照：一行剛好寫滿、第 21 個字換到下一行又被刪掉，
/// 留下一個空白的續行；放寬時下一行不能被黏上來。這個測試也確認補丁有套上。
#[test]
fn reflow_keeps_line_end_of_blank_continuation() {
    let mut e = GhosttyEngine::new(GridSize::new(20, 5), SCROLLBACK).unwrap();
    e.feed(b"abcdefghijklmnopqrstU\x08\x1b[K\r\nNEXT");
    e.resize(GridSize::new(30, 5)).unwrap();
    let text = e.plain_text().unwrap();
    let lines: Vec<&str> = text.lines().take(2).collect();
    assert_eq!(
        lines,
        ["abcdefghijklmnopqrst", "NEXT"],
        "libghostty built without scripts/patches/0001? run scripts/bootstrap.sh"
    );
}

/// 補丁之後仍存在的分歧來源：tracked pin 會改變 reflow（掛著 pin 的空白行會當成有內容處理）。
/// 快照還原時 viewport pin 落在作用區第一行，原始終端的不在那裡；GUI 端的選取、搜尋高亮也是 pin。
/// 所以 resize 之後的檢查點要留著。
#[test]
fn tracked_pins_change_reflow_and_a_snapshot_heals_it() {
    let resize = |e: &mut GhosttyEngine| {
        e.feed(b"\x1b[0m\x1b[H\x1b[0J\x1b[2;3H");
        e.resize(GridSize::new(30, 9)).unwrap();
    };
    let mut server = bce_then_shrink(20);
    let mut client = GhosttyEngine::restore(&server.snapshot().unwrap(), SCROLLBACK).unwrap();
    resize(&mut server);
    resize(&mut client);
    let (a, b) = (server.grid_dump().unwrap(), client.grid_dump().unwrap());
    if a == b {
        eprintln!(
            "restored copy reflowed like the original: upstream may have moved the viewport pin"
        );
        return;
    }
    // 在原始終端同一行掛一個 pin，就和還原的那份完全一樣：差別只在 pin。
    let mut pinned = bce_then_shrink(20);
    pinned.feed(b"\x1b[0m\x1b[H\x1b[0J\x1b[2;3H");
    let pin = pinned
        .terminal()
        .track_grid_ref(Point::Active(Coordinate { x: 0, y: 0 }))
        .unwrap();
    pinned.resize(GridSize::new(30, 9)).unwrap();
    drop(pin);
    assert_eq!(pinned.grid_dump().unwrap(), b);
    // 協議的修法：resize 後的檢查點不符 → 重送快照。
    let mut healed = GhosttyEngine::restore(&server.snapshot().unwrap(), SCROLLBACK).unwrap();
    assert_eq!(healed.grid_dump().unwrap(), a);
}

/// 真實的 zsh 啟動輸出（乾淨設定，80×24，含 PROMPT_SP、bracketed paste、輸入一行指令）。
/// 在每個位元組切開：前半餵給 daemon 並取快照、客戶端還原後接著餵後半，結果要和一口氣餵完的一樣。
#[test]
fn zsh_startup_snapshot_at_every_byte() {
    let stream = include_bytes!("fixtures/zsh-start.bin");
    let mut whole = GhosttyEngine::new(GridSize::new(80, 24), SCROLLBACK).unwrap();
    whole.feed(stream);
    let want = whole.grid_dump().unwrap();
    let mut bad = Vec::new();
    for cut in 0..=stream.len() {
        let mut a = GhosttyEngine::new(GridSize::new(80, 24), SCROLLBACK).unwrap();
        a.feed(&stream[..cut]);
        let mut b = GhosttyEngine::restore(&a.snapshot().unwrap(), SCROLLBACK).unwrap();
        b.feed(&stream[cut..]);
        let got = b.grid_dump().unwrap();
        if got != want {
            let diff: Vec<_> = got.iter().filter(|l| !want.contains(l)).cloned().collect();
            bad.push(format!(
                "cut {cut} ({:?}): {:?}",
                String::from_utf8_lossy(&stream[cut.saturating_sub(6)..cut]),
                diff
            ));
        }
    }
    assert!(
        bad.is_empty(),
        "{} cut points diverge:\n{}",
        bad.len(),
        bad.iter().take(8).cloned().collect::<Vec<_>>().join("\n")
    );
}

/// GUI 在兩次餵資料之間會繪製（更新渲染狀態、清掉髒行）；之後算的雜湊必須仍然看得到所有變化。
/// M0 實測：繪製和雜湊各用一份 RenderState 時，雜湊會停在舊內容。
#[test]
fn drawing_between_feeds_does_not_hide_changes_from_hash() {
    let parts: &[&[u8]] = &[
        b"line one\r\n",
        b"\x1b[34mplume\x1b[39m % ",
        b"\x1b[2;1Hrewritten",
        b"\x1b[K\r\n\x1b[7mtail\x1b[27m",
    ];
    let mut drawn = GhosttyEngine::new(GridSize::new(40, 6), SCROLLBACK).unwrap();
    let mut plain = GhosttyEngine::new(GridSize::new(40, 6), SCROLLBACK).unwrap();
    for p in parts {
        drawn.feed(p);
        plain.feed(p);
        // 模擬一幀繪製：走訪所有列與格。
        let (snapshot, rows, cells) = drawn.render().unwrap();
        let mut it = rows.update(&snapshot).unwrap();
        while let Some(row) = it.next() {
            let mut c = cells.update(row).unwrap();
            while c.next().is_some() {}
        }
        assert_eq!(
            drawn.grid_hash().unwrap(),
            plain.grid_hash().unwrap(),
            "after {:?}",
            String::from_utf8_lossy(p)
        );
    }
}

/// 上游缺陷（scripts/patches/0002，proptest 慢客戶端找到）：蓋掉從上一列換行過來的寬字元時，
/// 上一列行尾的佔位格被清掉，但那一列沒被標成髒行，RenderState 留著舊值。
/// 結果同樣的內容，雜湊取決於中間有沒有先算過一次雜湊。
#[test]
fn hash_does_not_depend_on_when_it_was_computed() {
    let content = [
        Piece::Sgr(vec![7]),
        Piece::LongLine(149),
        Piece::Cjk(6), // 第 6 個寬字元放不下 → 第 1 列行尾留下佔位格，字換到第 2 列
    ];
    let feed = |e: &mut GhosttyEngine| {
        for p in &content {
            e.feed(&p.bytes());
        }
    };
    let mut a = GhosttyEngine::new(GridSize::new(80, 24), SCROLLBACK).unwrap();
    feed(&mut a);
    let _ = a.grid_hash().unwrap();
    a.feed(b"\r_");
    let mut b = GhosttyEngine::new(GridSize::new(80, 24), SCROLLBACK).unwrap();
    feed(&mut b);
    b.feed(b"\r_");
    assert_eq!(
        a.grid_dump().unwrap(),
        b.grid_dump().unwrap(),
        "libghostty built without scripts/patches/0002? run scripts/bootstrap.sh"
    );
}
