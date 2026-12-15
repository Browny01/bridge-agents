//! The journal: an append-only event log in SQLite plus a content-addressed blob store.
//!
//! Every durable step is written here before any client sees it ("commit before show").
//! Clients replay from a sequence number after reconnecting. Streaming text is broadcast
//! as ephemeral events (seq 0) and is not stored; the finished message is.

use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tokio::sync::broadcast;

#[derive(Serialize, Clone, Debug)]
pub struct Event {
    pub seq: i64,
    pub session: String,
    pub kind: String,
    pub data: Value,
    pub at: i64,
}

#[derive(Serialize, Clone, Debug)]
pub struct Agent {
    pub id: String,
    pub name: String,
    pub model: String,
    pub workspace: String,
    pub persona: String,
    /// Client-owned presentation data (colour, shape, description).
    pub meta: Value,
}

#[derive(Serialize, Clone, Debug)]
pub struct Session {
    pub id: String,
    pub agent: String,
    pub title: String,
    pub created: i64,
    pub updated: i64,
    pub fold_seq: i64,
}

/// Model calls on one UTC day for one `provider/model` reference.
#[derive(Debug, Clone, Serialize)]
pub struct DayUsage {
    pub day: i64,
    pub model: String,
    pub calls: u64,
    pub input: u64,
    pub cached: u64,
    pub output: u64,
    pub cost: f64,
}

pub struct Journal {
    conn: Mutex<Connection>,
    blobs: PathBuf,
    tx: broadcast::Sender<Event>,
}

pub fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

const SCHEMA: &str = r#"
PRAGMA journal_mode = WAL;
PRAGMA synchronous = NORMAL;
CREATE TABLE IF NOT EXISTS events (
  seq INTEGER PRIMARY KEY AUTOINCREMENT,
  session TEXT NOT NULL,
  kind TEXT NOT NULL,
  data TEXT NOT NULL,
  at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS events_session ON events(session, seq);
CREATE INDEX IF NOT EXISTS events_kind ON events(session, kind, seq);
CREATE INDEX IF NOT EXISTS events_spend ON events(at) WHERE kind IN ('assistant.message', 'llm.call');
CREATE TABLE IF NOT EXISTS agents (
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  model TEXT NOT NULL,
  workspace TEXT NOT NULL,
  persona TEXT NOT NULL DEFAULT '',
  meta TEXT NOT NULL DEFAULT '{}'
);
CREATE TABLE IF NOT EXISTS sessions (
  id TEXT PRIMARY KEY,
  agent TEXT NOT NULL,
  title TEXT NOT NULL DEFAULT '',
  created INTEGER NOT NULL,
  updated INTEGER NOT NULL,
  fold_seq INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS blobs (
  handle TEXT PRIMARY KEY,
  hash TEXT NOT NULL,
  size INTEGER NOT NULL,
  kind TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS kv (
  session TEXT NOT NULL,
  key TEXT NOT NULL,
  value TEXT NOT NULL,
  PRIMARY KEY (session, key)
);
CREATE TABLE IF NOT EXISTS routine_runs (
  run INTEGER PRIMARY KEY AUTOINCREMENT,
  routine TEXT NOT NULL,
  started INTEGER NOT NULL,
  finished INTEGER,
  status TEXT NOT NULL,
  mode TEXT NOT NULL,
  trigger TEXT NOT NULL DEFAULT '',
  summary TEXT NOT NULL DEFAULT '',
  tokens INTEGER NOT NULL DEFAULT 0,
  cost REAL NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS routine_runs_by ON routine_runs(routine, run);
CREATE TABLE IF NOT EXISTS meta (
  key TEXT PRIMARY KEY,
  value TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS session_grants (
  session TEXT NOT NULL,
  scope TEXT NOT NULL,
  PRIMARY KEY (session, scope)
);
CREATE VIRTUAL TABLE IF NOT EXISTS history_fts USING fts5(
  text, session UNINDEXED, role UNINDEXED, tokenize = 'porter unicode61'
);
CREATE TRIGGER IF NOT EXISTS history_event_insert AFTER INSERT ON events
WHEN new.kind IN ('user.message', 'assistant.message') AND json_valid(new.data)
BEGIN
  INSERT INTO history_fts(rowid, text, session, role)
    SELECT new.seq, trim(json_extract(new.data, '$.text')), new.session,
           CASE new.kind WHEN 'user.message' THEN 'user' ELSE 'agent' END
    WHERE json_extract(new.data, '$.command') IS NULL
      AND json_type(new.data, '$.text') = 'text'
      AND trim(json_extract(new.data, '$.text')) != ''
      AND EXISTS (SELECT 1 FROM sessions WHERE id = new.session);
END;
CREATE TRIGGER IF NOT EXISTS history_event_delete AFTER DELETE ON events
WHEN old.kind IN ('user.message', 'assistant.message')
BEGIN
  DELETE FROM history_fts WHERE rowid = old.seq;
END;
"#;

/// `meta` key: events up to this seq are in `history_fts` (the backfill's watermark).
const HISTORY_MARK: &str = "history_indexed";
/// Events indexed per backfill transaction.
const HISTORY_BATCH: i64 = 500;

/// The searchable text of an event: what the user and the agent said (no code, no tool output,
/// no runtime commands). `(role, text)`.
fn history_text(kind: &str, data: &Value) -> Option<(&'static str, String)> {
    if data.get("command").is_some_and(|c| !c.is_null()) {
        return None;
    }
    let role = match kind {
        "user.message" => "user",
        "assistant.message" => "agent",
        _ => return None,
    };
    let text = data["text"].as_str().unwrap_or("").trim();
    (!text.is_empty()).then(|| (role, text.to_string()))
}

/// Indexes one event (replacing any row it already has, so indexing is idempotent).
fn index_history(
    tx: &rusqlite::Transaction<'_>,
    seq: i64,
    session: &str,
    kind: &str,
    data: &Value,
) -> rusqlite::Result<()> {
    if let Some((role, text)) = history_text(kind, data) {
        tx.execute("DELETE FROM history_fts WHERE rowid = ?1", [seq])?;
        tx.execute(
            "INSERT INTO history_fts (rowid, text, session, role)
             SELECT ?1, ?2, ?3, ?4 WHERE EXISTS (SELECT 1 FROM sessions WHERE id = ?3)",
            params![seq, text, session, role],
        )?;
    }
    Ok(())
}

/// One search hit in past conversations.
#[derive(Serialize, Clone, Debug)]
pub struct HistoryHit {
    pub session: String,
    pub title: String,
    pub agent: String,
    /// When it was said (ms since the epoch).
    pub when: i64,
    pub role: String,
    pub snippet: String,
    pub seq: i64,
    #[serde(skip)]
    pub(crate) tainted: bool,
}

// Routine and peer conversations are not owner history. Check both new markers and
// the events written by older releases.
const OWNER_HISTORY: &str = "NOT EXISTS (SELECT 1 FROM kv WHERE kv.session = s.id
    AND kv.key IN ('capsule.root', 'capsule.origin'))
    AND NOT EXISTS (SELECT 1 FROM events WHERE session = s.id AND
        (kind = 'routine.run' OR (kind = 'session.tainted' AND
            CASE WHEN json_valid(data) THEN json_extract(data, '$.source') = 'a2a' END)))";

/// One routine run, for history in Bridge.
#[derive(Serialize, Clone, Debug)]
pub struct Run {
    pub run: i64,
    pub routine: String,
    pub started: i64,
    pub finished: Option<i64>,
    /// `running`, `ok`, `quiet`, `failed`.
    pub status: String,
    /// `agent`, `script`, or `script → agent`.
    pub mode: String,
    pub trigger: String,
    pub summary: String,
    pub tokens: i64,
    pub cost: f64,
}

/// Event kinds that carry model spend.
const SPEND: &str = "kind IN ('assistant.message', 'llm.call')";

impl Journal {
    pub fn open(home: &Path) -> Result<Journal> {
        let blobs = home.join("blobs");
        std::fs::create_dir_all(&blobs)?;
        let conn = Connection::open(home.join("runtime.db")).context("open runtime.db")?;
        conn.busy_timeout(std::time::Duration::from_secs(15))?;
        conn.execute_batch(SCHEMA)?;
        // Columns added after the first release of the schema.
        let _ = conn.execute(
            "ALTER TABLE agents ADD COLUMN meta TEXT NOT NULL DEFAULT '{}'",
            [],
        );
        let (tx, _) = broadcast::channel(4096);
        let journal = Journal {
            conn: Mutex::new(conn),
            blobs,
            tx,
        };
        // Messages written before the search index existed (resumes where it stopped).
        journal.backfill_history(HISTORY_BATCH)?;
        Ok(journal)
    }

    /// Indexes past messages for `history.search`, `batch` events per transaction. Each batch
    /// commits its rows with the watermark, so an interrupted backfill resumes where it
    /// stopped; rows are replaced by seq, so running it again changes nothing. New messages
    /// are indexed by `append` itself (from this process or a CLI with the journal open).
    pub fn backfill_history(&self, batch: i64) -> Result<usize> {
        let mut done = 0;
        loop {
            let mut db = self.db();
            let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            let mark: i64 = tx
                .query_row(
                    "SELECT CAST(value AS INTEGER) FROM meta WHERE key = ?1",
                    [HISTORY_MARK],
                    |r| r.get(0),
                )
                .optional()?
                .unwrap_or(0);
            let rows: Vec<(i64, String, String, String)> = {
                let mut stmt = tx.prepare(
                    "SELECT seq, session, kind,
                        CASE WHEN kind IN ('user.message', 'assistant.message') THEN data ELSE 'null' END
                     FROM events WHERE seq > ?1 ORDER BY seq LIMIT ?2",
                )?;
                stmt.query_map(params![mark, batch.max(1)], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
                })?
                .collect::<std::result::Result<_, _>>()?
            };
            let Some(last) = rows.last().map(|r| r.0) else {
                // Caught up: from here on `append` keeps the watermark moving.
                tx.execute(
                    "INSERT OR IGNORE INTO meta (key, value) VALUES (?1, ?2)",
                    params![HISTORY_MARK, mark.to_string()],
                )?;
                tx.commit()?;
                return Ok(done);
            };
            for (seq, session, kind, data) in &rows {
                let data: Value = serde_json::from_str(data).unwrap_or(Value::Null);
                index_history(&tx, *seq, session, kind, &data)?;
            }
            tx.execute(
                "INSERT OR REPLACE INTO meta (key, value) VALUES (?1, ?2)",
                params![HISTORY_MARK, last.to_string()],
            )?;
            tx.commit()?;
            done += rows.len();
        }
    }

    /// Searches what was said in past conversations: `agent`'s own top-level conversations
    /// (never sub-agent sessions, never another agent's), or every agent's for the owner
    /// (`None`, the CLI). Ownership is part of the query, so no other text is ever read.
    /// Queries are free text (FTS syntax is quoted away); ranked by BM25, newest first on ties.
    pub fn search_history(
        &self,
        agent: Option<&str>,
        query: &str,
        exclude: Option<&str>,
        limit: usize,
    ) -> Result<Vec<HistoryHit>> {
        let Some(q) = crate::memory::history_query(query) else {
            return Ok(vec![]);
        };
        let db = self.db();
        let mut stmt = db.prepare(&format!(
            "SELECT h.session, s.title, s.agent, e.at, h.role,
                    substr(snippet(history_fts, 0, '«', '»', '…', 16), 1, 600), h.rowid,
                    EXISTS (SELECT 1 FROM events WHERE session = s.id AND kind = 'session.tainted')
             FROM history_fts h
             JOIN sessions s ON s.id = h.session
             JOIN events e ON e.seq = h.rowid
             WHERE history_fts MATCH ?1
               AND (?2 IS NULL OR s.agent = ?2)
               AND s.id != COALESCE(?3, '')
               AND {OWNER_HISTORY}
             ORDER BY bm25(history_fts), h.rowid DESC
             LIMIT ?4",
        ))?;
        let rows = stmt.query_map(params![q, agent, exclude, limit as i64], |r| {
            Ok(HistoryHit {
                session: r.get(0)?,
                title: r.get(1)?,
                agent: r.get(2)?,
                when: r.get(3)?,
                role: r.get(4)?,
                snippet: r.get(5)?,
                seq: r.get(6)?,
                tainted: r.get(7)?,
            })
        })?;
        Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
    }

    /// Whether `session` is one of `agent`'s own top-level conversations (not a sub-agent's).
    pub fn owns_conversation(&self, agent: &str, session: &str) -> Result<bool> {
        Ok(self.db().query_row(
            &format!(
                "SELECT EXISTS(SELECT 1 FROM sessions s WHERE s.id = ?1 AND s.agent = ?2
               AND {OWNER_HISTORY})"
            ),
            params![session, agent],
            |r| r.get(0),
        )?)
    }

    /// Owner history is outside the scope of incoming peer messages and delegated tasks.
    pub(crate) fn allows_history_lookup(&self, session: &str) -> Result<bool> {
        Ok(self.db().query_row(
            &format!(
                "SELECT EXISTS (SELECT 1 FROM sessions s WHERE s.id = ?1 AND {OWNER_HISTORY})"
            ),
            [session],
            |r| r.get(0),
        )?)
    }

    pub(crate) fn try_session_lock(
        &self,
        session: &str,
    ) -> Result<Option<crate::checkpoint::FileLock>> {
        let id = hex::encode(Sha256::digest(session.as_bytes()));
        let dir = self.blobs.with_file_name("session-locks");
        let lock = crate::checkpoint::lock_file(&dir.join(id))?;
        match lock.0.try_lock() {
            Ok(()) => Ok(Some(lock)),
            Err(std::fs::TryLockError::WouldBlock) => Ok(None),
            Err(std::fs::TryLockError::Error(e)) => Err(e.into()),
        }
    }

    pub(crate) fn has_grant(&self, session: &str, scope: &str) -> Result<bool> {
        Ok(self.db().query_row(
            "SELECT EXISTS(SELECT 1 FROM session_grants WHERE session = ?1 AND scope = ?2)",
            params![session, scope],
            |r| r.get(0),
        )?)
    }

    pub(crate) fn set_grant(&self, session: &str, scope: &str) -> Result<()> {
        self.db().execute(
            "INSERT OR IGNORE INTO session_grants (session, scope)
             SELECT ?1, ?2 WHERE EXISTS (SELECT 1 FROM sessions WHERE id = ?1)",
            params![session, scope],
        )?;
        Ok(())
    }

    fn db(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Writes a durable event, then broadcasts it.
    ///
    /// The broadcast happens while the database lock is still held, so live subscribers receive
    /// durable events in `seq` order. Broadcasting after the lock let two concurrent appends (two
    /// agents, sub-agents, a routine) arrive as 6 then 5; a subscriber that had moved on to 6
    /// then dropped 5 as already seen, and that event was missing until the next reconnect.
    pub fn append(&self, session: &str, kind: &str, data: Value) -> Result<Event> {
        self.append_message_events(session, None, kind, data)
    }

    /// Optionally records a plan switch in the same transaction as its user message.
    pub(crate) fn append_message_events(
        &self,
        session: &str,
        before: Option<(&str, Value)>,
        kind: &str,
        data: Value,
    ) -> Result<Event> {
        let at = now();
        let mut db = self.db();
        let tx = db.transaction()?;
        let mut events = Vec::with_capacity(1 + usize::from(before.is_some()));
        for (kind, data) in before.into_iter().chain([(kind, data)]) {
            tx.execute(
                "INSERT INTO events (session, kind, data, at) VALUES (?1, ?2, ?3, ?4)",
                params![session, kind, data.to_string(), at],
            )?;
            let seq = tx.last_insert_rowid();
            // Move the watermark only if all preceding events were already indexed.
            tx.execute(
                "UPDATE meta SET value = ?1 WHERE key = ?2 AND CAST(value AS INTEGER) >=
                   (SELECT COALESCE(MAX(seq), 0) FROM events WHERE seq < ?1)",
                params![seq.to_string(), HISTORY_MARK],
            )?;
            events.push(Event {
                seq,
                session: session.into(),
                kind: kind.into(),
                data,
                at,
            });
        }
        tx.execute(
            "UPDATE sessions SET updated = ?2 WHERE id = ?1",
            params![session, at],
        )?;
        tx.commit()?;
        // Broadcast under the lock so live subscribers see durable events in seq order.
        for event in &events {
            let _ = self.tx.send(event.clone());
        }
        Ok(events.pop().expect("the requested event was appended"))
    }

    /// Broadcasts a transient event (streaming text, state changes). Not stored; seq is 0.
    pub fn ephemeral(&self, session: &str, kind: &str, data: Value) {
        let _ = self.tx.send(Event {
            seq: 0,
            session: session.into(),
            kind: kind.into(),
            data,
            at: now(),
        });
    }

    pub fn subscribe(&self) -> broadcast::Receiver<Event> {
        self.tx.subscribe()
    }

    fn rows(&self, sql: &str, args: &[&dyn rusqlite::ToSql]) -> Result<Vec<Event>> {
        let db = self.db();
        let mut stmt = db.prepare(sql)?;
        let rows = stmt.query_map(args, |r| {
            let data: String = r.get(3)?;
            Ok(Event {
                seq: r.get(0)?,
                session: r.get(1)?,
                kind: r.get(2)?,
                data: serde_json::from_str(&data).unwrap_or(Value::Null),
                at: r.get(4)?,
            })
        })?;
        Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
    }

    /// A random id made when this journal was created. Clients compare it across reconnects: a
    /// different id means the runtime's home was replaced or restored, so `seq` numbers they
    /// remember mean nothing here.
    pub fn id(&self) -> Result<String> {
        let db = self.db();
        db.execute(
            "INSERT OR IGNORE INTO meta (key, value) VALUES ('journal', ?1)",
            [uuid::Uuid::new_v4().simple().to_string()],
        )?;
        Ok(
            db.query_row("SELECT value FROM meta WHERE key = 'journal'", [], |r| {
                r.get(0)
            })?,
        )
    }

    pub fn since(&self, seq: i64, limit: i64) -> Result<Vec<Event>> {
        self.rows(
            "SELECT seq, session, kind, data, at FROM events WHERE seq > ?1 ORDER BY seq LIMIT ?2",
            &[&seq, &limit],
        )
    }

    pub fn session_events(&self, session: &str) -> Result<Vec<Event>> {
        self.session_events_from(session, 0)
    }

    /// A session's events from `seq` on.
    pub fn session_events_from(&self, session: &str, seq: i64) -> Result<Vec<Event>> {
        self.rows(
            "SELECT seq, session, kind, data, at FROM events WHERE session = ?1 AND seq >= ?2 ORDER BY seq",
            &[&session, &seq],
        )
    }

    /// Whether a session has an event of `kind` after `seq` (an index lookup, no parsing).
    pub fn has_event(&self, session: &str, kind: &str, seq: i64) -> Result<bool> {
        Ok(self.db().query_row(
            "SELECT EXISTS(SELECT 1 FROM events WHERE session = ?1 AND kind = ?2 AND seq > ?3)",
            params![session, kind, seq],
            |r| r.get(0),
        )?)
    }

    /// Get a bounded window of visible history lines, ordered by event sequence.
    pub(crate) fn history_lines(
        &self,
        agent: &str,
        session: &str,
        seq: Option<i64>,
        around: i64,
    ) -> Result<Vec<(i64, String, bool)>> {
        let db = self.db();
        let mut stmt = db.prepare(&format!(
            "WITH visible AS NOT MATERIALIZED (
                SELECT seq, kind, data FROM events e
                JOIN sessions s ON s.id = e.session AND s.agent = ?5
                WHERE e.session = ?1 AND {OWNER_HISTORY} AND json_valid(e.data) AND (
                    (kind = 'user.message' AND json_extract(data, '$.command') IS NULL)
                    OR (kind = 'assistant.message' AND trim(json_extract(data, '$.text')) != '')
                    OR kind = 'cell.result'
                )
            ), before AS (
                SELECT * FROM visible WHERE ?2 IS NULL OR seq < ?2 ORDER BY seq DESC LIMIT ?3
            ), after AS (
                SELECT * FROM visible WHERE seq >= ?2 ORDER BY seq LIMIT ?4
            )
            SELECT seq, substr(CASE kind
                WHEN 'user.message' THEN 'user: ' || COALESCE(json_extract(data, '$.text'), '')
                WHEN 'assistant.message' THEN 'agent: ' || trim(json_extract(data, '$.text'))
                ELSE '  ' || replace(COALESCE(json_extract(data, '$.receipt'), ''),
                    ' [' || COALESCE(json_extract(data, '$.handle'), '') || ']', '')
            END, 1, 1501),
            EXISTS (SELECT 1 FROM events WHERE session = ?1 AND kind = 'session.tainted')
            FROM (SELECT * FROM before UNION ALL SELECT * FROM after) ORDER BY seq",
        ))?;
        let before = if seq.is_some() { around } else { around * 2 };
        let rows = stmt.query_map(params![session, seq, before, around + 1, agent], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    /// The newest event of one of `kinds` in a session.
    pub fn last_of(&self, session: &str, kinds: &[&str]) -> Result<Option<Event>> {
        let list = serde_json::to_string(kinds)?;
        Ok(self
            .rows(
                "SELECT seq, session, kind, data, at FROM events WHERE session = ?1
                 AND kind IN (SELECT value FROM json_each(?2)) ORDER BY seq DESC LIMIT 1",
                &[&session, &list],
            )?
            .pop())
    }

    /// Text of the newest assistant reply in a session, for previews.
    pub fn last_reply(&self, session: &str) -> Result<Option<String>> {
        let data: Option<String> = self
            .db()
            .query_row(
                "SELECT data FROM events WHERE session = ?1 AND kind = 'assistant.message'
                 AND json_extract(data, '$.text') != '' ORDER BY seq DESC LIMIT 1",
                [session],
                |r| r.get(0),
            )
            .optional()?;
        Ok(data
            .and_then(|d| serde_json::from_str::<Value>(&d).ok())
            .and_then(|v| v["text"].as_str().map(String::from)))
    }

    /// Dollars spent on model calls since `since_ms`.
    pub fn spent_since(&self, since_ms: i64) -> Result<f64> {
        Ok(self.db().query_row(
            &format!(
                "SELECT COALESCE(SUM(json_extract(data, '$.cost')), 0.0) FROM events
             WHERE {SPEND} AND at >= ?1"
            ),
            [since_ms],
            |r| r.get(0),
        )?)
    }

    /// Prompt plus output tokens of every model call since a time.
    pub fn tokens_since(&self, since_ms: i64) -> Result<u64> {
        let n: i64 = self.db().query_row(
            &format!("SELECT COALESCE(SUM(
               COALESCE(json_extract(data, '$.usage.input'), 0) + COALESCE(json_extract(data, '$.usage.output'), 0)
             + COALESCE(json_extract(data, '$.usage.cache_read'), 0) + COALESCE(json_extract(data, '$.usage.cache_write'), 0)), 0)
             FROM events WHERE {SPEND} AND at >= ?1"),
            [since_ms],
            |r| r.get(0),
        )?;
        Ok(n.max(0) as u64)
    }

    /// Model calls since a time, summed per UTC day and model reference (`provider/model`):
    /// `(day_start_ms, model, calls, input, cached, output, cost)`. Input counts cache writes;
    /// `cached` is cache reads.
    pub fn usage_by_day_model(&self, since_ms: i64) -> Result<Vec<DayUsage>> {
        let db = self.db();
        let mut stmt = db.prepare(&format!(
            "SELECT at / 86400000 * 86400000 AS day, COALESCE(json_extract(data, '$.model'), '') AS model,
               COUNT(*),
               SUM(COALESCE(json_extract(data, '$.usage.input'), 0) + COALESCE(json_extract(data, '$.usage.cache_write'), 0)),
               SUM(COALESCE(json_extract(data, '$.usage.cache_read'), 0)),
               SUM(COALESCE(json_extract(data, '$.usage.output'), 0)),
               SUM(COALESCE(json_extract(data, '$.cost'), 0.0))
             FROM events WHERE {SPEND} AND at >= ?1 GROUP BY day, model ORDER BY day, model"
        ))?;
        let rows = stmt.query_map([since_ms], |r| {
            Ok(DayUsage {
                day: r.get(0)?,
                model: r.get(1)?,
                calls: r.get::<_, i64>(2)?.max(0) as u64,
                input: r.get::<_, i64>(3)?.max(0) as u64,
                cached: r.get::<_, i64>(4)?.max(0) as u64,
                output: r.get::<_, i64>(5)?.max(0) as u64,
                cost: r.get(6)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn run_start(&self, routine: &str, mode: &str, trigger: &str) -> Result<i64> {
        let db = self.db();
        db.execute(
            "INSERT INTO routine_runs (routine, started, status, mode, trigger) VALUES (?1, ?2, 'running', ?3, ?4)",
            params![routine, now(), mode, trigger],
        )?;
        Ok(db.last_insert_rowid())
    }

    pub fn run_finish(
        &self,
        run: i64,
        status: &str,
        mode: &str,
        summary: &str,
        tokens: i64,
        cost: f64,
    ) -> Result<()> {
        self.db().execute(
            "UPDATE routine_runs SET finished = ?2, status = ?3, mode = ?4, summary = ?5, tokens = ?6, cost = ?7 WHERE run = ?1",
            params![run, now(), status, mode, summary, tokens, cost],
        )?;
        Ok(())
    }

    /// Newest first.
    pub fn runs(&self, routine: &str, limit: i64) -> Result<Vec<Run>> {
        let db = self.db();
        let mut stmt = db.prepare(
            "SELECT run, routine, started, finished, status, mode, trigger, summary, tokens, cost
             FROM routine_runs WHERE routine = ?1 ORDER BY run DESC LIMIT ?2",
        )?;
        let rows = stmt
            .query_map(params![routine, limit], |r| {
                Ok(Run {
                    run: r.get(0)?,
                    routine: r.get(1)?,
                    started: r.get(2)?,
                    finished: r.get(3)?,
                    status: r.get(4)?,
                    mode: r.get(5)?,
                    trigger: r.get(6)?,
                    summary: r.get(7)?,
                    tokens: r.get(8)?,
                    cost: r.get(9)?,
                })
            })?
            .collect::<Result<_, _>>()?;
        Ok(rows)
    }

    /// Runs left `running` by a restart are marked failed.
    pub fn close_stale_runs(&self) -> Result<()> {
        self.db().execute(
            "UPDATE routine_runs SET status = 'failed', finished = ?1, summary = 'Interrupted by a restart' WHERE status = 'running'",
            [now()],
        )?;
        Ok(())
    }

    /// The newest `seq` this journal has handed out. Deleting an agent removes its events, so
    /// `MAX(seq)` can go down; the AUTOINCREMENT counter never does, and a client that saw a
    /// higher `seq` than this is talking to a different (replaced or restored) journal.
    pub fn last_seq(&self) -> Result<i64> {
        Ok(self.db().query_row(
            "SELECT MAX(COALESCE((SELECT seq FROM sqlite_sequence WHERE name = 'events'), 0),
                        COALESCE((SELECT MAX(seq) FROM events), 0))",
            [],
            |r| r.get(0),
        )?)
    }

    pub fn preference(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .db()
            .query_row("SELECT value FROM meta WHERE key=?1", [key], |r| r.get(0))
            .optional()?)
    }

    pub fn set_preference(&self, key: &str, value: &str) -> Result<()> {
        self.db().execute(
            "INSERT OR REPLACE INTO meta(key,value) VALUES (?1,?2)",
            [key, value],
        )?;
        Ok(())
    }

    // ---- agents ----

    pub fn upsert_agent(&self, a: &Agent) -> Result<()> {
        self.db().execute(
            "INSERT INTO agents (id, name, model, workspace, persona, meta) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(id) DO UPDATE SET name = ?2, model = ?3, workspace = ?4, persona = ?5, meta = ?6",
            params![a.id, a.name, a.model, a.workspace, a.persona, a.meta.to_string()],
        )?;
        Ok(())
    }

    pub fn agents(&self) -> Result<Vec<Agent>> {
        let db = self.db();
        let mut stmt = db.prepare(
            "SELECT id, name, CASE WHEN json_extract(meta,'$.modelSource')='default'
             THEN coalesce((SELECT value FROM meta WHERE key='defaultModel'),model)
             ELSE model END, workspace, persona, meta FROM agents ORDER BY name",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(Agent {
                id: r.get(0)?,
                name: r.get(1)?,
                model: r.get(2)?,
                workspace: r.get(3)?,
                persona: r.get(4)?,
                meta: serde_json::from_str(&r.get::<_, String>(5)?).unwrap_or(json!({})),
            })
        })?;
        Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
    }

    /// Removes an agent with its conversations (sessions, their events and state). Returns how
    /// many conversations went with it.
    pub fn delete_agent(&self, id: &str) -> Result<usize> {
        let mut db = self.db();
        let tx = db.transaction()?;
        tx.execute(
            "DELETE FROM events WHERE session IN (SELECT id FROM sessions WHERE agent = ?1)",
            [id],
        )?;
        tx.execute(
            "DELETE FROM kv WHERE session IN (SELECT id FROM sessions WHERE agent = ?1)",
            [id],
        )?;
        tx.execute(
            "DELETE FROM session_grants WHERE session IN (SELECT id FROM sessions WHERE agent = ?1)",
            [id],
        )?;
        let sessions = tx.execute("DELETE FROM sessions WHERE agent = ?1", [id])?;
        if tx.execute("DELETE FROM agents WHERE id = ?1", [id])? == 0 {
            anyhow::bail!("no agent `{id}`");
        }
        tx.commit()?;
        Ok(sessions)
    }

    pub fn agent(&self, id: &str) -> Result<Agent> {
        self.agents()?
            .into_iter()
            .find(|a| a.id == id)
            .with_context(|| format!("no agent `{id}`"))
    }

    // ---- sessions ----

    pub fn create_session(&self, agent: &str) -> Result<Session> {
        self.agent(agent)?;
        let id = uuid::Uuid::new_v4().to_string();
        let at = now();
        self.db().execute(
            "INSERT INTO sessions (id, agent, title, created, updated) VALUES (?1, ?2, '', ?3, ?3)",
            params![id, agent, at],
        )?;
        Ok(Session {
            id,
            agent: agent.into(),
            title: String::new(),
            created: at,
            updated: at,
            fold_seq: 0,
        })
    }

    fn session_rows(&self, sql: &str, arg: &str) -> Result<Vec<Session>> {
        let db = self.db();
        let mut stmt = db.prepare(sql)?;
        let rows = stmt.query_map([arg], |r| {
            Ok(Session {
                id: r.get(0)?,
                agent: r.get(1)?,
                title: r.get(2)?,
                created: r.get(3)?,
                updated: r.get(4)?,
                fold_seq: r.get(5)?,
            })
        })?;
        Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
    }

    pub fn sessions(&self, agent: &str) -> Result<Vec<Session>> {
        self.session_rows(
            "SELECT id, agent, title, created, updated, fold_seq FROM sessions WHERE agent = ?1 ORDER BY updated DESC",
            agent,
        )
    }

    pub fn all_sessions(&self) -> Result<Vec<Session>> {
        self.session_rows(
            "SELECT id, agent, title, created, updated, fold_seq FROM sessions WHERE ?1 = ?1 ORDER BY updated DESC",
            "",
        )
    }

    pub fn session(&self, id: &str) -> Result<Session> {
        self.session_rows(
            "SELECT id, agent, title, created, updated, fold_seq FROM sessions WHERE id = ?1",
            id,
        )?
        .pop()
        .with_context(|| format!("no session `{id}`"))
    }

    pub fn set_title(&self, id: &str, title: &str) -> Result<()> {
        self.db().execute(
            "UPDATE sessions SET title = ?2 WHERE id = ?1 AND title = ''",
            params![id, title],
        )?;
        Ok(())
    }

    pub fn set_fold(&self, id: &str, seq: i64) -> Result<()> {
        self.db().execute(
            "UPDATE sessions SET fold_seq = ?2 WHERE id = ?1",
            params![id, seq],
        )?;
        Ok(())
    }

    // ---- blobs and handles ----

    /// Stores bytes by content hash and returns a short handle such as `h:3f2a91c0`.
    pub fn put_blob(&self, bytes: &[u8], kind: &str) -> Result<String> {
        let hash = hex::encode(Sha256::digest(bytes));
        let path = self.blobs.join(&hash[..2]).join(&hash);
        // Written whole or not at all: a crash mid-write must not leave a short blob that
        // later looks complete.
        if !path.exists() {
            std::fs::create_dir_all(path.parent().unwrap())?;
            let tmp = path.with_extension(format!("tmp-{}", uuid::Uuid::new_v4()));
            let stored = std::fs::write(&tmp, bytes).and_then(|()| std::fs::rename(&tmp, &path));
            if stored.is_err() {
                let _ = std::fs::remove_file(&tmp);
            }
            stored?;
        }
        let db = self.db();
        for len in [8usize, 12, 16, 64] {
            let handle = format!("h:{}", &hash[..len]);
            let existing: Option<String> = db
                .query_row("SELECT hash FROM blobs WHERE handle = ?1", [&handle], |r| {
                    r.get(0)
                })
                .optional()?;
            match existing {
                Some(h) if h == hash => return Ok(handle),
                Some(_) => continue,
                None => {
                    db.execute(
                        "INSERT INTO blobs (handle, hash, size, kind) VALUES (?1, ?2, ?3, ?4)",
                        params![handle, hash, bytes.len() as i64, kind],
                    )?;
                    return Ok(handle);
                }
            }
        }
        anyhow::bail!("handle collision")
    }

    pub fn get_blob(&self, handle: &str) -> Result<Vec<u8>> {
        let handle = handle.trim().trim_start_matches('[').trim_end_matches(']');
        let hash: String = self
            .db()
            .query_row("SELECT hash FROM blobs WHERE handle = ?1", [handle], |r| {
                r.get(0)
            })
            .optional()?
            .with_context(|| format!("unknown handle {handle}"))?;
        Ok(std::fs::read(self.blobs.join(&hash[..2]).join(&hash))?)
    }

    pub(crate) fn cell_blob(&self, session: &str, handle: &str) -> Result<Vec<u8>> {
        let handle = handle.trim().trim_start_matches('[').trim_end_matches(']');
        let allowed: bool = self.db().query_row(
            "SELECT EXISTS(SELECT 1 FROM events WHERE session = ?1 AND CASE WHEN json_valid(data) THEN
                (kind IN ('cell.result', 'agent.result') AND json_extract(data, '$.handle') = ?2)
                OR (kind = 'user.message' AND EXISTS (
                    SELECT 1 FROM json_each(data, '$.attachments') a WHERE a.value ->> 'handle' = ?2))
                OR (kind = 'cell.result' AND EXISTS (
                    SELECT 1 FROM json_each(data, '$.ui') u, json_each(u.value, '$.datasets') d
                    WHERE d.value = ?2))
                END)",
            params![session, handle],
            |r| r.get(0),
        )?;
        anyhow::ensure!(allowed, "no such output handle in this conversation");
        self.get_blob(handle)
    }

    // ---- per-session key/value store for cells ----

    pub fn kv_set(&self, session: &str, key: &str, value: &Value) -> Result<()> {
        self.db().execute(
            "INSERT INTO kv (session, key, value) VALUES (?1, ?2, ?3)
             ON CONFLICT(session, key) DO UPDATE SET value = ?3",
            params![session, key, value.to_string()],
        )?;
        Ok(())
    }

    pub fn kv_get(&self, session: &str, key: &str) -> Result<Value> {
        let v: Option<String> = self
            .db()
            .query_row(
                "SELECT value FROM kv WHERE session = ?1 AND key = ?2",
                [session, key],
                |r| r.get(0),
            )
            .optional()?;
        Ok(v.and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or(json!(null)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agents_sessions_and_previews_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let j = Journal::open(dir.path()).unwrap();
        j.upsert_agent(&Agent {
            id: "a".into(),
            name: "A".into(),
            model: "p/m".into(),
            workspace: "/tmp".into(),
            persona: "".into(),
            meta: json!({"color": "#fff"}),
        })
        .unwrap();
        assert_eq!(j.agent("a").unwrap().meta["color"], "#fff");
        let s = j.create_session("a").unwrap();
        j.append(&s.id, "assistant.message", json!({"text": "first"}))
            .unwrap();
        j.append(&s.id, "assistant.message", json!({"text": "", "calls": []}))
            .unwrap();
        assert_eq!(j.last_reply(&s.id).unwrap().as_deref(), Some("first"));
        assert_eq!(j.sessions("a").unwrap().len(), 1);
        let h = j.put_blob(b"hello", "t").unwrap();
        assert_eq!(j.get_blob(&format!("[{h}]")).unwrap(), b"hello");
    }

    #[test]
    fn live_events_arrive_in_seq_order_under_concurrent_appends() {
        let dir = tempfile::tempdir().unwrap();
        let j = std::sync::Arc::new(Journal::open(dir.path()).unwrap());
        let mut rx = j.subscribe();
        let writers: Vec<_> = (0..4)
            .map(|w| {
                let j = j.clone();
                std::thread::spawn(move || {
                    for i in 0..200 {
                        j.append(&format!("s{w}"), "step", json!({ "i": i }))
                            .unwrap();
                    }
                })
            })
            .collect();
        for w in writers {
            w.join().unwrap();
        }
        let mut last = 0;
        for _ in 0..800 {
            let e = rx.try_recv().expect("every append is broadcast");
            assert!(e.seq > last, "{} arrived after {last}", e.seq);
            last = e.seq;
        }
    }

    #[test]
    fn last_seq_never_goes_down_and_the_id_is_stable() {
        let dir = tempfile::tempdir().unwrap();
        let j = Journal::open(dir.path()).unwrap();
        j.upsert_agent(&Agent {
            id: "gone".into(),
            name: "Gone".into(),
            model: "p/m".into(),
            workspace: "/tmp".into(),
            persona: "".into(),
            meta: json!({}),
        })
        .unwrap();
        let s = j.create_session("gone").unwrap();
        j.append("other", "x", json!({})).unwrap();
        j.append(&s.id, "x", json!({})).unwrap();
        assert_eq!(j.last_seq().unwrap(), 2);
        j.delete_agent("gone").unwrap();
        assert_eq!(
            j.last_seq().unwrap(),
            2,
            "deleting the newest events doesn't look like a different journal"
        );
        let id = j.id().unwrap();
        assert_eq!(id.len(), 32);
        drop(j);
        assert_eq!(Journal::open(dir.path()).unwrap().id().unwrap(), id);
        let other = tempfile::tempdir().unwrap();
        assert_ne!(Journal::open(other.path()).unwrap().id().unwrap(), id);
    }
}
