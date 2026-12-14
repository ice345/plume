//! 送出端（daemon）：事件序號與每客戶端的有界佇列。

use std::collections::VecDeque;

use crate::{FramePayload, GridSize, SessionId, TerminalFrame};

/// 一個終端會話的事件序號器。daemon 每把一個事件套用到權威引擎，就向它要一個號。
#[derive(Debug, Clone)]
pub struct Sequencer {
    last: u64,
}

impl Default for Sequencer {
    fn default() -> Self {
        Self::new()
    }
}

impl Sequencer {
    pub fn new() -> Self {
        Self { last: 0 }
    }

    /// 給下一個事件編號（從 1 開始）。
    pub fn advance(&mut self) -> u64 {
        self.last += 1;
        self.last
    }

    /// 最後一個已編號的事件；尚無事件時為 0。快照就帶這個號。
    pub fn last(&self) -> u64 {
        self.last
    }
}

/// 某個客戶端連線的送出佇列。
///
/// - 新連線先處於「需要快照」狀態，期間推入的事件直接丟掉，因為之後的快照會包含它們。
/// - 佇列中的位元組超過上限時，整個積壓丟掉並回到「需要快照」，而不是讓 daemon
///   的記憶體跟著慢客戶端一起長。
/// - 客戶端偵測到缺號時可要求重同步（[`Outbox::request_resync`]）。
#[derive(Debug)]
pub struct Outbox {
    session: SessionId,
    generation: u64,
    queue: VecDeque<TerminalFrame>,
    queued_bytes: usize,
    limit_bytes: usize,
    needs_snapshot: bool,
    stats: OutboxStats,
}

/// 佇列的統計，用於 M0 報告與之後的診斷。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct OutboxStats {
    pub snapshots: u64,
    pub overflows: u64,
    pub resyncs: u64,
    pub dropped_events: u64,
}

impl Outbox {
    pub fn new(session: SessionId, limit_bytes: usize) -> Self {
        Self {
            session,
            generation: 0,
            queue: VecDeque::new(),
            queued_bytes: 0,
            limit_bytes,
            needs_snapshot: true,
            stats: OutboxStats::default(),
        }
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn stats(&self) -> OutboxStats {
        self.stats
    }

    pub fn queued_bytes(&self) -> usize {
        self.queued_bytes
    }

    pub fn len(&self) -> usize {
        self.queue.len()
    }

    pub fn is_empty(&self) -> bool {
        self.queue.is_empty()
    }

    /// 呼叫端應盡快從權威引擎取快照並呼叫 [`Outbox::push_snapshot`]。
    pub fn needs_snapshot(&self) -> bool {
        self.needs_snapshot
    }

    /// 推入一個已編號的事件（輸出、resize、結束）。
    pub fn push_event(&mut self, sequence: u64, payload: FramePayload) {
        debug_assert!(payload.is_event(), "push_event takes events only");
        if self.needs_snapshot {
            self.stats.dropped_events += 1;
            return;
        }
        self.queued_bytes += payload.cost();
        self.queue.push_back(TerminalFrame {
            session_id: self.session,
            sequence,
            generation: self.generation,
            payload,
        });
        if self.queued_bytes > self.limit_bytes {
            self.stats.overflows += 1;
            self.stats.dropped_events += self.queue.len() as u64;
            self.clear();
            self.needs_snapshot = true;
        }
    }

    /// 推入快照。`last_sequence` 是快照已包含的最後一個事件（[`Sequencer::last`]）。
    ///
    /// 這會開啟新的 generation，並丟掉尚未送出的舊幀：快照已經涵蓋它們。
    pub fn push_snapshot(&mut self, last_sequence: u64, size: GridSize, vt: Vec<u8>) {
        self.generation += 1;
        self.stats.snapshots += 1;
        self.clear();
        self.needs_snapshot = false;
        let payload = FramePayload::Snapshot { size, vt };
        self.queued_bytes = payload.cost();
        self.queue.push_back(TerminalFrame {
            session_id: self.session,
            sequence: last_sequence,
            generation: self.generation,
            payload,
        });
    }

    /// 推入檢查點：`last_sequence` 為權威引擎已套用的最後一個事件，`grid_hash` 為它此刻的網格雜湊。
    /// 等快照期間不送（快照之後會有新的檢查點）。
    pub fn push_checkpoint(&mut self, last_sequence: u64, grid_hash: u64) {
        if self.needs_snapshot {
            return;
        }
        let payload = FramePayload::Checkpoint { grid_hash };
        self.queued_bytes += payload.cost();
        self.queue.push_back(TerminalFrame {
            session_id: self.session,
            sequence: last_sequence,
            generation: self.generation,
            payload,
        });
    }

    /// 客戶端報告缺號或狀態不一致：丟掉積壓，等下一個快照。
    pub fn request_resync(&mut self) {
        self.stats.resyncs += 1;
        self.clear();
        self.needs_snapshot = true;
    }

    /// 取出下一個要寫到連線上的幀。
    pub fn pop(&mut self) -> Option<TerminalFrame> {
        let f = self.queue.pop_front()?;
        self.queued_bytes -= f.payload.cost();
        Some(f)
    }

    fn clear(&mut self) {
        self.queue.clear();
        self.queued_bytes = 0;
    }
}
