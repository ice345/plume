//! libghostty-vt 1.x 實作。
//!
//! libghostty-vt 的型別都是 `!Send`：每個引擎只在建立它的執行緒上使用。

use std::hash::{Hash, Hasher};

use anyhow::{Context, Result, anyhow, bail};
use libghostty_vt::Terminal;
use libghostty_vt::color::Rgb;
use libghostty_vt::effect::{self, ClipboardMime};
use libghostty_vt::fmt::{Format, Formatter};
use libghostty_vt::mode::Mode;
use libghostty_vt::paste;
use libghostty_vt::point::{Coordinate, Point, Space};
use libghostty_vt::render::{CellIterator, RenderState, RowIterator, Snapshot};
use libghostty_vt::report::ColorScheme;
use libghostty_vt::screen::CellWide;
use libghostty_vt::search::{MatchBuffer, Search, Status};
use libghostty_vt::snapshot::Decoder;
use libghostty_vt::style::{StyleColor, Underline};
use plume_proto::{GridSize, TermColors};

use crate::VtEngine;

/// 快照時能重建的未完成轉義序列上限。PTY 的一次讀取可能在序列中間切斷。
const CONTINUATION_MAX_BYTES: usize = 64 * 1024;

pub struct GhosttyEngine {
    term: Terminal<'static>,
    render: RenderState<'static>,
    rows: RowIterator<'static>,
    cells: CellIterator<'static>,
    size: GridSize,
    /// 搜尋列打開時的搜尋。會在終端裡掛追蹤標記（pin），resize 後可能和 daemon 分歧，由檢查點修復。
    find: Option<Find>,
}

struct Find {
    search: Search<'static>,
    buffer: MatchBuffer,
    /// 目前這一個的起點（整個畫面含 scrollback 的座標），用來在畫面上標出它。
    current: Option<Coordinate>,
    index: Option<usize>,
}

/// 搜尋進度：共幾個、目前是第幾個（從最新的算起，1 起算）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FindStatus {
    pub total: usize,
    pub current: Option<usize>,
}

/// 畫面上的一段符合：第 `row` 列、`start..=end` 欄。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FindHit {
    pub row: u16,
    pub start: u16,
    pub end: u16,
    /// 是目前選到的那一個。
    pub current: bool,
}

impl std::fmt::Debug for GhosttyEngine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GhosttyEngine")
            .field("size", &self.size)
            .finish_non_exhaustive()
    }
}

/// 選取的單位：拖曳按格，雙擊按字，三擊按行。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectUnit {
    Cell,
    Word,
    Line,
}

/// 滑鼠底下的連結。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkSpan {
    pub url: String,
    /// 視口的（列, 起始欄, 結束欄），兩端都含。
    pub cells: Vec<(u16, u16, u16)>,
}

/// 貼上的結果。
#[derive(Debug, PartialEq, Eq)]
pub enum PasteOutcome {
    /// 要送進 PTY 的位元組：已依 bracketed paste 模式編碼，危險的控制字元換成空白。
    Bytes(Vec<u8>),
    /// 內容可能直接執行命令（沒開 bracketed paste 卻含換行，或含 bracketed paste 的結束序列），
    /// 要先問使用者，確認後以 `allow_unsafe` 再貼一次。
    NeedsConfirmation,
}

#[derive(Default)]
struct Effects {
    responses: Vec<u8>,
    /// 配色的深淺（回答 `CSI ? 996 n`）。還不知道配色時不回答。
    scheme: Option<ColorScheme>,
    accept_clipboard: bool,
    clipboard: Option<String>,
}

/// 程式寫進剪貼簿的文字最多多大。
const MAX_CLIPBOARD: usize = 1024 * 1024;

impl effect::OnClipboardWrite for Effects {
    fn on_clipboard_write<'t>(
        &mut self,
        _terminal: &'t Terminal<'_>,
        write: effect::ClipboardWrite<'t>,
    ) -> effect::Replied {
        // 只收文字；清空剪貼簿的要求（沒有內容）不理。
        let text = write
            .contents()
            .find(|c| c.mime.starts_with(b"text/plain"))
            .map(|c| c.data)
            .filter(|d| !d.is_empty() && d.len() <= MAX_CLIPBOARD)
            .and_then(|d| std::str::from_utf8(d).ok());
        match text {
            Some(t) if self.accept_clipboard => {
                self.clipboard = Some(t.to_owned());
                write.reply(Ok(())).finish()
            }
            _ => write
                .reply(Err(effect::ClipboardWriteError::Unsupported))
                .finish(),
        }
    }
}

impl effect::OnPtyWrite for Effects {
    fn on_pty_write(&mut self, _terminal: &Terminal<'_>, data: &[u8]) {
        self.responses.extend_from_slice(data);
    }
}

impl effect::OnColorScheme for Effects {
    fn on_color_scheme(&mut self, _terminal: &Terminal<'_>) -> Option<ColorScheme> {
        self.scheme
    }
}

/// XTVERSION（`CSI > q`）的回答。
const XTVERSION: &str = concat!("Plume ", env!("CARGO_PKG_VERSION"));

impl effect::OnXtversion for Effects {
    fn on_xtversion<'t>(&mut self, _terminal: &'t Terminal<'_>) -> Option<&'t [u8]> {
        Some(XTVERSION.as_bytes())
    }
}

fn rgb([r, g, b]: [u8; 3]) -> Rgb {
    Rgb { r, g, b }
}

fn gh<T, E: std::fmt::Debug>(r: std::result::Result<T, E>) -> Result<T> {
    r.map_err(|e| anyhow!("libghostty: {e:?}"))
}

impl GhosttyEngine {
    fn wrap(mut term: Terminal<'static>, scrollback_lines: usize) -> Result<Self> {
        gh(term.set_continuation_max_bytes(CONTINUATION_MAX_BYTES))?;
        // 預設的位元組上限只有 10KB（以約 400KB 的 page 取整），會把行數上限架空；只用行數控制。
        gh(term.set_scrollback_max_bytes(Some(usize::MAX)))?;
        gh(term.set_scrollback_max_lines(Some(scrollback_lines)))?;
        gh(gh(gh(
            gh(gh(term.register_effects(Effects::default()))?.with_on_pty_write())?
                .with_on_color_scheme(),
        )?
        .with_on_xtversion())?
        .with_on_clipboard_write())?;
        let size = GridSize::new(gh(term.cols())?, gh(term.rows())?);
        Ok(Self {
            term,
            render: gh(RenderState::new())?,
            rows: gh(RowIterator::new())?,
            cells: gh(CellIterator::new())?,
            size,
            find: None,
        })
    }

    /// 換配色：預設前景、背景、游標與 ANSI 0–15（16–255 維持 xterm 的標準色）。
    /// 程式用 OSC 4/10/11 改過的顏色照舊。深淺改變而程式訂閱了 mode 2031 時，
    /// 回應裡會多一則通知（daemon 端寫回 PTY）。
    pub fn set_colors(&mut self, colors: &TermColors) -> Result<()> {
        let mut palette = gh(self.term.default_color_palette())?;
        for (slot, c) in palette.0.iter_mut().zip(colors.ansi) {
            *slot = rgb(c);
        }
        gh(self.term.set_default_color_palette(Some(palette)))?;
        gh(self.term.set_default_fg_color(Some(rgb(colors.foreground))))?;
        gh(self.term.set_default_bg_color(Some(rgb(colors.background))))?;
        gh(self.term.set_default_cursor_color(Some(rgb(colors.cursor))))?;
        let scheme = if colors.is_dark() {
            ColorScheme::Dark
        } else {
            ColorScheme::Light
        };
        let subscribed = self.term.mode(Mode::COLOR_SCHEME_REPORT).unwrap_or(false);
        if let Ok(e) = self.term.effect_handler_mut::<Effects>() {
            let before = e.scheme.replace(scheme);
            if subscribed && before.is_some_and(|b| b != scheme) {
                let mut buf = [0u8; 16];
                if let Ok(n) = scheme.encode(&mut buf) {
                    e.responses.extend_from_slice(&buf[..n]);
                }
            }
        }
        Ok(())
    }

    // ---------- 搜尋 ----------

    /// 設定要找的字（ASCII 字母不分大小寫，其他逐位元組比對），找遍 scrollback，
    /// 並選到最新的一個（視口捲過去）。空字串結束搜尋。
    pub fn find(&mut self, needle: &str) -> Result<FindStatus> {
        if needle.is_empty() {
            self.find = None;
            return Ok(FindStatus::default());
        }
        if self.find.is_none() {
            self.find = Some(Find {
                search: gh(Search::new(&self.term))?,
                buffer: MatchBuffer::new(),
                current: None,
                index: None,
            });
        }
        let Self { term, find, .. } = self;
        let f = find.as_mut().expect("just created");
        let same =
            gh(f.search.needle())?.is_some_and(|n| n.eq_ignore_ascii_case(needle.as_bytes()));
        gh(f.search.set_needle(term, needle.as_bytes()))?;
        gh(f.search.run(term))?;
        if same && f.index.is_some() {
            return self.find_status();
        }
        f.current = None;
        f.index = None;
        self.find_step(true)
    }

    /// 選下一個：`older` 往舊的（往上）找，否則往新的；到頭會繞回來。
    pub fn find_step(&mut self, older: bool) -> Result<FindStatus> {
        let Self { term, find, .. } = self;
        let Some(f) = find.as_mut() else {
            return Ok(FindStatus::default());
        };
        let selected = if older {
            gh(f.search.select_next(term))?
        } else {
            gh(f.search.select_prev(term))?
        };
        if let Some(m) = selected {
            let index = gh(m.index())?;
            let start = gh(m.selection())?.start();
            f.current = gh(term.point_from_grid_ref(start, Space::Screen))?;
            f.index = Some(index);
        }
        self.find_status()
    }

    pub fn find_status(&self) -> Result<FindStatus> {
        let Some(f) = self.find.as_ref() else {
            return Ok(FindStatus::default());
        };
        Ok(FindStatus {
            total: gh(f.search.total_matches())?,
            current: f.index.map(|i| i + 1),
        })
    }

    pub fn is_finding(&self) -> bool {
        self.find.is_some()
    }

    /// 視口裡要高亮的符合，一列一段（跨列的符合拆成幾段）。順便讓搜尋跟上新的輸出。
    pub fn find_highlights(&mut self) -> Result<Vec<FindHit>> {
        let Self {
            term, find, size, ..
        } = self;
        let Some(f) = find.as_mut() else {
            return Ok(Vec::new());
        };
        gh(f.search.feed(term))?;
        for _ in 0..256 {
            match gh(f.search.tick())? {
                Status::Running => {}
                Status::FeedRequired => gh(f.search.feed(term))?,
                _ => break,
            }
        }
        let rows = size.rows as u32;
        let last_col = size.cols.saturating_sub(1);
        let mut hits = Vec::new();
        for m in gh(f.search.viewport_matches(term, &mut f.buffer))? {
            let (Ok(Some(a)), Ok(Some(b))) = (
                term.point_from_grid_ref(m.start(), Space::Viewport),
                term.point_from_grid_ref(m.end(), Space::Viewport),
            ) else {
                continue;
            };
            let current = f.current.is_some()
                && term
                    .point_from_grid_ref(m.start(), Space::Screen)
                    .ok()
                    .flatten()
                    == f.current;
            for y in a.y..=b.y.min(rows.saturating_sub(1)) {
                if y >= rows {
                    break;
                }
                hits.push(FindHit {
                    row: y as u16,
                    start: if y == a.y { a.x } else { 0 },
                    end: if y == b.y { b.x } else { last_col },
                    current,
                });
            }
        }
        Ok(hits)
    }

    /// 給渲染器用的底層終端。
    pub fn terminal(&self) -> &Terminal<'static> {
        &self.term
    }

    pub fn terminal_mut(&mut self) -> &mut Terminal<'static> {
        &mut self.term
    }

    /// 更新並取得渲染狀態，以及走訪列與格用的迭代器。
    ///
    /// 一個終端只能有**一份** RenderState：它按終端的髒行增量更新、並清掉髒標記；
    /// 兩份 RenderState 共用一個終端會互相吃掉更新（M0 在 GUI 上實測到：繪製用的那份
    /// 把髒行吃掉，雜湊用的那份就停在舊內容）。所以 GUI 繪製也走這裡。
    pub fn render(
        &mut self,
    ) -> Result<(
        Snapshot<'static, '_>,
        &mut RowIterator<'static>,
        &mut CellIterator<'static>,
    )> {
        let snapshot = gh(self.render.update(&self.term))?;
        Ok((snapshot, &mut self.rows, &mut self.cells))
    }

    /// 視口第 `row` 列在整個緩衝區（含回滾）裡是第幾列。
    pub fn screen_row(&self, row: u16) -> u32 {
        let top = self.term.scrollbar().map_or(0, |s| s.offset);
        u32::try_from(top)
            .unwrap_or(u32::MAX)
            .saturating_add(row.into())
    }

    /// 往上捲了的時候：（畫面第一列、整個緩衝區的列數、畫面的列數）。在最底下時是 None。
    pub fn scrolled_back(&self) -> Option<(u64, u64, u64)> {
        if self.term.viewport_active().unwrap_or(true) {
            return None;
        }
        let s = self.term.scrollbar().ok()?;
        Some((s.offset, s.total, s.len))
    }

    /// 清掉回滾，畫面留著。引擎正在收一個還沒完的序列時不能插進去，回傳 None；
    /// 清了就回傳要給其他客戶端套用的位元組。
    pub fn clear_scrollback(&mut self) -> Option<&'static [u8]> {
        const ERASE: &[u8] = b"\x1b[3J";
        if !self.term.is_vt_ground().unwrap_or(false) {
            return None;
        }
        self.feed(ERASE);
        Some(ERASE)
    }

    /// 程式用 OSC 52 寫剪貼簿時留下來（GUI 端打開；plumed 的引擎不收）。
    pub fn accept_clipboard(&mut self, on: bool) -> Result<()> {
        gh(self.term.effect_handler_mut::<Effects>())?.accept_clipboard = on;
        Ok(())
    }

    /// 取走程式寫進剪貼簿的文字。
    pub fn take_clipboard(&mut self) -> Option<String> {
        self.term
            .effect_handler_mut::<Effects>()
            .ok()
            .and_then(|e| e.clipboard.take())
    }

    /// 從 `anchor` 選到 `head`，兩端都含在內。座標是整個緩衝區的（欄, 列），見
    /// [`Self::screen_row`]：拖曳時畫面還在捲也不會跑掉。`rect` 是選一塊矩形（只有按格選時）。
    ///
    /// 選取只存在 GUI 端的引擎裡。它是 tracked pin，會影響 resize 時的 reflow
    /// （見 docs/upstream/libghostty-patches.md §6），所以 GUI 在 resize 時清掉選取。
    pub fn select(
        &mut self,
        anchor: (u16, u32),
        head: (u16, u32),
        unit: SelectUnit,
        rect: bool,
    ) -> Result<()> {
        let t = &self.term;
        let at = |(x, y): (u16, u32)| gh(t.grid_ref(Point::Screen(Coordinate { x, y })));
        let forward = (anchor.1, anchor.0) <= (head.1, head.0);
        let selection = match unit {
            SelectUnit::Cell => Some(t.select(at(anchor)?, at(head)?, rect)),
            SelectUnit::Word => {
                // 雙擊後拖曳：兩端各自找「朝對方方向最近的字」，再取外側邊界。
                let near_anchor = gh(t.select_word_between(at(anchor)?, at(head)?).finish())?;
                let near_head = gh(t.select_word_between(at(head)?, at(anchor)?).finish())?;
                match (near_anchor, near_head) {
                    (Some(a), Some(h)) if forward => Some(t.select(a.start(), h.end(), false)),
                    (Some(a), Some(h)) => Some(t.select(h.start(), a.end(), false)),
                    (a, h) => a.or(h),
                }
            }
            SelectUnit::Line => {
                let (first, last) = if forward {
                    (anchor, head)
                } else {
                    (head, anchor)
                };
                let a = gh(t.select_line(at(first)?).finish())?;
                let b = gh(t.select_line(at(last)?).finish())?;
                match (a, b) {
                    (Some(a), Some(b)) => Some(t.select(a.start(), b.end(), false)),
                    (a, b) => a.or(b),
                }
            }
        };
        gh(t.set_selection(selection))?;
        Ok(())
    }

    /// 現在畫面上的字，自動折行的接回同一行（`plain_text` 是一列一行）。會動到選取。
    pub fn visible_text_unwrapped(&mut self) -> Result<String> {
        let (top, bottom) = (0, self.size.rows.saturating_sub(1));
        let (from, to) = (self.screen_row(top), self.screen_row(bottom));
        let last = self.size.cols.saturating_sub(1);
        self.select((0, from), (last, to), SelectUnit::Cell, false)?;
        let text = self.selection_text()?.unwrap_or_default();
        self.clear_selection()?;
        Ok(text)
    }

    pub fn select_all(&mut self) -> Result<()> {
        let t = &self.term;
        let all = gh(t.select_all())?;
        gh(t.set_selection(all))?;
        Ok(())
    }

    pub fn clear_selection(&mut self) -> Result<()> {
        gh(self.term.set_selection(None))?;
        Ok(())
    }

    pub fn has_selection(&self) -> bool {
        matches!(self.term.selection(), Ok(Some(_)))
    }

    /// 選取內容的純文字：軟換行接回同一行，去掉行尾空白。沒有選取時回傳 `None`。
    pub fn selection_text(&self) -> Result<Option<String>> {
        let t = &self.term;
        let Some(selection) = gh(t.selection())? else {
            return Ok(None);
        };
        let mut f = gh(Formatter::new(t))?;
        gh(f.set_format(Format::Plain))?;
        gh(f.set_unwrap(true))?;
        gh(f.set_trim(true))?;
        gh(f.set_selection(Some(selection)))?;
        let bytes = gh(f.format_alloc(None))?;
        Ok(Some(String::from_utf8_lossy(&bytes).into_owned()))
    }

    /// 把剪貼簿的文字編碼成要送進 PTY 的位元組。終端目前的模式（bracketed paste）
    /// 由 GUI 端的引擎決定：它和 daemon 端解析同一串輸出，模式一致。
    pub fn paste(&mut self, text: &str, allow_unsafe: bool) -> Result<PasteOutcome> {
        let _ = self.take_responses();
        let mimes = [ClipboardMime::new(b"text/plain")];
        let options = paste::Options::new()
            .with_source(paste::Source::Clipboard)
            .with_allow_unsafe(allow_unsafe);
        match self
            .term
            .paste(options, &mimes, |_, out| out.write_all(text.as_bytes()))
        {
            Ok(_) => Ok(PasteOutcome::Bytes(self.take_responses())),
            Err(libghostty_vt::Error::Rejected) => Ok(PasteOutcome::NeedsConfirmation),
            Err(e) => Err(anyhow!("libghostty paste: {e:?}")),
        }
    }

    /// 視口 (欄, 列) 上的連結：先看 OSC 8 超連結，再找輸出文字裡的網址（軟換行接起來找）。
    /// 只回傳 [`LINK_SCHEMES`] 裡的協定，其他（例如 `vscode://`）一律不開。
    pub fn link_at(&self, at: (u16, u16)) -> Result<Option<String>> {
        Ok(self.link_span(at)?.map(|l| l.url))
    }

    /// 同 [`Self::link_at`]，連同它佔了視口的哪些格子（滑過時畫底線）。
    pub fn link_span(&self, at: (u16, u16)) -> Result<Option<LinkSpan>> {
        let t = &self.term;
        let cell = |x: u16, y: u32| gh(t.grid_ref(Point::Viewport(Coordinate { x, y })));
        let here = cell(at.0, at.1 as u32)?;
        let mut buf = vec![0u8; 4096];
        if let Ok(n) = here.hyperlink_uri(&mut buf)
            && n > 0
        {
            let uri = buf[..n].to_vec();
            // 同一列上左右相鄰、同一個目標的格子。
            let same = |x: u16| {
                let mut b = vec![0u8; 4096];
                cell(x, at.1 as u32)
                    .ok()
                    .and_then(|r| r.hyperlink_uri(&mut b).ok())
                    .is_some_and(|n| b[..n] == uri[..])
            };
            let (mut a, mut z) = (at.0, at.0);
            while a > 0 && same(a - 1) {
                a -= 1;
            }
            while z + 1 < self.size.cols && same(z + 1) {
                z += 1;
            }
            let url = String::from_utf8_lossy(&uri).into_owned();
            return Ok(allowed_link(&url).then(|| LinkSpan {
                url,
                cells: vec![(at.1, a, z)],
            }));
        }

        // 收集這個邏輯行（往上找到行首、往下找到行尾），記下每個字對應的格子。
        let rows = self.size.rows as u32;
        let mut top = at.1 as u32;
        while top > 0 && gh(gh(cell(0, top)?.row())?.is_wrap_continuation())? {
            top -= 1;
        }
        let mut bottom = at.1 as u32;
        while bottom + 1 < rows && gh(gh(cell(0, bottom)?.row())?.is_wrapped())? {
            bottom += 1;
        }
        let mut chars: Vec<char> = Vec::new();
        let mut owner: Vec<(u16, u32)> = Vec::new();
        for y in top..=bottom {
            for x in 0..self.size.cols {
                let r = cell(x, y)?;
                let c = gh(r.cell())?;
                if matches!(gh(c.wide())?, CellWide::SpacerTail | CellWide::SpacerHead) {
                    continue;
                }
                let mut g = ['\0'; 16];
                let n = gh(r.graphemes(&mut g)).unwrap_or(0);
                if n == 0 {
                    chars.push(' ');
                    owner.push((x, y));
                }
                for &ch in &g[..n] {
                    chars.push(ch);
                    owner.push((x, y));
                }
            }
        }
        let Some(i) = owner
            .iter()
            .position(|&(x, y)| (x, y) == (at.0, at.1 as u32))
        else {
            return Ok(None);
        };
        let Some((from, to)) = url_around(&chars, i) else {
            return Ok(None);
        };
        // 一列一段；寬字元的尾格也算進去。
        let mut cells: Vec<(u16, u16, u16)> = Vec::new();
        for &(x, y) in &owner[from..to] {
            match cells.last_mut() {
                Some((row, _, end)) if u32::from(*row) == y => *end = x,
                _ => cells.push((y as u16, x, x)),
            }
        }
        Ok(Some(LinkSpan {
            url: chars[from..to].iter().collect(),
            cells,
        }))
    }

    /// 診斷用：列出作用區裡「有內容或有背景」的格子與游標，一行一格。兩端分歧時拿來 diff。
    pub fn grid_dump(&mut self) -> Result<Vec<String>> {
        let mut out = Vec::new();
        self.walk_active(|y, x, g, look| {
            if g.is_empty() && look.bg == StyleColor::None && !look.inverse {
                return;
            }
            let text: String = g.iter().collect();
            out.push(format!(
                "{y:>3},{x:>3} {text:?} fg={:?} bg={:?} b={} i={} f={} inv={} hid={} s={} u={:?} w={}",
                look.fg,
                look.bg,
                look.bold as u8,
                look.italic as u8,
                look.faint as u8,
                look.inverse as u8,
                look.invisible as u8,
                look.strikethrough as u8,
                look.underline,
                look.wide
            ));
        })?;
        out.push(format!(
            "cursor {},{} visible={}",
            gh(self.term.cursor_y())?,
            gh(self.term.cursor_x())?,
            gh(self.term.is_cursor_visible())?
        ));
        Ok(out)
    }

    /// 逐格走訪作用區：回呼收到 (列, 欄, 字素, 外觀)。
    ///
    /// 每次檢查點、每次看畫面都走一遍全部的格子，所以不配置記憶體，空白格也不去查樣式。
    fn walk_active(&mut self, mut visit: impl FnMut(u16, u16, &[char], &CellLook)) -> Result<()> {
        if !gh(self.term.viewport_active())? {
            bail!("grid walk needs the viewport at the active area");
        }
        let snapshot = gh(self.render.update(&self.term))?;
        let mut row_iter = gh(self.rows.update(&snapshot))?;
        let mut y: u16 = 0;
        let mut text: Vec<char> = vec!['\0'; 16];
        while let Some(row) = row_iter.next() {
            let mut cell_iter = gh(self.cells.update(row))?;
            let mut x: u16 = 0;
            while let Some(cell) = cell_iter.next() {
                let raw = gh(cell.raw_cell())?;
                let wide = match gh(raw.wide())? {
                    CellWide::Narrow => 0,
                    CellWide::Wide => 1,
                    CellWide::SpacerTail => 2,
                    CellWide::SpacerHead => 3,
                };
                let len = gh(cell.graphemes_len())? as usize;
                if len == 0 && !gh(raw.has_styling())? {
                    visit(y, x, &[], &CellLook::blank(wide));
                    x += 1;
                    continue;
                }
                if text.len() < len {
                    text.resize(len, '\0');
                }
                gh(cell.graphemes_buf(&mut text))?;
                let style = gh(cell.style())?;
                // 雜湊樣式本身的顏色規格（預設 / 色盤索引 / RGB），不用解析後的 RGB：
                // GUI 會套用 Plume 的終端主題，daemon 不會，兩端解析後的顏色本來就不同。
                let look = CellLook {
                    fg: style.fg_color,
                    bg: style.bg_color,
                    bold: style.bold,
                    italic: style.italic,
                    faint: style.faint,
                    inverse: style.inverse,
                    invisible: style.invisible,
                    strikethrough: style.strikethrough,
                    underline: style.underline,
                    wide,
                };
                visit(y, x, &text[..len], &look);
                x += 1;
            }
            y += 1;
        }
        Ok(())
    }
}

/// ⌘ 點擊可以開啟的協定。
pub const LINK_SCHEMES: &[&str] = &["http://", "https://", "file://", "mailto:"];

fn allowed_link(uri: &str) -> bool {
    let lower = uri.to_ascii_lowercase();
    LINK_SCHEMES.iter().any(|s| lower.starts_with(s)) && uri.len() > 8
}

/// 在 `chars[i]` 所在的詞裡找網址：詞以空白與引號、角括號為界，去掉結尾的標點與不成對的右括號。
fn url_around(chars: &[char], i: usize) -> Option<(usize, usize)> {
    let stop = |c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>' | '`');
    if stop(chars[i]) {
        return None;
    }
    let mut start = i;
    while start > 0 && !stop(chars[start - 1]) {
        start -= 1;
    }
    let mut end = i + 1;
    while end < chars.len() && !stop(chars[end]) {
        end += 1;
    }
    let word: String = chars[start..end].iter().collect();
    // 網址可能前面黏著別的字（例如 `(https://…`）：從協定開始的地方切。
    let lower = word.to_ascii_lowercase();
    let offset = LINK_SCHEMES.iter().filter_map(|s| lower.find(s)).min()?;
    let from = start + word[..offset].chars().count();
    if from > i {
        return None; // 點的是協定前面的字
    }
    let mut url = word[offset..].to_owned();
    while let Some(last) = url.chars().last() {
        let unbalanced = |open: char, close: char| {
            last == close && url.matches(open).count() < url.matches(close).count()
        };
        if matches!(last, '.' | ',' | ';' | ':' | '!' | '?')
            || unbalanced('(', ')')
            || unbalanced('[', ']')
            || unbalanced('{', '}')
        {
            url.pop();
        } else {
            break;
        }
    }
    allowed_link(&url).then(|| (from, from + url.chars().count()))
}

struct CellLook {
    fg: StyleColor,
    bg: StyleColor,
    bold: bool,
    italic: bool,
    faint: bool,
    inverse: bool,
    invisible: bool,
    strikethrough: bool,
    underline: Underline,
    /// 0 窄、1 寬、2 寬字元的尾格、3 行尾換行的寬字元佔位
    wide: u8,
}

impl CellLook {
    /// 沒有字、沒有樣式的格子。
    fn blank(wide: u8) -> Self {
        Self {
            fg: StyleColor::None,
            bg: StyleColor::None,
            bold: false,
            italic: false,
            faint: false,
            inverse: false,
            invisible: false,
            strikethrough: false,
            underline: Underline::None,
            wide,
        }
    }

    /// 雜湊用的 (前景, 背景, 樣式)。兩端是同一版的 Plume（協議版本相同），數值怎麼排不影響。
    fn packed(&self) -> (u32, u32, u32) {
        let color = |c: StyleColor| match c {
            StyleColor::None => 0,
            StyleColor::Palette(i) => 1 << 24 | u32::from(i.0),
            StyleColor::Rgb(c) => {
                2 << 24 | u32::from(c.r) << 16 | u32::from(c.g) << 8 | u32::from(c.b)
            }
        };
        let flags = [
            self.bold,
            self.italic,
            self.faint,
            self.inverse,
            self.invisible,
            self.strikethrough,
        ]
        .iter()
        .enumerate()
        .fold(0, |n, (i, on)| n | u32::from(*on) << i);
        (
            color(self.fg),
            color(self.bg),
            flags | u32::from(self.wide) << 8 | (self.underline as u32) << 16,
        )
    }
}

impl VtEngine for GhosttyEngine {
    fn new(size: GridSize, scrollback_lines: usize) -> Result<Self> {
        let term = gh(Terminal::new(size.cols, size.rows)).context("create terminal")?;
        Self::wrap(term, scrollback_lines)
    }

    fn restore(snapshot: &[u8], scrollback_lines: usize) -> Result<Self> {
        let decoder = gh(Decoder::new_buf(snapshot))?;
        let term = gh(decoder.decode()).context("decode snapshot")?;
        Self::wrap(term, scrollback_lines)
    }

    fn size(&self) -> GridSize {
        self.size
    }

    fn feed(&mut self, bytes: &[u8]) {
        self.term.vt_write(bytes);
    }

    fn resize(&mut self, size: GridSize) -> Result<()> {
        gh(self.term.resize(size.cols, size.rows, 0, 0))?;
        self.size = size;
        Ok(())
    }

    fn snapshot(&mut self) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        gh(self.term.encode_snapshot(&mut out)).context("encode snapshot")?;
        Ok(out)
    }

    fn grid_hash(&mut self) -> Result<u64> {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.size.cols.hash(&mut h);
        self.size.rows.hash(&mut h);
        self.walk_active(|y, x, g, look| {
            if g.is_empty() && look.bg == StyleColor::None && !look.inverse {
                return;
            }
            (y, x, look.packed()).hash(&mut h);
            g.hash(&mut h);
        })?;
        let cursor = (
            gh(self.term.cursor_x())?,
            gh(self.term.cursor_y())?,
            gh(self.term.is_cursor_visible())?,
        );
        cursor.hash(&mut h);
        Ok(h.finish())
    }

    fn plain_text(&mut self) -> Result<String> {
        let mut lines = vec![String::new(); self.size.rows as usize];
        self.walk_active(|y, _x, g, look| {
            if let Some(line) = lines.get_mut(y as usize) {
                if look.wide >= 2 {
                    // 寬字元的佔位格：文字已在前一格輸出。
                } else if g.is_empty() {
                    line.push(' ');
                } else {
                    line.extend(g.iter());
                }
            }
        })?;
        let mut out = String::new();
        for l in lines {
            out.push_str(l.trim_end());
            out.push('\n');
        }
        Ok(out)
    }

    fn take_responses(&mut self) -> Vec<u8> {
        self.term
            .effect_handler_mut::<Effects>()
            .map(|e| std::mem::take(&mut e.responses))
            .unwrap_or_default()
    }
}
