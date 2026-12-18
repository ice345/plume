//! 配色交給引擎之後，程式問得到正確的顏色與深淺。

use plume_vt::{GhosttyEngine, GridSize, TermColors, VtEngine};

fn ask(e: &mut GhosttyEngine, q: &str) -> String {
    e.feed(q.as_bytes());
    String::from_utf8_lossy(&e.take_responses()).into_owned()
}

fn light() -> TermColors {
    let mut ansi = [[0u8; 3]; 16];
    ansi[1] = [0xa1, 0x1a, 0x38];
    TermColors {
        foreground: [0x22, 0x33, 0x49],
        background: [0xfa, 0xfc, 0xff],
        cursor: [0x16, 0x5d, 0xad],
        ansi,
    }
}

#[test]
fn programs_can_ask_for_the_colors() {
    let mut e = GhosttyEngine::new(GridSize::new(80, 24), 100).unwrap();
    // 還不知道配色：不回答（程式會照自己的預設）。
    assert_eq!(ask(&mut e, "\x1b]11;?\x1b\\"), "");
    assert_eq!(ask(&mut e, "\x1b[?996n"), "");

    e.set_colors(&light()).unwrap();
    assert_eq!(
        ask(&mut e, "\x1b]10;?\x1b\\"),
        "\x1b]10;rgb:2222/3333/4949\x1b\\"
    );
    assert_eq!(
        ask(&mut e, "\x1b]11;?\x1b\\"),
        "\x1b]11;rgb:fafa/fcfc/ffff\x1b\\"
    );
    assert_eq!(
        ask(&mut e, "\x1b]12;?\x07"),
        "\x1b]12;rgb:1616/5d5d/adad\x07"
    );
    assert_eq!(
        ask(&mut e, "\x1b]4;1;?\x07"),
        "\x1b]4;1;rgb:a1a1/1a1a/3838\x07"
    );
    // 16 以上維持 xterm 的標準色。
    assert_eq!(
        ask(&mut e, "\x1b]4;196;?\x07"),
        "\x1b]4;196;rgb:ffff/0000/0000\x07"
    );
    assert_eq!(ask(&mut e, "\x1b[?996n"), "\x1b[?997;2n");
    assert!(ask(&mut e, "\x1b[>0q").contains("Plume "));
}

#[test]
fn subscribers_hear_when_light_turns_dark() {
    let mut e = GhosttyEngine::new(GridSize::new(80, 24), 100).unwrap();
    e.set_colors(&light()).unwrap();
    assert_eq!(e.take_responses(), b"");
    // 沒訂閱：換配色不通知。
    let mut dark = light();
    dark.background = [0x10, 0x19, 0x25];
    e.set_colors(&dark).unwrap();
    assert_eq!(e.take_responses(), b"");
    // 訂閱之後（mode 2031）：深淺改變才通知，同樣的深淺不重複通知。
    e.feed(b"\x1b[?2031h");
    e.set_colors(&light()).unwrap();
    assert_eq!(e.take_responses(), b"\x1b[?997;2n");
    e.set_colors(&light()).unwrap();
    assert_eq!(e.take_responses(), b"");
    e.set_colors(&dark).unwrap();
    assert_eq!(e.take_responses(), b"\x1b[?997;1n");
}

#[test]
fn programs_can_still_change_the_palette() {
    let mut e = GhosttyEngine::new(GridSize::new(80, 24), 100).unwrap();
    e.set_colors(&light()).unwrap();
    e.feed(b"\x1b]4;1;rgb:12/34/56\x07\x1b]11;rgb:00/00/00\x07");
    assert_eq!(
        ask(&mut e, "\x1b]4;1;?\x07"),
        "\x1b]4;1;rgb:1212/3434/5656\x07"
    );
    assert_eq!(
        ask(&mut e, "\x1b]11;?\x07"),
        "\x1b]11;rgb:0000/0000/0000\x07"
    );
    // 換主題不會蓋掉程式自己設的顏色。
    e.set_colors(&light()).unwrap();
    assert_eq!(
        ask(&mut e, "\x1b]4;1;?\x07"),
        "\x1b]4;1;rgb:1212/3434/5656\x07"
    );
}
