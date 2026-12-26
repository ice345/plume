//! 在輸出餵給 VT 引擎之前截取 OSC 序列。
//!
//! libghostty 不認得的 OSC（Plume 的 7501、通知用的 9 / 777）會被它默默丟掉，所以會話執行緒在
//! 餵給引擎之前先讓 [`Sniffer`] 看一遍同一串位元組。嗅探器只觀察、不改動串流：客戶端收到的位元組
//! 與權威引擎完全相同。
//!
//! 串流可能在任何位置被切開（一個序列跨兩次讀取），狀態跨呼叫保留。只收集感興趣的代碼，
//! 其他 OSC 只找結尾；單一序列超過 [`MAX_OSC`] 就整個丟掉。8 位元的 C1 引導字（0x9d）不認：
//! 在 UTF-8 串流裡它是一般字元的後續位元組。

/// Plume 的代理狀態協議。
pub const OSC_PLUME: u32 = 7501;
/// iTerm2 的通知（`9;訊息`）與 ConEmu 的進度（`9;4;狀態;百分比`）。
pub const OSC_NOTIFY_ITERM: u32 = 9;
/// urxvt / Ghostty 的通知（`777;notify;標題;內文`）。
pub const OSC_NOTIFY_URXVT: u32 = 777;

/// 程式用終端序列送的通知。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notification {
    pub title: Option<String>,
    pub body: String,
}

/// 通知的文字最多幾個字。
const MAX_NOTIFICATION: usize = 300;

impl Osc {
    /// `9;訊息` 或 `777;notify;標題;內文`。`9;4;…` 是進度、`9;9;…` 之類是 ConEmu 的其他命令，不是通知。
    pub fn notification(&self) -> Option<Notification> {
        let data = String::from_utf8_lossy(&self.data);
        let clean = |s: &str| {
            let s: String = s
                .chars()
                .map(|c| if c.is_control() { ' ' } else { c })
                .take(MAX_NOTIFICATION)
                .collect();
            s.trim().to_owned()
        };
        let (title, body) = match self.code {
            OSC_NOTIFY_ITERM => {
                let command = data
                    .split_once(';')
                    .is_some_and(|(n, _)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
                if command {
                    return None;
                }
                (String::new(), clean(&data))
            }
            OSC_NOTIFY_URXVT => {
                let rest = data.strip_prefix("notify;")?;
                let (title, body) = rest.split_once(';').unwrap_or(("", rest));
                (clean(title), clean(body))
            }
            _ => return None,
        };
        let title = (!title.is_empty()).then_some(title);
        match (title, body.is_empty()) {
            (None, true) => None,
            // 只有標題：標題就是內容。
            (Some(t), true) => Some(Notification {
                title: None,
                body: t,
            }),
            (title, false) => Some(Notification { title, body }),
        }
    }
}
/// 終端重設（RIS，`ESC c`）：不是 OSC，借用同一條路告訴會話。
pub const RIS: u32 = u32::MAX;
/// 殼層整合的提示與命令標記（`133;A` … `133;D;結束碼`）。
pub const OSC_SHELL: u32 = 133;

/// 單一 OSC 序列的資料上限。
pub const MAX_OSC: usize = 64 * 1024;

const ESC: u8 = 0x1b;
const BEL: u8 = 0x07;
const CAN: u8 = 0x18;

/// 截到的一個 OSC：代碼與第一個 `;` 之後的資料（不含結尾）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Osc {
    pub code: u32,
    pub data: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum St {
    Ground,
    /// 剛看到 ESC。
    Esc,
    /// `ESC ]` 之後的數字代碼。
    Code,
    /// 收集感興趣的資料。
    Data,
    /// 不感興趣：只找結尾。
    Skip,
    /// OSC 裡看到 ESC：後面是 `\` 就是結尾（ST），否則序列中止、這個 ESC 開始新的序列。
    EscInOsc {
        keep: bool,
    },
}

#[derive(Debug, Clone)]
pub struct Sniffer {
    st: St,
    code: u32,
    digits: u8,
    data: Vec<u8>,
    overflow: bool,
    codes: Vec<u32>,
}

impl Default for Sniffer {
    fn default() -> Self {
        Self::new(&[OSC_PLUME, OSC_NOTIFY_ITERM, OSC_NOTIFY_URXVT, OSC_SHELL])
    }
}

impl Sniffer {
    /// 只收集 `codes` 列出的代碼。
    pub fn new(codes: &[u32]) -> Self {
        Self {
            st: St::Ground,
            code: 0,
            digits: 0,
            data: Vec::new(),
            overflow: false,
            codes: codes.to_vec(),
        }
    }

    fn wanted(&self) -> bool {
        self.codes.contains(&self.code)
    }

    fn emit(&mut self, out: &mut Vec<Osc>) {
        if !self.overflow {
            out.push(Osc {
                code: self.code,
                data: std::mem::take(&mut self.data),
            });
        }
        self.data.clear();
        self.overflow = false;
    }

    fn start_osc(&mut self) {
        self.st = St::Code;
        self.code = 0;
        self.digits = 0;
        self.data.clear();
        self.overflow = false;
    }

    /// 看一段輸出，把完整的序列附加到 `out`。
    pub fn feed(&mut self, bytes: &[u8], out: &mut Vec<Osc>) {
        let mut i = 0;
        while i < bytes.len() {
            match self.st {
                St::Ground => match memchr::memchr(ESC, &bytes[i..]) {
                    Some(p) => {
                        i += p + 1;
                        self.st = St::Esc;
                    }
                    None => return,
                },
                St::Esc => {
                    let b = bytes[i];
                    i += 1;
                    self.st = match b {
                        b']' => {
                            self.start_osc();
                            St::Code
                        }
                        ESC => St::Esc,
                        b'c' => {
                            out.push(Osc {
                                code: RIS,
                                data: Vec::new(),
                            });
                            St::Ground
                        }
                        _ => St::Ground,
                    };
                }
                St::Code => {
                    let b = bytes[i];
                    i += 1;
                    match b {
                        b'0'..=b'9' if self.digits < 6 => {
                            self.code = self.code * 10 + u32::from(b - b'0');
                            self.digits += 1;
                        }
                        b';' if self.digits > 0 => {
                            self.st = if self.wanted() { St::Data } else { St::Skip };
                        }
                        BEL => {
                            if self.digits > 0 && self.wanted() {
                                self.emit(out);
                            }
                            self.st = St::Ground;
                        }
                        ESC => {
                            self.st = St::EscInOsc {
                                keep: self.digits > 0 && self.wanted(),
                            }
                        }
                        CAN => self.st = St::Ground,
                        _ => self.st = St::Skip,
                    }
                }
                St::Data => {
                    let rest = &bytes[i..];
                    match memchr::memchr3(BEL, ESC, CAN, rest) {
                        Some(p) => {
                            self.push_data(&rest[..p]);
                            i += p + 1;
                            match rest[p] {
                                BEL => {
                                    self.emit(out);
                                    self.st = St::Ground;
                                }
                                ESC => self.st = St::EscInOsc { keep: true },
                                _ => {
                                    self.data.clear();
                                    self.st = St::Ground;
                                }
                            }
                        }
                        None => {
                            self.push_data(rest);
                            return;
                        }
                    }
                }
                St::Skip => match memchr::memchr3(BEL, ESC, CAN, &bytes[i..]) {
                    Some(p) => {
                        let b = bytes[i + p];
                        i += p + 1;
                        self.st = if b == ESC {
                            St::EscInOsc { keep: false }
                        } else {
                            St::Ground
                        };
                    }
                    None => return,
                },
                St::EscInOsc { keep } => {
                    let b = bytes[i];
                    if b == b'\\' {
                        i += 1;
                        if keep {
                            self.emit(out);
                        }
                        self.st = St::Ground;
                    } else {
                        // 序列被新的 ESC 中止；這個位元組由 ESC 狀態重新處理。
                        self.data.clear();
                        self.st = St::Esc;
                    }
                }
            }
        }
    }

    fn push_data(&mut self, bytes: &[u8]) {
        if self.overflow {
            return;
        }
        if self.data.len() + bytes.len() > MAX_OSC {
            self.overflow = true;
            self.data.clear();
        } else {
            self.data.extend_from_slice(bytes);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sniff(chunks: &[&[u8]]) -> Vec<Osc> {
        let mut s = Sniffer::default();
        let mut out = Vec::new();
        for c in chunks {
            s.feed(c, &mut out);
        }
        out
    }

    fn osc(code: u32, data: &str) -> Osc {
        Osc {
            code,
            data: data.as_bytes().to_vec(),
        }
    }

    #[test]
    fn both_terminators() {
        assert_eq!(
            sniff(&[b"a\x1b]7501;state=working\x07b\x1b]9;hi\x1b\\c"]),
            vec![osc(7501, "state=working"), osc(9, "hi")]
        );
    }

    #[test]
    fn split_at_every_byte() {
        let stream =
            "前\x1b]0;title\x07\x1b]7501;state=blocked;detail=編輯 a.rs\x1b\\後\x1b]133;D;1\x07";
        let bytes = stream.as_bytes();
        let want = vec![osc(7501, "state=blocked;detail=編輯 a.rs"), osc(133, "D;1")];
        for cut in 0..=bytes.len() {
            assert_eq!(sniff(&[&bytes[..cut], &bytes[cut..]]), want, "cut at {cut}");
        }
        let singles: Vec<&[u8]> = bytes.chunks(1).collect();
        assert_eq!(sniff(&singles), want);
    }

    #[test]
    fn other_codes_and_sequences_are_ignored() {
        // OSC 0 標題、OSC 8 連結、CSI、DCS 都不收；裡面的 7501 字樣也不算。
        let s = b"\x1b]0;7501\x07\x1b]8;;http://x\x1b\\\x1b[31m\x1bP7501\x1b\\\x1b]52;c;7501\x07";
        assert!(sniff(&[s]).is_empty());
    }

    #[test]
    fn interrupted_and_cancelled_sequences() {
        // ESC 開始新序列時，前一個未結束的 OSC 作廢；CAN 中止。
        assert_eq!(
            sniff(&[b"\x1b]7501;state=idle\x1b]7501;state=done\x07"]),
            vec![osc(7501, "state=done")]
        );
        assert!(sniff(&[b"\x1b]7501;state=idle\x18\x07"]).is_empty());
        assert_eq!(sniff(&[b"\x1b]7501\x07"]), vec![osc(7501, "")]);
    }

    #[test]
    fn notifications_from_programs() {
        let n = |code, data| osc(code, data).notification();
        let note = |title: Option<&str>, body: &str| {
            Some(Notification {
                title: title.map(Into::into),
                body: body.into(),
            })
        };
        assert_eq!(n(9, "build finished"), note(None, "build finished"));
        assert_eq!(n(9, "4;1;50"), None, "進度");
        assert_eq!(n(9, "3 tests; 1 failed"), note(None, "3 tests; 1 failed"));
        assert_eq!(n(777, "notify;make;done\x01"), note(Some("make"), "done"));
        assert_eq!(n(777, "notify;only a title;"), note(None, "only a title"));
        assert_eq!(n(777, "precmd"), None);
        assert_eq!(n(9, ""), None);
    }

    #[test]
    fn a_reset_is_noticed() {
        assert_eq!(sniff(&[b"a\x1bcb"]), vec![osc(RIS, "")]);
    }

    #[test]
    fn oversized_sequences_are_dropped_whole() {
        let mut big = b"\x1b]7501;detail=".to_vec();
        big.extend(std::iter::repeat_n(b'x', MAX_OSC + 10));
        big.extend_from_slice(b"\x07\x1b]7501;state=idle\x07");
        assert_eq!(sniff(&[&big]), vec![osc(7501, "state=idle")]);
    }

    #[test]
    fn c1_bytes_inside_utf8_are_text() {
        // 「蝝」= E8 9D 9D：含 0x9d（8 位元 OSC 引導字），不能當成 OSC。
        let s = "蝝7501;state=done\x07".as_bytes();
        assert!(sniff(&[s]).is_empty());
    }
}
