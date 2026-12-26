//! 換成新版的 plumed，不結束終端裡的程式。
//!
//! 舊的 plumed 用 `exec` 換成新的：程序還是同一個（pid 不變），終端裡的程式仍然是它的子程序。
//! 換之前先停在乾淨的地方，把記憶體裡的東西寫進一個沒有名字的檔案，連同留著不關的描述元
//! （每個終端的 PTY、socket、鎖）交給新的程式：
//!
//! 1. 先問 `program --handover-format`：答得出同一個 [`FORMAT`] 才換。舊到不會換的、新到格式改了的，
//!    都不會動到在跑的東西。
//! 2. 不再處理呼叫；等做到一半的事做完（送交接、按 Enter、跑 git）；存好回滾。
//! 3. 每個會話停下讀端、留下快照（[`plume_session::Session::hand_over`]）。沒讀的輸出留在核心裡，
//!    新的程式接著讀；socket 一直開著，這時連上來的（代理的 hook）會等到新的程式來接。
//! 4. `exec`。失敗就全部接著跑，像沒發生過。
//!
//! 檔案的樣子：8 個位元組的標頭長度、標頭（JSON），接著是每個終端的快照。

use std::convert::Infallible;
use std::fs::File;
use std::io::{Read, Seek, Write};
use std::os::fd::{AsRawFd, FromRawFd, RawFd};
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail, ensure};
use plume_agents::Arbiter;
use plume_agents::program::Board;
use plume_i18n::t;
use plume_proto::{GridSize, SessionId};
use plume_pty::keep_across_exec;
use plume_session::{Handed, Session};
use serde::{Deserialize, Serialize};

use super::{Daemon, Entry, Launch, OpenedFor, State};

/// 交接檔的格式。改了就加一：不同格式的兩個版本之間照舊重新啟動。
pub const FORMAT: u32 = 1;

/// 做到一半的事最多等多久。
const SETTLE: Duration = Duration::from_secs(10);
/// 所有會話停下來最多等多久。
const PAUSE: Duration = Duration::from_secs(5);

/// 換過去的請求：回覆送出去之後才動手。
pub(super) struct Upgrade {
    pub program: PathBuf,
    pub replied: tokio::sync::oneshot::Receiver<()>,
}

/// 做到一半的事；丟掉就是做完了。
pub(super) struct Working(Arc<State>);

impl Drop for Working {
    fn drop(&mut self) {
        self.0.working.fetch_sub(1, Ordering::AcqRel);
    }
}

#[derive(Serialize, Deserialize)]
struct Header {
    format: u32,
    socket: PathBuf,
    listener: RawFd,
    lock: RawFd,
    next_session: u64,
    next_request: u64,
    layout: Option<String>,
    sessions: Vec<Live>,
}

/// 一個還在跑的終端。
#[derive(Serialize, Deserialize)]
pub(super) struct Live {
    pub id: u64,
    fd: RawFd,
    pid: u32,
    cols: u16,
    rows: u16,
    scrollback: usize,
    /// 快照有多長（接在標頭後面，照順序）。
    vt: usize,
    board: Board,
    program: String,
    launch: Launch,
    pub terminal: Option<i64>,
    arbiter: Arbiter,
    foreground: Option<u32>,
    last_message: Option<String>,
    draft: crate::draft::Draft,
    /// 記著要接回的代理：名字、會話、目錄。
    record: Option<(String, String, Option<PathBuf>)>,
    used: bool,
    screen_at: u64,
    opened_for: Option<OpenedFor>,
}

/// 上一個 plumed 交過來的東西。
pub(super) struct Taken {
    pub next_session: u64,
    pub next_request: u64,
    pub layout: Option<String>,
    pub sessions: Vec<(Live, Vec<u8>)>,
}

/// `program` 是不是接得住的 plumed。
pub(super) fn check(program: &Path) -> Result<()> {
    let name = || program.display().to_string();
    let mut child = Command::new(program)
        .arg("--handover-format")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .with_context(|| t!("d-upgrade-cant-run", path = name()))?;
    let deadline = Instant::now() + Duration::from_secs(5);
    while child.try_wait()?.is_none() {
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            bail!(t!("d-upgrade-unsupported", path = name()));
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let mut said = String::new();
    if let Some(out) = child.stdout.take() {
        let _ = out.take(64).read_to_string(&mut said);
    }
    ensure!(
        said.trim() == FORMAT.to_string(),
        t!("d-upgrade-unsupported", path = name())
    );
    Ok(())
}

/// 留給新程式的描述元；沒換成就改回來。
struct Kept(Vec<RawFd>);

impl Kept {
    fn new(fds: Vec<RawFd>) -> Result<Self> {
        let kept = Self(fds);
        for fd in &kept.0 {
            keep_across_exec(*fd, true).context("keep descriptor")?;
        }
        Ok(kept)
    }
}

impl Drop for Kept {
    fn drop(&mut self) {
        for fd in &self.0 {
            let _ = keep_across_exec(*fd, false);
        }
    }
}

impl State {
    /// 開始做一件不能被打斷的事。
    pub(super) fn work(self: &Arc<Self>) -> Working {
        self.working.fetch_add(1, Ordering::AcqRel);
        Working(self.clone())
    }

    /// 正要換成新版：不開始新的事。
    pub(super) fn leaving(&self) -> bool {
        *self.leaving.borrow()
    }

    /// 接手一個還在跑的終端。
    pub(super) fn adopt(&self, live: Live, vt: Vec<u8>) -> Result<()> {
        let handed = Handed {
            fd: live.fd,
            pid: live.pid,
            size: GridSize::new(live.cols, live.rows),
            vt,
            scrollback_lines: live.scrollback,
            board: live.board,
        };
        // SAFETY：描述元是上一個 plumed 用 `exec` 留下來的，標頭裡每個只出現一次（take_over 檢查過）。
        let session = unsafe {
            Session::adopt(
                SessionId(live.id),
                handed,
                self.opts.clone(),
                Some(self.session_events.clone()),
            )
        }?;
        let entry = Entry::new(session, live.program, live.launch, live.terminal);
        // 換的時候的畫面比資料庫裡的新：下一次就存。
        entry.saved_seq.store(u64::MAX, Ordering::Relaxed);
        entry.used.store(live.used, Ordering::Relaxed);
        entry.screen_at.store(live.screen_at, Ordering::Relaxed);
        if let Some(o) = live.opened_for {
            let _ = entry.opened_for.set(o);
        }
        {
            let mut a = entry.agent.lock().unwrap();
            a.arbiter = live.arbiter;
            a.foreground = live.foreground;
            a.last_message = live.last_message;
            a.draft = live.draft;
        }
        *entry.agent_record.lock().unwrap() = live
            .record
            .map(|(name, session, cwd)| super::AgentRecord { name, session, cwd });
        self.sessions
            .lock()
            .unwrap()
            .insert(live.id, Arc::new(entry));
        Ok(())
    }

    /// 每個還在跑的會話都停下來，交出 PTY 與快照。
    fn pause_all(&self, entries: &[(u64, Arc<Entry>)]) -> Result<Vec<(Live, Vec<u8>)>> {
        let waiting: Vec<_> = entries.iter().map(|(_, e)| e.session.hand_over()).collect();
        let deadline = Instant::now() + PAUSE;
        let mut out = Vec::new();
        for ((id, e), rx) in entries.iter().zip(waiting) {
            let left = deadline.saturating_duration_since(Instant::now());
            let handed = rx
                .recv_timeout(left)
                .map_err(|_| anyhow!("terminal {id} did not pause in time"))?
                .with_context(|| format!("terminal {id}"))?;
            // 待續、已結束的：新的程式從資料庫接回。
            let Some(h) = handed else { continue };
            let a = e.agent.lock().unwrap();
            let record = e.agent_record.lock().unwrap().clone();
            out.push((
                Live {
                    id: *id,
                    fd: h.fd,
                    pid: h.pid,
                    cols: h.size.cols,
                    rows: h.size.rows,
                    scrollback: h.scrollback_lines,
                    vt: h.vt.len(),
                    board: h.board,
                    program: e.program.clone(),
                    launch: e.launch.clone(),
                    terminal: e.terminal,
                    arbiter: a.arbiter.clone(),
                    foreground: a.foreground,
                    last_message: a.last_message.clone(),
                    draft: a.draft.clone(),
                    record: record.map(|r| (r.name, r.session, r.cwd)),
                    used: e.used.load(Ordering::Relaxed),
                    screen_at: e.screen_at.load(Ordering::Relaxed),
                    opened_for: e.opened_for.get().copied(),
                },
                h.vt,
            ));
        }
        Ok(out)
    }
}

/// 寫好交接檔：打開後立刻刪掉名字（裡面有終端的畫面與環境變數），只有拿著描述元的讀得到。
fn write_state(dir: &Path, header: &Header, vts: &[Vec<u8>]) -> Result<File> {
    let path = dir.join(format!(".handover-{}", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let mut f = File::options()
        .read(true)
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&path)
        .with_context(|| format!("create {}", path.display()))?;
    std::fs::remove_file(&path)?;
    let head = serde_json::to_vec(header)?;
    f.write_all(&(head.len() as u64).to_le_bytes())?;
    f.write_all(&head)?;
    for vt in vts {
        f.write_all(vt)?;
    }
    f.rewind()?;
    Ok(f)
}

fn read_state(f: &mut File) -> Result<(Header, Vec<Vec<u8>>)> {
    let mut all = Vec::new();
    f.read_to_end(&mut all)?;
    let (len, rest) = all.split_first_chunk::<8>().context("truncated")?;
    let len = usize::try_from(u64::from_le_bytes(*len))?;
    let (head, mut rest) = rest.split_at_checked(len).context("truncated header")?;
    let header: Header = serde_json::from_slice(head)?;
    ensure!(header.format == FORMAT, "format {}", header.format);
    let mut vts = Vec::new();
    for s in &header.sessions {
        let (vt, more) = rest.split_at_checked(s.vt).context("truncated snapshot")?;
        vts.push(vt.to_vec());
        rest = more;
    }
    Ok((header, vts))
}

impl Daemon {
    /// 換成 `program`。成功就不會回來；失敗時一切照舊。
    pub(super) async fn hand_over(&self, state: &Arc<State>, program: &Path) -> Result<Infallible> {
        let settle = Instant::now() + SETTLE;
        while state.working.load(Ordering::Acquire) > 0 {
            ensure!(Instant::now() < settle, "still busy after {SETTLE:?}");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        {
            let state = state.clone();
            let _ = tokio::task::spawn_blocking(move || state.save_dirty()).await;
        }
        let entries: Vec<(u64, Arc<Entry>)> = {
            let map = state.sessions.lock().unwrap();
            map.iter().map(|(id, e)| (*id, e.clone())).collect()
        };
        let result = self.switch(state, &entries, program).await;
        for (_, e) in &entries {
            e.session.carry_on();
        }
        result
    }

    async fn switch(
        &self,
        state: &Arc<State>,
        entries: &[(u64, Arc<Entry>)],
        program: &Path,
    ) -> Result<Infallible> {
        let paused = {
            let (state, entries) = (state.clone(), entries.to_vec());
            tokio::task::spawn_blocking(move || {
                state.pause_all(&entries)?;
                // 停下來之前的上報、通知、結束都在通道裡：等它們處理完再記下狀態。
                let until = Instant::now() + Duration::from_secs(2);
                while !state.session_events.is_empty() && Instant::now() < until {
                    std::thread::sleep(Duration::from_millis(2));
                }
                // 會話已經停了，再問一次很快，狀態是處理完之後的。
                state.pause_all(&entries)
            })
            .await??
        };
        let (sessions, vts): (Vec<Live>, Vec<Vec<u8>>) = paused.into_iter().unzip();
        let mut fds: Vec<RawFd> = sessions.iter().map(|s| s.fd).collect();
        fds.extend([self.listener.as_raw_fd(), self.lock.as_raw_fd()]);
        let n = sessions.len();
        let header = Header {
            format: FORMAT,
            socket: self.path.clone(),
            listener: self.listener.as_raw_fd(),
            lock: self.lock.as_raw_fd(),
            next_session: state.next_session.load(Ordering::Relaxed),
            next_request: state.request_ids.load(Ordering::Relaxed),
            layout: state.get_layout(),
            sessions,
        };
        let dir = self.path.parent().context("socket has no directory")?;
        let file = write_state(dir, &header, &vts)?;
        fds.push(file.as_raw_fd());
        let kept = Kept::new(fds)?;
        // 不要停在寫資料庫寫到一半的時候。
        let _db = state.store.as_ref().map(|s| s.lock().unwrap());
        log::info!("換成 {}：{n} 個終端裡的程式繼續跑", program.display());
        let e = Command::new(program)
            .arg(format!("--handover={}", file.as_raw_fd()))
            .exec();
        drop(kept);
        Err(anyhow!(e).context(format!("exec {}", program.display())))
    }

    /// 接手上一個 plumed（`--handover=FD`）留下來的終端、socket 與鎖。
    pub fn take_over(fd: RawFd) -> Result<Self> {
        keep_across_exec(fd, false).context("handover file")?;
        // SAFETY：上一行確認它是開著的；`--handover` 說好這個號碼歸我們。
        let mut file = unsafe { File::from_raw_fd(fd) };
        let (h, vts) = read_state(&mut file).context("handover file")?;
        let mut fds: Vec<RawFd> = h.sessions.iter().map(|s| s.fd).collect();
        fds.extend([h.listener, h.lock, fd]);
        let all = fds.len();
        fds.sort_unstable();
        fds.dedup();
        ensure!(fds.len() == all, "descriptor listed twice");
        for fd in [h.listener, h.lock] {
            keep_across_exec(fd, false).context("handover descriptor")?;
        }
        // SAFETY：都是開著的（上面檢查過），每個只出現一次，沒有別人在用。
        let (listener, lock) = unsafe {
            (
                std::os::unix::net::UnixListener::from_raw_fd(h.listener),
                File::from_raw_fd(h.lock),
            )
        };
        let mut d = Self::new(listener, h.socket, lock);
        d.taken = Some(Taken {
            next_session: h.next_session,
            next_request: h.next_request,
            layout: h.layout,
            sessions: h.sessions.into_iter().zip(vts).collect(),
        });
        Ok(d)
    }
}
