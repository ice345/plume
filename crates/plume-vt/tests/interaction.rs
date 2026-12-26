//! GUI 互動要用到的引擎功能：選取、複製的文字、貼上的編碼。

use plume_vt::{FindStatus, GhosttyEngine, GridSize, PasteOutcome, SelectUnit, VtEngine};

fn term(cols: u16, rows: u16, content: &[u8]) -> GhosttyEngine {
    let mut e = GhosttyEngine::new(GridSize::new(cols, rows), 100).unwrap();
    e.feed(content);
    e
}

#[test]
fn copies_cells_words_and_lines() {
    let mut e = term(40, 5, b"hello world\r\nsecond line here");
    e.select((0, 0), (4, 0), SelectUnit::Cell, false).unwrap();
    assert_eq!(e.selection_text().unwrap().as_deref(), Some("hello"));
    e.select((7, 0), (7, 0), SelectUnit::Word, false).unwrap();
    assert_eq!(e.selection_text().unwrap().as_deref(), Some("world"));
    e.select((2, 0), (8, 0), SelectUnit::Word, false).unwrap();
    assert_eq!(e.selection_text().unwrap().as_deref(), Some("hello world"));
    e.select((3, 1), (3, 1), SelectUnit::Line, false).unwrap();
    assert_eq!(
        e.selection_text().unwrap().as_deref(),
        Some("second line here")
    );
    e.select((3, 1), (0, 0), SelectUnit::Line, false).unwrap();
    assert_eq!(
        e.selection_text().unwrap().as_deref(),
        Some("hello world\nsecond line here")
    );
    e.clear_selection().unwrap();
    assert!(!e.has_selection());
    assert_eq!(e.selection_text().unwrap(), None);
}

#[test]
fn copy_joins_soft_wrapped_lines_and_keeps_cjk() {
    // 10 欄：第一行自動換行成兩列；寬字元佔兩格。
    let mut e = term(10, 4, "0123456789abc\r\n羽毛終端".as_bytes());
    e.select((0, 0), (2, 1), SelectUnit::Cell, false).unwrap();
    assert_eq!(
        e.selection_text().unwrap().as_deref(),
        Some("0123456789abc")
    );
    e.select((0, 2), (7, 2), SelectUnit::Cell, false).unwrap();
    assert_eq!(e.selection_text().unwrap().as_deref(), Some("羽毛終端"));
}

#[test]
fn paste_follows_bracketed_paste_mode() {
    let mut e = term(40, 5, b"");
    assert_eq!(
        e.paste("ls -la", false).unwrap(),
        PasteOutcome::Bytes(b"ls -la".to_vec())
    );
    // 沒開 bracketed paste：換行會直接執行，要先確認；確認後換行變成 CR。
    assert_eq!(
        e.paste("ls\nrm -rf x", false).unwrap(),
        PasteOutcome::NeedsConfirmation
    );
    assert_eq!(
        e.paste("ls\nrm -rf x", true).unwrap(),
        PasteOutcome::Bytes(b"ls\rrm -rf x".to_vec())
    );
    // shell 開了 bracketed paste：整段包起來，多行也安全。
    e.feed(b"\x1b[?2004h");
    let PasteOutcome::Bytes(b) = e.paste("echo a\necho b", false).unwrap() else {
        panic!("bracketed multi-line paste should not need confirmation");
    };
    assert!(
        b.starts_with(b"\x1b[200~") && b.ends_with(b"\x1b[201~"),
        "{b:?}"
    );
    // 內容裡夾帶結束序列：可能跳出 bracketed paste，要確認。
    assert_eq!(
        e.paste("a\x1b[201~\nrm -rf x\n", false).unwrap(),
        PasteOutcome::NeedsConfirmation
    );
}

#[test]
fn selection_does_not_change_the_grid_hash() {
    let mut e = term(40, 5, b"hello world");
    let before = e.grid_hash().unwrap();
    e.select((0, 0), (4, 0), SelectUnit::Cell, false).unwrap();
    assert_eq!(e.grid_hash().unwrap(), before);
}

#[test]
fn finds_links_under_the_pointer() {
    let e = term(
        40,
        6,
        b"see https://example.com/a_(b). ok\r\n\x1b]8;;https://plume.test/x\x1b\\here\x1b]8;;\x1b\\ vscode://x\r\nmailto:me@example.com",
    );
    assert_eq!(
        e.link_at((10, 0)).unwrap().as_deref(),
        Some("https://example.com/a_(b)")
    );
    assert_eq!(e.link_at((1, 0)).unwrap(), None, "plain word");
    assert_eq!(e.link_at((31, 0)).unwrap(), None, "after the URL");
    assert_eq!(
        e.link_at((2, 1)).unwrap().as_deref(),
        Some("https://plume.test/x"),
        "OSC 8"
    );
    assert_eq!(e.link_at((8, 1)).unwrap(), None, "scheme not allowed");
    assert_eq!(
        e.link_at((3, 2)).unwrap().as_deref(),
        Some("mailto:me@example.com")
    );
}

#[test]
fn finds_links_across_soft_wraps() {
    // 20 欄：網址被自動換行切成兩列，點哪一段都要拿到完整網址。
    let e = term(20, 4, b"go https://example.com/long/path end");
    let url = Some("https://example.com/long/path");
    assert_eq!(e.link_at((5, 0)).unwrap().as_deref(), url);
    assert_eq!(e.link_at((3, 1)).unwrap().as_deref(), url);
    assert_eq!(e.link_at((15, 1)).unwrap(), None);
}

#[test]
fn finds_text_in_scrollback_and_steps_through_matches() {
    // 10 列的終端寫 40 行：大部分符合都在 scrollback 裡。
    let mut input = Vec::new();
    for i in 0..40 {
        input.extend_from_slice(
            format!(
                "line {i:02} {}\r\n",
                if i % 10 == 3 { "ERROR here" } else { "ok" }
            )
            .as_bytes(),
        );
    }
    let mut e = term(30, 10, &input);
    let s = e.find("error").unwrap();
    assert_eq!(s.total, 4, "case-insensitive, includes scrollback");
    assert_eq!(s.current, Some(1), "starts at the newest match");
    // 最新的一個（line 33）在畫面上：要有一段標成目前。
    let hits = e.find_highlights().unwrap();
    assert!(
        hits.iter()
            .any(|h| h.current && h.start == 8 && h.end == 12),
        "{hits:?}"
    );
    // 往舊的找：視口會捲到 line 23。
    assert_eq!(e.find_step(true).unwrap().current, Some(2));
    let hits = e.find_highlights().unwrap();
    assert!(
        hits.iter().any(|h| h.current),
        "viewport scrolled to the match: {hits:?}"
    );
    assert_eq!(e.find_step(true).unwrap().current, Some(3));
    assert_eq!(
        e.find_step(false).unwrap().current,
        Some(2),
        "back toward newer"
    );
    // 同樣的字再設一次（大小寫不同）：保留目前位置。
    assert_eq!(e.find("ERROR").unwrap().current, Some(2));
    assert_eq!(e.find("").unwrap(), FindStatus::default());
    assert!(!e.is_finding());
}

#[test]
fn finds_cjk_and_does_not_change_the_grid_hash() {
    let mut e = term(20, 4, "終端 · リズと青い鳥 · 終端".as_bytes());
    let before = e.grid_hash().unwrap();
    let s = e.find("終端").unwrap();
    assert_eq!(s.total, 2);
    let hits = e.find_highlights().unwrap();
    assert_eq!(hits.len(), 2, "{hits:?}");
    assert_eq!((hits.iter().filter(|h| h.current).count()), 1);
    assert_eq!(e.grid_hash().unwrap(), before);
}

#[test]
fn selection_follows_the_text_while_output_scrolls() {
    let mut e = term(20, 3, b"one\r\ntwo\r\nthree");
    let at = e.screen_row(1);
    e.feed(b"\r\nfour\r\nfive");
    // 「two」已經捲出畫面，錨點還是它。
    e.select((0, at), (2, at), SelectUnit::Cell, false).unwrap();
    assert_eq!(e.selection_text().unwrap().as_deref(), Some("two"));
    assert_eq!(e.screen_row(0), 2);
}

#[test]
fn a_rectangle_takes_the_same_columns_of_each_row() {
    let mut e = term(20, 4, b"ab 12 x\r\ncd 34 y\r\nef 56 z");
    e.select((3, 0), (4, 2), SelectUnit::Cell, true).unwrap();
    assert_eq!(e.selection_text().unwrap().as_deref(), Some("12\n34\n56"));
}

#[test]
fn clearing_the_scrollback_keeps_the_screen() {
    let mut e = term(20, 2, b"one\r\ntwo\r\nthree\r\nfour");
    assert!(e.scrolled_back().is_none());
    e.terminal_mut()
        .scroll_viewport(plume_vt::libghostty_vt::terminal::ScrollViewport::Top)
        .unwrap();
    assert_eq!(e.scrolled_back(), Some((0, 4, 2)));
    // 序列收到一半：不能插進去。
    e.feed(b"\x1b[3");
    assert_eq!(e.clear_scrollback(), None);
    e.feed(b"1m");
    assert!(e.clear_scrollback().is_some());
    assert_eq!(e.terminal().scrollback_rows().unwrap(), 0);
    assert!(e.plain_text().unwrap().contains("four"));
}

#[test]
fn programs_can_write_the_clipboard_only_where_it_is_accepted() {
    let mut e = term(20, 2, b"");
    e.feed(b"\x1b]52;c;aGVsbG8=\x07");
    assert_eq!(e.take_clipboard(), None);
    e.accept_clipboard(true).unwrap();
    e.feed(b"\x1b]52;c;aGVsbG8=\x07");
    assert_eq!(e.take_clipboard().as_deref(), Some("hello"));
    assert_eq!(e.take_clipboard(), None);
    // 讀剪貼簿（`?`）不回答。
    e.take_responses();
    e.feed(b"\x1b]52;c;?\x07");
    let answer = String::from_utf8(e.take_responses()).unwrap();
    assert!(!answer.contains("aGVsbG8"), "{answer:?}");
}

#[test]
fn the_cursor_still_has_a_place_when_the_program_hides_it() {
    // 代理的介面自己畫游標：輸入法的組字要跟著真正的位置。
    let mut e = term(20, 3, b"\x1b[?25l\x1b[2;5H");
    let (snapshot, _, _) = e.render().unwrap();
    let c = snapshot.cursor().unwrap();
    assert!(!c.visible);
    let at = c.viewport.unwrap();
    assert_eq!((at.x, at.y), (4, 1));
}

#[test]
fn link_cells_cover_the_url() {
    let e = term(12, 3, "看 https://a.dev/xyz 。".as_bytes());
    let l = e.link_span((5, 0)).unwrap().unwrap();
    assert_eq!(l.url, "https://a.dev/xyz");
    assert_eq!(l.cells, [(0, 3, 11), (1, 0, 7)]);
}
