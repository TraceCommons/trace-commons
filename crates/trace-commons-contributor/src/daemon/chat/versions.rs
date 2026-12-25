//! What Regenerate replaces, kept.
//!
//! Regenerating a reply replaces it and every message after it. The replaced
//! part stays as an earlier version of the chat, which can be shown again.
//!
//! `chat_messages` always holds exactly the version being shown, so every
//! other reader (history sent to a model, export, search, counts) sees one
//! chat. The other versions are parked as rows in `chat_versions`, keyed by
//! the message they follow. The table goes with its thread, so deleting a
//! chat deletes its versions too.
//!
//! The table is created beside the schema without raising `user_version`: the
//! Gateway and Chat share this file and update apart, and an older app
//! refuses a version it does not know.

use super::*;
use rusqlite::Transaction;
use rusqlite::types::Value as SqlValue;
use serde_json::Value;

pub(super) const VERSIONS_SQL: &str = "
CREATE TABLE IF NOT EXISTS chat_versions (
    thread_id         TEXT NOT NULL REFERENCES chat_threads(id) ON DELETE CASCADE,
    anchor_message_id TEXT NOT NULL,
    position          INTEGER NOT NULL,
    parked            TEXT,
    restores          INTEGER,
    PRIMARY KEY (thread_id, anchor_message_id, position)
);";

/// The tables a message's rows live in, parents first, with the column that
/// names the message.
const TABLES: [(&str, &str); 3] = [
    ("chat_messages", "id"),
    ("chat_attachments", "message_id"),
    ("chat_receipts", "message_id"),
];

/// Where one regenerated part of the shown chat stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ChatVersionView {
    /// The first message of the part.
    pub message_id: Uuid,
    /// Which version shows, from 1.
    pub index: usize,
    pub count: usize,
}

type Rows = Vec<(String, Vec<serde_json::Map<String, Value>>)>;

fn storage<E>(_: E) -> ChatStoreError {
    ChatStoreError::StorageUnavailable
}

fn rows_of(
    tx: &Transaction<'_>,
    table: &str,
    column: &str,
    message_id: &str,
) -> Result<Vec<serde_json::Map<String, Value>>, ChatStoreError> {
    let mut stmt = tx.prepare(&format!(
        "SELECT * FROM {table} WHERE {column} = ?1 ORDER BY rowid"
    ))?;
    let names: Vec<String> = stmt.column_names().map(String::from).collect();
    let mut rows = stmt.query(params![message_id])?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        let mut map = serde_json::Map::new();
        for (idx, name) in names.iter().enumerate() {
            let value = match row.get::<_, SqlValue>(idx)? {
                SqlValue::Null => Value::Null,
                SqlValue::Integer(n) => Value::from(n),
                SqlValue::Text(text) => Value::from(text),
                SqlValue::Real(_) | SqlValue::Blob(_) => {
                    return Err(ChatStoreError::StorageUnavailable);
                }
            };
            map.insert(name.clone(), value);
        }
        out.push(map);
    }
    Ok(out)
}

fn tail_ids(
    tx: &Transaction<'_>,
    thread_id: Uuid,
    after_seq: i64,
) -> Result<Vec<String>, ChatStoreError> {
    let mut stmt =
        tx.prepare("SELECT id FROM chat_messages WHERE thread_id = ?1 AND seq > ?2 ORDER BY seq")?;
    let ids = stmt
        .query_map(params![thread_id.to_string(), after_seq], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    Ok(ids)
}

/// Take the messages after `after_seq` out of the shown chat, as one value.
fn park(tx: &Transaction<'_>, thread_id: Uuid, after_seq: i64) -> Result<String, ChatStoreError> {
    let ids = tail_ids(tx, thread_id, after_seq)?;
    let mut parked: Rows = Vec::new();
    for (table, column) in TABLES {
        let mut rows = Vec::new();
        for id in &ids {
            rows.extend(rows_of(tx, table, column, id)?);
        }
        parked.push((table.to_string(), rows));
    }
    delete_tail(tx, thread_id, after_seq)?;
    serde_json::to_string(&parked).map_err(storage)
}

fn delete_tail(
    tx: &Transaction<'_>,
    thread_id: Uuid,
    after_seq: i64,
) -> Result<(), ChatStoreError> {
    tx.execute(
        "DELETE FROM chat_messages WHERE thread_id = ?1 AND seq > ?2",
        params![thread_id.to_string(), after_seq],
    )?;
    Ok(())
}

/// Put a parked version back into the shown chat.
fn unpark(tx: &Transaction<'_>, parked: &str) -> Result<(), ChatStoreError> {
    let tables: Rows = serde_json::from_str(parked).map_err(storage)?;
    for (table, rows) in tables {
        // The names come from this module's own list, never from the value.
        let Some((table, _)) = TABLES.iter().find(|(known, _)| *known == table) else {
            return Err(ChatStoreError::StorageUnavailable);
        };
        for row in rows {
            if !row
                .keys()
                .all(|k| k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
            {
                return Err(ChatStoreError::StorageUnavailable);
            }
            let columns: Vec<&str> = row.keys().map(String::as_str).collect();
            let marks = vec!["?"; columns.len()].join(", ");
            let values = row.values().map(|value| match value {
                Value::Number(n) => n.as_i64().map_or(SqlValue::Null, SqlValue::Integer),
                Value::String(s) => SqlValue::Text(s.clone()),
                _ => SqlValue::Null,
            });
            tx.execute(
                &format!(
                    "INSERT INTO {table} ({}) VALUES ({marks})",
                    columns.join(", ")
                ),
                rusqlite::params_from_iter(values),
            )?;
        }
    }
    Ok(())
}

/// Whether the tail holds anything a person would miss: not just a reply that
/// never got a word out.
fn has_content(
    tx: &Transaction<'_>,
    thread_id: Uuid,
    after_seq: i64,
) -> Result<bool, ChatStoreError> {
    Ok(tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM chat_messages
                       WHERE thread_id = ?1 AND seq > ?2
                         AND (role <> 'assistant' OR TRIM(content) <> '' OR tool_calls_json IS NOT NULL))",
        params![thread_id.to_string(), after_seq],
        |row| row.get(0),
    )?)
}

fn seq_of(tx: &Transaction<'_>, message_id: &str) -> Result<Option<i64>, ChatStoreError> {
    Ok(tx
        .query_row(
            "SELECT seq FROM chat_messages WHERE id = ?1",
            params![message_id],
            |row| row.get(0),
        )
        .optional()?)
}

/// Before a regenerate writes its new reply at `target_seq`: move what it
/// replaces out of the shown chat, to be put back if the new reply does not
/// finish.
pub(super) fn begin_regenerate(
    tx: &Transaction<'_>,
    thread_id: Uuid,
    target_seq: i64,
) -> Result<(), ChatStoreError> {
    let thread = thread_id.to_string();
    let (anchor, anchor_seq): (String, i64) = tx.query_row(
        "SELECT id, seq FROM chat_messages WHERE thread_id = ?1 AND seq < ?2
         ORDER BY seq DESC LIMIT 1",
        params![thread, target_seq],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    if !has_content(tx, thread_id, anchor_seq)? {
        // A retry of a reply that never arrived replaces nothing.
        return delete_tail(tx, thread_id, anchor_seq);
    }
    let live: Option<i64> = tx
        .query_row(
            "SELECT position FROM chat_versions
             WHERE thread_id = ?1 AND anchor_message_id = ?2 AND parked IS NULL",
            params![thread, anchor],
            |row| row.get(0),
        )
        .optional()?;
    let parked = park(tx, thread_id, anchor_seq)?;
    let position = live.unwrap_or(1);
    tx.execute(
        "INSERT OR REPLACE INTO chat_versions (thread_id, anchor_message_id, position, parked)
         VALUES (?1, ?2, ?3, ?4)",
        params![thread, anchor, position, parked],
    )?;
    tx.execute(
        "INSERT INTO chat_versions (thread_id, anchor_message_id, position, restores)
         SELECT ?1, ?2, MAX(position) + 1, ?3 FROM chat_versions
         WHERE thread_id = ?1 AND anchor_message_id = ?2",
        params![thread, anchor, position],
    )?;
    Ok(())
}

/// A regenerate ended without a finished reply: show what it replaced again.
/// A partial reply is kept as a version; an empty one is dropped.
fn restore(tx: &Transaction<'_>, thread_id: Uuid) -> Result<bool, ChatStoreError> {
    let thread = thread_id.to_string();
    let open: Option<(String, i64, i64)> = tx
        .query_row(
            "SELECT anchor_message_id, position, restores FROM chat_versions
             WHERE thread_id = ?1 AND parked IS NULL AND restores IS NOT NULL",
            params![thread],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    let Some((anchor, position, restores)) = open else {
        return Ok(false);
    };
    let Some(anchor_seq) = seq_of(tx, &anchor)? else {
        return Ok(false);
    };
    if has_content(tx, thread_id, anchor_seq)? {
        let parked = park(tx, thread_id, anchor_seq)?;
        tx.execute(
            "UPDATE chat_versions SET parked = ?4, restores = NULL
             WHERE thread_id = ?1 AND anchor_message_id = ?2 AND position = ?3",
            params![thread, anchor, position, parked],
        )?;
    } else {
        delete_tail(tx, thread_id, anchor_seq)?;
        tx.execute(
            "DELETE FROM chat_versions
             WHERE thread_id = ?1 AND anchor_message_id = ?2 AND position = ?3",
            params![thread, anchor, position],
        )?;
    }
    show(tx, &thread, &anchor, restores)?;
    Ok(true)
}

/// Put `position` back into the shown chat, whose tail is already empty.
fn show(
    tx: &Transaction<'_>,
    thread: &str,
    anchor: &str,
    position: i64,
) -> Result<(), ChatStoreError> {
    let parked: String = tx.query_row(
        "SELECT parked FROM chat_versions
         WHERE thread_id = ?1 AND anchor_message_id = ?2 AND position = ?3",
        params![thread, anchor, position],
        |row| row.get(0),
    )?;
    unpark(tx, &parked)?;
    tx.execute(
        "UPDATE chat_versions SET parked = NULL
         WHERE thread_id = ?1 AND anchor_message_id = ?2 AND position = ?3",
        params![thread, anchor, position],
    )?;
    Ok(())
}

/// Commit the replacement in the same transaction as its final text. An
/// interrupted write must leave the earlier version recoverable on restart.
pub(super) fn keep_regenerated(
    tx: &Transaction<'_>,
    thread_id: Uuid,
) -> Result<(), ChatStoreError> {
    tx.execute(
        "UPDATE chat_versions SET restores = NULL WHERE thread_id = ?1 AND restores IS NOT NULL",
        params![thread_id.to_string()],
    )?;
    Ok(())
}

impl ChatStore {
    /// See [`restore`]. True when an earlier version shows again.
    pub fn restore_unfinished(&self, thread_id: Uuid) -> Result<bool, ChatStoreError> {
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let restored = restore(&tx, thread_id)?;
        tx.commit()?;
        Ok(restored)
    }

    /// As [`Self::restore_unfinished`], for every chat a stopped core left
    /// in the middle of a regenerate.
    pub(super) fn restore_all_unfinished(&self) -> Result<(), ChatStoreError> {
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let threads: Vec<String> = {
            let mut stmt = tx.prepare(
                "SELECT DISTINCT thread_id FROM chat_versions
                 WHERE parked IS NULL AND restores IS NOT NULL",
            )?;
            stmt.query_map([], |row| row.get(0))?
                .collect::<Result<_, _>>()?
        };
        for thread in threads {
            restore(&tx, Uuid::parse_str(&thread).map_err(storage)?)?;
        }
        tx.commit()?;
        Ok(())
    }

    /// The regenerated parts of the shown chat that have more than one version.
    pub fn versions(&self, thread_id: Uuid) -> Result<Vec<ChatVersionView>, ChatStoreError> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT (SELECT n.id FROM chat_messages n
                     WHERE n.thread_id = a.thread_id AND n.seq > a.seq ORDER BY n.seq LIMIT 1),
                    (SELECT COUNT(*) FROM chat_versions v WHERE v.thread_id = l.thread_id
                       AND v.anchor_message_id = l.anchor_message_id AND v.position <= l.position),
                    (SELECT COUNT(*) FROM chat_versions v WHERE v.thread_id = l.thread_id
                       AND v.anchor_message_id = l.anchor_message_id)
             FROM chat_versions l
             JOIN chat_messages a ON a.id = l.anchor_message_id AND a.thread_id = l.thread_id
             WHERE l.thread_id = ?1 AND l.parked IS NULL
             ORDER BY a.seq",
        )?;
        let rows = stmt.query_map(params![thread_id.to_string()], |row| {
            Ok((
                row.get::<_, Option<String>>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, i64>(2)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (Some(id), index, count) = row? else {
                continue;
            };
            if count > 1 {
                out.push(ChatVersionView {
                    message_id: Uuid::parse_str(&id).map_err(storage)?,
                    index: usize::try_from(index).map_err(storage)?,
                    count: usize::try_from(count).map_err(storage)?,
                });
            }
        }
        Ok(out)
    }

    /// Show version `index` (from 1) of the part that starts at `message_id`.
    pub fn select_version(
        &self,
        thread_id: Uuid,
        message_id: Uuid,
        index: usize,
    ) -> Result<(), ChatStoreError> {
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let thread = thread_id.to_string();
        let (anchor, anchor_seq): (String, i64) = tx
            .query_row(
                "SELECT a.id, a.seq FROM chat_messages a JOIN chat_messages m
                   ON m.thread_id = a.thread_id AND a.seq < m.seq
                 WHERE m.id = ?1 AND m.thread_id = ?2 ORDER BY a.seq DESC LIMIT 1",
                params![message_id.to_string(), thread],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?
            .ok_or(ChatStoreError::MessageNotFound)?;
        let positions: Vec<(i64, bool)> = {
            let mut stmt = tx.prepare(
                "SELECT position, parked IS NULL FROM chat_versions
                 WHERE thread_id = ?1 AND anchor_message_id = ?2 ORDER BY position",
            )?;
            stmt.query_map(params![thread, anchor], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })?
            .collect::<Result<_, _>>()?
        };
        let (wanted, shown) = index
            .checked_sub(1)
            .and_then(|i| positions.get(i).copied())
            .ok_or(ChatStoreError::InvalidParams)?;
        if shown {
            return Ok(());
        }
        let live = positions
            .iter()
            .find_map(|(position, live)| live.then_some(*position))
            .ok_or(ChatStoreError::StorageUnavailable)?;
        let parked = park(&tx, thread_id, anchor_seq)?;
        tx.execute(
            "UPDATE chat_versions SET parked = ?4, restores = NULL
             WHERE thread_id = ?1 AND anchor_message_id = ?2 AND position = ?3",
            params![thread, anchor, live, parked],
        )?;
        show(&tx, &thread, &anchor, wanted)?;
        tx.commit()?;
        Ok(())
    }
}

/// A receipt settled after its message was parked goes with that version.
/// `insert` writes the receipt's row. False when no version holds the message.
pub(super) fn park_receipt(
    tx: &Transaction<'_>,
    message_id: &str,
    insert: impl FnOnce(&Transaction<'_>) -> rusqlite::Result<()>,
) -> Result<bool, ChatStoreError> {
    let found: Option<(i64, String)> = tx
        .query_row(
            "SELECT rowid, parked FROM chat_versions WHERE instr(parked, ?1) > 0 LIMIT 1",
            params![format!("\"id\":\"{message_id}\"")],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((rowid, parked)) = found else {
        return Ok(false);
    };
    let mut tables: Rows = serde_json::from_str(&parked).map_err(storage)?;
    // Written and read back so the parked row has the table's own columns.
    // Its message is not in the table, so the reference is checked only at
    // the end, when the row is gone again.
    tx.execute_batch("PRAGMA defer_foreign_keys = ON;")?;
    insert(tx)?;
    let row = rows_of(tx, "chat_receipts", "message_id", message_id)?;
    tx.execute(
        "DELETE FROM chat_receipts WHERE message_id = ?1",
        params![message_id],
    )?;
    let receipts = tables
        .iter_mut()
        .find(|(table, _)| table == "chat_receipts")
        .ok_or(ChatStoreError::StorageUnavailable)?;
    receipts
        .1
        .retain(|r| r.get("message_id").and_then(Value::as_str) != Some(message_id));
    receipts.1.extend(row);
    tx.execute(
        "UPDATE chat_versions SET parked = ?2 WHERE rowid = ?1",
        params![rowid, serde_json::to_string(&tables).map_err(storage)?],
    )?;
    Ok(true)
}

// ---- Temporary chats, in memory ----

#[derive(Debug, Clone)]
pub(super) struct EphemeralVersion {
    anchor: Uuid,
    position: i64,
    /// `None`: this version is the one in the thread's messages.
    parked: Option<Vec<EphemeralMessage>>,
    restores: Option<i64>,
}

fn worth_keeping(messages: &[EphemeralMessage]) -> bool {
    messages
        .iter()
        .any(|m| m.role != "assistant" || !m.content.trim().is_empty() || m.tool_calls.is_some())
}

impl EphemeralThread {
    /// As [`begin_regenerate`], for the message at `pos`.
    pub(super) fn begin_regenerate(&mut self, pos: usize) {
        let tail = self.messages.split_off(pos);
        let Some(anchor) = self.messages.last().map(|m| m.id) else {
            return;
        };
        if !worth_keeping(&tail) {
            return;
        }
        let position = match self.live(anchor) {
            Some(live) => {
                live.parked = Some(tail);
                live.position
            }
            None => {
                self.versions.push(EphemeralVersion {
                    anchor,
                    position: 1,
                    parked: Some(tail),
                    restores: None,
                });
                1
            }
        };
        let next = self
            .versions
            .iter()
            .filter(|v| v.anchor == anchor)
            .map(|v| v.position)
            .max()
            .unwrap_or(1)
            + 1;
        self.versions.push(EphemeralVersion {
            anchor,
            position: next,
            parked: None,
            restores: Some(position),
        });
    }

    fn live(&mut self, anchor: Uuid) -> Option<&mut EphemeralVersion> {
        self.versions
            .iter_mut()
            .find(|v| v.anchor == anchor && v.parked.is_none())
    }

    fn tail(&mut self, anchor: Uuid) -> Vec<EphemeralMessage> {
        match self.messages.iter().position(|m| m.id == anchor) {
            Some(at) => self.messages.split_off(at + 1),
            None => Vec::new(),
        }
    }

    fn show(&mut self, anchor: Uuid, position: i64) {
        if let Some(parked) = self
            .versions
            .iter_mut()
            .find(|v| v.anchor == anchor && v.position == position)
            .and_then(|v| v.parked.take())
        {
            self.messages.extend(parked);
        }
        self.next_seq = self.messages.last().map_or(1, |m| m.seq + 1);
    }

    fn restore(&mut self) -> bool {
        let Some(open) = self
            .versions
            .iter()
            .position(|v| v.parked.is_none() && v.restores.is_some())
        else {
            return false;
        };
        let anchor = self.versions[open].anchor;
        let Some(restores) = self.versions[open].restores.take() else {
            return false;
        };
        let tail = self.tail(anchor);
        if worth_keeping(&tail) {
            self.versions[open].parked = Some(tail);
        } else {
            self.versions.remove(open);
        }
        self.show(anchor, restores);
        true
    }

    fn version_views(&self) -> Vec<ChatVersionView> {
        self.messages
            .windows(2)
            .filter_map(|pair| {
                let group = || self.versions.iter().filter(|v| v.anchor == pair[0].id);
                let live = group().find(|v| v.parked.is_none())?.position;
                let count = group().count();
                (count > 1).then(|| ChatVersionView {
                    message_id: pair[1].id,
                    index: group().filter(|v| v.position <= live).count(),
                    count,
                })
            })
            .collect()
    }

    fn select(&mut self, message_id: Uuid, index: usize) -> Result<(), ChatStoreError> {
        let anchor = self
            .messages
            .windows(2)
            .find(|pair| pair[1].id == message_id)
            .map(|pair| pair[0].id)
            .ok_or(ChatStoreError::MessageNotFound)?;
        let mut positions: Vec<i64> = self
            .versions
            .iter()
            .filter(|v| v.anchor == anchor)
            .map(|v| v.position)
            .collect();
        positions.sort_unstable();
        let wanted = index
            .checked_sub(1)
            .and_then(|i| positions.get(i).copied())
            .ok_or(ChatStoreError::InvalidParams)?;
        if self.live(anchor).is_some_and(|v| v.position == wanted) {
            return Ok(());
        }
        let tail = self.tail(anchor);
        if let Some(live) = self.live(anchor) {
            live.parked = Some(tail);
        }
        self.show(anchor, wanted);
        Ok(())
    }

    /// The parked message `id`, for a receipt that settles late.
    pub(super) fn parked_message(&mut self, id: Uuid) -> Option<&mut EphemeralMessage> {
        self.versions
            .iter_mut()
            .filter_map(|v| v.parked.as_mut())
            .flatten()
            .find(|m| m.id == id)
    }

    pub(super) fn keep_regenerated(&mut self) {
        for version in &mut self.versions {
            version.restores = None;
        }
    }
}

impl EphemeralStore {
    pub fn restore_unfinished(&self, thread_id: Uuid) -> bool {
        self.lock()
            .get_mut(&thread_id.to_string())
            .is_some_and(EphemeralThread::restore)
    }

    #[must_use]
    pub fn versions(&self, thread_id: Uuid) -> Vec<ChatVersionView> {
        self.lock()
            .get(&thread_id.to_string())
            .map(EphemeralThread::version_views)
            .unwrap_or_default()
    }

    pub fn select_version(
        &self,
        thread_id: Uuid,
        message_id: Uuid,
        index: usize,
    ) -> Result<(), ChatStoreError> {
        self.lock()
            .get_mut(&thread_id.to_string())
            .ok_or(ChatStoreError::ThreadNotFound)?
            .select(message_id, index)
    }
}

#[cfg(test)]
#[path = "versions_tests.rs"]
mod tests;
