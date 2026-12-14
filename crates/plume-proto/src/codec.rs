//! 幀的二進位編碼。
//!
//! 每一幀：
//!
//! ```text
//! u32  body_len      // 之後所有位元組的長度（小端）
//! u8   version       // 目前為 1
//! u8   kind          // 1 輸出 · 2 resize · 3 快照 · 4 結束 · 5 網格差量 · 6 檢查點
//! u64  session_id
//! u64  sequence
//! u64  generation
//! ...  payload       // 輸出 / 差量：原始位元組；resize：u16 cols, u16 rows；
//!                    // 快照：u16 cols, u16 rows, VT 位元組；結束：i32；檢查點：u64
//! ```
//!
//! 位元組串流可能在任何位置被切開，[`Decoder`] 負責累積並切出完整的幀。

use crate::{FramePayload, GridSize, SessionId, TerminalFrame};

pub const VERSION: u8 = 1;
/// 單一幀的上限。快照（含回滾）可能有數 MB；超過上限視為協議錯誤。
pub const MAX_FRAME_BYTES: usize = 32 * 1024 * 1024;

const HEADER: usize = 1 + 1 + 8 + 8 + 8;

const KIND_OUTPUT: u8 = 1;
const KIND_RESIZE: u8 = 2;
const KIND_SNAPSHOT: u8 = 3;
const KIND_EXIT: u8 = 4;
const KIND_GRID_DELTA: u8 = 5;
const KIND_CHECKPOINT: u8 = 6;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecodeError {
    UnknownVersion(u8),
    UnknownKind(u8),
    TooLarge(usize),
    Malformed(&'static str),
}

impl std::fmt::Display for DecodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DecodeError::UnknownVersion(v) => write!(f, "unknown frame version {v}"),
            DecodeError::UnknownKind(k) => write!(f, "unknown frame kind {k}"),
            DecodeError::TooLarge(n) => write!(f, "frame of {n} bytes exceeds the limit"),
            DecodeError::Malformed(what) => write!(f, "malformed frame: {what}"),
        }
    }
}

impl std::error::Error for DecodeError {}

/// 把一幀附加到 `out`。
pub fn encode(frame: &TerminalFrame, out: &mut Vec<u8>) {
    let (kind, extra) = match &frame.payload {
        FramePayload::Output(b) => (KIND_OUTPUT, b.len()),
        FramePayload::Resize(_) => (KIND_RESIZE, 4),
        FramePayload::Snapshot { vt, .. } => (KIND_SNAPSHOT, 4 + vt.len()),
        FramePayload::Exit(_) => (KIND_EXIT, 4),
        FramePayload::GridDelta(b) => (KIND_GRID_DELTA, b.len()),
        FramePayload::Checkpoint { .. } => (KIND_CHECKPOINT, 8),
    };
    let body = HEADER + extra;
    out.reserve(4 + body);
    out.extend_from_slice(&(body as u32).to_le_bytes());
    out.push(VERSION);
    out.push(kind);
    out.extend_from_slice(&frame.session_id.0.to_le_bytes());
    out.extend_from_slice(&frame.sequence.to_le_bytes());
    out.extend_from_slice(&frame.generation.to_le_bytes());
    match &frame.payload {
        FramePayload::Output(b) | FramePayload::GridDelta(b) => out.extend_from_slice(b),
        FramePayload::Resize(size) => put_size(out, *size),
        FramePayload::Snapshot { size, vt } => {
            put_size(out, *size);
            out.extend_from_slice(vt);
        }
        FramePayload::Exit(code) => out.extend_from_slice(&code.to_le_bytes()),
        FramePayload::Checkpoint { grid_hash } => out.extend_from_slice(&grid_hash.to_le_bytes()),
    }
}

/// 編碼成一個新的緩衝區。
pub fn encode_to_vec(frame: &TerminalFrame) -> Vec<u8> {
    let mut out = Vec::new();
    encode(frame, &mut out);
    out
}

fn put_size(out: &mut Vec<u8>, size: GridSize) {
    out.extend_from_slice(&size.cols.to_le_bytes());
    out.extend_from_slice(&size.rows.to_le_bytes());
}

/// 從位元組串流切出幀。
#[derive(Debug, Default)]
pub struct Decoder {
    buf: Vec<u8>,
    start: usize,
}

impl Decoder {
    pub fn new() -> Self {
        Self::default()
    }

    /// 放進剛讀到的位元組。
    pub fn push(&mut self, bytes: &[u8]) {
        if self.start > 0 && self.start >= self.buf.len() / 2 {
            self.buf.drain(..self.start);
            self.start = 0;
        }
        self.buf.extend_from_slice(bytes);
    }

    /// 尚未切出的位元組數。
    pub fn buffered(&self) -> usize {
        self.buf.len() - self.start
    }

    /// 取出下一個完整的幀；資料不夠時回傳 `Ok(None)`。
    ///
    /// 回傳錯誤之後這條串流就不可信了，呼叫端應斷線重連。
    pub fn next_frame(&mut self) -> Result<Option<TerminalFrame>, DecodeError> {
        let avail = &self.buf[self.start..];
        if avail.len() < 4 {
            return Ok(None);
        }
        let body = u32::from_le_bytes(avail[..4].try_into().unwrap()) as usize;
        if body > MAX_FRAME_BYTES {
            return Err(DecodeError::TooLarge(body));
        }
        if body < HEADER {
            return Err(DecodeError::Malformed("body shorter than header"));
        }
        if avail.len() < 4 + body {
            return Ok(None);
        }
        let frame = decode_body(&avail[4..4 + body])?;
        self.start += 4 + body;
        Ok(Some(frame))
    }
}

fn decode_body(b: &[u8]) -> Result<TerminalFrame, DecodeError> {
    let version = b[0];
    if version != VERSION {
        return Err(DecodeError::UnknownVersion(version));
    }
    let kind = b[1];
    let u64_at = |at: usize| u64::from_le_bytes(b[at..at + 8].try_into().unwrap());
    let session_id = SessionId(u64_at(2));
    let sequence = u64_at(10);
    let generation = u64_at(18);
    let rest = &b[HEADER..];
    let size = |rest: &[u8]| -> Result<GridSize, DecodeError> {
        if rest.len() < 4 {
            return Err(DecodeError::Malformed("missing grid size"));
        }
        Ok(GridSize {
            cols: u16::from_le_bytes([rest[0], rest[1]]),
            rows: u16::from_le_bytes([rest[2], rest[3]]),
        })
    };
    let payload = match kind {
        KIND_OUTPUT => FramePayload::Output(rest.to_vec()),
        KIND_GRID_DELTA => FramePayload::GridDelta(rest.to_vec()),
        KIND_RESIZE => {
            if rest.len() != 4 {
                return Err(DecodeError::Malformed("resize payload must be 4 bytes"));
            }
            FramePayload::Resize(size(rest)?)
        }
        KIND_SNAPSHOT => FramePayload::Snapshot {
            size: size(rest)?,
            vt: rest[4..].to_vec(),
        },
        KIND_EXIT => {
            let code: [u8; 4] = rest
                .try_into()
                .map_err(|_| DecodeError::Malformed("exit payload must be 4 bytes"))?;
            FramePayload::Exit(i32::from_le_bytes(code))
        }
        KIND_CHECKPOINT => {
            let h: [u8; 8] = rest
                .try_into()
                .map_err(|_| DecodeError::Malformed("checkpoint payload must be 8 bytes"))?;
            FramePayload::Checkpoint {
                grid_hash: u64::from_le_bytes(h),
            }
        }
        other => return Err(DecodeError::UnknownKind(other)),
    };
    Ok(TerminalFrame {
        session_id,
        sequence,
        generation,
        payload,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn payload() -> impl Strategy<Value = FramePayload> {
        let bytes = prop::collection::vec(any::<u8>(), 0..512);
        let size = (1u16..500, 1u16..200).prop_map(|(c, r)| GridSize::new(c, r));
        prop_oneof![
            bytes.clone().prop_map(FramePayload::Output),
            size.clone().prop_map(FramePayload::Resize),
            (size, bytes.clone()).prop_map(|(size, vt)| FramePayload::Snapshot { size, vt }),
            any::<i32>().prop_map(FramePayload::Exit),
            any::<u64>().prop_map(|grid_hash| FramePayload::Checkpoint { grid_hash }),
            bytes.prop_map(FramePayload::GridDelta),
        ]
    }

    fn frame() -> impl Strategy<Value = TerminalFrame> {
        (any::<u64>(), any::<u64>(), any::<u64>(), payload()).prop_map(
            |(s, sequence, generation, payload)| TerminalFrame {
                session_id: SessionId(s),
                sequence,
                generation,
                payload,
            },
        )
    }

    proptest! {
        /// 任意幀序列，在任意位置切開後送進解碼器，都能原樣還原。
        #[test]
        fn roundtrip_with_arbitrary_chunking(
            frames in prop::collection::vec(frame(), 0..24),
            cuts in prop::collection::vec(1usize..97, 0..64),
        ) {
            let mut wire = Vec::new();
            for f in &frames {
                encode(f, &mut wire);
            }
            let mut dec = Decoder::new();
            let mut got = Vec::new();
            let mut at = 0;
            let mut cuts = cuts.into_iter().cycle();
            while at < wire.len() {
                let n = cuts.next().unwrap_or(wire.len()).min(wire.len() - at);
                dec.push(&wire[at..at + n]);
                at += n;
                while let Some(f) = dec.next_frame().unwrap() {
                    got.push(f);
                }
            }
            prop_assert_eq!(dec.buffered(), 0);
            prop_assert_eq!(got, frames);
        }
    }

    #[test]
    fn rejects_oversized_and_unknown() {
        let mut dec = Decoder::new();
        dec.push(&((MAX_FRAME_BYTES as u32) + 1).to_le_bytes());
        assert!(matches!(dec.next_frame(), Err(DecodeError::TooLarge(_))));

        let mut wire = encode_to_vec(&TerminalFrame {
            session_id: SessionId(1),
            sequence: 1,
            generation: 1,
            payload: FramePayload::Exit(0),
        });
        wire[5] = 99;
        let mut dec = Decoder::new();
        dec.push(&wire);
        assert_eq!(dec.next_frame(), Err(DecodeError::UnknownKind(99)));
    }
}
