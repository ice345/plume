//! Plume 的持久資料（M2-04）：工作區、終端、筆記放在 SQLite，回滾快照用 zstd 壓縮後放進同一個資料庫。
//!
//! 由 plumed 持有（GUI、CLI 經過 daemon 讀寫）。終端有自己的 ID，跨 daemon 重啟不變；
//! `session` 是這一次 daemon 裡的會話 ID，daemon 重啟後清掉，還在跑的終端標為「待續」（M2-06）。
//!
//! 資料庫裡有終端的內容，可能含有密碼或金鑰：目錄 0700、檔案 0600（WAL 與 shm 檔 SQLite 會沿用同樣的權限）。

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use rusqlite::{Connection, OptionalExtension, params};

/// 目前的資料表版本（`PRAGMA user_version`）。
const SCHEMA: i64 = 6;

/// 做過的對話最多留幾筆（最近的）。
const MAX_PAST: i64 = 100;

/// 解壓縮的上限：壞掉的資料不能讓 daemon 配置任意大的記憶體。
const MAX_SNAPSHOT: usize = 256 * 1024 * 1024;

/// zstd 壓縮等級：3 是預設，1 萬行回滾約數毫秒。
const ZSTD_LEVEL: i32 = 3;

const MIGRATIONS: &[&str] = &[
    // 1
    "
    CREATE TABLE workspaces (
        id         INTEGER PRIMARY KEY,
        name       TEXT NOT NULL,
        root       TEXT,
        layout     TEXT,
        created_at INTEGER NOT NULL,
        updated_at INTEGER NOT NULL
    );
    CREATE UNIQUE INDEX workspaces_root ON workspaces(root) WHERE root IS NOT NULL;

    CREATE TABLE terminals (
        id         INTEGER PRIMARY KEY,
        workspace  INTEGER NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
        position   INTEGER NOT NULL,
        session    INTEGER,
        title      TEXT NOT NULL DEFAULT '',
        program    TEXT,
        args       TEXT NOT NULL DEFAULT '[]',
        cwd        TEXT,
        cols       INTEGER NOT NULL,
        rows       INTEGER NOT NULL,
        state      TEXT NOT NULL CHECK (state IN ('running', 'exited', 'pending')),
        exit_code  INTEGER,
        created_at INTEGER NOT NULL,
        updated_at INTEGER NOT NULL
    );
    CREATE INDEX terminals_workspace ON terminals(workspace, position);
    CREATE UNIQUE INDEX terminals_session ON terminals(session) WHERE session IS NOT NULL;

    CREATE TABLE scrollback (
        terminal   INTEGER PRIMARY KEY REFERENCES terminals(id) ON DELETE CASCADE,
        taken_at   INTEGER NOT NULL,
        cols       INTEGER NOT NULL,
        rows       INTEGER NOT NULL,
        raw_len    INTEGER NOT NULL,
        data       BLOB NOT NULL
    );

    CREATE TABLE notes (
        id         INTEGER PRIMARY KEY,
        workspace  INTEGER NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
        terminal   INTEGER REFERENCES terminals(id) ON DELETE SET NULL,
        body       TEXT NOT NULL,
        created_at INTEGER NOT NULL,
        updated_at INTEGER NOT NULL
    );
    CREATE INDEX notes_workspace ON notes(workspace, created_at);
    ",
    // 2：終端裡的代理（daemon 重啟後用 `claude --resume` 之類接回）。
    "
    ALTER TABLE terminals ADD COLUMN agent TEXT;
    ALTER TABLE terminals ADD COLUMN agent_session TEXT;
    ALTER TABLE terminals ADD COLUMN agent_cwd TEXT;
    ",
    // 3：交接單（內容是 JSON，格式由 plume-handoff 決定；這裡只管存取）。
    "
    CREATE TABLE handoffs (
        id         INTEGER PRIMARY KEY,
        workspace  INTEGER NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
        state      TEXT NOT NULL,
        body       TEXT NOT NULL,
        created_at INTEGER NOT NULL,
        updated_at INTEGER NOT NULL
    );
    CREATE INDEX handoffs_workspace ON handoffs(workspace, id);
    ",
    // 4：並行執行（內容是 JSON，格式由 plume-handoff 決定）。
    "
    CREATE TABLE runs (
        id         INTEGER PRIMARY KEY,
        workspace  INTEGER NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
        body       TEXT NOT NULL,
        created_at INTEGER NOT NULL,
        updated_at INTEGER NOT NULL
    );
    CREATE INDEX runs_workspace ON runs(workspace, id);
    ",
    // 5：和代理做過的對話（終端關了也留著，之後用代理自己的會話 ID 接回去）。
    "
    CREATE TABLE past_agents (
        id         INTEGER PRIMARY KEY,
        agent      TEXT NOT NULL,
        session    TEXT NOT NULL,
        cwd        TEXT,
        branch     TEXT,
        title      TEXT NOT NULL DEFAULT '',
        message    TEXT,
        updated_at INTEGER NOT NULL,
        UNIQUE (agent, session)
    );
    CREATE INDEX past_agents_updated ON past_agents(updated_at);
    ",
    // 6：開終端時指定的環境變數（重新開始時照樣帶上）。
    "
    ALTER TABLE terminals ADD COLUMN env TEXT NOT NULL DEFAULT '[]';
    ",
];

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Workspace {
    pub id: i64,
    pub name: String,
    pub root: Option<PathBuf>,
    /// GUI 的佈局（JSON，由 GUI 決定格式）。
    pub layout: Option<String>,
}

/// 終端的狀態。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TerminalState {
    Running,
    Exited(i32),
    /// daemon 重啟前還在跑：程式已經不在了，畫面與回滾還在，可以在原來的目錄重新開始。
    Pending,
}

/// 開一個新終端時記下的東西。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NewTerminal {
    pub session: Option<u64>,
    /// None：登入 shell。
    pub program: Option<String>,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    pub cwd: Option<PathBuf>,
    pub cols: u16,
    pub rows: u16,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Terminal {
    pub id: i64,
    pub workspace: i64,
    pub position: i64,
    pub session: Option<u64>,
    pub title: String,
    pub program: Option<String>,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    pub cwd: Option<PathBuf>,
    pub cols: u16,
    pub rows: u16,
    pub state: TerminalState,
    /// 終端裡最後一個還沒結束的代理（正常結束或離開時清掉）。
    pub agent: Option<AgentRecord>,
    pub created_at: i64,
    pub updated_at: i64,
}

/// 終端裡的代理：名字、它自己的會話 ID、工作目錄。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentRecord {
    pub name: String,
    pub session: String,
    pub cwd: Option<PathBuf>,
}

/// 和代理做過的一段對話：每做完一輪更新一次。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PastAgent {
    pub agent: AgentRecord,
    pub branch: Option<String>,
    /// 終端當時的標題（代理自己寫的摘要；可能是空的）。
    pub title: String,
    /// 代理最後說的話。
    pub message: Option<String>,
    /// 最後一輪做完的時刻（Unix 秒）。
    pub updated_at: i64,
}

/// 還原用的回滾快照（`VtEngine::snapshot` 的位元組）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scrollback {
    pub taken_at: i64,
    pub cols: u16,
    pub rows: u16,
    pub vt: Vec<u8>,
}

/// 存了多少：原始大小與壓縮後大小。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Saved {
    pub raw: usize,
    pub stored: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    pub id: i64,
    pub workspace: i64,
    pub terminal: Option<i64>,
    pub body: String,
    pub created_at: i64,
    pub updated_at: i64,
}

pub struct Store {
    conn: Connection,
}

impl Store {
    /// 開啟（或建立）資料庫，必要時升級資料表。
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(dir) = path.parent() {
            create_private_dir(dir)?;
        }
        create_private_file(path)?;
        let conn = Connection::open(path)
            .with_context(|| plume_i18n::t!("ipc-cant-open", path = path.display().to_string()))?;
        Self::init(conn)
    }

    /// 測試用：資料庫最多長到這麼多頁（每頁 4 KB），再寫就和磁碟滿了一樣失敗（SQLITE_FULL）。
    #[doc(hidden)]
    pub fn limit_pages(&self, pages: u32) -> Result<()> {
        self.conn.pragma_update(None, "max_page_count", pages)?;
        Ok(())
    }

    /// 測試用：只在記憶體裡。
    pub fn open_in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Self> {
        // WAL：寫入時讀者不會被擋；NORMAL 在 WAL 下只有斷電可能丟掉最後一筆交易，不會損壞。
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.pragma_update(None, "foreign_keys", true)?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        let mut store = Self { conn };
        store.migrate()?;
        Ok(store)
    }

    fn migrate(&mut self) -> Result<()> {
        let version: i64 = self
            .conn
            .pragma_query_value(None, "user_version", |r| r.get(0))?;
        if version > SCHEMA {
            bail!(plume_i18n::t!(
                "store-newer",
                version = version,
                schema = SCHEMA
            ));
        }
        for (i, sql) in MIGRATIONS.iter().enumerate().skip(version as usize) {
            let tx = self.conn.transaction()?;
            tx.execute_batch(sql)
                .with_context(|| format!("升級資料表到第 {} 版失敗", i + 1))?;
            tx.pragma_update(None, "user_version", (i + 1) as i64)?;
            tx.commit()?;
        }
        Ok(())
    }

    pub fn schema_version(&self) -> Result<i64> {
        Ok(self
            .conn
            .pragma_query_value(None, "user_version", |r| r.get(0))?)
    }

    // ── 工作區 ────────────────────────────────────────────

    /// 以根目錄找工作區，沒有就建立。`root` 為 None 時每次都建立新的。
    pub fn ensure_workspace(&self, name: &str, root: Option<&Path>) -> Result<i64> {
        let root_s = root.map(|r| r.to_string_lossy().into_owned());
        if let Some(r) = &root_s
            && let Some(id) = self
                .conn
                .query_row(
                    "SELECT id FROM workspaces WHERE root = ?1",
                    params![r],
                    |row| row.get(0),
                )
                .optional()?
        {
            return Ok(id);
        }
        let t = now();
        self.conn.execute(
            "INSERT INTO workspaces (name, root, created_at, updated_at) VALUES (?1, ?2, ?3, ?3)",
            params![name, root_s, t],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    /// 第一個工作區；一個都沒有就建立「Plume」。M4 之前 daemon 只用這一個。
    pub fn default_workspace(&self) -> Result<i64> {
        if let Some(id) = self
            .conn
            .query_row("SELECT id FROM workspaces ORDER BY id LIMIT 1", [], |r| {
                r.get(0)
            })
            .optional()?
        {
            return Ok(id);
        }
        self.ensure_workspace("Plume", None)
    }

    pub fn workspace(&self, id: i64) -> Result<Option<Workspace>> {
        Ok(self.workspaces()?.into_iter().find(|w| w.id == id))
    }

    pub fn workspaces(&self) -> Result<Vec<Workspace>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, name, root, layout FROM workspaces ORDER BY id")?;
        let rows = stmt.query_map([], |r| {
            Ok(Workspace {
                id: r.get(0)?,
                name: r.get(1)?,
                root: r.get::<_, Option<String>>(2)?.map(PathBuf::from),
                layout: r.get(3)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn set_layout(&self, workspace: i64, layout: &str) -> Result<()> {
        self.touch(
            "UPDATE workspaces SET layout = ?2, updated_at = ?3 WHERE id = ?1",
            params![workspace, layout, now()],
        )
    }

    pub fn rename_workspace(&self, workspace: i64, name: &str) -> Result<()> {
        self.touch(
            "UPDATE workspaces SET name = ?2, updated_at = ?3 WHERE id = ?1",
            params![workspace, name, now()],
        )
    }

    /// 刪掉工作區與它的終端、回滾、筆記。
    pub fn remove_workspace(&self, workspace: i64) -> Result<()> {
        self.conn
            .execute("DELETE FROM workspaces WHERE id = ?1", params![workspace])?;
        Ok(())
    }

    // ── 終端 ──────────────────────────────────────────────

    /// 新終端排在工作區的最後。
    pub fn add_terminal(&self, workspace: i64, t: &NewTerminal) -> Result<i64> {
        let now = now();
        let args = serde_json::to_string(&t.args)?;
        let env = serde_json::to_string(&t.env)?;
        self.conn.execute(
            "INSERT INTO terminals
                (workspace, position, session, program, args, cwd, cols, rows, state, created_at, updated_at, env)
             VALUES (?1,
                (SELECT COALESCE(MAX(position) + 1, 0) FROM terminals WHERE workspace = ?1),
                ?2, ?3, ?4, ?5, ?6, ?7, 'running', ?8, ?8, ?9)",
            params![
                workspace,
                t.session.map(|s| s as i64),
                t.program,
                args,
                t.cwd.as_ref().map(|c| c.to_string_lossy().into_owned()),
                t.cols,
                t.rows,
                now,
                env
            ],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    /// 某個工作區（None：全部）的終端，依工作區與位置排序。
    pub fn terminals(&self, workspace: Option<i64>) -> Result<Vec<Terminal>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, workspace, position, session, title, program, args, cwd, cols, rows,
                    state, exit_code, created_at, updated_at, agent, agent_session, agent_cwd, env
             FROM terminals
             WHERE ?1 IS NULL OR workspace = ?1
             ORDER BY workspace, position, id",
        )?;
        let rows = stmt.query_map(params![workspace], terminal_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn terminal(&self, id: i64) -> Result<Option<Terminal>> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, workspace, position, session, title, program, args, cwd, cols, rows,
                        state, exit_code, created_at, updated_at, agent, agent_session, agent_cwd, env
                 FROM terminals WHERE id = ?1",
                params![id],
                terminal_row,
            )
            .optional()?)
    }

    /// 這一次 daemon 的會話 ID 對應的終端。
    pub fn terminal_for_session(&self, session: u64) -> Result<Option<i64>> {
        Ok(self
            .conn
            .query_row(
                "SELECT id FROM terminals WHERE session = ?1",
                params![session as i64],
                |r| r.get(0),
            )
            .optional()?)
    }

    /// 記下（或清掉）終端裡的代理。
    pub fn set_agent(&self, id: i64, agent: Option<&AgentRecord>) -> Result<()> {
        self.touch(
            "UPDATE terminals SET agent = ?2, agent_session = ?3, agent_cwd = ?4, updated_at = ?5
             WHERE id = ?1",
            params![
                id,
                agent.map(|a| a.name.as_str()),
                agent.map(|a| a.session.as_str()),
                agent
                    .and_then(|a| a.cwd.as_ref())
                    .map(|c| c.to_string_lossy().into_owned()),
                now()
            ],
        )
    }

    pub fn set_session(&self, id: i64, session: Option<u64>) -> Result<()> {
        self.touch(
            "UPDATE terminals SET session = ?2, updated_at = ?3 WHERE id = ?1",
            params![id, session.map(|s| s as i64), now()],
        )
    }

    pub fn set_title(&self, id: i64, title: &str) -> Result<()> {
        self.touch(
            "UPDATE terminals SET title = ?2, updated_at = ?3 WHERE id = ?1 AND title != ?2",
            params![id, title, now()],
        )
    }

    pub fn set_size(&self, id: i64, cols: u16, rows: u16) -> Result<()> {
        self.touch(
            "UPDATE terminals SET cols = ?2, rows = ?3, updated_at = ?4 WHERE id = ?1",
            params![id, cols, rows, now()],
        )
    }

    pub fn set_state(&self, id: i64, state: TerminalState) -> Result<()> {
        let (s, code) = state_columns(state);
        self.touch(
            "UPDATE terminals SET state = ?2, exit_code = ?3, updated_at = ?4 WHERE id = ?1",
            params![id, s, code, now()],
        )
    }

    /// 把終端搬到工作區裡的第 `position` 個（其他的依序往後）。
    pub fn move_terminal(&self, id: i64, position: i64) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        let workspace: i64 = tx.query_row(
            "SELECT workspace FROM terminals WHERE id = ?1",
            params![id],
            |r| r.get(0),
        )?;
        let mut ids: Vec<i64> = tx
            .prepare(
                "SELECT id FROM terminals WHERE workspace = ?1 AND id != ?2 ORDER BY position, id",
            )?
            .query_map(params![workspace, id], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        let at = (position.max(0) as usize).min(ids.len());
        ids.insert(at, id);
        for (i, t) in ids.iter().enumerate() {
            tx.execute(
                "UPDATE terminals SET position = ?2 WHERE id = ?1",
                params![t, i as i64],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// 刪掉終端與它的回滾；筆記留著（不再連到終端）。
    pub fn remove_terminal(&self, id: i64) -> Result<()> {
        self.conn
            .execute("DELETE FROM terminals WHERE id = ?1", params![id])?;
        Ok(())
    }

    /// daemon 啟動時：上一次還在跑的終端標為「待續」。會話 ID 留著：還原時用同一個，
    /// 交接單、並行執行、佈局裡記的才不會指到別的終端。回傳標為待續的數目。
    pub fn mark_running_as_pending(&self) -> Result<usize> {
        Ok(self.conn.execute(
            "UPDATE terminals SET state = 'pending', exit_code = NULL, updated_at = ?1
             WHERE state = 'running'",
            params![now()],
        )?)
    }

    // ── 回滾 ──────────────────────────────────────────────

    /// 存一份回滾快照（取代上一份）。
    pub fn save_scrollback(&self, terminal: i64, cols: u16, rows: u16, vt: &[u8]) -> Result<Saved> {
        let data = compress(vt)?;
        self.conn.execute(
            "INSERT INTO scrollback (terminal, taken_at, cols, rows, raw_len, data)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(terminal) DO UPDATE SET
                taken_at = excluded.taken_at, cols = excluded.cols, rows = excluded.rows,
                raw_len = excluded.raw_len, data = excluded.data",
            params![terminal, now(), cols, rows, vt.len() as i64, data],
        )?;
        Ok(Saved {
            raw: vt.len(),
            stored: data.len(),
        })
    }

    pub fn load_scrollback(&self, terminal: i64) -> Result<Option<Scrollback>> {
        let row = self
            .conn
            .query_row(
                "SELECT taken_at, cols, rows, raw_len, data FROM scrollback WHERE terminal = ?1",
                params![terminal],
                |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, u16>(1)?,
                        r.get::<_, u16>(2)?,
                        r.get::<_, i64>(3)?,
                        r.get::<_, Vec<u8>>(4)?,
                    ))
                },
            )
            .optional()?;
        let Some((taken_at, cols, rows, raw_len, data)) = row else {
            return Ok(None);
        };
        let vt = decompress(&data, raw_len)
            .with_context(|| format!("終端 {terminal} 的回滾快照壞了"))?;
        Ok(Some(Scrollback {
            taken_at,
            cols,
            rows,
            vt,
        }))
    }

    /// 所有回滾快照壓縮後的總大小（位元組）。
    pub fn scrollback_bytes(&self) -> Result<i64> {
        Ok(self.conn.query_row(
            "SELECT COALESCE(SUM(LENGTH(data)), 0) FROM scrollback",
            [],
            |r| r.get(0),
        )?)
    }

    // ── 筆記 ──────────────────────────────────────────────

    pub fn add_note(&self, workspace: i64, terminal: Option<i64>, body: &str) -> Result<i64> {
        let t = now();
        self.conn.execute(
            "INSERT INTO notes (workspace, terminal, body, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?4)",
            params![workspace, terminal, body, t],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn notes(&self, workspace: i64) -> Result<Vec<Note>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, workspace, terminal, body, created_at, updated_at
             FROM notes WHERE workspace = ?1 ORDER BY created_at, id",
        )?;
        let rows = stmt.query_map(params![workspace], |r| {
            Ok(Note {
                id: r.get(0)?,
                workspace: r.get(1)?,
                terminal: r.get(2)?,
                body: r.get(3)?,
                created_at: r.get(4)?,
                updated_at: r.get(5)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn update_note(&self, id: i64, body: &str) -> Result<()> {
        self.touch(
            "UPDATE notes SET body = ?2, updated_at = ?3 WHERE id = ?1",
            params![id, body, now()],
        )
    }

    pub fn remove_note(&self, id: i64) -> Result<()> {
        self.conn
            .execute("DELETE FROM notes WHERE id = ?1", params![id])?;
        Ok(())
    }

    // ── 交接 ──────────────────────────────────────────────

    /// 存一張交接單（ID 由呼叫者決定；已經有就覆寫）。
    pub fn save_handoff(&self, workspace: i64, id: i64, state: &str, body: &str) -> Result<()> {
        let t = now();
        self.conn.execute(
            "INSERT INTO handoffs (id, workspace, state, body, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?5)
             ON CONFLICT(id) DO UPDATE SET state = ?3, body = ?4, updated_at = ?5",
            params![id, workspace, state, body, t],
        )?;
        Ok(())
    }

    /// 這個工作區的交接單（ID, JSON），依 ID 排序。
    pub fn handoffs(&self, workspace: i64) -> Result<Vec<(i64, String)>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, body FROM handoffs WHERE workspace = ?1 ORDER BY id")?;
        let rows = stmt.query_map(params![workspace], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// 用過的最大交接 ID（所有工作區；新的從它加一開始）。
    pub fn last_handoff_id(&self) -> Result<i64> {
        Ok(self
            .conn
            .query_row("SELECT COALESCE(MAX(id), 0) FROM handoffs", [], |r| {
                r.get(0)
            })?)
    }

    // ── 並行執行 ──────────────────────────────────────────

    /// 存一次並行執行（ID 由呼叫者決定；已經有就覆寫）。
    pub fn save_run(&self, workspace: i64, id: i64, body: &str) -> Result<()> {
        let t = now();
        self.conn.execute(
            "INSERT INTO runs (id, workspace, body, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?4)
             ON CONFLICT(id) DO UPDATE SET body = ?3, updated_at = ?4",
            params![id, workspace, body, t],
        )?;
        Ok(())
    }

    /// 這個工作區的並行執行（ID, JSON），依 ID 排序。
    pub fn runs(&self, workspace: i64) -> Result<Vec<(i64, String)>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, body FROM runs WHERE workspace = ?1 ORDER BY id")?;
        let rows = stmt.query_map(params![workspace], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn last_run_id(&self) -> Result<i64> {
        Ok(self
            .conn
            .query_row("SELECT COALESCE(MAX(id), 0) FROM runs", [], |r| r.get(0))?)
    }

    // ── 做過的對話 ────────────────────────────────────────

    /// 記下一段對話做完了一輪（同一段只留一筆）；時間由呼叫者給。
    pub fn remember_past(&self, p: &PastAgent) -> Result<()> {
        self.conn.execute(
            "INSERT INTO past_agents (agent, session, cwd, branch, title, message, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(agent, session) DO UPDATE SET
                 cwd = COALESCE(?3, cwd), branch = COALESCE(?4, branch),
                 title = CASE WHEN ?5 = '' THEN title ELSE ?5 END,
                 message = COALESCE(?6, message), updated_at = ?7",
            params![
                p.agent.name,
                p.agent.session,
                p.agent
                    .cwd
                    .as_ref()
                    .map(|c| c.to_string_lossy().into_owned()),
                p.branch,
                p.title,
                p.message,
                p.updated_at,
            ],
        )?;
        self.conn.execute(
            "DELETE FROM past_agents WHERE id NOT IN
                 (SELECT id FROM past_agents ORDER BY updated_at DESC, id DESC LIMIT ?1)",
            params![MAX_PAST],
        )?;
        Ok(())
    }

    /// 忘掉一段對話（代理自己的紀錄不動）。
    pub fn forget_past(&self, agent: &str, session: &str) -> Result<()> {
        self.touch(
            "DELETE FROM past_agents WHERE agent = ?1 AND session = ?2",
            params![agent, session],
        )
    }

    /// 做過的對話，最近的在前。
    pub fn past(&self) -> Result<Vec<PastAgent>> {
        let mut stmt = self.conn.prepare(
            "SELECT agent, session, cwd, branch, title, message, updated_at
             FROM past_agents ORDER BY updated_at DESC, id DESC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(PastAgent {
                agent: AgentRecord {
                    name: r.get(0)?,
                    session: r.get(1)?,
                    cwd: r.get::<_, Option<String>>(2)?.map(PathBuf::from),
                },
                branch: r.get(3)?,
                title: r.get(4)?,
                message: r.get(5)?,
                updated_at: r.get(6)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// 執行一個 UPDATE；目標不存在不算錯（例如終端剛被刪掉）。
    fn touch(&self, sql: &str, p: impl rusqlite::Params) -> Result<()> {
        self.conn.execute(sql, p)?;
        Ok(())
    }
}

fn state_columns(s: TerminalState) -> (&'static str, Option<i32>) {
    match s {
        TerminalState::Running => ("running", None),
        TerminalState::Exited(c) => ("exited", Some(c)),
        TerminalState::Pending => ("pending", None),
    }
}

fn terminal_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Terminal> {
    let state: String = r.get(10)?;
    let code: Option<i32> = r.get(11)?;
    let state = match (state.as_str(), code) {
        ("exited", c) => TerminalState::Exited(c.unwrap_or(0)),
        ("pending", _) => TerminalState::Pending,
        _ => TerminalState::Running,
    };
    let args: String = r.get(6)?;
    let env: String = r.get(17)?;
    Ok(Terminal {
        id: r.get(0)?,
        workspace: r.get(1)?,
        position: r.get(2)?,
        session: r.get::<_, Option<i64>>(3)?.map(|s| s as u64),
        title: r.get(4)?,
        program: r.get(5)?,
        args: serde_json::from_str(&args).unwrap_or_default(),
        env: serde_json::from_str(&env).unwrap_or_default(),
        cwd: r.get::<_, Option<String>>(7)?.map(PathBuf::from),
        cols: r.get(8)?,
        rows: r.get(9)?,
        state,
        agent: match (
            r.get::<_, Option<String>>(14)?,
            r.get::<_, Option<String>>(15)?,
        ) {
            (Some(name), Some(session)) => Some(AgentRecord {
                name,
                session,
                cwd: r.get::<_, Option<String>>(16)?.map(PathBuf::from),
            }),
            _ => None,
        },
        created_at: r.get(12)?,
        updated_at: r.get(13)?,
    })
}

pub fn compress(raw: &[u8]) -> Result<Vec<u8>> {
    Ok(zstd::bulk::compress(raw, ZSTD_LEVEL)?)
}

pub fn decompress(data: &[u8], raw_len: i64) -> Result<Vec<u8>> {
    let len = usize::try_from(raw_len).unwrap_or(usize::MAX);
    if len > MAX_SNAPSHOT {
        bail!("快照太大（{raw_len} 位元組）");
    }
    let out = zstd::bulk::decompress(data, len)?;
    if out.len() != len {
        bail!("快照長度不符：{} ≠ {len}", out.len());
    }
    Ok(out)
}

#[cfg(unix)]
fn create_private_dir(dir: &Path) -> Result<()> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    if !dir.exists() {
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)
            .with_context(|| format!("無法建立 {}", dir.display()))?;
    }
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    Ok(())
}

#[cfg(not(unix))]
fn create_private_dir(dir: &Path) -> Result<()> {
    std::fs::create_dir_all(dir).with_context(|| format!("無法建立 {}", dir.display()))
}

/// 先用 0600 建好檔案，SQLite 才不會用 umask 的預設權限建立它。
#[cfg(unix)]
fn create_private_file(path: &Path) -> Result<()> {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(path)
        .with_context(|| format!("無法建立 {}", path.display()))?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    Ok(())
}

#[cfg(not(unix))]
fn create_private_file(_: &Path) -> Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("pst{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    fn shell(cols: u16) -> NewTerminal {
        NewTerminal {
            cols,
            rows: 24,
            ..Default::default()
        }
    }

    #[test]
    fn a_default_workspace_is_created_once() {
        let s = Store::open_in_memory().unwrap();
        let w = s.default_workspace().unwrap();
        assert_eq!(s.default_workspace().unwrap(), w);
        assert_eq!(s.workspace(w).unwrap().unwrap().name, "Plume");
        assert_eq!(s.workspace(w + 1).unwrap(), None);
    }

    #[test]
    fn workspaces_are_found_by_root() {
        let s = Store::open_in_memory().unwrap();
        let a = s
            .ensure_workspace("Plume", Some(Path::new("/src/plume")))
            .unwrap();
        assert_eq!(
            s.ensure_workspace("other name", Some(Path::new("/src/plume")))
                .unwrap(),
            a
        );
        assert_eq!(s.default_workspace().unwrap(), a);
        let b = s.ensure_workspace("scratch", None).unwrap();
        let c = s.ensure_workspace("scratch", None).unwrap();
        assert!(a != b && b != c);
        s.set_layout(a, r#"{"kind":"grid"}"#).unwrap();
        s.rename_workspace(a, "Plume 2").unwrap();
        let w = &s.workspaces().unwrap()[0];
        assert_eq!(
            (w.name.as_str(), w.layout.as_deref()),
            ("Plume 2", Some(r#"{"kind":"grid"}"#))
        );
    }

    #[test]
    fn terminals_keep_their_order_and_state() {
        let s = Store::open_in_memory().unwrap();
        let w = s.ensure_workspace("w", None).unwrap();
        let a = s
            .add_terminal(
                w,
                &NewTerminal {
                    session: Some(7),
                    program: Some("cargo".into()),
                    args: vec!["test".into(), "--workspace".into()],
                    env: vec![("RUST_LOG".into(), "debug".into())],
                    cwd: Some("/src/plume".into()),
                    cols: 120,
                    rows: 40,
                },
            )
            .unwrap();
        let b = s.add_terminal(w, &shell(80)).unwrap();
        let c = s.add_terminal(w, &shell(90)).unwrap();
        assert_eq!(s.terminal_for_session(7).unwrap(), Some(a));

        let t = s.terminal(a).unwrap().unwrap();
        assert_eq!(t.args, ["test", "--workspace"]);
        assert_eq!(t.cwd.as_deref(), Some(Path::new("/src/plume")));
        assert_eq!((t.cols, t.rows, t.state), (120, 40, TerminalState::Running));

        s.set_title(a, "cargo test").unwrap();
        s.set_size(a, 100, 30).unwrap();
        s.set_state(b, TerminalState::Exited(3)).unwrap();
        s.move_terminal(c, 0).unwrap();
        let order: Vec<i64> = s.terminals(Some(w)).unwrap().iter().map(|t| t.id).collect();
        assert_eq!(order, [c, a, b]);
        let all = s.terminals(None).unwrap();
        assert_eq!(all[1].title, "cargo test");
        assert_eq!((all[1].cols, all[1].rows), (100, 30));
        assert_eq!(all[2].state, TerminalState::Exited(3));

        // daemon 重啟：還在跑的變成待續；會話 ID 留著，還原時用同一個。
        let ids: Vec<_> = s
            .terminals(None)
            .unwrap()
            .iter()
            .map(|t| t.session)
            .collect();
        assert_eq!(s.mark_running_as_pending().unwrap(), 2);
        let all = s.terminals(None).unwrap();
        assert_eq!(
            all.iter().map(|t| t.state).collect::<Vec<_>>(),
            [
                TerminalState::Pending,
                TerminalState::Pending,
                TerminalState::Exited(3)
            ]
        );
        assert_eq!(all.iter().map(|t| t.session).collect::<Vec<_>>(), ids);
    }

    #[test]
    fn scrollback_round_trips_compressed() {
        let s = Store::open_in_memory().unwrap();
        let w = s.ensure_workspace("w", None).unwrap();
        let t = s.add_terminal(w, &shell(80)).unwrap();
        assert_eq!(s.load_scrollback(t).unwrap(), None);

        let mut vt = Vec::new();
        for i in 0..10_000 {
            vt.extend_from_slice(
                format!("\x1b[32mline {i:05}\x1b[0m  some build output\r\n").as_bytes(),
            );
        }
        let saved = s.save_scrollback(t, 80, 24, &vt).unwrap();
        assert_eq!(saved.raw, vt.len());
        assert!(saved.stored * 5 < saved.raw, "{saved:?}");
        let back = s.load_scrollback(t).unwrap().unwrap();
        assert_eq!((back.cols, back.rows), (80, 24));
        assert_eq!(back.vt, vt);

        // 取代上一份。
        s.save_scrollback(t, 100, 30, b"short").unwrap();
        assert_eq!(s.load_scrollback(t).unwrap().unwrap().vt, b"short");
        assert_eq!(
            s.scrollback_bytes().unwrap(),
            compress(b"short").unwrap().len() as i64
        );

        // 刪掉終端，回滾跟著刪掉。
        s.remove_terminal(t).unwrap();
        assert_eq!(s.scrollback_bytes().unwrap(), 0);
    }

    #[test]
    fn corrupt_snapshots_are_refused() {
        assert!(decompress(b"not zstd", 10).is_err());
        let good = compress(b"hello").unwrap();
        assert!(decompress(&good, 4).is_err());
        assert!(decompress(&good, (MAX_SNAPSHOT + 1) as i64).is_err());
        assert_eq!(decompress(&good, 5).unwrap(), b"hello");
    }

    #[test]
    fn notes_outlive_their_terminal_but_not_their_workspace() {
        let s = Store::open_in_memory().unwrap();
        let w = s.ensure_workspace("w", None).unwrap();
        let t = s.add_terminal(w, &shell(80)).unwrap();
        let n = s.add_note(w, Some(t), "記得看 flaky 測試").unwrap();
        s.add_note(w, None, "第二則").unwrap();
        s.update_note(n, "記得看 flaky 測試（已修）").unwrap();
        s.remove_terminal(t).unwrap();
        let notes = s.notes(w).unwrap();
        assert_eq!(notes.len(), 2);
        assert_eq!(notes[0].body, "記得看 flaky 測試（已修）");
        assert_eq!(notes[0].terminal, None);
        s.remove_note(notes[1].id).unwrap();
        assert_eq!(s.notes(w).unwrap().len(), 1);
        s.remove_workspace(w).unwrap();
        assert!(s.notes(w).unwrap().is_empty());
    }

    #[test]
    fn persists_on_disk_privately_and_reopens() {
        let dir = temp("disk");
        let path = dir.join("nested/plume.db");
        let t;
        {
            let s = Store::open(&path).unwrap();
            let w = s.ensure_workspace("w", Some(Path::new("/src/a"))).unwrap();
            t = s.add_terminal(w, &shell(80)).unwrap();
            s.save_scrollback(t, 80, 24, b"\x1b[1mhello\x1b[0m")
                .unwrap();
        }
        let s = Store::open(&path).unwrap();
        assert_eq!(s.schema_version().unwrap(), SCHEMA);
        assert_eq!(s.terminals(None).unwrap().len(), 1);
        assert_eq!(
            s.load_scrollback(t).unwrap().unwrap().vt,
            b"\x1b[1mhello\x1b[0m"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(path.parent().unwrap()), 0o700);
            assert_eq!(mode(&path), 0o600);
            let wal = path.with_extension("db-wal");
            if wal.exists() {
                assert_eq!(mode(&wal), 0o600);
            }
        }
        drop(s);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn refuses_a_newer_schema() {
        let dir = temp("newer");
        let path = dir.join("plume.db");
        {
            let s = Store::open(&path).unwrap();
            s.conn
                .pragma_update(None, "user_version", SCHEMA + 1)
                .unwrap();
        }
        let err = Store::open(&path).err().unwrap().to_string();
        assert!(err.contains("比這個 Plume"), "{err}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn agents_are_remembered_and_old_databases_upgrade() {
        // 第 1 版的資料庫（沒有代理欄位）升級後，舊的終端還在、可以記下代理。
        let dir = std::env::temp_dir().join(format!("plume-store-v1-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("plume.db");
        let _ = std::fs::remove_file(&path);
        {
            let c = Connection::open(&path).unwrap();
            c.execute_batch(MIGRATIONS[0]).unwrap();
            c.pragma_update(None, "user_version", 1).unwrap();
            c.execute(
                "INSERT INTO workspaces (name, created_at, updated_at) VALUES ('w', 0, 0)",
                [],
            )
            .unwrap();
            c.execute(
                "INSERT INTO terminals (workspace, position, cols, rows, state, created_at, updated_at)
                 VALUES (1, 0, 80, 24, 'running', 0, 0)",
                [],
            )
            .unwrap();
        }
        let s = Store::open(&path).unwrap();
        assert_eq!(s.schema_version().unwrap(), SCHEMA);
        let t = s.terminals(None).unwrap();
        assert_eq!((t.len(), t[0].agent.clone()), (1, None));
        let rec = AgentRecord {
            name: "claude".into(),
            session: "0b9f-uuid".into(),
            cwd: Some("/src/app".into()),
        };
        s.set_agent(t[0].id, Some(&rec)).unwrap();
        assert_eq!(s.terminal(t[0].id).unwrap().unwrap().agent, Some(rec));
        s.set_agent(t[0].id, None).unwrap();
        assert_eq!(s.terminal(t[0].id).unwrap().unwrap().agent, None);
        drop(s);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn handoffs_are_kept_per_workspace() {
        let s = Store::open_in_memory().unwrap();
        let w = s.ensure_workspace("w", None).unwrap();
        let v = s.ensure_workspace("v", Some(Path::new("/v"))).unwrap();
        assert_eq!(s.last_handoff_id().unwrap(), 0);
        s.save_handoff(w, 1, "queued", r#"{"id":1}"#).unwrap();
        s.save_handoff(v, 2, "draft", r#"{"id":2}"#).unwrap();
        s.save_handoff(w, 1, "done", r#"{"id":1,"x":true}"#)
            .unwrap();
        assert_eq!(
            s.handoffs(w).unwrap(),
            [(1, r#"{"id":1,"x":true}"#.to_string())]
        );
        assert_eq!(s.last_handoff_id().unwrap(), 2);
        s.remove_workspace(v).unwrap();
        assert!(s.handoffs(v).unwrap().is_empty());
    }

    #[test]
    fn runs_are_kept_per_workspace() {
        let s = Store::open_in_memory().unwrap();
        let w = s.ensure_workspace("w", None).unwrap();
        assert_eq!(s.last_run_id().unwrap(), 0);
        s.save_run(w, 3, r#"{"id":3}"#).unwrap();
        s.save_run(w, 3, r#"{"id":3,"adopted":1}"#).unwrap();
        assert_eq!(
            s.runs(w).unwrap(),
            [(3, r#"{"id":3,"adopted":1}"#.to_string())]
        );
        assert_eq!(s.last_run_id().unwrap(), 3);
        s.remove_workspace(w).unwrap();
        assert!(s.runs(w).unwrap().is_empty());
    }
    #[test]
    fn past_conversations_keep_one_row_each_newest_first() {
        let s = Store::open_in_memory().unwrap();
        let p = |session: &str, title: &str, message: Option<&str>, at: i64| PastAgent {
            agent: AgentRecord {
                name: "claude".into(),
                session: session.into(),
                cwd: Some("/w".into()),
            },
            branch: Some("main".into()),
            title: title.into(),
            message: message.map(String::from),
            updated_at: at,
        };
        s.remember_past(&p("a", "修登入", Some("第一輪"), 10))
            .unwrap();
        s.remember_past(&p("b", "查快取", None, 20)).unwrap();
        // 再做一輪：同一筆，標題空的不蓋掉原來的。
        s.remember_past(&p("a", "", Some("第二輪"), 30)).unwrap();
        assert_eq!(
            s.past().unwrap(),
            [
                p("a", "修登入", Some("第二輪"), 30),
                p("b", "查快取", None, 20)
            ]
        );
        s.forget_past("claude", "b").unwrap();
        assert_eq!(s.past().unwrap().len(), 1);
        for i in 0..MAX_PAST + 5 {
            s.remember_past(&p(&format!("n{i}"), "", None, 100 + i))
                .unwrap();
        }
        let all = s.past().unwrap();
        assert_eq!(all.len() as i64, MAX_PAST);
        assert!(all.iter().all(|x| x.updated_at > 100));
    }
}
