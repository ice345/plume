//! 接收端（GUI）：決定每一幀要套用、丟棄，還是請求重同步。

use crate::{FramePayload, TerminalFrame};

/// [`Receiver::accept`] 的判定。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// 依序套用到本地引擎。
    Apply,
    /// 這是新的快照：丟掉本地引擎，用快照重建。
    Reset,
    /// 舊的或重複的幀，丟掉。
    Stale,
    /// 發現缺號或錯過了快照：丟掉，並請 daemon 送新快照。每次失步只回報一次。
    Resync,
    /// 已請求重同步，正在等快照；這一幀丟掉。
    Waiting,
    /// 檢查點，且本地剛好套用到同一號：比對網格雜湊；不同就呼叫 [`Receiver::diverged`]。
    Check,
}

/// 一個終端會話在客戶端的接收狀態。
#[derive(Debug, Clone)]
pub struct Receiver {
    /// 目前本地狀態所屬的 generation（最後套用的快照）。
    generation: u64,
    /// 在任何幀上看過的最高 generation。增量帶著比它更高的 generation 出現，
    /// 表示那一代的快照在途中丟了，需要再請求一次；同一代只請求一次。
    seen: u64,
    /// 下一個應套用的事件序號；`None` 表示正在等快照。
    next: Option<u64>,
}

impl Default for Receiver {
    fn default() -> Self {
        Self::new()
    }
}

impl Receiver {
    /// 新連線：等待第一個快照（連線本身就是請求）。
    pub fn new() -> Self {
        Self {
            generation: 0,
            seen: 0,
            next: None,
        }
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// 已套用的最後一個事件序號（等快照時為 `None`）。
    pub fn last_applied(&self) -> Option<u64> {
        self.next.map(|n| n - 1)
    }

    pub fn is_synced(&self) -> bool {
        self.next.is_some()
    }

    /// 檢查點的雜湊與本地不同：放棄本地狀態，回傳 [`Verdict::Resync`]，呼叫端應請求快照。
    pub fn diverged(&mut self) -> Verdict {
        self.next = None;
        Verdict::Resync
    }

    pub fn accept(&mut self, frame: &TerminalFrame) -> Verdict {
        if frame.generation < self.generation {
            return Verdict::Stale;
        }
        if let FramePayload::Snapshot { .. } = frame.payload {
            if frame.generation == self.generation {
                // 同一代只會有一個快照；重複的丟掉。
                return Verdict::Stale;
            }
            self.generation = frame.generation;
            self.seen = self.seen.max(frame.generation);
            self.next = Some(frame.sequence + 1);
            return Verdict::Reset;
        }
        if frame.generation > self.seen {
            // 新一代的增量先到：那一代的快照丟了。
            self.seen = frame.generation;
            self.next = None;
            return Verdict::Resync;
        }
        if frame.generation > self.generation {
            // 這一代已經請求過了，等它的下一個快照。
            return Verdict::Waiting;
        }
        if let FramePayload::Checkpoint { .. } = frame.payload {
            return match self.next {
                None => Verdict::Waiting,
                Some(n) if frame.sequence + 1 == n => Verdict::Check,
                Some(n) if frame.sequence + 1 < n => Verdict::Stale,
                // 檢查點說已經到了某一號，我們卻還沒收到：中間的幀丟了。
                Some(_) => {
                    self.next = None;
                    Verdict::Resync
                }
            };
        }
        match self.next {
            None => Verdict::Waiting,
            Some(n) if frame.sequence < n => Verdict::Stale,
            Some(n) if frame.sequence == n => {
                self.next = Some(n + 1);
                Verdict::Apply
            }
            Some(_) => {
                self.next = None;
                Verdict::Resync
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{GridSize, Outbox, Sequencer, SessionId};
    use proptest::prelude::*;

    fn snap(seq: u64, generation: u64) -> TerminalFrame {
        TerminalFrame {
            session_id: SessionId(1),
            sequence: seq,
            generation,
            payload: FramePayload::Snapshot {
                size: GridSize::new(80, 24),
                vt: vec![],
            },
        }
    }

    fn out(seq: u64, generation: u64) -> TerminalFrame {
        TerminalFrame {
            session_id: SessionId(1),
            sequence: seq,
            generation,
            payload: FramePayload::Output(vec![b'x']),
        }
    }

    #[test]
    fn waits_for_first_snapshot_then_applies_in_order() {
        let mut r = Receiver::new();
        assert_eq!(r.accept(&snap(3, 1)), Verdict::Reset);
        assert_eq!(r.accept(&out(3, 1)), Verdict::Stale);
        assert_eq!(r.accept(&out(4, 1)), Verdict::Apply);
        assert_eq!(r.accept(&out(5, 1)), Verdict::Apply);
        assert_eq!(r.last_applied(), Some(5));
    }

    #[test]
    fn gap_requests_resync_once() {
        let mut r = Receiver::new();
        r.accept(&snap(0, 1));
        assert_eq!(r.accept(&out(1, 1)), Verdict::Apply);
        assert_eq!(r.accept(&out(3, 1)), Verdict::Resync);
        assert_eq!(r.accept(&out(4, 1)), Verdict::Waiting);
        assert_eq!(r.accept(&snap(4, 2)), Verdict::Reset);
        assert_eq!(r.accept(&out(4, 1)), Verdict::Stale);
        assert_eq!(r.accept(&out(5, 2)), Verdict::Apply);
    }

    #[test]
    fn lost_snapshot_is_requested_again_once_per_generation() {
        let mut r = Receiver::new();
        // 初次連線的快照丟了。
        assert_eq!(r.accept(&out(1, 1)), Verdict::Resync);
        assert_eq!(r.accept(&out(2, 1)), Verdict::Waiting);
        // 重同步的快照（第 2 代）也丟了。
        assert_eq!(r.accept(&out(3, 2)), Verdict::Resync);
        assert_eq!(r.accept(&out(4, 2)), Verdict::Waiting);
        assert_eq!(r.accept(&snap(4, 3)), Verdict::Reset);
        assert_eq!(r.accept(&out(5, 3)), Verdict::Apply);
    }

    /// 模型：一個「引擎」只是事件號的列表；快照就是到某號為止的完整列表；網格雜湊
    /// 就是列表的雜湊。不論事件、溢位、途中丟幀、重同步、斷線重連怎麼交錯，客戶端
    /// 的狀態都必須是伺服端狀態的前綴；只要伺服端送出檢查點並排空佇列，兩者就相同。
    #[derive(Debug, Clone)]
    enum Op {
        Event(u16),
        Deliver(u8),
        DropInTransit(u8),
        Checkpoint,
        Reconnect,
    }

    fn op() -> impl Strategy<Value = Op> {
        prop_oneof![
            6 => (1u16..400).prop_map(Op::Event),
            4 => (1u8..12).prop_map(Op::Deliver),
            1 => (1u8..4).prop_map(Op::DropInTransit),
            1 => Just(Op::Checkpoint),
            1 => Just(Op::Reconnect),
        ]
    }

    fn model_hash(v: &[u64]) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        v.hash(&mut h);
        h.finish()
    }

    struct World {
        seq: Sequencer,
        server: Vec<u64>,
        outbox: Outbox,
        client: Vec<u64>,
        rx: Receiver,
    }

    impl World {
        fn pump(&mut self) {
            if self.outbox.needs_snapshot() {
                let vt: Vec<u8> = self.server.iter().flat_map(|e| e.to_le_bytes()).collect();
                self.outbox
                    .push_snapshot(self.seq.last(), GridSize::new(80, 24), vt);
            }
        }

        fn deliver(&mut self, f: &TerminalFrame) {
            let verdict = match self.rx.accept(f) {
                Verdict::Check => {
                    let FramePayload::Checkpoint { grid_hash } = f.payload else {
                        unreachable!()
                    };
                    if grid_hash == model_hash(&self.client) {
                        Verdict::Check
                    } else {
                        self.rx.diverged()
                    }
                }
                v => v,
            };
            match verdict {
                Verdict::Apply => self.client.push(f.sequence),
                Verdict::Reset => {
                    let FramePayload::Snapshot { vt, .. } = &f.payload else {
                        unreachable!()
                    };
                    self.client = vt
                        .chunks(8)
                        .map(|c| u64::from_le_bytes(c.try_into().unwrap()))
                        .collect();
                }
                Verdict::Resync => self.outbox.request_resync(),
                Verdict::Stale | Verdict::Waiting | Verdict::Check => {}
            }
        }
    }

    proptest! {
        #[test]
        fn client_converges_to_server(ops in prop::collection::vec(op(), 1..300)) {
            let session = SessionId(7);
            let mut w = World {
                seq: Sequencer::new(),
                server: Vec::new(),
                outbox: Outbox::new(session, 2_000),
                client: Vec::new(),
                rx: Receiver::new(),
            };
            for op in ops {
                match op {
                    Op::Event(n) => {
                        let s = w.seq.advance();
                        w.server.push(s);
                        w.outbox.push_event(s, FramePayload::Output(vec![0; n as usize]));
                    }
                    Op::Deliver(k) => {
                        w.pump();
                        for _ in 0..k {
                            let Some(f) = w.outbox.pop() else { break };
                            w.deliver(&f);
                        }
                    }
                    Op::DropInTransit(k) => {
                        for _ in 0..k { w.outbox.pop(); }
                    }
                    Op::Checkpoint => {
                        let h = model_hash(&w.server);
                        w.outbox.push_checkpoint(w.seq.last(), h);
                    }
                    Op::Reconnect => {
                        w.outbox = Outbox::new(session, 2_000);
                        w.rx = Receiver::new();
                    }
                }
                prop_assert!(w.server.starts_with(&w.client), "client {:?} is not a prefix of server", w.client);
            }

            // 收尾：每一輪先補快照、送檢查點，再排空。最多三輪：發現缺號 → 收快照 → 確認。
            for _ in 0..3 {
                w.pump();
                let h = model_hash(&w.server);
                w.outbox.push_checkpoint(w.seq.last(), h);
                while let Some(f) = w.outbox.pop() {
                    w.deliver(&f);
                }
            }
            prop_assert_eq!(&w.client, &w.server);
            prop_assert!(w.rx.is_synced());
        }
    }
}
