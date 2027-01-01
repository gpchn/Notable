use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};

pub const SYNC_FORMAT: u32 = 2;
pub const SYNC_CHANGE_FORMAT: u32 = 2;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Default)]
pub struct SyncNote {
    pub uid: String,
    pub parent_uid: Option<String>,
    pub title: String,
    pub content: String,
    pub created_at: i64,
    pub updated_at: i64,
    pub board_only: bool,
    pub ai_visibility: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Default)]
pub struct SyncCard {
    pub uid: String,
    pub note_uid: String,
    pub position: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Default)]
pub struct SyncColumn {
    pub uid: String,
    pub name: String,
    pub position: i64,
    pub cards: Vec<SyncCard>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Default)]
pub struct SyncBoard {
    pub uid: String,
    pub name: String,
    pub position: i64,
    pub columns: Vec<SyncColumn>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Default)]
pub struct SyncTombstone {
    pub kind: String,
    pub uid: String,
    pub deleted_at: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct SyncPayload {
    pub format: u32,
    #[serde(default)]
    pub notes: Vec<SyncNote>,
    #[serde(default)]
    pub boards: Vec<SyncBoard>,
    #[serde(default)]
    pub tombstones: Vec<SyncTombstone>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct SyncChange {
    pub kind: String,
    pub uid: String,
    #[serde(default)]
    pub base_hash: Option<String>,
    #[serde(default)]
    pub deleted_at: Option<i64>,
    #[serde(default)]
    pub note: Option<SyncNote>,
    #[serde(default)]
    pub board: Option<SyncBoard>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct SyncChangeSet {
    pub format: u32,
    #[serde(default)]
    pub changes: Vec<SyncChange>,
}

#[derive(Default)]
pub struct MergeOutcome {
    pub applied: bool,
    pub conflicts: usize,
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let digest = hasher.finalize();
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

fn links_to_uid(content: &str, id_to_uid: &HashMap<i64, String>) -> String {
    if !content.contains("](note:") {
        return content.to_string();
    }
    let mut out = String::with_capacity(content.len() + 16);
    let mut rest = content;
    while let Some(pos) = rest.find("](note:") {
        out.push_str(&rest[..pos + 7]);
        let after = &rest[pos + 7..];
        let digits_len = after.chars().take_while(|c| c.is_ascii_digit()).count();
        if digits_len > 0 {
            let digits = &after[..digits_len];
            if let Ok(id) = digits.parse::<i64>() {
                out.push_str("uid:");
                match id_to_uid.get(&id) {
                    Some(uid) => out.push_str(uid),
                    None => {
                        out.push_str("missing:");
                        out.push_str(digits);
                    }
                }
                rest = &after[digits_len..];
                continue;
            }
        }
        rest = after;
    }
    out.push_str(rest);
    out
}

fn links_to_local(content: &str, uid_to_id: &HashMap<String, i64>) -> String {
    if !content.contains("](note:uid:") {
        return content.to_string();
    }
    let mut out = String::with_capacity(content.len());
    let mut rest = content;
    while let Some(pos) = rest.find("](note:") {
        out.push_str(&rest[..pos + 7]);
        let after = &rest[pos + 7..];
        if let Some(after_uid) = after.strip_prefix("uid:") {
            if let Some(close) = after_uid.find(')') {
                let uid = &after_uid[..close];
                match uid_to_id.get(uid) {
                    Some(id) => out.push_str(&id.to_string()),
                    None => {
                        out.push_str("missing:");
                        out.push_str(uid);
                    }
                }
                out.push(')');
                rest = &after_uid[close + 1..];
                continue;
            }
        }
        rest = after;
    }
    out.push_str(rest);
    out
}

fn note_hash(note: &SyncNote) -> String {
    let bytes = serde_json::to_vec(&(
        &note.uid,
        &note.parent_uid,
        &note.title,
        &note.content,
        note.board_only,
        &note.ai_visibility,
    ))
    .unwrap_or_default();
    sha256_hex(&bytes)
}

fn board_hash(board: &SyncBoard) -> String {
    let bytes = serde_json::to_vec(board).unwrap_or_default();
    sha256_hex(&bytes)
}

pub type BaseKey = (String, String);

fn tombstone_key(kind: &str, uid: &str) -> BaseKey {
    ("tombstone".to_string(), format!("{kind}:{uid}"))
}

pub fn payload_hashes(payload: &SyncPayload) -> HashMap<BaseKey, String> {
    let mut map = HashMap::new();
    for note in &payload.notes {
        map.insert(("note".to_string(), note.uid.clone()), note_hash(note));
    }
    for board in &payload.boards {
        map.insert(("board".to_string(), board.uid.clone()), board_hash(board));
    }
    for tomb in &payload.tombstones {
        map.insert(tombstone_key(&tomb.kind, &tomb.uid), "1".to_string());
    }
    map
}

fn collect_boards(conn: &Connection) -> Result<HashMap<String, (i64, SyncBoard)>, String> {
    let mut stmt = conn
        .prepare("SELECT id, uid, name, position FROM boards ORDER BY position, id")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, i64>(3)?,
            ))
        })
        .map_err(|e| e.to_string())?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| e.to_string())?;
    drop(stmt);
    let mut out = HashMap::new();
    for (id, uid, name, position) in rows {
        let mut cstmt = conn
            .prepare("SELECT id, uid, name, position FROM columns WHERE board_id=?1 ORDER BY position, id")
            .map_err(|e| e.to_string())?;
        let cols = cstmt
            .query_map(params![id], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, i64>(3)?,
                ))
            })
            .map_err(|e| e.to_string())?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|e| e.to_string())?;
        drop(cstmt);
        let mut columns = Vec::with_capacity(cols.len());
        for (col_id, col_uid, col_name, col_pos) in cols {
            let mut kstmt = conn
                .prepare(
                    "SELECT c.uid, n.uid, c.position FROM cards c
                     JOIN notes n ON n.id=c.note_id
                     WHERE c.column_id=?1 AND n.deleted_at IS NULL AND n.external_path IS NULL
                     ORDER BY c.position, c.id",
                )
                .map_err(|e| e.to_string())?;
            let cards = kstmt
                .query_map(params![col_id], |r| {
                    Ok(SyncCard {
                        uid: r.get(0)?,
                        note_uid: r.get(1)?,
                        position: r.get(2)?,
                    })
                })
                .map_err(|e| e.to_string())?
                .collect::<rusqlite::Result<Vec<_>>>()
                .map_err(|e| e.to_string())?;
            drop(kstmt);
            columns.push(SyncColumn {
                uid: col_uid,
                name: col_name,
                position: col_pos,
                cards,
            });
        }
        out.insert(
            uid.clone(),
            (
                id,
                SyncBoard {
                    uid,
                    name,
                    position,
                    columns,
                },
            ),
        );
    }
    Ok(out)
}

fn collect_local_notes(
    conn: &Connection,
) -> Result<HashMap<String, (i64, SyncNote)>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, uid, parent_id, title, content, created_at, updated_at, board_only, ai_visibility
             FROM notes WHERE deleted_at IS NULL AND external_path IS NULL ORDER BY id",
        )
        .map_err(|e| e.to_string())?;
    let raw = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<i64>>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, i64>(5)?,
                r.get::<_, i64>(6)?,
                r.get::<_, i64>(7)?,
                r.get::<_, String>(8)?,
            ))
        })
        .map_err(|e| e.to_string())?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| e.to_string())?;
    let id_to_uid: HashMap<i64, String> = raw
        .iter()
        .map(|row| (row.0, row.1.clone()))
        .collect();
    let mut out = HashMap::new();
    for (id, uid, parent_id, title, content, created_at, updated_at, board_only, visibility) in raw
    {
        let parent_uid = parent_id.and_then(|pid| id_to_uid.get(&pid).cloned());
        let content = links_to_uid(&content, &id_to_uid);
        out.insert(
            uid.clone(),
            (
                id,
                SyncNote {
                    uid,
                    parent_uid,
                    title,
                    content,
                    created_at,
                    updated_at,
                    board_only: board_only != 0,
                    ai_visibility: visibility,
                },
            ),
        );
    }
    Ok(out)
}

fn collect_tombstones(
    conn: &Connection,
) -> Result<Vec<SyncTombstone>, String> {
    let active_notes: HashSet<String> = collect_local_notes(conn)?
        .into_keys()
        .collect();
    let active_boards: HashSet<String> = collect_boards(conn)?.into_keys().collect();
    let mut out = Vec::new();
    for tomb in crate::db::list_sync_tombstones(conn).map_err(|e| e.to_string())? {
        if (tomb.kind == "note" && active_notes.contains(&tomb.uid))
            || (tomb.kind == "board" && active_boards.contains(&tomb.uid))
        {
            continue;
        }
        out.push(SyncTombstone {
            kind: tomb.kind,
            uid: tomb.uid,
            deleted_at: tomb.deleted_at,
        });
    }
    Ok(out)
}

pub fn collect_payload(conn: &Connection) -> Result<SyncPayload, String> {
    let mut notes: Vec<SyncNote> = collect_local_notes(conn)?
        .into_values()
        .map(|(_, note)| note)
        .collect();
    notes.sort_by(|a, b| a.uid.cmp(&b.uid));
    let mut boards: Vec<SyncBoard> = collect_boards(conn)?
        .into_values()
        .map(|(_, board)| board)
        .collect();
    boards.sort_by_key(|b| (b.position, b.uid.clone()));
    let tombstones = collect_tombstones(conn)?;
    Ok(SyncPayload {
        format: SYNC_FORMAT,
        notes,
        boards,
        tombstones,
    })
}

pub fn read_base(conn: &Connection) -> Result<HashMap<BaseKey, String>, String> {
    let mut stmt = conn
        .prepare("SELECT kind, uid, hash FROM sync_base")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| {
            Ok((
                (r.get::<_, String>(0)?, r.get::<_, String>(1)?),
                r.get::<_, String>(2)?,
            ))
        })
        .map_err(|e| e.to_string())?
        .collect::<rusqlite::Result<HashMap<_, _>>>()
        .map_err(|e| e.to_string())?;
    Ok(rows)
}

pub fn write_base_tx(
    conn: &Connection,
    hashes: &HashMap<BaseKey, String>,
) -> Result<(), String> {
    conn.execute("DELETE FROM sync_base", [])
        .map_err(|e| e.to_string())?;
    for ((kind, uid), hash) in hashes {
        conn.execute(
            "INSERT INTO sync_base(kind, uid, hash) VALUES(?1, ?2, ?3)",
            params![kind, uid, hash],
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(test)]
pub fn write_base(conn: &Connection, hashes: &HashMap<BaseKey, String>) -> Result<(), String> {
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    write_base_tx(&tx, hashes)?;
    tx.commit().map_err(|e| e.to_string())
}

pub fn local_needs_push(conn: &Connection) -> Result<bool, String> {
    let payload = collect_payload(conn)?;
    let local = payload_hashes(&payload);
    let base = read_base(conn)?;
    Ok(local != base)
}

fn build_changes_from_payload(
    payload: &SyncPayload,
    base: &HashMap<BaseKey, String>,
    tombstones: &HashMap<BaseKey, i64>,
    now: i64,
) -> SyncChangeSet {
    let mut changes = Vec::new();
    let mut local_note_uids = HashSet::new();
    let mut local_board_uids = HashSet::new();
    for note in &payload.notes {
        local_note_uids.insert(note.uid.clone());
        let key = ("note".to_string(), note.uid.clone());
        let hash = note_hash(note);
        let base_hash = base.get(&key).cloned();
        if base_hash.as_deref() != Some(hash.as_str()) {
            changes.push(SyncChange {
                kind: "note".into(),
                uid: note.uid.clone(),
                base_hash,
                deleted_at: None,
                note: Some(note.clone()),
                board: None,
            });
        }
    }
    for board in &payload.boards {
        local_board_uids.insert(board.uid.clone());
        let key = ("board".to_string(), board.uid.clone());
        let hash = board_hash(board);
        let base_hash = base.get(&key).cloned();
        if base_hash.as_deref() != Some(hash.as_str()) {
            changes.push(SyncChange {
                kind: "board".into(),
                uid: board.uid.clone(),
                base_hash,
                deleted_at: None,
                note: None,
                board: Some(board.clone()),
            });
        }
    }
    let mut emitted = HashSet::new();
    for ((kind, uid), base_hash) in base {
        if kind != "note" && kind != "board" {
            continue;
        }
        let present = if kind == "note" {
            local_note_uids.contains(uid)
        } else {
            local_board_uids.contains(uid)
        };
        if present {
            continue;
        }
        let deleted_at = tombstones
            .get(&(kind.clone(), uid.clone()))
            .copied()
            .unwrap_or(now);
        changes.push(SyncChange {
            kind: kind.clone(),
            uid: uid.clone(),
            base_hash: Some(base_hash.clone()),
            deleted_at: Some(deleted_at),
            note: None,
            board: None,
        });
        emitted.insert((kind.clone(), uid.clone()));
    }
    for tomb in &payload.tombstones {
        if tomb.kind != "note" && tomb.kind != "board" {
            continue;
        }
        let entity_key = (tomb.kind.clone(), tomb.uid.clone());
        if emitted.contains(&entity_key) {
            continue;
        }
        let present = if tomb.kind == "note" {
            local_note_uids.contains(&tomb.uid)
        } else {
            local_board_uids.contains(&tomb.uid)
        };
        if present || base.contains_key(&entity_key) {
            continue;
        }
        let tkey = tombstone_key(&tomb.kind, &tomb.uid);
        if base.contains_key(&tkey) {
            continue;
        }
        changes.push(SyncChange {
            kind: tomb.kind.clone(),
            uid: tomb.uid.clone(),
            base_hash: None,
            deleted_at: Some(tomb.deleted_at),
            note: None,
            board: None,
        });
        emitted.insert(entity_key);
    }
    changes.sort_by(|a, b| {
        (a.kind.as_str(), a.uid.as_str(), a.deleted_at)
            .cmp(&(b.kind.as_str(), b.uid.as_str(), b.deleted_at))
    });
    SyncChangeSet {
        format: SYNC_CHANGE_FORMAT,
        changes,
    }
}

pub fn build_local_changes(
    conn: &Connection,
) -> Result<(SyncChangeSet, HashMap<BaseKey, String>), String> {
    let payload = collect_payload(conn)?;
    let base = read_base(conn)?;
    let tombstones = read_tombstone_map(conn)?;
    let local_hashes = payload_hashes(&payload);
    let changes = build_changes_from_payload(&payload, &base, &tombstones, crate::db::now_ms());
    Ok((changes, local_hashes))
}

pub fn change_set_payload(changes: &SyncChangeSet) -> SyncPayload {
    let mut payload = SyncPayload {
        format: SYNC_FORMAT,
        notes: Vec::new(),
        boards: Vec::new(),
        tombstones: Vec::new(),
    };
    for change in &changes.changes {
        if change.kind != "note" && change.kind != "board" {
            continue;
        }
        if let Some(deleted_at) = change.deleted_at {
            payload.tombstones.push(SyncTombstone {
                kind: change.kind.clone(),
                uid: change.uid.clone(),
                deleted_at,
            });
        } else if change.kind == "note" {
            if let Some(note) = &change.note {
                payload.notes.push(note.clone());
            }
        } else if let Some(board) = &change.board {
            payload.boards.push(board.clone());
        }
    }
    payload
}

pub fn apply_change_set_to_base(base: &mut HashMap<BaseKey, String>, changes: &SyncChangeSet) {
    for change in &changes.changes {
        if change.kind != "note" && change.kind != "board" {
            continue;
        }
        let entity_key = (change.kind.clone(), change.uid.clone());
        let tkey = tombstone_key(&change.kind, &change.uid);
        if change.deleted_at.is_some() {
            base.remove(&entity_key);
            base.insert(tkey, "1".to_string());
        } else if change.kind == "note" {
            if let Some(note) = &change.note {
                base.insert(entity_key, note_hash(note));
                base.remove(&tkey);
            }
        } else if let Some(board) = &change.board {
            base.insert(entity_key, board_hash(board));
            base.remove(&tkey);
        }
    }
}

fn read_tombstone_map(conn: &Connection) -> Result<HashMap<BaseKey, i64>, String> {
    let mut map = HashMap::new();
    for tomb in crate::db::list_sync_tombstones(conn).map_err(|e| e.to_string())? {
        map.insert((tomb.kind, tomb.uid), tomb.deleted_at);
    }
    Ok(map)
}

fn active_note_ids_by_uid(conn: &Connection) -> Result<HashMap<String, i64>, String> {
    let mut stmt = conn
        .prepare("SELECT uid, id FROM notes WHERE deleted_at IS NULL AND external_path IS NULL")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))
        .map_err(|e| e.to_string())?
        .collect::<rusqlite::Result<HashMap<_, _>>>()
        .map_err(|e| e.to_string())?;
    Ok(rows)
}

fn deleted_note_id_by_uid(conn: &Connection) -> Result<HashMap<String, i64>, String> {
    let mut stmt = conn
        .prepare("SELECT uid, id FROM notes WHERE deleted_at IS NOT NULL ORDER BY id")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))
        .map_err(|e| e.to_string())?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| e.to_string())?;
    let mut map = HashMap::new();
    for (uid, id) in rows {
        map.entry(uid).or_insert(id);
    }
    Ok(map)
}

fn touch_tombstone(
    tx: &Connection,
    kind: &str,
    uid: &str,
    deleted_at: i64,
) -> Result<(), String> {
    crate::db::record_sync_tombstone(tx, kind, uid, deleted_at).map_err(|e| e.to_string())
}

fn remove_tombstone(tx: &Connection, kind: &str, uid: &str) -> Result<(), String> {
    tx.execute(
        "DELETE FROM sync_tombstones WHERE kind=?1 AND uid=?2",
        params![kind, uid],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

enum NoteOp {
    Upsert {
        existing_id: Option<i64>,
        note: SyncNote,
    },
    Copy {
        source: SyncNote,
    },
    Delete {
        id: i64,
    },
}

enum BoardOp {
    Upsert {
        existing_id: Option<i64>,
        board: SyncBoard,
    },
    Copy {
        source: SyncBoard,
    },
    Delete {
        id: i64,
    },
}

fn upsert_note(tx: &Connection, existing_id: Option<i64>, note: &SyncNote) -> Result<i64, String> {
    let id = if let Some(id) = existing_id {
        let old_state: Option<(Option<i64>, Option<i64>)> = tx
            .query_row(
                "SELECT deleted_at, trash_root FROM notes WHERE id=?1",
                params![id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        if let Some((Some(_), Some(root))) = old_state {
            if root == id {
                tx.execute(
                    "UPDATE notes SET trash_root=id
                     WHERE trash_root=?1 AND deleted_at IS NOT NULL AND id<>?1",
                    params![id],
                )
                .map_err(|e| e.to_string())?;
            }
        }
        tx.execute(
            "UPDATE notes SET title=?2, content=?3, created_at=?4, updated_at=?5,
                    board_only=?6, ai_visibility=?7, deleted_at=NULL, trash_root=NULL,
                    external_path=NULL, parent_id=NULL WHERE id=?1",
            params![
                id,
                note.title,
                note.content,
                note.created_at,
                note.updated_at,
                if note.board_only { 1 } else { 0 },
                crate::db::normalize_ai_visibility(&note.ai_visibility)
            ],
        )
        .map_err(|e| e.to_string())?;
        id
    } else {
        tx.execute(
            "INSERT INTO notes(parent_id, title, content, created_at, updated_at, board_only, uid, ai_visibility)
             VALUES(NULL, ?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                note.title,
                note.content,
                note.created_at,
                note.updated_at,
                if note.board_only { 1 } else { 0 },
                note.uid,
                crate::db::normalize_ai_visibility(&note.ai_visibility)
            ],
        )
        .map_err(|e| e.to_string())?;
        tx.last_insert_rowid()
    };
    Ok(id)
}

fn upsert_card(
    tx: &Connection,
    column_id: i64,
    note_id: i64,
    position: i64,
    card_uid: &str,
) -> Result<(), String> {
    let existing: Option<i64> = tx
        .query_row(
            "SELECT id FROM cards WHERE uid=?1",
            params![card_uid],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    if let Some(card_id) = existing {
        tx.execute(
            "UPDATE cards SET column_id=?2, note_id=?3, position=?4 WHERE id=?1",
            params![card_id, column_id, note_id, position],
        )
        .map_err(|e| e.to_string())?;
    } else {
        tx.execute(
            "INSERT INTO cards(column_id, note_id, position, uid) VALUES(?1, ?2, ?3, ?4)",
            params![column_id, note_id, position, card_uid],
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn insert_board(
    tx: &Connection,
    board: &SyncBoard,
    note_ids: &HashMap<String, i64>,
    fresh_uids: bool,
) -> Result<i64, String> {
    let board_uid = if fresh_uids {
        crate::db::new_uid(tx).map_err(|e| e.to_string())?
    } else {
        board.uid.clone()
    };
    let max_pos: i64 = tx
        .query_row("SELECT COALESCE(MAX(position), -1) FROM boards", [], |r| r.get(0))
        .map_err(|e| e.to_string())?;
    let position = if fresh_uids {
        max_pos + 1
    } else {
        board.position
    };
    tx.execute(
        "INSERT INTO boards(name, position, uid) VALUES(?1, ?2, ?3)",
        params![board.name, position, board_uid],
    )
    .map_err(|e| e.to_string())?;
    let board_id = tx.last_insert_rowid();
    for column in &board.columns {
        let column_uid = if fresh_uids {
            crate::db::new_uid(tx).map_err(|e| e.to_string())?
        } else {
            column.uid.clone()
        };
        tx.execute(
            "INSERT INTO columns(board_id, name, position, uid) VALUES(?1, ?2, ?3, ?4)",
            params![board_id, column.name, column.position, column_uid],
        )
        .map_err(|e| e.to_string())?;
        let column_id = tx.last_insert_rowid();
        for card in &column.cards {
            let Some(&note_id) = note_ids.get(&card.note_uid) else {
                continue;
            };
            let card_uid = if fresh_uids {
                crate::db::new_uid(tx).map_err(|e| e.to_string())?
            } else {
                card.uid.clone()
            };
            upsert_card(tx, column_id, note_id, card.position, &card_uid)?;
        }
    }
    Ok(board_id)
}

fn replace_board(
    tx: &Connection,
    board_id: i64,
    board: &SyncBoard,
    note_ids: &HashMap<String, i64>,
) -> Result<(), String> {
    tx.execute(
        "UPDATE boards SET name=?2, position=?3 WHERE id=?1",
        params![board_id, board.name, board.position],
    )
    .map_err(|e| e.to_string())?;
    tx.execute("DELETE FROM columns WHERE board_id=?1", params![board_id])
        .map_err(|e| e.to_string())?;
    for column in &board.columns {
        tx.execute(
            "INSERT INTO columns(board_id, name, position, uid) VALUES(?1, ?2, ?3, ?4)",
            params![board_id, column.name, column.position, column.uid],
        )
        .map_err(|e| e.to_string())?;
        let column_id = tx.last_insert_rowid();
        for card in &column.cards {
            let Some(&note_id) = note_ids.get(&card.note_uid) else {
                continue;
            };
            upsert_card(tx, column_id, note_id, card.position, &card.uid)?;
        }
    }
    Ok(())
}

fn conflict_title(title: &str) -> String {
    if title.trim().is_empty() {
        "未命名笔记（冲突副本）".to_string()
    } else {
        format!("{title}（冲突副本）")
    }
}

#[cfg(test)]
pub fn merge_remote(conn: &Connection, remote: &SyncPayload) -> Result<MergeOutcome, String> {
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    let outcome = merge_remote_tx(&tx, remote)?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(outcome)
}

pub fn merge_remote_tx(conn: &Connection, remote: &SyncPayload) -> Result<MergeOutcome, String> {
    if remote.format != SYNC_FORMAT {
        return Err(format!("不支持的同步格式：{}", remote.format));
    }
    let local_notes = collect_local_notes(conn)?;
    let local_boards = collect_boards(conn)?;
    let local_tombstones = read_tombstone_map(conn)?;
    let base = read_base(conn)?;
    let remote_notes: HashMap<String, &SyncNote> = remote
        .notes
        .iter()
        .map(|n| (n.uid.clone(), n))
        .collect();
    let remote_boards: HashMap<String, &SyncBoard> = remote
        .boards
        .iter()
        .map(|b| (b.uid.clone(), b))
        .collect();
    let remote_tombstones: HashMap<(String, String), &SyncTombstone> = remote
        .tombstones
        .iter()
        .map(|t| ((t.kind.clone(), t.uid.clone()), t))
        .collect();

    let mut note_ops: Vec<NoteOp> = Vec::new();
    let mut board_ops: Vec<BoardOp> = Vec::new();
    let mut tombstone_adds: Vec<(String, String, i64)> = Vec::new();
    let mut tombstone_removes: Vec<(String, String)> = Vec::new();
    let mut conflicts = 0usize;
    let now = crate::db::now_ms();

    let mut note_uids: HashSet<String> = HashSet::new();
    note_uids.extend(local_notes.keys().cloned());
    note_uids.extend(remote_notes.keys().cloned());
    for (kind, uid) in local_tombstones.keys() {
        if kind == "note" {
            note_uids.insert(uid.clone());
        }
    }
    for (kind, uid) in remote_tombstones.keys() {
        if kind == "note" {
            note_uids.insert(uid.clone());
        }
    }
    let mut note_uids: Vec<String> = note_uids.into_iter().collect();
    note_uids.sort();

    let mut delete_note_uids: HashSet<String> = HashSet::new();
    for uid in note_uids {
        let l = local_notes.get(&uid).map(|(_, n)| n.clone());
        let r = remote_notes.get(&uid).copied().cloned();
        let l_tomb = local_tombstones.get(&("note".to_string(), uid.clone())).copied();
        let r_tomb = remote_tombstones
            .get(&("note".to_string(), uid.clone()))
            .map(|t| t.deleted_at);
        let base_hash = base.get(&("note".to_string(), uid.clone())).cloned();
        match (l, r) {
            (Some(local), Some(remote_note)) => {
                if l_tomb.is_some() {
                    tombstone_removes.push(("note".to_string(), uid.clone()));
                }
                let lh = note_hash(&local);
                let rh = note_hash(&remote_note);
                if lh == rh {
                    continue;
                }
                if base_hash.as_deref() == Some(lh.as_str()) {
                    let existing = local_notes.get(&uid).map(|(id, _)| *id);
                    note_ops.push(NoteOp::Upsert {
                        existing_id: existing,
                        note: remote_note,
                    });
                } else if base_hash.as_deref() == Some(rh.as_str()) {
                    continue;
                } else {
                    note_ops.push(NoteOp::Copy {
                        source: remote_note,
                    });
                    conflicts += 1;
                }
            }
            (Some(local), None) => {
                if r_tomb.is_some() {
                    let lh = note_hash(&local);
                    if base_hash.as_deref() == Some(lh.as_str()) {
                        let existing = local_notes.get(&uid).map(|(id, _)| *id);
                        if let Some(id) = existing {
                            delete_note_uids.insert(uid.clone());
                            note_ops.push(NoteOp::Delete { id });
                        }
                    }
                } else {
                    // 远端没有该笔记也没有墓碑，保留本地并在推送时补回。
                    if l_tomb.is_some() {
                        tombstone_removes.push(("note".to_string(), uid.clone()));
                    }
                }
            }
            (None, Some(remote_note)) => {
                let rh = note_hash(&remote_note);
                if l_tomb.is_some() {
                    if base_hash.as_deref() == Some(rh.as_str()) {
                        // 本地删除且远端未变化，保留删除并推送。
                        continue;
                    }
                    // 远端已修改（或基线未知），修改优先，恢复本地笔记。
                    tombstone_removes.push(("note".to_string(), uid.clone()));
                }
                let deleted_id = deleted_note_id_by_uid(conn)?.get(&uid).copied();
                note_ops.push(NoteOp::Upsert {
                    existing_id: deleted_id,
                    note: remote_note,
                });
            }
            (None, None) => {
                if let Some(at) = r_tomb {
                    if l_tomb.is_none() {
                        tombstone_adds.push(("note".to_string(), uid.clone(), at));
                    }
                }
            }
        }
    }

    let mut board_uids: HashSet<String> = HashSet::new();
    board_uids.extend(local_boards.keys().cloned());
    board_uids.extend(remote_boards.keys().cloned());
    for (kind, uid) in local_tombstones.keys() {
        if kind == "board" {
            board_uids.insert(uid.clone());
        }
    }
    for (kind, uid) in remote_tombstones.keys() {
        if kind == "board" {
            board_uids.insert(uid.clone());
        }
    }
    let mut board_uids: Vec<String> = board_uids.into_iter().collect();
    board_uids.sort();
    for uid in board_uids {
        let l = local_boards.get(&uid).map(|(id, b)| (*id, b.clone()));
        let r = remote_boards.get(&uid).map(|b| (*b).clone());
        let l_tomb = local_tombstones.get(&("board".to_string(), uid.clone())).copied();
        let r_tomb = remote_tombstones
            .get(&("board".to_string(), uid.clone()))
            .map(|t| t.deleted_at);
        let base_hash = base.get(&("board".to_string(), uid.clone())).cloned();
        match (l, r) {
            (Some((local_id, local_board)), Some(remote_board)) => {
                if l_tomb.is_some() {
                    tombstone_removes.push(("board".to_string(), uid.clone()));
                }
                let lh = board_hash(&local_board);
                let rh = board_hash(&remote_board);
                if lh == rh {
                    continue;
                }
                if base_hash.as_deref() == Some(lh.as_str()) {
                    board_ops.push(BoardOp::Upsert {
                        existing_id: Some(local_id),
                        board: remote_board,
                    });
                } else if base_hash.as_deref() == Some(rh.as_str()) {
                    continue;
                } else {
                    board_ops.push(BoardOp::Copy {
                        source: remote_board,
                    });
                    conflicts += 1;
                }
            }
            (Some((local_id, local_board)), None) => {
                if r_tomb.is_some() {
                    let lh = board_hash(&local_board);
                    if base_hash.as_deref() == Some(lh.as_str()) {
                        board_ops.push(BoardOp::Delete { id: local_id });
                    }
                }
            }
            (None, Some(remote_board)) => {
                let rh = board_hash(&remote_board);
                if l_tomb.is_some() {
                    if base_hash.as_deref() == Some(rh.as_str()) {
                        continue;
                    }
                    tombstone_removes.push(("board".to_string(), uid.clone()));
                }
                board_ops.push(BoardOp::Upsert {
                    existing_id: None,
                    board: remote_board,
                });
            }
            (None, None) => {
                if let Some(at) = r_tomb {
                    if l_tomb.is_none() {
                        tombstone_adds.push(("board".to_string(), uid.clone(), at));
                    }
                }
            }
        }
    }

    let mut applied = false;
    let tx: &Connection = conn;
    for (kind, uid) in tombstone_removes {
        remove_tombstone(&tx, &kind, &uid)?;
    }
    for (kind, uid, deleted_at) in tombstone_adds {
        touch_tombstone(&tx, &kind, &uid, deleted_at)?;
    }
    let mut pending_parents: Vec<(i64, Option<String>)> = Vec::new();
    let mut pending_links: Vec<(i64, String)> = Vec::new();
    for op in note_ops {
        match op {
            NoteOp::Upsert { existing_id, note } => {
                let parent_uid = note.parent_uid.clone();
                let content = note.content.clone();
                let id = upsert_note(&tx, existing_id, &note)?;
                pending_parents.push((id, parent_uid));
                pending_links.push((id, content));
                applied = true;
            }
            NoteOp::Copy { source } => {
                let mut copy = source;
                copy.uid = String::new();
                copy.title = conflict_title(&copy.title);
                copy.board_only = false;
                copy.created_at = now;
                copy.updated_at = now;
                let fresh_uid = crate::db::new_uid(&tx).map_err(|e| e.to_string())?;
                copy.uid = fresh_uid;
                let parent_uid = copy.parent_uid.clone();
                let content = copy.content.clone();
                let id = upsert_note(&tx, None, &copy)?;
                pending_parents.push((id, parent_uid));
                pending_links.push((id, content));
                applied = true;
            }
            NoteOp::Delete { id } => {
                let uid: Option<String> = tx
                    .query_row("SELECT uid FROM notes WHERE id=?1", params![id], |r| r.get(0))
                    .optional()
                    .map_err(|e| e.to_string())?;
                let changed = tx
                    .execute(
                        "UPDATE notes SET deleted_at=?2, trash_root=?1 WHERE id=?1 AND deleted_at IS NULL",
                        params![id, now],
                    )
                    .map_err(|e| e.to_string())?;
                if changed > 0 {
                    if let Some(uid) = uid.filter(|u| !u.is_empty()) {
                        touch_tombstone(&tx, "note", &uid, now)?;
                    }
                    applied = true;
                }
            }
        }
    }
    // 重新解析父级 uid，避免批量新增/移动后父级尚未落库，并打断并发移动形成的环。
    let note_ids = active_note_ids_by_uid(&tx)?;
    let mut parent_map: HashMap<i64, Option<i64>> = {
        let mut stmt = tx
            .prepare("SELECT id, parent_id FROM notes WHERE deleted_at IS NULL AND external_path IS NULL")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Option<i64>>(1)?)))
            .map_err(|e| e.to_string())?
            .collect::<rusqlite::Result<HashMap<_, _>>>()
            .map_err(|e| e.to_string())?;
        rows
    };
    let mut pending_ids = Vec::new();
    for (id, parent_uid) in pending_parents {
        let parent_id = parent_uid
            .as_deref()
            .and_then(|p| note_ids.get(p).copied())
            .filter(|pid| *pid != id);
        parent_map.insert(id, parent_id);
        pending_ids.push(id);
    }
    for id in &pending_ids {
        let mut seen = HashSet::new();
        seen.insert(*id);
        let mut cur = parent_map.get(id).copied().flatten();
        let mut cycle = false;
        while let Some(pid) = cur {
            if !seen.insert(pid) {
                cycle = true;
                break;
            }
            cur = parent_map.get(&pid).copied().flatten();
        }
        if cycle {
            parent_map.insert(*id, None);
        }
    }
    for id in pending_ids {
        let parent_id = parent_map.get(&id).copied().flatten();
        tx.execute(
            "UPDATE notes SET parent_id=?2 WHERE id=?1",
            params![id, parent_id],
        )
        .map_err(|e| e.to_string())?;
    }
    if !delete_note_uids.is_empty() {
        tx.execute(
            "UPDATE notes SET parent_id=NULL, updated_at=?1
             WHERE deleted_at IS NULL AND parent_id IN (SELECT id FROM notes WHERE deleted_at IS NOT NULL)",
            params![now],
        )
        .map_err(|e| e.to_string())?;
    }
    let note_ids = active_note_ids_by_uid(&tx)?;
    let uid_to_id: HashMap<String, i64> = note_ids
        .iter()
        .map(|(uid, id)| (uid.clone(), *id))
        .collect();
    for (id, canonical) in pending_links {
        let content = links_to_local(&canonical, &uid_to_id);
        tx.execute(
            "UPDATE notes SET content=?2 WHERE id=?1",
            params![id, content],
        )
        .map_err(|e| e.to_string())?;
        crate::db::sync_links(&tx, id, &content).map_err(|e| e.to_string())?;
    }
    for op in board_ops {
        match op {
            BoardOp::Upsert {
                existing_id,
                board,
            } => {
                if let Some(id) = existing_id {
                    replace_board(&tx, id, &board, &note_ids)?;
                } else {
                    insert_board(&tx, &board, &note_ids, false)?;
                }
                applied = true;
            }
            BoardOp::Copy { source } => {
                let mut copy = source;
                copy.name = format!("{}（冲突副本）", copy.name);
                insert_board(&tx, &copy, &note_ids, true)?;
                applied = true;
            }
            BoardOp::Delete { id } => {
                let board_uid: Option<String> = tx
                    .query_row("SELECT uid FROM boards WHERE id=?1", params![id], |r| r.get(0))
                    .optional()
                    .map_err(|e| e.to_string())?;
                tx.execute("DELETE FROM boards WHERE id=?1", params![id])
                    .map_err(|e| e.to_string())?;
                tx.execute(
                    "UPDATE notes SET board_only=0 WHERE board_only=1 AND id NOT IN (SELECT note_id FROM cards)",
                    [],
                )
                .map_err(|e| e.to_string())?;
                if let Some(board_uid) = board_uid.filter(|u| !u.is_empty()) {
                    touch_tombstone(&tx, "board", &board_uid, now)?;
                }
                applied = true;
            }
        }
    }
    tx.execute(
        "UPDATE notes SET board_only=0 WHERE board_only=1 AND id NOT IN (SELECT note_id FROM cards)",
        [],
    )
    .map_err(|e| e.to_string())?;
    Ok(MergeOutcome {
        applied,
        conflicts,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open_db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        crate::db::test_prepare(&conn).unwrap();
        conn
    }

    fn create_note(conn: &Connection, title: &str, content: &str) -> String {
        let id = crate::db::create_note(conn, None, title, content).unwrap();
        conn.query_row(
            "SELECT uid FROM notes WHERE id=?1",
            params![id],
            |r| r.get(0),
        )
        .unwrap()
    }

    fn set_note(conn: &Connection, uid: &str, title: &str, content: &str) {
        let id: i64 = conn
            .query_row("SELECT id FROM notes WHERE uid=?1", params![uid], |r| r.get(0))
            .unwrap();
        crate::db::update_note(conn, id, title, content).unwrap();
    }

    fn payload_for(conn: &Connection) -> SyncPayload {
        collect_payload(conn).unwrap()
    }

    fn seed_base(conn: &Connection, payload: &SyncPayload) {
        write_base(conn, &payload_hashes(payload)).unwrap();
    }

    #[test]
    fn merges_remote_update_when_local_unchanged() {
        let conn = open_db();
        let uid = create_note(&conn, "base", "base body");
        let base_payload = payload_for(&conn);
        seed_base(&conn, &base_payload);

        let mut remote = base_payload.clone();
        let n = remote.notes.iter_mut().find(|n| n.uid == uid).unwrap();
        n.title = "remote title".into();
        n.content = "remote body".into();
        n.updated_at += 10;

        let outcome = merge_remote(&conn, &remote).unwrap();
        assert!(outcome.applied);
        assert_eq!(outcome.conflicts, 0);
        let (_, note) = collect_local_notes(&conn).unwrap().remove(&uid).unwrap();
        assert_eq!(note.title, "remote title");
        assert_eq!(note.content, "remote body");
        seed_base(&conn, &remote);
        assert!(!local_needs_push(&conn).unwrap());
    }

    #[test]
    fn conflict_keeps_local_and_creates_remote_copy() {
        let conn = open_db();
        let uid = create_note(&conn, "base", "base body");
        let base_payload = payload_for(&conn);
        seed_base(&conn, &base_payload);
        set_note(&conn, &uid, "local title", "local body");

        let mut remote = base_payload.clone();
        let n = remote.notes.iter_mut().find(|n| n.uid == uid).unwrap();
        n.title = "remote title".into();
        n.content = "remote body".into();
        n.updated_at += 10;

        let outcome = merge_remote(&conn, &remote).unwrap();
        assert!(outcome.applied);
        assert_eq!(outcome.conflicts, 1);
        let local = collect_local_notes(&conn).unwrap();
        assert_eq!(local.len(), 2);
        assert_eq!(local[&uid].1.content, "local body");
        let copy = local
            .values()
            .find(|(_, n)| n.uid != uid)
            .map(|(_, n)| n.clone())
            .unwrap();
        assert_eq!(copy.content, "remote body");
        assert!(copy.title.contains("冲突副本"));
    }

    #[test]
    fn remote_tombstone_deletes_unchanged_local_note() {
        let conn = open_db();
        let uid = create_note(&conn, "note", "body");
        let base_payload = payload_for(&conn);
        seed_base(&conn, &base_payload);

        let remote = SyncPayload {
            format: SYNC_FORMAT,
            notes: vec![],
            boards: vec![],
            tombstones: vec![SyncTombstone {
                kind: "note".into(),
                uid: uid.clone(),
                deleted_at: 12345,
            }],
        };
        let outcome = merge_remote(&conn, &remote).unwrap();
        assert!(outcome.applied);
        assert!(collect_local_notes(&conn).unwrap().is_empty());
        let tomb = read_tombstone_map(&conn).unwrap();
        assert!(tomb.contains_key(&("note".to_string(), uid)));
    }

    #[test]
    fn modified_note_survives_remote_tombstone() {
        let conn = open_db();
        let uid = create_note(&conn, "note", "body");
        let base_payload = payload_for(&conn);
        seed_base(&conn, &base_payload);
        set_note(&conn, &uid, "edited", "edited body");

        let remote = SyncPayload {
            format: SYNC_FORMAT,
            notes: vec![],
            boards: vec![],
            tombstones: vec![SyncTombstone {
                kind: "note".into(),
                uid: uid.clone(),
                deleted_at: 12345,
            }],
        };
        let outcome = merge_remote(&conn, &remote).unwrap();
        assert!(!outcome.applied);
        let local = collect_local_notes(&conn).unwrap();
        assert_eq!(local[&uid].1.content, "edited body");
        let tomb = read_tombstone_map(&conn).unwrap();
        assert!(!tomb.contains_key(&("note".to_string(), uid)));
    }

    #[test]
    fn build_local_changes_is_incremental_and_updates_base() {
        let conn = open_db();
        let uid1 = create_note(&conn, "one", "body one");
        let uid2 = create_note(&conn, "two", "body two");
        let old_payload = payload_for(&conn);
        let base = payload_hashes(&old_payload);
        seed_base(&conn, &old_payload);

        set_note(&conn, &uid1, "one changed", "body one changed");
        let id2: i64 = conn
            .query_row("SELECT id FROM notes WHERE uid=?1", params![uid2], |r| r.get(0))
            .unwrap();
        crate::db::delete_note(&conn, id2).unwrap();
        let uid3 = create_note(&conn, "three", "body three");
        let uid4 = create_note(&conn, "temp", "temp");
        let id4: i64 = conn
            .query_row("SELECT id FROM notes WHERE uid=?1", params![uid4], |r| r.get(0))
            .unwrap();
        crate::db::delete_note(&conn, id4).unwrap();

        let (changes, local_hashes) = build_local_changes(&conn).unwrap();
        assert_eq!(changes.changes.len(), 4);
        let change_for = |uid: &str| {
            changes
                .changes
                .iter()
                .find(|c| c.uid == uid)
                .unwrap()
        };
        let c1 = change_for(&uid1);
        assert!(c1.deleted_at.is_none());
        assert!(c1.base_hash.is_some());
        assert_eq!(c1.note.as_ref().unwrap().title, "one changed");
        let c2 = change_for(&uid2);
        assert!(c2.deleted_at.is_some());
        assert_eq!(c2.base_hash.as_deref(), base.get(&("note".into(), uid2.clone())).map(String::as_str));
        assert!(c2.note.is_none());
        let c3 = change_for(&uid3);
        assert!(c3.base_hash.is_none());
        assert!(c3.note.is_some());
        let c4 = change_for(&uid4);
        assert!(c4.deleted_at.is_some());
        assert!(c4.base_hash.is_none());

        let mut updated_base = base;
        apply_change_set_to_base(&mut updated_base, &changes);
        assert_eq!(updated_base, local_hashes);
        // Unchanged board is not in the change set.
        assert!(changes.changes.iter().all(|c| c.kind != "board"));

        let partial = change_set_payload(&changes);
        assert_eq!(partial.notes.len(), 2);
        assert_eq!(partial.tombstones.len(), 2);
    }

    #[test]
    fn applying_partial_change_set_merges_like_snapshot() {
        let conn = open_db();
        let uid = create_note(&conn, "base", "body");
        let old_payload = payload_for(&conn);
        let mut base = payload_hashes(&old_payload);
        seed_base(&conn, &old_payload);
        let mut remote_note = old_payload.notes[0].clone();
        remote_note.title = "remote".into();
        remote_note.content = "remote body".into();
        remote_note.updated_at += 5;
        let changes = SyncChangeSet {
            format: SYNC_CHANGE_FORMAT,
            changes: vec![SyncChange {
                kind: "note".into(),
                uid: uid.clone(),
                base_hash: base.get(&("note".into(), uid.clone())).cloned(),
                deleted_at: None,
                note: Some(remote_note),
                board: None,
            }],
        };
        let partial = change_set_payload(&changes);
        let outcome = merge_remote(&conn, &partial).unwrap();
        assert!(outcome.applied);
        apply_change_set_to_base(&mut base, &changes);
        write_base(&conn, &base).unwrap();
        assert!(!local_needs_push(&conn).unwrap());
        let local = collect_local_notes(&conn).unwrap();
        assert_eq!(local[&uid].1.content, "remote body");
    }

    #[test]
    fn sync_links_roundtrip_across_databases_with_different_ids() {
        let conn = open_db();
        let target_id = crate::db::create_note(&conn, None, "Target", "").unwrap();
        let target_uid: String = conn
            .query_row("SELECT uid FROM notes WHERE id=?1", params![target_id], |r| r.get(0))
            .unwrap();
        let source_id = crate::db::create_note(
            &conn,
            None,
            "Source",
            &format!("[Target](note:{target_id})"),
        )
        .unwrap();
        let source_uid: String = conn
            .query_row("SELECT uid FROM notes WHERE id=?1", params![source_id], |r| r.get(0))
            .unwrap();
        let payload = payload_for(&conn);
        let synced_source = payload
            .notes
            .iter()
            .find(|n| n.uid == source_uid)
            .unwrap();
        assert!(synced_source
            .content
            .contains(&format!("](note:uid:{target_uid})")));

        let conn2 = open_db();
        let _dummy = crate::db::create_note(&conn2, None, "Dummy", "").unwrap();
        merge_remote(&conn2, &payload).unwrap();
        let target_new_id: i64 = conn2
            .query_row("SELECT id FROM notes WHERE uid=?1", params![target_uid], |r| r.get(0))
            .unwrap();
        let source_content: String = conn2
            .query_row(
                "SELECT content FROM notes WHERE uid=?1",
                params![source_uid],
                |r| r.get(0),
            )
            .unwrap();
        assert!(target_new_id != target_id);
        assert!(source_content.contains(&format!("](note:{target_new_id})")));
        assert!(!source_content.contains(&format!("](note:{target_id})")));
        let links: i64 = conn2
            .query_row("SELECT COUNT(*) FROM links", [], |r| r.get(0))
            .unwrap();
        assert_eq!(links, 1);
    }

    #[test]
    fn concurrent_parent_moves_do_not_create_cycles() {
        let conn = open_db();
        let a_id = crate::db::create_note(&conn, None, "A", "").unwrap();
        let b_id = crate::db::create_note(&conn, None, "B", "").unwrap();
        let a_uid: String = conn
            .query_row("SELECT uid FROM notes WHERE id=?1", params![a_id], |r| r.get(0))
            .unwrap();
        let b_uid: String = conn
            .query_row("SELECT uid FROM notes WHERE id=?1", params![b_id], |r| r.get(0))
            .unwrap();
        let base_payload = payload_for(&conn);
        seed_base(&conn, &base_payload);
        let mut remote = base_payload.clone();
        for note in &mut remote.notes {
            if note.uid == a_uid {
                note.parent_uid = Some(b_uid.clone());
            } else if note.uid == b_uid {
                note.parent_uid = Some(a_uid.clone());
            }
        }
        merge_remote(&conn, &remote).unwrap();
        let parents: Vec<(i64, Option<i64>)> = {
            let mut stmt = conn
                .prepare("SELECT id, parent_id FROM notes WHERE uid IN (?1, ?2)")
                .unwrap();
            let rows = stmt
                .query_map(params![a_uid, b_uid], |r| Ok((r.get(0)?, r.get(1)?)))
                .unwrap();
            rows.collect::<rusqlite::Result<Vec<_>>>().unwrap()
        };
        let a_parent = parents.iter().find(|(id, _)| *id == a_id).unwrap().1;
        let b_parent = parents.iter().find(|(id, _)| *id == b_id).unwrap().1;
        assert!(a_parent != Some(b_id) || b_parent != Some(a_id));
        crate::db::delete_note(&conn, a_id).unwrap();
    }

    #[test]
    fn board_conflict_preserves_both_structures() {
        let conn = open_db();
        let note_id = crate::db::create_note(&conn, None, "card note", "").unwrap();
        let note_uid: String = conn
            .query_row("SELECT uid FROM notes WHERE id=?1", params![note_id], |r| r.get(0))
            .unwrap();
        let boards = crate::db::list_boards(&conn).unwrap();
        assert_eq!(boards.len(), 1);
        let board_id = boards[0].id;
        let column_id = crate::db::board_data(&conn, board_id).unwrap().columns[0].id;
        crate::db::create_card(&conn, column_id, note_id).unwrap();
        let base_payload = payload_for(&conn);
        seed_base(&conn, &base_payload);

        crate::db::rename_board(&conn, board_id, "本地看板").unwrap();
        let mut remote = base_payload.clone();
        remote.boards[0].name = "远端看板".into();
        let outcome = merge_remote(&conn, &remote).unwrap();
        assert_eq!(outcome.conflicts, 1);
        let local = collect_boards(&conn).unwrap();
        assert_eq!(local.len(), 2);
        assert_eq!(local[&base_payload.boards[0].uid].1.name, "本地看板");
        let copy = local
            .values()
            .find(|(_, b)| b.uid != base_payload.boards[0].uid)
            .map(|(_, b)| b.clone())
            .unwrap();
        assert_eq!(copy.name, "远端看板（冲突副本）");
        assert_eq!(copy.columns[0].cards[0].note_uid, note_uid);
    }
}
