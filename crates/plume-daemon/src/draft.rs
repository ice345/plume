//! 終端裡有沒有打到一半的字。
//!
//! 交接、廣播會貼上文字再按 Enter：代理的輸入框裡要是有你還沒送出的字，兩段會黏在一起送出去。
//! 所以 plumed 從你打進去的按鍵記著「輸入框裡大概還剩幾個字」。**不記你打了什麼**：每個字只留一個
//! 記號（字、空白、換行、反斜線），送出或清掉就沒了，也不寫進日誌或資料庫。
//!
//! 這是估計：用 ↑ 叫回來的舊指示、補完出來的字看不出來。估多了就是晚一點送，會說在等什麼。

use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

/// 剛按過鍵的這段時間也算「正在打字」：剛送出的指示，代理的狀態還沒跟上。
const QUIET: Duration = Duration::from_secs(3);
/// 最多記這麼多個字。
const MAX: usize = 64 * 1024;

const WORD: char = 'x';

/// 換成新版 plumed 時帶過去的只有遮過的草稿。
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct Draft {
    /// 遮過的草稿。
    text: String,
    /// 最後一次按鍵。
    #[serde(skip)]
    at: Option<Instant>,
}

impl Draft {
    /// 使用者送進終端的一段輸入。`dialog`：代理正在等一個回答（按的是選項，不是打字）。
    pub fn typed(&mut self, bytes: &[u8], dialog: bool, now: Instant) {
        let keys = self.read(bytes, dialog);
        if keys {
            self.at = Some(now);
        }
    }

    /// 有打到一半的字，或剛剛還在按鍵。
    pub fn busy(&self, now: Instant) -> bool {
        !self.text.is_empty()
            || self
                .at
                .is_some_and(|t| now.saturating_duration_since(t) < QUIET)
    }

    /// 輸入框確定是空的了（指示送出了、代理結束了）。
    pub fn clear(&mut self) {
        self.text.clear();
    }

    /// 回傳裡面有沒有按鍵（滑鼠、焦點的回報不算）。
    fn read(&mut self, bytes: &[u8], dialog: bool) -> bool {
        let mut keys = false;
        let mut pasting = false;
        let mut i = 0;
        while i < bytes.len() {
            let b = bytes[i];
            if b == 0x1b {
                let rest = &bytes[i + 1..];
                match rest.first() {
                    Some(b'[') => {
                        let end = rest[1..]
                            .iter()
                            .position(|c| (0x40..=0x7e).contains(c))
                            .map_or(rest.len(), |n| n + 2);
                        let seq = &rest[1..end];
                        match seq {
                            b"200~" => pasting = true,
                            b"201~" => pasting = false,
                            _ => keys |= self.csi(seq, dialog),
                        }
                        // X10 的滑鼠回報後面還有三個位元組。
                        i += 1 + end + if seq == b"M" { 3 } else { 0 };
                    }
                    Some(b'O') => {
                        keys = true;
                        i += 3;
                    }
                    Some(&c) => {
                        keys = true;
                        if !dialog {
                            match c {
                                b'\r' | b'\n' => self.push('\n'),
                                0x7f | 0x08 => self.pop_word(),
                                _ => {}
                            }
                        }
                        i += 2;
                    }
                    None => {
                        keys = true;
                        i += 1;
                    }
                }
                continue;
            }
            i += 1;
            keys = true;
            if dialog {
                continue;
            }
            match b {
                b'\r' | b'\n' if pasting => self.push('\n'),
                b'\r' => self.enter(),
                b'\n' => self.push('\n'),
                0x03 => self.clear(),
                0x15 => self.pop_line(),
                0x17 => self.pop_word(),
                0x7f | 0x08 => {
                    self.text.pop();
                }
                b' ' => self.push(' '),
                b'\\' => self.push('\\'),
                0x21..=0x5b | 0x5d..=0x7e => self.push(WORD),
                // UTF-8：一個字算一個，只看開頭的位元組。
                0xc0.. => self.push(WORD),
                _ => {}
            }
        }
        keys
    }

    /// `ESC [` 之後的內容（含最後一個位元組）。
    fn csi(&mut self, seq: &[u8], dialog: bool) -> bool {
        match seq.last() {
            // 滑鼠（`<0;1;1M`、`M…`）、焦點（`I`、`O`）。
            Some(b'M' | b'm' | b'I' | b'O') => return false,
            Some(b'u') if !dialog => {}
            _ => return true,
        }
        // Kitty 鍵盤協議：`字碼[:…];修飾鍵[:…]u`，修飾鍵是 1 + 位元（shift 1、alt 2、ctrl 4）。
        let text = String::from_utf8_lossy(&seq[..seq.len() - 1]).into_owned();
        let mut parts = text.split(';').map(|p| {
            p.split(':')
                .next()
                .and_then(|n| n.parse::<u32>().ok())
                .unwrap_or(1)
        });
        let code = parts.next().unwrap_or(0);
        let mods = parts.next().unwrap_or(1).saturating_sub(1);
        let (shift, alt, ctrl) = (mods & 1 != 0, mods & 2 != 0, mods & 4 != 0);
        match code {
            13 if shift || alt => self.push('\n'),
            13 => self.enter(),
            8 | 127 if alt || ctrl => self.pop_word(),
            8 | 127 => {
                self.text.pop();
            }
            99 if ctrl => self.clear(),
            117 if ctrl => self.pop_line(),
            119 if ctrl => self.pop_word(),
            106 if ctrl => self.push('\n'),
            32 if mods == 0 => self.push(' '),
            // 57344 以後是功能鍵。
            33..=57343 if !alt && !ctrl => self.push(WORD),
            _ => {}
        }
        true
    }

    /// Enter 送出；前面是反斜線時是換行（Claude Code 的寫法）。
    fn enter(&mut self) {
        if self.text.ends_with('\\') {
            self.text.pop();
            self.push('\n');
        } else {
            self.clear();
        }
    }

    fn push(&mut self, c: char) {
        if self.text.len() < MAX {
            self.text.push(c);
        }
    }

    fn pop_word(&mut self) {
        let t = self.text.trim_end_matches([' ', '\n']);
        let t = t.trim_end_matches([WORD, '\\']);
        self.text.truncate(t.len());
    }

    fn pop_line(&mut self) {
        let keep = self.text.rfind('\n').map_or(0, |i| i + 1);
        // 已經在行首：再按一次刪掉換行。
        if keep == self.text.len() {
            self.text.pop();
        } else {
            self.text.truncate(keep);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn after(keys: &[&[u8]]) -> String {
        let mut d = Draft::default();
        for k in keys {
            d.typed(k, false, Instant::now());
        }
        d.text
    }

    #[test]
    fn knows_when_the_prompt_is_empty_again() {
        assert_eq!(after(&[b"p", b"l", "請 a".as_bytes()]), "xxx x");
        // 送出、⌃C、刪光。
        assert_eq!(after(&[b"hi", b"\r"]), "");
        assert_eq!(after(&[b"hi", b"\x03"]), "");
        assert_eq!(after(&[b"hi", b"\x7f", b"\x7f", b"\x7f"]), "");
        assert_eq!(after(&[b"two words", b"\x17"]), "xxx ");
        assert_eq!(after(&[b"two words", b"\x1b\x7f", b"\x17"]), "");
        assert_eq!(after(&[b"a b\nc d", b"\x15"]), "x x\n");
        assert_eq!(after(&[b"a b\nc", b"\x15", b"\x15", b"\x15"]), "");
        // 換行不是送出：⌥Enter、反斜線加 Enter、⇧Enter（Kitty）。
        assert_eq!(after(&[b"a", b"\x1b\r", b"b"]), "x\nx");
        assert_eq!(after(&[b"a\\", b"\r"]), "x\n");
        assert_eq!(after(&[b"a", b"\x1b[13;2u"]), "x\n");
        assert_eq!(after(&[b"a", b"\x1b[13u"]), "");
        assert_eq!(after(&[b"a b", b"\x1b[119;5u", b"\x1b[127u"]), "x");
        assert_eq!(after(&[b"a", b"\x1b[99;5u"]), "");
        // 貼上的換行不是送出。
        assert_eq!(after(&[b"\x1b[200~a\rb\x1b[201~"]), "x\nx");
        // 方向鍵、滑鼠、焦點不是字。
        assert_eq!(
            after(&[
                b"\x1b[A",
                b"\x1bOA",
                b"\x1b[<0;3;4M",
                b"\x1b[M !!",
                b"\x1b[I",
                b"\x1b"
            ]),
            ""
        );
    }

    #[test]
    fn answers_are_not_drafts_and_typing_needs_a_pause() {
        let t = Instant::now();
        let mut d = Draft::default();
        assert!(!d.busy(t));
        // 選項的按鍵不是草稿，但手還在鍵盤上。
        d.typed(b"1", true, t);
        assert!(d.busy(t) && !d.busy(t + QUIET));
        // 剛送出：等狀態跟上。
        d.typed(b"go\r", false, t);
        assert!(d.busy(t + Duration::from_secs(1)) && !d.busy(t + QUIET));
        // 滑鼠與焦點不算按鍵。
        let mut d = Draft::default();
        d.typed(b"\x1b[I", false, t);
        d.typed(b"\x1b[<35;3;4M", false, t);
        assert!(!d.busy(t));
        // 打到一半：等多久都算。
        d.typed(b"half", false, t);
        assert!(d.busy(t + Duration::from_secs(3600)));
        d.clear();
        assert!(!d.busy(t + QUIET));
    }
}
