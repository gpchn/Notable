use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::Serialize;
use std::collections::{HashMap, HashSet};

#[cfg(test)]
#[path = "db_tests.rs"]
mod db_tests;

#[derive(Serialize, Clone)]
pub struct NoteMeta {
    pub id: i64,
    pub uid: String,
    pub parent_id: Option<i64>,
    pub title: String,
    pub updated_at: i64,
    pub board_only: bool,
    pub ai_visibility: String,
    pub ai_visible: bool,
    pub external_path: Option<String>,
}

#[derive(Serialize, Clone)]
pub struct Note {
    pub id: i64,
    pub uid: String,
    pub parent_id: Option<i64>,
    pub title: String,
    pub content: String,
    pub updated_at: i64,
    pub ai_visibility: String,
    pub ai_visible: bool,
    pub external_path: Option<String>,
}

#[derive(Serialize)]
pub struct Hit {
    pub id: i64,
    pub title: String,
    pub content: String,
    pub updated_at: i64,
}

#[derive(Clone)]
pub struct ExportNote {
    pub id: i64,
    pub uid: String,
    pub parent_id: Option<i64>,
    pub title: String,
    pub content: String,
    pub board_only: bool,
    pub ai_visibility: String,
}

#[derive(Serialize)]
pub struct SearchHit {
    pub id: i64,
    pub title: String,
    pub snippet: String,
    pub updated_at: i64,
}

#[derive(Serialize)]
pub struct Board {
    pub id: i64,
    pub uid: String,
    pub name: String,
}

#[derive(Serialize)]
pub struct Column {
    pub id: i64,
    pub uid: String,
    pub board_id: i64,
    pub name: String,
    pub position: i64,
}

#[derive(Serialize)]
pub struct Card {
    pub id: i64,
    pub uid: String,
    pub column_id: i64,
    pub note_id: i64,
    pub position: i64,
    pub title: String,
}

#[derive(Serialize)]
pub struct BoardData {
    pub columns: Vec<Column>,
    pub cards: Vec<Card>,
}

#[derive(Serialize, Clone)]
pub struct ChatSession {
    pub id: i64,
    pub title: String,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Serialize, Clone)]
pub struct StudySession {
    pub id: i64,
    pub title: String,
    pub goal: String,
    pub root_note_id: i64,
    pub web_search: bool,
    pub progress: i64,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Serialize, Clone)]
pub struct StoredMessage {
    pub id: i64,
    pub role: String,
    pub content: String,
    pub sources: serde_json::Value,
    pub thinking_ms: i64,
    pub created_at: i64,
}

#[derive(Serialize, Clone)]
pub struct GraphNode {
    pub id: i64,
    pub uid: String,
    pub title: String,
    pub parent_id: Option<i64>,
    pub board_only: bool,
    pub created_at: i64,
    pub ai_visibility: String,
    pub ai_visible: bool,
}

#[derive(Serialize, Clone)]
pub struct GraphLink {
    pub source: i64,
    pub target: i64,
}

#[derive(Serialize)]
pub struct GraphData {
    pub nodes: Vec<GraphNode>,
    pub links: Vec<GraphLink>,
}

#[derive(Serialize)]
pub struct StudyContext {
    pub content: String,
    pub hidden_excluded: usize,
    pub root_hidden: bool,
}

pub fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

const SCHEMA: &str = "CREATE TABLE IF NOT EXISTS notes(
           id INTEGER PRIMARY KEY AUTOINCREMENT,
           parent_id INTEGER REFERENCES notes(id) ON DELETE CASCADE,
           title TEXT NOT NULL DEFAULT '',
           content TEXT NOT NULL DEFAULT '',
           created_at INTEGER NOT NULL,
           updated_at INTEGER NOT NULL,
           deleted_at INTEGER,
           trash_root INTEGER,
           board_only INTEGER NOT NULL DEFAULT 0,
           uid TEXT NOT NULL DEFAULT '',
           ai_visibility TEXT NOT NULL DEFAULT 'inherit',
           external_path TEXT
         );
         CREATE INDEX IF NOT EXISTS idx_notes_parent ON notes(parent_id);
         CREATE TABLE IF NOT EXISTS links(
           from_id INTEGER NOT NULL REFERENCES notes(id) ON DELETE CASCADE,
           to_id INTEGER NOT NULL,
           PRIMARY KEY(from_id, to_id)
         );
         CREATE INDEX IF NOT EXISTS idx_links_to ON links(to_id);
         CREATE TABLE IF NOT EXISTS boards(
           id INTEGER PRIMARY KEY AUTOINCREMENT,
           name TEXT NOT NULL,
           position INTEGER NOT NULL DEFAULT 0,
           uid TEXT NOT NULL DEFAULT ''
         );
         CREATE TABLE IF NOT EXISTS columns(
           id INTEGER PRIMARY KEY AUTOINCREMENT,
           board_id INTEGER NOT NULL REFERENCES boards(id) ON DELETE CASCADE,
           name TEXT NOT NULL,
           position INTEGER NOT NULL DEFAULT 0,
           uid TEXT NOT NULL DEFAULT ''
         );
         CREATE TABLE IF NOT EXISTS cards(
           id INTEGER PRIMARY KEY AUTOINCREMENT,
           column_id INTEGER NOT NULL REFERENCES columns(id) ON DELETE CASCADE,
           note_id INTEGER NOT NULL,
           position INTEGER NOT NULL DEFAULT 0,
           uid TEXT NOT NULL DEFAULT ''
         );
         CREATE TABLE IF NOT EXISTS settings(
           key TEXT PRIMARY KEY,
           value TEXT NOT NULL
         );
         CREATE TABLE IF NOT EXISTS sync_tombstones(
           kind TEXT NOT NULL,
           uid TEXT NOT NULL,
           deleted_at INTEGER NOT NULL,
           PRIMARY KEY(kind, uid)
         );
         CREATE TABLE IF NOT EXISTS sync_base(
           kind TEXT NOT NULL,
           uid TEXT NOT NULL,
           hash TEXT NOT NULL,
           PRIMARY KEY(kind, uid)
         );
         CREATE TABLE IF NOT EXISTS chat_sessions(
           id INTEGER PRIMARY KEY AUTOINCREMENT,
           title TEXT NOT NULL DEFAULT '',
           created_at INTEGER NOT NULL,
           updated_at INTEGER NOT NULL
         );
         CREATE TABLE IF NOT EXISTS chat_messages(
           id INTEGER PRIMARY KEY AUTOINCREMENT,
           session_id INTEGER NOT NULL REFERENCES chat_sessions(id) ON DELETE CASCADE,
           role TEXT NOT NULL,
           content TEXT NOT NULL,
           sources TEXT NOT NULL DEFAULT '[]',
           thinking_ms INTEGER NOT NULL DEFAULT 0,
           created_at INTEGER NOT NULL
         );
         CREATE INDEX IF NOT EXISTS idx_chat_messages_session ON chat_messages(session_id);
         CREATE TABLE IF NOT EXISTS study_sessions(
           id INTEGER PRIMARY KEY AUTOINCREMENT,
           title TEXT NOT NULL,
           goal TEXT NOT NULL DEFAULT '',
           root_note_id INTEGER NOT NULL,
           web_search INTEGER NOT NULL DEFAULT 1,
           progress INTEGER NOT NULL DEFAULT 0,
           created_at INTEGER NOT NULL,
           updated_at INTEGER NOT NULL
         );
         CREATE TABLE IF NOT EXISTS study_messages(
           id INTEGER PRIMARY KEY AUTOINCREMENT,
           session_id INTEGER NOT NULL REFERENCES study_sessions(id) ON DELETE CASCADE,
           role TEXT NOT NULL,
           content TEXT NOT NULL,
           sources TEXT NOT NULL DEFAULT '[]',
           thinking_ms INTEGER NOT NULL DEFAULT 0,
           created_at INTEGER NOT NULL
         );
         CREATE INDEX IF NOT EXISTS idx_study_messages_session ON study_messages(session_id);";

fn meta(r: &Row) -> rusqlite::Result<NoteMeta> {
    Ok(NoteMeta {
        id: r.get(0)?,
        parent_id: r.get(1)?,
        title: r.get(2)?,
        updated_at: r.get(3)?,
        board_only: r.get::<_, i64>(4)? != 0,
        uid: r.get(5)?,
        ai_visibility: r.get(6)?,
        ai_visible: true,
        external_path: r.get(7)?,
    })
}

pub fn normalize_ai_visibility(value: &str) -> &str {
    match value {
        "private" | "allow" | "deny" | "inherit" => value,
        _ => "inherit",
    }
}

pub fn new_uid(conn: &Connection) -> rusqlite::Result<String> {
    conn.query_row(
        "SELECT lower(hex(randomblob(4))) || '-' || lower(hex(randomblob(2))) || '-4' || substr(lower(hex(randomblob(2))),2) || '-' || substr('89ab',(random() & 3) + 1,1) || substr(lower(hex(randomblob(2))),2) || '-' || lower(hex(randomblob(6)))",
        [],
        |r| r.get(0),
    )
}

fn has_column(conn: &Connection, table: &str, column: &str) -> rusqlite::Result<bool> {
    let mut stmt = conn.prepare(&format!("PRAGMA table_info({table})"))?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let name: String = row.get(1)?;
        if name == column {
            return Ok(true);
        }
    }
    Ok(false)
}

fn ensure_column(conn: &Connection, table: &str, column: &str, decl: &str) -> rusqlite::Result<()> {
    if !has_column(conn, table, column)? {
        conn.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {column} {decl};"))?;
    }
    Ok(())
}

fn backfill_uids(conn: &Connection, table: &str) -> rusqlite::Result<()> {
    let mut stmt = conn.prepare(&format!("SELECT id FROM {table} WHERE uid IS NULL OR uid=''"))?;
    let ids: Vec<i64> = stmt
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    drop(stmt);
    for id in ids {
        let uid = new_uid(conn)?;
        conn.execute(
            &format!("UPDATE {table} SET uid=?2 WHERE id=?1"),
            params![id, uid],
        )?;
    }
    conn.execute_batch(&format!(
        "CREATE UNIQUE INDEX IF NOT EXISTS idx_{table}_uid ON {table}(uid);"
    ))?;
    Ok(())
}

fn migrate(conn: &Connection) -> rusqlite::Result<()> {
    ensure_column(conn, "notes", "uid", "TEXT NOT NULL DEFAULT ''")?;
    ensure_column(conn, "notes", "ai_visibility", "TEXT NOT NULL DEFAULT 'inherit'")?;
    ensure_column(conn, "notes", "external_path", "TEXT")?;
    ensure_column(conn, "boards", "uid", "TEXT NOT NULL DEFAULT ''")?;
    ensure_column(conn, "columns", "uid", "TEXT NOT NULL DEFAULT ''")?;
    ensure_column(conn, "cards", "uid", "TEXT NOT NULL DEFAULT ''")?;
    ensure_column(conn, "chat_messages", "thinking_ms", "INTEGER NOT NULL DEFAULT 0")?;
    ensure_column(conn, "study_messages", "thinking_ms", "INTEGER NOT NULL DEFAULT 0")?;
    ensure_column(conn, "study_sessions", "progress", "INTEGER NOT NULL DEFAULT 0")?;
    for table in ["notes", "boards", "columns", "cards"] {
        backfill_uids(conn, table)?;
    }
    Ok(())
}

// 新增需要迁移的 schema 变更时递增。
const SCHEMA_VERSION: i64 = 2;
const SYNC_PROTOCOL_VERSION: &str = "3";

fn reset_legacy_sync_state(conn: &Connection) -> rusqlite::Result<()> {
    if get_setting(conn, "sync_protocol_version").as_deref() == Some(SYNC_PROTOCOL_VERSION) {
        return Ok(());
    }
    conn.execute_batch(
        "DELETE FROM sync_base;
         DELETE FROM sync_tombstones;
         DELETE FROM settings WHERE key IN ('cloud_sync_version', 'cloud_last_backup_at');",
    )?;
    set_setting(conn, "sync_protocol_version", SYNC_PROTOCOL_VERSION)?;
    Ok(())
}

fn prepare(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA foreign_keys=ON;")?;
    conn.execute_batch(SCHEMA)?;
    let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if version < SCHEMA_VERSION {
        migrate(conn)?;
        conn.execute_batch(&format!("PRAGMA user_version = {SCHEMA_VERSION};"))?;
    }
    reset_legacy_sync_state(conn)?;
    conn.execute(
        "DELETE FROM cards WHERE note_id NOT IN (SELECT id FROM notes)",
        [],
    )?;
    conn.execute(
        "DELETE FROM links WHERE from_id NOT IN (SELECT id FROM notes) OR to_id NOT IN (SELECT id FROM notes)",
        [],
    )?;
    promote_orphan_board_notes(conn)?;
    ensure_defaults(conn)?;
    Ok(())
}

// 外部文件笔记只用于当次会话的临时编辑，仅在应用启动时清理；
// 切换数据位置会重新打开数据库，不能顺手清掉当前会话的临时笔记。
pub fn cleanup_external_notes(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute("DELETE FROM notes WHERE external_path IS NOT NULL", [])?;
    conn.execute(
        "DELETE FROM cards WHERE note_id NOT IN (SELECT id FROM notes)",
        [],
    )?;
    conn.execute(
        "DELETE FROM links WHERE from_id NOT IN (SELECT id FROM notes) OR to_id NOT IN (SELECT id FROM notes)",
        [],
    )?;
    Ok(())
}

fn hidden_from_rows(rows: Vec<(i64, Option<i64>, String)>) -> HashSet<i64> {
    let active: HashSet<i64> = rows.iter().map(|(id, _, _)| *id).collect();
    let mut children: HashMap<Option<i64>, Vec<(i64, String)>> = HashMap::new();
    for (id, parent, visibility) in rows {
        let parent = parent.filter(|pid| active.contains(pid));
        children
            .entry(parent)
            .or_default()
            .push((id, normalize_ai_visibility(&visibility).to_string()));
    }
    fn walk(
        id: i64,
        visibility: &str,
        inherited_hidden: bool,
        children: &HashMap<Option<i64>, Vec<(i64, String)>>,
        hidden: &mut HashSet<i64>,
        visited: &mut HashSet<i64>,
    ) {
        if !visited.insert(id) {
            return;
        }
        let own_hidden = match visibility {
            "allow" => false,
            "deny" | "private" => true,
            _ => inherited_hidden,
        };
        if own_hidden {
            hidden.insert(id);
        }
        let child_inherited = inherited_hidden || visibility == "private";
        if let Some(list) = children.get(&Some(id)) {
            for (child_id, child_vis) in list {
                walk(
                    *child_id,
                    child_vis,
                    child_inherited,
                    children,
                    hidden,
                    visited,
                );
            }
        }
    }
    let mut hidden = HashSet::new();
    let mut visited = HashSet::new();
    if let Some(roots) = children.get(&None) {
        for (id, visibility) in roots {
            walk(*id, visibility, false, &children, &mut hidden, &mut visited);
        }
    }
    // 防御异常数据中的孤立节点/环。
    let remaining: Vec<(i64, String)> = children
        .values()
        .flatten()
        .filter(|(id, _)| !visited.contains(id))
        .cloned()
        .collect();
    for (id, visibility) in remaining {
        walk(id, &visibility, false, &children, &mut hidden, &mut visited);
    }
    hidden
}

pub fn hidden_note_ids(conn: &Connection) -> rusqlite::Result<HashSet<i64>> {
    let mut stmt = conn.prepare(
        "SELECT id, parent_id, ai_visibility FROM notes WHERE deleted_at IS NULL ORDER BY id",
    )?;
    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, Option<i64>>(1)?,
                r.get::<_, String>(2)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(hidden_from_rows(rows))
}

pub fn is_note_hidden_effective(conn: &Connection, id: i64) -> rusqlite::Result<bool> {
    let mut stmt = conn.prepare(
        "WITH RECURSIVE anc(id, parent_id, ai_visibility, depth) AS (
            SELECT id, parent_id, ai_visibility, 0 FROM notes WHERE id=?1 AND deleted_at IS NULL
            UNION ALL
            SELECT n.id, n.parent_id, n.ai_visibility, anc.depth + 1
            FROM notes n JOIN anc ON n.id = anc.parent_id
            WHERE n.deleted_at IS NULL AND anc.depth < 1000
        )
        SELECT ai_visibility FROM anc ORDER BY depth DESC",
    )?;
    let rows = stmt.query_map(params![id], |r| r.get::<_, String>(0))?;
    let mut inherited_hidden = false;
    let mut hidden = false;
    for row in rows {
        let visibility = row?;
        let visibility = normalize_ai_visibility(&visibility);
        hidden = match visibility {
            "allow" => false,
            "deny" | "private" => true,
            _ => inherited_hidden,
        };
        inherited_hidden = inherited_hidden || visibility == "private";
    }
    Ok(hidden)
}

fn link_label_start(prefix: &str) -> Option<usize> {
    let mut depth = 1usize;
    for (idx, ch) in prefix.char_indices().rev() {
        let escaped = prefix[..idx]
            .chars()
            .rev()
            .take_while(|&c| c == '\\')
            .count()
            % 2
            == 1;
        if escaped {
            continue;
        }
        match ch {
            ']' => depth += 1,
            '[' => {
                depth -= 1;
                if depth == 0 {
                    return Some(idx);
                }
            }
            _ => {}
        }
    }
    None
}

pub fn redact_hidden_links_with_set(content: &str, hidden: &HashSet<i64>) -> String {
    if hidden.is_empty() || !content.contains("](note:") {
        return content.to_string();
    }
    let mut out = String::with_capacity(content.len());
    let mut rest = content;
    while let Some(pos) = rest.find("](note:") {
        let after = &rest[pos + 7..];
        let digits: String = after.chars().take_while(|c| c.is_ascii_digit()).collect();
        let target = digits.parse::<i64>().ok();
        let mut target_end = pos + 7 + digits.len();
        if rest[target_end..].starts_with(')') {
            target_end += 1;
        }
        if let Some(id) = target {
            if hidden.contains(&id) {
                let prefix = &rest[..pos];
                if let Some(open) = link_label_start(prefix) {
                    out.push_str(&rest[..open]);
                    out.push_str("[已隐藏笔记]");
                    rest = &rest[target_end..];
                    continue;
                }
            }
        }
        out.push_str(&rest[..target_end]);
        rest = &rest[target_end..];
    }
    out.push_str(rest);
    out
}

fn promote_orphan_board_notes(conn: &Connection) -> rusqlite::Result<()> {
    // 看板专属笔记必须至少挂在一张卡片上；卡片被删光就让它回到普通笔记树。
    conn.execute("UPDATE notes SET board_only=0 WHERE board_only=1 AND id NOT IN (SELECT note_id FROM cards)", [])?;
    Ok(())
}

const SQLITE_HEADER: &[u8; 16] = b"SQLite format 3\0";

#[derive(Debug, PartialEq, Eq)]
pub enum DbFileKind {
    Missing,
    Plaintext,
    Encrypted,
}

pub fn detect_file_kind(path: &std::path::Path) -> DbFileKind {
    let Ok(mut file) = std::fs::File::open(path) else {
        return DbFileKind::Missing;
    };
    let mut header = [0u8; 16];
    let mut read = 0;
    while read < header.len() {
        match std::io::Read::read(&mut file, &mut header[read..]) {
            Ok(0) => break,
            Ok(n) => read += n,
            Err(_) => return DbFileKind::Encrypted,
        }
    }
    if read == 0 {
        return DbFileKind::Missing;
    }
    if read == header.len() && &header == SQLITE_HEADER {
        DbFileKind::Plaintext
    } else {
        DbFileKind::Encrypted
    }
}

pub fn generate_key_hex() -> Result<String, String> {
    let mut bytes = [0u8; 32];
    getrandom::getrandom(&mut bytes).map_err(|e| e.to_string())?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

pub fn normalize_key_hex(input: &str) -> Result<String, String> {
    let key: String = input
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect::<String>()
        .to_ascii_lowercase();
    if key.len() == 64 && key.bytes().all(|b| b.is_ascii_hexdigit()) {
        Ok(key)
    } else {
        Err("恢复密钥格式无效".into())
    }
}

fn sidecar(path: &std::path::Path, suffix: &str) -> std::path::PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(suffix);
    std::path::PathBuf::from(name)
}

fn remove_db_files(path: &std::path::Path) {
    let _ = std::fs::remove_file(path);
    let _ = std::fs::remove_file(sidecar(path, "-wal"));
    let _ = std::fs::remove_file(sidecar(path, "-shm"));
}

fn apply_key(conn: &Connection, key_hex: &str) -> rusqlite::Result<()> {
    conn.execute_batch(&format!("PRAGMA key = \"x'{key_hex}'\";"))
}

pub fn open_encrypted(path: &std::path::Path, key_hex: &str) -> rusqlite::Result<Connection> {
    let conn = Connection::open(path)?;
    apply_key(&conn, key_hex)?;
    prepare(&conn)?;
    Ok(conn)
}

pub fn encrypt_plaintext_database(path: &std::path::Path, key_hex: &str) -> Result<(), String> {
    let tmp = sidecar(path, ".enc.tmp");
    remove_db_files(&tmp);
    let result = (|| -> Result<(), String> {
        let source = Connection::open(path).map_err(|e| e.to_string())?;
        source
            .execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")
            .map_err(|e| e.to_string())?;
        let escaped_path = tmp.to_string_lossy().replace('\'', "''");
        source
            .execute_batch(&format!(
                "ATTACH DATABASE '{escaped_path}' AS encrypted KEY \"x'{key_hex}'\";"
            ))
            .map_err(|e| e.to_string())?;
        source
            .execute_batch("SELECT sqlcipher_export('encrypted'); DETACH DATABASE encrypted;")
            .map_err(|e| e.to_string())?;
        drop(source);

        let check = open_encrypted(&tmp, key_hex).map_err(|e| e.to_string())?;
        let check_result: String = check
            .query_row("PRAGMA quick_check", [], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        drop(check);
        if check_result != "ok" {
            return Err(format!("加密数据库校验失败：{check_result}"));
        }
        for suffix in ["-wal", "-shm"] {
            let _ = std::fs::remove_file(sidecar(&tmp, suffix));
        }

        // 原 WAL 已检查点合入主文件，先清残留再覆盖
        for suffix in ["-wal", "-shm"] {
            let _ = std::fs::remove_file(sidecar(path, suffix));
        }
        std::fs::rename(&tmp, path).map_err(|e| format!("替换为加密数据库失败：{e}"))?;
        Ok(())
    })();
    if result.is_err() {
        remove_db_files(&tmp);
    }
    result
}

#[cfg(test)]
fn open_memory() -> rusqlite::Result<Connection> {
    let conn = Connection::open_in_memory()?;
    prepare(&conn)?;
    Ok(conn)
}

#[cfg(test)]
pub(crate) fn test_prepare(conn: &Connection) -> rusqlite::Result<()> {
    prepare(conn)
}

fn ensure_defaults(conn: &Connection) -> rusqlite::Result<()> {
    let seeded: Option<String> = conn
        .query_row("SELECT value FROM settings WHERE key='seeded'", [], |r| {
            r.get(0)
        })
        .optional()?;
    if seeded.is_some() {
        return Ok(());
    }
    // 只在全新的空库里放默认看板；用户删光看板后不再复活。
    let board_count: i64 = conn.query_row("SELECT COUNT(*) FROM boards", [], |r| r.get(0))?;
    let note_count: i64 = conn.query_row("SELECT COUNT(*) FROM notes", [], |r| r.get(0))?;
    if board_count == 0 && note_count == 0 {
        let board_uid = new_uid(conn)?;
        conn.execute(
            "INSERT INTO boards(name, position, uid) VALUES('我的看板', 0, ?1)",
            params![board_uid],
        )?;
        let bid = conn.last_insert_rowid();
        for (i, name) in ["待办", "进行中", "完成"].iter().enumerate() {
            let col_uid = new_uid(conn)?;
            conn.execute(
                "INSERT INTO columns(board_id, name, position, uid) VALUES(?1, ?2, ?3, ?4)",
                params![bid, name, i as i64, col_uid],
            )?;
        }
    }
    conn.execute(
        "INSERT OR IGNORE INTO settings(key, value) VALUES('seeded', '1')",
        [],
    )?;
    Ok(())
}

pub fn get_setting(conn: &Connection, key: &str) -> Option<String> {
    conn.query_row(
        "SELECT value FROM settings WHERE key=?1",
        params![key],
        |r| r.get(0),
    )
    .optional()
    .ok()
    .flatten()
}

pub fn set_setting(conn: &Connection, key: &str, value: &str) -> rusqlite::Result<()> {
    conn.execute("INSERT INTO settings(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
        params![key, value])?;
    Ok(())
}

pub fn list_tree(conn: &Connection) -> rusqlite::Result<Vec<NoteMeta>> {
    let mut stmt = conn.prepare("SELECT id, parent_id, title, updated_at, board_only, uid, ai_visibility, external_path FROM notes WHERE deleted_at IS NULL ORDER BY updated_at DESC")?;
    let rows = stmt.query_map([], meta)?;
    let mut notes = rows.collect::<rusqlite::Result<Vec<_>>>()?;
    let hidden = hidden_from_rows(
        notes
            .iter()
            .map(|n| (n.id, n.parent_id, n.ai_visibility.clone()))
            .collect(),
    );
    for note in &mut notes {
        note.ai_visible = !hidden.contains(&note.id);
    }
    Ok(notes)
}

pub fn list_tree_for_ai(conn: &Connection) -> rusqlite::Result<Vec<NoteMeta>> {
    let mut notes = list_tree(conn)?;
    let hidden: HashSet<i64> = notes
        .iter()
        .filter(|n| !n.ai_visible)
        .map(|n| n.id)
        .collect();
    notes.retain(|n| n.ai_visible && n.external_path.is_none());
    for note in &mut notes {
        if note
            .parent_id
            .map(|pid| hidden.contains(&pid))
            .unwrap_or(false)
        {
            note.parent_id = None;
        }
    }
    Ok(notes)
}

pub fn get_note(conn: &Connection, id: i64) -> rusqlite::Result<Option<Note>> {
    let note = conn.query_row("SELECT id, parent_id, title, content, updated_at, uid, ai_visibility, external_path FROM notes WHERE id=?1 AND deleted_at IS NULL",
        params![id], |r| {
            Ok(Note {
                id: r.get(0)?,
                parent_id: r.get(1)?,
                title: r.get(2)?,
                content: r.get(3)?,
                updated_at: r.get(4)?,
                uid: r.get(5)?,
                ai_visibility: r.get(6)?,
                ai_visible: true,
                external_path: r.get(7)?,
            })
        }).optional()?;
    if let Some(mut note) = note {
        note.ai_visible = !is_note_hidden_effective(conn, note.id)?;
        return Ok(Some(note));
    }
    Ok(None)
}

pub fn get_note_for_ai(conn: &Connection, id: i64) -> rusqlite::Result<Option<Note>> {
    // 对外部 AI 统一用“未找到”语义，不返回隐藏笔记是否存在。
    let hidden = hidden_note_ids(conn)?;
    let Some(mut note) = get_note(conn, id)? else { return Ok(None); };
    if hidden.contains(&note.id) || note.external_path.is_some() {
        return Ok(None);
    }
    if note
        .parent_id
        .map(|pid| hidden.contains(&pid))
        .unwrap_or(false)
    {
        note.parent_id = None;
    }
    note.content = redact_hidden_links_with_set(&note.content, &hidden);
    Ok(Some(note))
}

pub fn set_note_ai_visibility(
    conn: &Connection,
    id: i64,
    visibility: &str,
) -> rusqlite::Result<()> {
    let visibility = normalize_ai_visibility(visibility);
    let changed = conn.execute(
        "UPDATE notes SET ai_visibility=?2, updated_at=?3 WHERE id=?1 AND deleted_at IS NULL",
        params![id, visibility, now_ms()],
    )?;
    if changed == 0 {
        return Err(rusqlite::Error::QueryReturnedNoRows);
    }
    Ok(())
}

fn parent_deleted(conn: &Connection, pid: i64) -> rusqlite::Result<Option<Option<i64>>> {
    conn.query_row(
        "SELECT deleted_at FROM notes WHERE id=?1",
        params![pid],
        |r| r.get(0),
    )
    .optional()
}

pub fn create_note(
    conn: &Connection,
    parent_id: Option<i64>,
    title: &str,
    content: &str,
) -> rusqlite::Result<i64> {
    if let Some(pid) = parent_id {
        match parent_deleted(conn, pid)? {
            Some(None) => {}
            Some(Some(_)) => {
                return Err(rusqlite::Error::InvalidParameterName(
                    "parent is in trash".into(),
                ))
            }
            None => {
                return Err(rusqlite::Error::InvalidParameterName(
                    "parent not found".into(),
                ))
            }
        }
    }
    let now = now_ms();
    let tx = conn.unchecked_transaction()?;
    let uid = new_uid(&tx)?;
    tx.execute(
        "INSERT INTO notes(parent_id,title,content,created_at,updated_at,uid) VALUES(?1,?2,?3,?4,?4,?5)",
        params![parent_id, title, content, now, uid],
    )?;
    let id = tx.last_insert_rowid();
    sync_links(&tx, id, content)?;
    tx.commit()?;
    Ok(id)
}

pub fn open_or_create_external_note(
    conn: &Connection,
    title: &str,
    content: &str,
    external_path: &str,
) -> rusqlite::Result<i64> {
    let existing: Option<i64> = conn
        .query_row(
            "SELECT id FROM notes WHERE external_path=?1 AND deleted_at IS NULL",
            params![external_path],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(id) = existing {
        update_note(conn, id, title, content)?;
        return Ok(id);
    }
    let now = now_ms();
    let tx = conn.unchecked_transaction()?;
    let uid = new_uid(&tx)?;
    tx.execute(
        "INSERT INTO notes(parent_id,title,content,created_at,updated_at,uid,external_path) VALUES(NULL,?1,?2,?3,?3,?4,?5)",
        params![title, content, now, uid, external_path],
    )?;
    let id = tx.last_insert_rowid();
    tx.commit()?;
    Ok(id)
}

pub fn note_external_path(conn: &Connection, id: i64) -> rusqlite::Result<Option<String>> {
    Ok(conn
        .query_row(
            "SELECT external_path FROM notes WHERE id=?1 AND deleted_at IS NULL",
            params![id],
            |r| r.get::<_, Option<String>>(0),
        )
        .optional()?
        .flatten())
}

pub fn list_notes_for_export(conn: &Connection) -> rusqlite::Result<Vec<ExportNote>> {
    let mut stmt = conn.prepare(
        "SELECT id, parent_id, title, content, board_only, uid, ai_visibility FROM notes WHERE deleted_at IS NULL AND external_path IS NULL ORDER BY id",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(ExportNote {
            id: r.get(0)?,
            uid: r.get(5)?,
            parent_id: r.get(1)?,
            title: r.get(2)?,
            content: r.get(3)?,
            board_only: r.get::<_, i64>(4)? != 0,
            ai_visibility: r.get(6)?,
        })
    })?;
    rows.collect()
}

pub fn import_notes(
    conn: &Connection,
    notes: &[(String, String)],
) -> rusqlite::Result<Vec<i64>> {
    let tx = conn.unchecked_transaction()?;
    let now = now_ms();
    let mut ids = Vec::with_capacity(notes.len());
    for (title, content) in notes {
        let uid = new_uid(&tx)?;
        tx.execute(
            "INSERT INTO notes(parent_id,title,content,created_at,updated_at,uid) VALUES(NULL,?1,?2,?3,?3,?4)",
            params![title, content, now, uid],
        )?;
        let id = tx.last_insert_rowid();
        sync_links(&tx, id, content)?;
        ids.push(id);
    }
    tx.commit()?;
    Ok(ids)
}

pub fn create_board_note(conn: &Connection, column_id: i64) -> rusqlite::Result<i64> {
    let now = now_ms();
    let tx = conn.unchecked_transaction()?;
    let note_uid = new_uid(&tx)?;
    tx.execute("INSERT INTO notes(parent_id,title,content,created_at,updated_at,board_only,uid) VALUES(NULL,'新任务','',?1,?1,1,?2)",
        params![now, note_uid])?;
    let id = tx.last_insert_rowid();
    let card_uid = new_uid(&tx)?;
    tx.execute("INSERT INTO cards(column_id,note_id,position,uid) VALUES(?1,?2,(SELECT COALESCE(MAX(position),-1)+1 FROM cards WHERE column_id=?1),?3)",
        params![column_id, id, card_uid])?;
    tx.commit()?;
    Ok(id)
}

pub fn update_note(conn: &Connection, id: i64, title: &str, content: &str) -> rusqlite::Result<()> {
    let tx = conn.unchecked_transaction()?;
    let changed = tx.execute(
        "UPDATE notes SET title=?2, content=?3, updated_at=?4 WHERE id=?1 AND deleted_at IS NULL",
        params![id, title, content, now_ms()],
    )?;
    if changed == 0 {
        return Err(rusqlite::Error::QueryReturnedNoRows);
    }
    sync_links(&tx, id, content)?;
    tx.commit()?;
    Ok(())
}

pub fn rename_note(conn: &Connection, id: i64, title: &str) -> rusqlite::Result<()> {
    let changed = conn.execute(
        "UPDATE notes SET title=?2, updated_at=?3 WHERE id=?1 AND deleted_at IS NULL",
        params![id, title, now_ms()],
    )?;
    if changed == 0 {
        return Err(rusqlite::Error::QueryReturnedNoRows);
    }
    Ok(())
}

pub fn move_note(conn: &Connection, id: i64, new_parent: Option<i64>) -> Result<(), String> {
    match parent_deleted(conn, id).map_err(|e| e.to_string())? {
        Some(None) => {}
        Some(Some(_)) => return Err("不能移动回收站里的笔记".into()),
        None => return Err("笔记不存在".into()),
    }
    if new_parent == Some(id) {
        return Err("不能移动到自身下".into());
    }
    if let Some(pid) = new_parent {
        match parent_deleted(conn, pid).map_err(|e| e.to_string())? {
            Some(None) => {}
            Some(Some(_)) => return Err("不能移动到回收站里的笔记下".into()),
            None => return Err("目标笔记不存在".into()),
        }
    }
    let mut cur = new_parent;
    while let Some(c) = cur {
        if c == id {
            return Err("不能移动到自己的子笔记下".into());
        }
        cur = conn
            .query_row("SELECT parent_id FROM notes WHERE id=?1", params![c], |r| {
                r.get::<_, Option<i64>>(0)
            })
            .optional()
            .map_err(|e| e.to_string())?
            .flatten();
    }
    conn.execute(
        "UPDATE notes SET parent_id=?2, updated_at=?3 WHERE id=?1",
        params![id, new_parent, now_ms()],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

fn record_tombstone(
    conn: &Connection,
    kind: &str,
    uid: &str,
    deleted_at: i64,
) -> rusqlite::Result<()> {
    if uid.is_empty() {
        return Ok(());
    }
    conn.execute(
        "INSERT INTO sync_tombstones(kind, uid, deleted_at) VALUES(?1, ?2, ?3)
         ON CONFLICT(kind, uid) DO UPDATE SET deleted_at=excluded.deleted_at",
        params![kind, uid, deleted_at],
    )?;
    Ok(())
}

pub fn delete_note(conn: &Connection, id: i64) -> rusqlite::Result<()> {
    let now = now_ms();
    let uids: Vec<String> = {
        let mut stmt = conn.prepare(
            "WITH RECURSIVE sub(id) AS (
               SELECT id FROM notes WHERE id=?1 AND deleted_at IS NULL
               UNION ALL
               SELECT n.id FROM notes n JOIN sub s ON n.parent_id = s.id WHERE n.deleted_at IS NULL)
             SELECT uid FROM notes WHERE id IN (SELECT id FROM sub)",
        )?;
        let rows = stmt.query_map(params![id], |r| r.get(0))?;
        rows.collect::<rusqlite::Result<Vec<String>>>()?
    };
    let changed = conn.execute(
        "WITH RECURSIVE sub(id) AS (
        SELECT id FROM notes WHERE id=?1 AND deleted_at IS NULL
        UNION ALL
        SELECT n.id FROM notes n JOIN sub s ON n.parent_id = s.id WHERE n.deleted_at IS NULL)
      UPDATE notes SET deleted_at=?2, trash_root=?1 WHERE id IN (SELECT id FROM sub)",
        params![id, now],
    )?;
    if changed > 0 {
        for uid in uids {
            record_tombstone(conn, "note", &uid, now)?;
        }
    }
    Ok(())
}

pub fn list_trash(conn: &Connection) -> rusqlite::Result<Vec<NoteMeta>> {
    let mut stmt = conn.prepare("SELECT id, parent_id, title, updated_at, board_only, uid, ai_visibility, external_path FROM notes WHERE deleted_at IS NOT NULL AND id=trash_root ORDER BY deleted_at DESC")?;
    let rows = stmt.query_map([], meta)?;
    rows.collect()
}

pub fn restore_note(conn: &Connection, id: i64) -> rusqlite::Result<()> {
    let uids: Vec<String> = {
        let mut stmt = conn.prepare(
            "WITH RECURSIVE sub(id) AS (
               SELECT id FROM notes WHERE trash_root=?1
               UNION ALL
               SELECT n.id FROM notes n JOIN sub s ON n.parent_id = s.id WHERE n.trash_root=?1)
             SELECT uid FROM notes WHERE id IN (SELECT id FROM sub)",
        )?;
        let rows = stmt.query_map(params![id], |r| r.get(0))?;
        rows.collect::<rusqlite::Result<Vec<String>>>()?
    };
    // 如果父级还在回收站，先把这个根挂到根级，避免之后清空回收站时级联删掉它。
    conn.execute("WITH RECURSIVE sub(id) AS (
        SELECT id FROM notes WHERE trash_root=?1
        UNION ALL
        SELECT n.id FROM notes n JOIN sub s ON n.parent_id = s.id WHERE n.trash_root=?1)
      UPDATE notes SET deleted_at=NULL, trash_root=NULL, updated_at=?2,
        parent_id=CASE WHEN parent_id IS NOT NULL AND parent_id NOT IN (SELECT id FROM sub)
          AND parent_id IN (SELECT id FROM notes WHERE deleted_at IS NOT NULL) THEN NULL ELSE parent_id END
      WHERE id IN (SELECT id FROM sub)", params![id, now_ms()])?;
    for uid in uids {
        conn.execute(
            "DELETE FROM sync_tombstones WHERE kind='note' AND uid=?1",
            params![uid],
        )?;
    }
    Ok(())
}

fn purge_orphan_cards(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute(
        "DELETE FROM cards WHERE note_id NOT IN (SELECT id FROM notes)",
        [],
    )?;
    Ok(())
}

pub fn delete_forever(conn: &Connection, id: i64) -> rusqlite::Result<()> {
    // 物理删除，外键级联清掉整棵子树和出链；子树里其他回收站根先挂到根级。
    let tx = conn.unchecked_transaction()?;
    let now = now_ms();
    {
        let mut stmt = tx.prepare(
            "WITH RECURSIVE sub(id) AS (
               SELECT id FROM notes WHERE id=?1
               UNION ALL
               SELECT n.id FROM notes n JOIN sub s ON n.parent_id=s.id)
             SELECT uid FROM notes WHERE id IN (SELECT id FROM sub)",
        )?;
        let rows = stmt.query_map(params![id], |r| r.get::<_, String>(0))?;
        let uids: Vec<String> = rows.collect::<rusqlite::Result<Vec<_>>>()?;
        drop(stmt);
        for uid in uids {
            record_tombstone(&tx, "note", &uid, now)?;
        }
    }
    tx.execute(
        "WITH RECURSIVE sub(id) AS (
        SELECT id FROM notes WHERE id=?1
        UNION ALL
        SELECT n.id FROM notes n JOIN sub s ON n.parent_id=s.id)
      UPDATE notes SET parent_id=NULL WHERE id IN (SELECT id FROM sub)
        AND deleted_at IS NOT NULL AND id = trash_root AND id <> ?1",
        params![id],
    )?;
    tx.execute("DELETE FROM notes WHERE id=?1", params![id])?;
    purge_orphan_cards(&tx)?;
    tx.execute(
        "DELETE FROM links WHERE from_id NOT IN (SELECT id FROM notes) OR to_id NOT IN (SELECT id FROM notes)",
        [],
    )?;
    tx.commit()
}

pub fn empty_trash(conn: &Connection) -> rusqlite::Result<()> {
    let tx = conn.unchecked_transaction()?;
    let now = now_ms();
    {
        let mut stmt = tx.prepare(
            "SELECT uid, COALESCE(deleted_at, ?1) FROM notes WHERE deleted_at IS NOT NULL",
        )?;
        let rows = stmt.query_map(params![now], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?;
        let items: Vec<(String, i64)> = rows.collect::<rusqlite::Result<Vec<_>>>()?;
        drop(stmt);
        for (uid, deleted_at) in items {
            record_tombstone(&tx, "note", &uid, deleted_at)?;
        }
    }
    tx.execute(
        "DELETE FROM notes WHERE deleted_at IS NOT NULL AND id=trash_root",
        [],
    )?;
    purge_orphan_cards(&tx)?;
    tx.execute(
        "DELETE FROM links WHERE from_id NOT IN (SELECT id FROM notes) OR to_id NOT IN (SELECT id FROM notes)",
        [],
    )?;
    tx.commit()
}

#[derive(Clone, Debug)]
pub struct SyncTombstone {
    pub kind: String,
    pub uid: String,
    pub deleted_at: i64,
}

pub fn list_sync_tombstones(conn: &Connection) -> rusqlite::Result<Vec<SyncTombstone>> {
    let mut stmt = conn.prepare(
        "SELECT kind, uid, deleted_at FROM sync_tombstones
         WHERE uid <> '' AND kind IN ('note','board') ORDER BY deleted_at, kind, uid",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(SyncTombstone {
            kind: r.get(0)?,
            uid: r.get(1)?,
            deleted_at: r.get(2)?,
        })
    })?;
    rows.collect()
}

pub(crate) fn record_sync_tombstone(
    conn: &Connection,
    kind: &str,
    uid: &str,
    deleted_at: i64,
) -> rusqlite::Result<()> {
    record_tombstone(conn, kind, uid, deleted_at)
}

pub fn search(conn: &Connection, q: &str) -> rusqlite::Result<Vec<SearchHit>> {
    let escaped = q
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    let like = format!("%{}%", escaped);
    // 只回传命中位置附近的一小段，避免把 60 篇完整正文都序列化到前端。
    let mut stmt = conn.prepare(
        "SELECT id, title,
        CASE WHEN instr(lower(content), lower(?1)) > 0
          THEN substr(content, max(1, instr(lower(content), lower(?1)) - 30), 140)
          ELSE substr(content, 1, 140) END, updated_at
      FROM notes WHERE deleted_at IS NULL AND external_path IS NULL
        AND (title LIKE ?2 ESCAPE '\\' OR content LIKE ?2 ESCAPE '\\')
      ORDER BY updated_at DESC LIMIT 60",
    )?;
    let rows = stmt.query_map(params![q, like], |r| {
        Ok(SearchHit {
            id: r.get(0)?,
            title: r.get(1)?,
            snippet: r.get(2)?,
            updated_at: r.get(3)?,
        })
    })?;
    rows.collect()
}

pub fn search_for_ai(conn: &Connection, q: &str) -> rusqlite::Result<Vec<SearchHit>> {
    let needle = q.to_lowercase();
    if needle.is_empty() {
        return Ok(Vec::new());
    }
    let hidden = hidden_note_ids(conn)?;
    let mut stmt = conn.prepare(
        "SELECT id, title, content, updated_at FROM notes WHERE deleted_at IS NULL AND external_path IS NULL ORDER BY updated_at DESC",
    )?;
    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, i64>(3)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    drop(stmt);
    let mut out = Vec::new();
    for (id, title, content, updated_at) in rows {
        if hidden.contains(&id) {
            continue;
        }
        let content = redact_hidden_links_with_set(&content, &hidden);
        let lower_title = title.to_lowercase();
        let lower_content = content.to_lowercase();
        if !lower_title.contains(&needle) && !lower_content.contains(&needle) {
            continue;
        }
        let snippet = if let Some(byte_pos) = lower_content.find(&needle) {
            let char_pos = lower_content[..byte_pos].chars().count();
            let chars: Vec<char> = content.chars().collect();
            let start = char_pos.saturating_sub(30);
            chars.into_iter().skip(start).take(140).collect()
        } else {
            content.chars().take(140).collect()
        };
        out.push(SearchHit {
            id,
            title,
            snippet,
            updated_at,
        });
        if out.len() >= 60 {
            break;
        }
    }
    Ok(out)
}

pub fn retrieve(conn: &Connection, terms: &[String], limit: usize) -> rusqlite::Result<Vec<Hit>> {
    retrieve_filtered(conn, terms, limit, false)
}

pub fn retrieve_for_ai(conn: &Connection, terms: &[String], limit: usize) -> rusqlite::Result<Vec<Hit>> {
    retrieve_filtered(conn, terms, limit, true)
}

fn retrieve_filtered(
    conn: &Connection,
    terms: &[String],
    limit: usize,
    hide_hidden: bool,
) -> rusqlite::Result<Vec<Hit>> {
    let hidden = if hide_hidden {
        hidden_note_ids(conn)?
    } else {
        HashSet::new()
    };
    let mut stmt = conn.prepare(
        "SELECT id, title, content, updated_at FROM notes WHERE deleted_at IS NULL AND external_path IS NULL",
    )?;
    let notes = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, i64>(3)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    drop(stmt);
    // 只按“是否命中”计分，再乘以 IDF；不再按出现次数累加。
    let mut seen = HashSet::new();
    let terms: Vec<String> = terms
        .iter()
        .map(|t| t.trim().to_lowercase())
        .filter(|t| !t.is_empty() && seen.insert(t.clone()))
        .collect();
    if terms.is_empty() {
        return Ok(Vec::new());
    }
    let mut df = vec![0usize; terms.len()];
    let mut candidates: Vec<(i64, i64, Vec<bool>, Vec<bool>)> = Vec::new();
    let mut total = 0usize;
    for (id, title, content, updated_at) in &notes {
        if hide_hidden && hidden.contains(id) {
            continue;
        }
        total += 1;
        let redacted;
        let content = if hide_hidden && !hidden.is_empty() {
            redacted = redact_hidden_links_with_set(content, &hidden);
            redacted.as_str()
        } else {
            content.as_str()
        };
        let lower_title = title.to_lowercase();
        let lower_content = content.to_lowercase();
        let (mut present, mut in_title, mut any) = (
            Vec::with_capacity(terms.len()),
            Vec::with_capacity(terms.len()),
            false,
        );
        for (i, term) in terms.iter().enumerate() {
            let in_body = lower_content.contains(term.as_str());
            let in_head = lower_title.contains(term.as_str());
            if in_body || in_head {
                df[i] += 1;
                any = true;
            }
            present.push(in_body || in_head);
            in_title.push(in_head);
        }
        if any {
            candidates.push((*id, *updated_at, present, in_title));
        }
    }
    let total = total as f64;
    let mut scored: Vec<(f64, i64, i64, usize, bool, usize)> = candidates
        .into_iter()
        .map(|(id, updated_at, present, in_title)| {
            let mut matched = 0usize;
            let mut matched_len = 0usize;
            let mut title_match = false;
            let score = present
                .iter()
                .enumerate()
                .filter(|(_, hit)| **hit)
                .map(|(i, _)| {
                    matched += 1;
                    matched_len = matched_len.max(terms[i].chars().count());
                    title_match |= in_title[i];
                    (((total + 1.0) / (df[i] as f64 + 1.0)).ln() + 1.0)
                        * if in_title[i] { 1.5 } else { 1.0 }
                })
                .sum();
            (score, updated_at, id, matched, title_match, matched_len)
        })
        .collect();
    scored.sort_by(|a, b| {
        b.0.partial_cmp(&a.0)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| b.1.cmp(&a.1))
    });
    // 长问题里只命中一个极短的非标题词，通常是“总结/一下”之类的噪声。
    scored.retain(|row| !(terms.len() > 3 && row.3 == 1 && !row.4 && row.5 <= 2));
    let max_score = scored.first().map(|row| row.0).unwrap_or(0.0);
    let min_score = max_score * 0.35;
    scored.retain(|row| row.0 >= min_score);
    scored.truncate(limit);
    let mut result = Vec::new();
    for (_, _, id, _, _, _) in scored {
        let note = if hide_hidden {
            get_note_for_ai(conn, id)?
        } else {
            get_note(conn, id)?
        };
        if let Some(note) = note {
            result.push(Hit {
                id: note.id,
                title: note.title,
                content: note.content,
                updated_at: note.updated_at,
            });
        }
    }
    Ok(result)
}

pub fn backlinks(conn: &Connection, id: i64) -> rusqlite::Result<Vec<NoteMeta>> {
    let mut stmt = conn.prepare("SELECT n.id, n.parent_id, n.title, n.updated_at, n.board_only, n.uid, n.ai_visibility, n.external_path
        FROM links l JOIN notes n ON n.id=l.from_id WHERE l.to_id=?1 AND n.deleted_at IS NULL AND n.external_path IS NULL ORDER BY n.updated_at DESC")?;
    let rows = stmt.query_map(params![id], meta)?;
    let mut notes = rows.collect::<rusqlite::Result<Vec<_>>>()?;
    for note in &mut notes {
        note.ai_visible = !is_note_hidden_effective(conn, note.id)?;
    }
    Ok(notes)
}

pub fn backlinks_for_ai(conn: &Connection, id: i64) -> rusqlite::Result<Vec<NoteMeta>> {
    let hidden = hidden_note_ids(conn)?;
    if hidden.contains(&id) {
        return Ok(Vec::new());
    }
    let mut notes = backlinks(conn, id)?;
    notes.retain(|n| !hidden.contains(&n.id));
    for note in &mut notes {
        if note
            .parent_id
            .map(|pid| hidden.contains(&pid))
            .unwrap_or(false)
        {
            note.parent_id = None;
        }
    }
    Ok(notes)
}

fn parse_links(content: &str) -> Vec<i64> {
    let mut ids = Vec::new();
    let mut rest = content;
    while let Some(pos) = rest.find("](note:") {
        let after = &rest[pos + 7..];
        let digits: String = after.chars().take_while(|c| c.is_ascii_digit()).collect();
        if let Ok(id) = digits.parse::<i64>() {
            ids.push(id);
        }
        rest = after;
    }
    ids.sort_unstable();
    ids.dedup();
    ids
}

pub(crate) fn sync_links(conn: &Connection, from_id: i64, content: &str) -> rusqlite::Result<()> {
    conn.execute("DELETE FROM links WHERE from_id=?1", params![from_id])?;
    for to_id in parse_links(content) {
        conn.execute(
            "INSERT OR IGNORE INTO links(from_id, to_id) VALUES(?1, ?2)",
            params![from_id, to_id],
        )?;
    }
    Ok(())
}

pub fn list_boards(conn: &Connection) -> rusqlite::Result<Vec<Board>> {
    let mut stmt = conn.prepare("SELECT id, uid, name FROM boards ORDER BY position, id")?;
    let rows = stmt.query_map([], |r| {
        Ok(Board {
            id: r.get(0)?,
            uid: r.get(1)?,
            name: r.get(2)?,
        })
    })?;
    rows.collect()
}

pub fn create_board(conn: &Connection, name: &str) -> rusqlite::Result<i64> {
    let uid = new_uid(conn)?;
    conn.execute("INSERT INTO boards(name, position, uid) VALUES(?1, (SELECT COALESCE(MAX(position),-1)+1 FROM boards), ?2)", params![name, uid])?;
    Ok(conn.last_insert_rowid())
}

pub fn rename_board(conn: &Connection, id: i64, name: &str) -> rusqlite::Result<()> {
    let changed = conn.execute("UPDATE boards SET name=?2 WHERE id=?1", params![id, name])?;
    if changed == 0 {
        return Err(rusqlite::Error::QueryReturnedNoRows);
    }
    Ok(())
}

pub fn delete_board(conn: &Connection, id: i64) -> rusqlite::Result<()> {
    let tx = conn.unchecked_transaction()?;
    let board_uid: Option<String> = tx
        .query_row("SELECT uid FROM boards WHERE id=?1", params![id], |r| r.get(0))
        .optional()?;
    let Some(board_uid) = board_uid else {
        return Err(rusqlite::Error::QueryReturnedNoRows);
    };
    record_tombstone(&tx, "board", &board_uid, now_ms())?;
    if tx.execute("DELETE FROM boards WHERE id=?1", params![id])? == 0 {
        return Err(rusqlite::Error::QueryReturnedNoRows);
    }
    promote_orphan_board_notes(&tx)?;
    tx.commit()
}

pub fn board_data(conn: &Connection, board_id: i64) -> rusqlite::Result<BoardData> {
    board_data_filtered(conn, board_id, false)
}

pub fn board_data_for_ai(conn: &Connection, board_id: i64) -> rusqlite::Result<BoardData> {
    board_data_filtered(conn, board_id, true)
}

fn board_data_filtered(conn: &Connection, board_id: i64, hide_hidden: bool) -> rusqlite::Result<BoardData> {
    let mut cstmt = conn.prepare(
        "SELECT id, board_id, name, position, uid FROM columns WHERE board_id=?1 ORDER BY position, id",
    )?;
    let columns = cstmt
        .query_map(params![board_id], |r| {
            Ok(Column {
                id: r.get(0)?,
                board_id: r.get(1)?,
                name: r.get(2)?,
                position: r.get(3)?,
                uid: r.get(4)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut kstmt = conn.prepare(
        "SELECT c.id, c.column_id, c.note_id, c.position, n.title, c.uid
        FROM cards c JOIN notes n ON n.id=c.note_id AND n.deleted_at IS NULL AND n.external_path IS NULL
        WHERE c.column_id IN (SELECT id FROM columns WHERE board_id=?1) ORDER BY c.position, c.id",
    )?;
    let mut cards = kstmt
        .query_map(params![board_id], |r| {
            Ok(Card {
                id: r.get(0)?,
                column_id: r.get(1)?,
                note_id: r.get(2)?,
                position: r.get(3)?,
                title: r.get(4)?,
                uid: r.get(5)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if hide_hidden {
        let hidden = hidden_note_ids(conn)?;
        cards.retain(|c| !hidden.contains(&c.note_id));
    }
    Ok(BoardData { columns, cards })
}

pub fn create_column(conn: &Connection, board_id: i64, name: &str) -> rusqlite::Result<i64> {
    let uid = new_uid(conn)?;
    conn.execute("INSERT INTO columns(board_id, name, position, uid) VALUES(?1, ?2, (SELECT COALESCE(MAX(position),-1)+1 FROM columns WHERE board_id=?1), ?3)",
        params![board_id, name, uid])?;
    Ok(conn.last_insert_rowid())
}

pub fn rename_column(conn: &Connection, id: i64, name: &str) -> rusqlite::Result<()> {
    let changed = conn.execute("UPDATE columns SET name=?2 WHERE id=?1", params![id, name])?;
    if changed == 0 {
        return Err(rusqlite::Error::QueryReturnedNoRows);
    }
    Ok(())
}

pub fn delete_column(conn: &Connection, id: i64) -> rusqlite::Result<()> {
    let tx = conn.unchecked_transaction()?;
    if tx.execute("DELETE FROM columns WHERE id=?1", params![id])? == 0 {
        return Err(rusqlite::Error::QueryReturnedNoRows);
    }
    promote_orphan_board_notes(&tx)?;
    tx.commit()
}

pub fn create_card(conn: &Connection, column_id: i64, note_id: i64) -> rusqlite::Result<i64> {
    let column: Option<i64> = conn
        .query_row(
            "SELECT id FROM columns WHERE id=?1",
            params![column_id],
            |r| r.get(0),
        )
        .optional()?;
    if column.is_none() {
        return Err(rusqlite::Error::InvalidParameterName(
            "column not found".into(),
        ));
    }
    let note_state: Option<Option<i64>> = conn
        .query_row(
            "SELECT deleted_at FROM notes WHERE id=?1",
            params![note_id],
            |r| r.get(0),
        )
        .optional()?;
    match note_state {
        Some(None) => {}
        Some(Some(_)) => {
            return Err(rusqlite::Error::InvalidParameterName(
                "note is in trash".into(),
            ))
        }
        None => {
            return Err(rusqlite::Error::InvalidParameterName(
                "note not found".into(),
            ))
        }
    }
    let uid = new_uid(conn)?;
    conn.execute("INSERT INTO cards(column_id, note_id, position, uid) VALUES(?1, ?2, (SELECT COALESCE(MAX(position),-1)+1 FROM cards WHERE column_id=?1), ?3)",
        params![column_id, note_id, uid])?;
    Ok(conn.last_insert_rowid())
}

pub fn move_card(
    conn: &Connection,
    card_id: i64,
    column_id: i64,
    before_card_id: Option<i64>,
) -> rusqlite::Result<()> {
    let tx = conn.unchecked_transaction()?;
    let old_column: i64 = tx.query_row(
        "SELECT column_id FROM cards WHERE id=?1",
        params![card_id],
        |r| r.get(0),
    )?;
    let target_column: Option<i64> = tx
        .query_row(
            "SELECT id FROM columns WHERE id=?1",
            params![column_id],
            |r| r.get(0),
        )
        .optional()?;
    if target_column.is_none() {
        return Err(rusqlite::Error::InvalidParameterName(
            "column not found".into(),
        ));
    }
    // 目标列中排除被移动卡片后的顺序
    let mut stmt =
        tx.prepare("SELECT id FROM cards WHERE column_id=?1 AND id<>?2 ORDER BY position, id")?;
    let mut ids: Vec<i64> = stmt
        .query_map(params![column_id, card_id], |r| r.get(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    drop(stmt);
    let index = match before_card_id {
        Some(before) => ids.iter().position(|&id| id == before).unwrap_or(ids.len()),
        None => ids.len(),
    };
    ids.insert(index, card_id);
    tx.execute(
        "UPDATE cards SET column_id=?2 WHERE id=?1",
        params![card_id, column_id],
    )?;
    for (pos, id) in ids.iter().enumerate() {
        tx.execute(
            "UPDATE cards SET position=?2 WHERE id=?1",
            params![id, pos as i64],
        )?;
    }
    // 跨列移动时把原列重新编号
    if old_column != column_id {
        let mut stmt =
            tx.prepare("SELECT id FROM cards WHERE column_id=?1 ORDER BY position, id")?;
        let old_ids: Vec<i64> = stmt
            .query_map(params![old_column], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        drop(stmt);
        for (pos, id) in old_ids.iter().enumerate() {
            tx.execute(
                "UPDATE cards SET position=?2 WHERE id=?1",
                params![id, pos as i64],
            )?;
        }
    }
    tx.commit()
}

pub fn delete_card(conn: &Connection, id: i64) -> rusqlite::Result<()> {
    let tx = conn.unchecked_transaction()?;
    if tx.execute("DELETE FROM cards WHERE id=?1", params![id])? == 0 {
        return Err(rusqlite::Error::QueryReturnedNoRows);
    }
    promote_orphan_board_notes(&tx)?;
    tx.commit()
}

pub fn graph_data(conn: &Connection) -> rusqlite::Result<GraphData> {
    graph_data_filtered(conn, false)
}

pub fn graph_data_for_ai(conn: &Connection) -> rusqlite::Result<GraphData> {
    graph_data_filtered(conn, true)
}

fn graph_data_filtered(conn: &Connection, hide_hidden: bool) -> rusqlite::Result<GraphData> {
    let hidden = hidden_note_ids(conn)?;
    let mut nstmt = conn.prepare(
        "SELECT id, title, parent_id, board_only, created_at, uid, ai_visibility FROM notes WHERE deleted_at IS NULL AND external_path IS NULL ORDER BY id",
    )?;
    let mut nodes = nstmt
        .query_map([], |r| {
            let id: i64 = r.get(0)?;
            Ok(GraphNode {
                id,
                title: r.get(1)?,
                parent_id: r.get(2)?,
                board_only: r.get::<_, i64>(3)? != 0,
                created_at: r.get(4)?,
                uid: r.get(5)?,
                ai_visibility: r.get(6)?,
                ai_visible: !hidden.contains(&id),
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if hide_hidden {
        nodes.retain(|n| !hidden.contains(&n.id));
        for node in &mut nodes {
            if node
                .parent_id
                .map(|pid| hidden.contains(&pid))
                .unwrap_or(false)
            {
                node.parent_id = None;
            }
        }
    }
    let mut lstmt = conn.prepare(
        "SELECT l.from_id, l.to_id FROM links l
         JOIN notes a ON a.id = l.from_id AND a.deleted_at IS NULL AND a.external_path IS NULL
         JOIN notes b ON b.id = l.to_id AND b.deleted_at IS NULL AND b.external_path IS NULL
         ORDER BY l.from_id, l.to_id",
    )?;
    let mut links = lstmt
        .query_map([], |r| {
            Ok(GraphLink {
                source: r.get(0)?,
                target: r.get(1)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if hide_hidden {
        links.retain(|l| !hidden.contains(&l.source) && !hidden.contains(&l.target));
    }
    Ok(GraphData { nodes, links })
}

pub fn list_chat_sessions(conn: &Connection) -> rusqlite::Result<Vec<ChatSession>> {
    let mut stmt = conn.prepare(
        "SELECT id, title, created_at, updated_at FROM chat_sessions ORDER BY updated_at DESC, id DESC",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(ChatSession {
            id: r.get(0)?,
            title: r.get(1)?,
            created_at: r.get(2)?,
            updated_at: r.get(3)?,
        })
    })?;
    rows.collect()
}

pub fn create_chat_session(conn: &Connection, title: &str) -> rusqlite::Result<i64> {
    let now = now_ms();
    conn.execute(
        "INSERT INTO chat_sessions(title, created_at, updated_at) VALUES(?1,?2,?2)",
        params![title, now],
    )?;
    Ok(conn.last_insert_rowid())
}

pub fn rename_chat_session(conn: &Connection, id: i64, title: &str) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE chat_sessions SET title=?2 WHERE id=?1",
        params![id, title],
    )?;
    Ok(())
}

pub fn delete_chat_session(conn: &Connection, id: i64) -> rusqlite::Result<()> {
    conn.execute("DELETE FROM chat_sessions WHERE id=?1", params![id])?;
    Ok(())
}

fn message_rows(
    conn: &Connection,
    sql: &str,
    session_id: i64,
) -> rusqlite::Result<Vec<StoredMessage>> {
    let mut stmt = conn.prepare(sql)?;
    let rows = stmt.query_map(params![session_id], |r| {
        let raw: String = r.get(3)?;
        let sources = serde_json::from_str(&raw).unwrap_or_else(|_| serde_json::json!([]));
        Ok(StoredMessage {
            id: r.get(0)?,
            role: r.get(1)?,
            content: r.get(2)?,
            sources,
            thinking_ms: r.get(4)?,
            created_at: r.get(5)?,
        })
    })?;
    rows.collect()
}

pub fn list_chat_messages(conn: &Connection, session_id: i64) -> rusqlite::Result<Vec<StoredMessage>> {
    message_rows(
        conn,
        "SELECT id, role, content, sources, thinking_ms, created_at FROM chat_messages WHERE session_id=?1 ORDER BY id",
        session_id,
    )
}

pub fn add_chat_message(
    conn: &Connection,
    session_id: i64,
    role: &str,
    content: &str,
    sources: &str,
    thinking_ms: i64,
) -> rusqlite::Result<i64> {
    let tx = conn.unchecked_transaction()?;
    let title: Option<String> = tx
        .query_row(
            "SELECT title FROM chat_sessions WHERE id=?1",
            params![session_id],
            |r| r.get(0),
        )
        .optional()?;
    let Some(title) = title else {
        return Err(rusqlite::Error::QueryReturnedNoRows);
    };
    let now = now_ms();
    tx.execute(
        "INSERT INTO chat_messages(session_id, role, content, sources, thinking_ms, created_at) VALUES(?1,?2,?3,?4,?5,?6)",
        params![session_id, role, content, sources, thinking_ms.max(0), now],
    )?;
    let id = tx.last_insert_rowid();
    if role == "user" && (title.trim().is_empty() || title == "新对话") {
        let new_title: String = content.trim().chars().take(30).collect();
        if !new_title.is_empty() {
            tx.execute(
                "UPDATE chat_sessions SET title=?2 WHERE id=?1",
                params![session_id, new_title],
            )?;
        }
    }
    tx.execute(
        "UPDATE chat_sessions SET updated_at=?2 WHERE id=?1",
        params![session_id, now],
    )?;
    tx.commit()?;
    Ok(id)
}

pub fn truncate_chat_messages(
    conn: &Connection,
    session_id: i64,
    from_message_id: i64,
) -> rusqlite::Result<()> {
    let tx = conn.unchecked_transaction()?;
    tx.execute(
        "DELETE FROM chat_messages WHERE session_id=?1 AND id>=?2",
        params![session_id, from_message_id],
    )?;
    let remaining: i64 = tx.query_row(
        "SELECT COUNT(*) FROM chat_messages WHERE session_id=?1",
        params![session_id],
        |r| r.get(0),
    )?;
    let now = now_ms();
    if remaining == 0 {
        tx.execute(
            "UPDATE chat_sessions SET title='新对话', updated_at=?2 WHERE id=?1",
            params![session_id, now],
        )?;
    } else {
        tx.execute(
            "UPDATE chat_sessions SET updated_at=?2 WHERE id=?1",
            params![session_id, now],
        )?;
    }
    tx.commit()
}

pub fn truncate_study_messages(
    conn: &Connection,
    session_id: i64,
    from_message_id: i64,
) -> rusqlite::Result<()> {
    let tx = conn.unchecked_transaction()?;
    tx.execute(
        "DELETE FROM study_messages WHERE session_id=?1 AND id>=?2",
        params![session_id, from_message_id],
    )?;
    tx.execute(
        "UPDATE study_sessions SET updated_at=?2 WHERE id=?1",
        params![session_id, now_ms()],
    )?;
    tx.commit()
}

pub fn list_study_sessions(conn: &Connection) -> rusqlite::Result<Vec<StudySession>> {
    let mut stmt = conn.prepare(
        "SELECT id, title, goal, root_note_id, web_search, progress, created_at, updated_at FROM study_sessions ORDER BY updated_at DESC, id DESC",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(StudySession {
            id: r.get(0)?,
            title: r.get(1)?,
            goal: r.get(2)?,
            root_note_id: r.get(3)?,
            web_search: r.get::<_, i64>(4)? != 0,
            progress: r.get::<_, i64>(5)?,
            created_at: r.get(6)?,
            updated_at: r.get(7)?,
        })
    })?;
    rows.collect()
}

pub fn create_study_session(
    conn: &Connection,
    title: &str,
    goal: &str,
    root_note_id: Option<i64>,
    web_search: bool,
) -> Result<i64, String> {
    let now = now_ms();
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    let root_id = match root_note_id {
        Some(id) => {
            let state: Option<Option<i64>> = tx
                .query_row(
                    "SELECT deleted_at FROM notes WHERE id=?1",
                    params![id],
                    |r| r.get(0),
                )
                .optional()
                .map_err(|e| e.to_string())?;
            match state {
                Some(None) => id,
                Some(Some(_)) => return Err("关联的笔记在回收站中".into()),
                None => return Err("关联的笔记不存在".into()),
            }
        }
        None => {
            let uid = new_uid(&tx).map_err(|e| e.to_string())?;
            tx.execute(
                "INSERT INTO notes(parent_id,title,content,created_at,updated_at,uid) VALUES(NULL,?1,'',?2,?2,?3)",
                params![title, now, uid],
            )
            .map_err(|e| e.to_string())?;
            tx.last_insert_rowid()
        }
    };
    tx.execute(
        "INSERT INTO study_sessions(title, goal, root_note_id, web_search, created_at, updated_at) VALUES(?1,?2,?3,?4,?5,?5)",
        params![title, goal, root_id, if web_search { 1 } else { 0 }, now],
    )
    .map_err(|e| e.to_string())?;
    let id = tx.last_insert_rowid();
    tx.commit().map_err(|e| e.to_string())?;
    Ok(id)
}

pub fn rename_study_session(conn: &Connection, id: i64, title: &str) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE study_sessions SET title=?2, updated_at=?3 WHERE id=?1",
        params![id, title, now_ms()],
    )?;
    Ok(())
}

pub fn delete_study_session(conn: &Connection, id: i64) -> rusqlite::Result<()> {
    conn.execute("DELETE FROM study_sessions WHERE id=?1", params![id])?;
    Ok(())
}

pub fn set_study_root_note(conn: &Connection, id: i64, root_note_id: i64) -> Result<(), String> {
    let state: Option<Option<i64>> = conn
        .query_row(
            "SELECT deleted_at FROM notes WHERE id=?1",
            params![root_note_id],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    match state {
        Some(None) => {}
        Some(Some(_)) => return Err("关联的笔记在回收站中".into()),
        None => return Err("关联的笔记不存在".into()),
    }
    let changed = conn
        .execute(
            "UPDATE study_sessions SET root_note_id=?2, updated_at=?3 WHERE id=?1",
            params![id, root_note_id, now_ms()],
        )
        .map_err(|e| e.to_string())?;
    if changed == 0 {
        return Err("学习记录不存在".into());
    }
    Ok(())
}

pub fn list_study_messages(conn: &Connection, session_id: i64) -> rusqlite::Result<Vec<StoredMessage>> {
    message_rows(
        conn,
        "SELECT id, role, content, sources, thinking_ms, created_at FROM study_messages WHERE session_id=?1 ORDER BY id",
        session_id,
    )
}

pub fn add_study_message(
    conn: &Connection,
    session_id: i64,
    role: &str,
    content: &str,
    sources: &str,
    thinking_ms: i64,
    progress: Option<i64>,
) -> rusqlite::Result<i64> {
    let tx = conn.unchecked_transaction()?;
    let exists: Option<i64> = tx
        .query_row(
            "SELECT id FROM study_sessions WHERE id=?1",
            params![session_id],
            |r| r.get(0),
        )
        .optional()?;
    if exists.is_none() {
        return Err(rusqlite::Error::QueryReturnedNoRows);
    }
    let now = now_ms();
    tx.execute(
        "INSERT INTO study_messages(session_id, role, content, sources, thinking_ms, created_at) VALUES(?1,?2,?3,?4,?5,?6)",
        params![session_id, role, content, sources, thinking_ms.max(0), now],
    )?;
    let id = tx.last_insert_rowid();
    if let Some(progress) = progress.filter(|_| role == "assistant") {
        let progress = progress.clamp(0, 100);
        tx.execute(
            "UPDATE study_sessions SET updated_at=?2, progress=?3 WHERE id=?1",
            params![session_id, now, progress],
        )?;
    } else {
        tx.execute(
            "UPDATE study_sessions SET updated_at=?2 WHERE id=?1",
            params![session_id, now],
        )?;
    }
    tx.commit()?;
    Ok(id)
}

#[cfg(test)]
pub fn study_notes_context(conn: &Connection, root_note_id: i64) -> rusqlite::Result<String> {
    Ok(study_notes_context_info(conn, root_note_id)?.content)
}

pub fn study_notes_context_info(
    conn: &Connection,
    root_note_id: i64,
) -> rusqlite::Result<StudyContext> {
    let hidden = hidden_note_ids(conn)?;
    let root_hidden = hidden.contains(&root_note_id);
    let mut stmt = conn.prepare(
        "WITH RECURSIVE sub(id, depth) AS (
           SELECT id, 0 FROM notes WHERE id=?1 AND deleted_at IS NULL AND external_path IS NULL
           UNION ALL
           SELECT n.id, s.depth + 1 FROM notes n JOIN sub s ON n.parent_id = s.id
             WHERE n.deleted_at IS NULL AND n.external_path IS NULL AND s.depth < 64
         )
         SELECT n.id, n.parent_id, n.title, n.content FROM sub JOIN notes n ON n.id=sub.id
         ORDER BY sub.depth, n.id",
    )?;
    let rows = stmt.query_map(params![root_note_id], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, Option<i64>>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
        ))
    })?;
    let all_nodes = rows.collect::<rusqlite::Result<Vec<_>>>()?;
    let hidden_excluded = all_nodes
        .iter()
        .filter(|(id, _, _, _)| hidden.contains(id))
        .count();
    if root_hidden {
        return Ok(StudyContext {
            content: String::new(),
            hidden_excluded,
            root_hidden: true,
        });
    }
    let nodes: Vec<_> = all_nodes
        .into_iter()
        .filter(|(id, _, _, _)| !hidden.contains(id))
        .collect();
    if nodes.is_empty() {
        return Ok(StudyContext {
            content: String::new(),
            hidden_excluded,
            root_hidden: false,
        });
    }
    const MAX_TOTAL: usize = 12000;
    const MAX_NOTE: usize = 4000;
    let mut out = String::new();
    for (idx, (_, _, title, content)) in nodes.iter().enumerate() {
        let title = if title.trim().is_empty() {
            "未命名笔记"
        } else {
            title.trim()
        };
        if idx == 0 {
            out.push_str(&format!("# 根笔记：{}\n", title));
        } else {
            out.push_str(&format!("\n## 子笔记：{}\n", title));
        }
        let content = redact_hidden_links_with_set(content, &hidden);
        let text = content.trim();
        if text.is_empty() {
            continue;
        }
        let remaining = MAX_TOTAL.saturating_sub(out.chars().count());
        if remaining == 0 {
            out.push_str("\n…（笔记内容过长，已截断）\n");
            break;
        }
        let total_chars = text.chars().count();
        let take = total_chars.min(MAX_NOTE).min(remaining);
        out.extend(text.chars().take(take));
        if take < total_chars {
            out.push('…');
        }
        out.push('\n');
    }
    Ok(StudyContext {
        content: out,
        hidden_excluded,
        root_hidden: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk(conn: &Connection, title: &str, parent: Option<i64>) -> i64 {
        create_note(conn, parent, title, "").unwrap()
    }

    fn default_col(conn: &Connection) -> (i64, i64) {
        let bid = list_boards(conn).unwrap()[0].id;
        (bid, board_data(conn, bid).unwrap().columns[0].id)
    }

    #[test]
    fn parse_internal_links() {
        assert_eq!(
            parse_links("[y](note:5) [z](note:abc) [w](note:3) [y](note:5)"),
            vec![3, 5]
        );
    }

    #[test]
    fn recursive_trash_and_restore() {
        let conn = open_memory().unwrap();
        let a = mk(&conn, "A", None);
        let b = mk(&conn, "B", Some(a));
        let c = mk(&conn, "C", Some(b));
        assert!(move_note(&conn, a, Some(c)).is_err()); // 不能把父笔记移进自己的子孙
        delete_note(&conn, a).unwrap();
        for id in [a, b, c] {
            assert!(get_note(&conn, id).unwrap().is_none());
        }
        assert_eq!(list_trash(&conn).unwrap().len(), 1);
        restore_note(&conn, a).unwrap();
        for id in [a, b, c] {
            assert!(get_note(&conn, id).unwrap().is_some());
        }
    }

    #[test]
    fn move_keeps_children() {
        let conn = open_memory().unwrap();
        let a = mk(&conn, "A", None);
        let b = mk(&conn, "B", Some(a));
        let d = mk(&conn, "D", None);
        move_note(&conn, b, Some(d)).unwrap();
        assert_eq!(get_note(&conn, b).unwrap().unwrap().parent_id, Some(d));
    }

    #[test]
    fn search_matches_chinese_substring() {
        let conn = open_memory().unwrap();
        create_note(&conn, None, "项目复盘", "关于项目的想法").unwrap();
        let hits = search(&conn, "项目").unwrap();
        assert_eq!(hits.len(), 1);
        assert!(hits[0].snippet.contains("项目"));
        assert_eq!(search(&conn, "不存在").unwrap().len(), 0);
    }

    #[test]
    fn search_snippet_centers_deep_match() {
        let conn = open_memory().unwrap();
        let deep = format!("{}关键结论{}", "前置".repeat(300), "后置".repeat(300));
        create_note(&conn, None, "长笔记", &deep).unwrap();
        let hits = search(&conn, "关键结论").unwrap();
        assert_eq!(hits.len(), 1);
        assert!(hits[0].snippet.contains("关键结论"));
        assert!(hits[0].snippet.chars().count() <= 140);
    }

    #[test]
    fn retrieve_rare_term_beats_repeated_common_term() {
        let conn = open_memory().unwrap();
        for i in 0..5 {
            create_note(
                &conn,
                None,
                &format!("闲聊{}", i),
                "我想讨论一下 我想讨论一下 我想讨论一下",
            )
            .unwrap();
        }
        let rare = create_note(&conn, None, "SQLite", "回收站级联删除").unwrap();
        let hits = retrieve(&conn, &["我想".into(), "sqlite".into()], 2).unwrap();
        assert_eq!(hits[0].id, rare);
    }

    #[test]
    fn deleting_last_board_does_not_reseed_after_restart() {
        let conn = open_memory().unwrap();
        for board in list_boards(&conn).unwrap() {
            delete_board(&conn, board.id).unwrap();
        }
        assert!(list_boards(&conn).unwrap().is_empty());
        ensure_defaults(&conn).unwrap();
        assert!(list_boards(&conn).unwrap().is_empty());
    }

    #[test]
    fn reorders_cards() {
        let conn = open_memory().unwrap();
        let (board_id, col1) = default_col(&conn);
        let col2 = board_data(&conn, board_id).unwrap().columns[1].id;
        let note = create_note(&conn, None, "n", "").unwrap();
        let (c1, c2, c3) = (
            create_card(&conn, col1, note).unwrap(),
            create_card(&conn, col1, note).unwrap(),
            create_card(&conn, col1, note).unwrap(),
        );
        move_card(&conn, c3, col1, Some(c1)).unwrap();
        let ids: Vec<i64> = board_data(&conn, board_id)
            .unwrap()
            .cards
            .into_iter()
            .filter(|c| c.column_id == col1)
            .map(|c| c.id)
            .collect();
        assert_eq!(ids, vec![c3, c1, c2]);
        move_card(&conn, c1, col2, None).unwrap();
        let ids: Vec<i64> = board_data(&conn, board_id)
            .unwrap()
            .cards
            .into_iter()
            .filter(|c| c.column_id == col2)
            .map(|c| c.id)
            .collect();
        assert_eq!(ids, vec![c1]);
    }

    #[test]
    fn backlinks_track_saved_links() {
        let conn = open_memory().unwrap();
        let target = mk(&conn, "目标", None);
        let src = mk(&conn, "来源", None);
        update_note(&conn, src, "来源", &format!("见 [目标](note:{})", target)).unwrap();
        let bl = backlinks(&conn, target).unwrap();
        assert_eq!(bl.len(), 1);
        assert_eq!(bl[0].id, src);
    }

    #[test]
    fn partial_restore_detaches_and_survives_empty_trash() {
        let conn = open_memory().unwrap();
        let a = mk(&conn, "A", None);
        let b = mk(&conn, "B", Some(a));
        let c = mk(&conn, "C", Some(b));
        delete_note(&conn, b).unwrap();
        delete_note(&conn, a).unwrap();
        restore_note(&conn, b).unwrap();
        assert_eq!(get_note(&conn, b).unwrap().unwrap().parent_id, None);
        assert_eq!(get_note(&conn, c).unwrap().unwrap().parent_id, Some(b));
        empty_trash(&conn).unwrap();
        assert!(get_note(&conn, b).unwrap().is_some());
        assert!(get_note(&conn, c).unwrap().is_some());
    }

    #[test]
    fn permanent_delete_keeps_separately_trashed_descendants() {
        let conn = open_memory().unwrap();
        let a = mk(&conn, "A", None);
        let b = mk(&conn, "B", Some(a));
        let c = mk(&conn, "C", Some(b));
        delete_note(&conn, c).unwrap();
        delete_note(&conn, b).unwrap();
        delete_note(&conn, a).unwrap();
        assert_eq!(list_trash(&conn).unwrap().len(), 3);
        delete_forever(&conn, a).unwrap();
        assert!(get_note(&conn, b).unwrap().is_none());
        let trash = list_trash(&conn).unwrap();
        assert_eq!(trash.len(), 2);
        assert!(trash.iter().any(|t| t.id == b) && trash.iter().any(|t| t.id == c));
        restore_note(&conn, c).unwrap();
        assert!(get_note(&conn, c).unwrap().is_some());
    }

    #[test]
    fn cannot_create_or_move_under_trashed_parent() {
        let conn = open_memory().unwrap();
        let a = mk(&conn, "A", None);
        let b = mk(&conn, "B", None);
        delete_note(&conn, a).unwrap();
        assert!(create_note(&conn, Some(a), "child", "").is_err());
        assert!(move_note(&conn, b, Some(a)).is_err());
    }

    #[test]
    fn restore_keeps_parent_when_parent_is_active() {
        let conn = open_memory().unwrap();
        let a = mk(&conn, "A", None);
        let b = mk(&conn, "B", Some(a));
        delete_note(&conn, b).unwrap();
        restore_note(&conn, b).unwrap();
        assert_eq!(get_note(&conn, b).unwrap().unwrap().parent_id, Some(a));
    }

    #[test]
    fn restore_does_not_revive_separately_trashed_child() {
        let conn = open_memory().unwrap();
        let a = mk(&conn, "A", None);
        let b = mk(&conn, "B", Some(a));
        let c = mk(&conn, "C", Some(b));
        delete_note(&conn, c).unwrap();
        delete_note(&conn, b).unwrap();
        restore_note(&conn, b).unwrap();
        assert!(get_note(&conn, b).unwrap().is_some());
        assert!(get_note(&conn, c).unwrap().is_none());
        assert_eq!(list_trash(&conn).unwrap().len(), 1);
    }

    #[test]
    fn trashing_note_keeps_board_card() {
        let conn = open_memory().unwrap();
        let (board_id, col) = default_col(&conn);
        let note = create_note(&conn, None, "卡片笔记", "").unwrap();
        let card = create_card(&conn, col, note).unwrap();
        delete_note(&conn, note).unwrap();
        assert!(get_note(&conn, note).unwrap().is_none());
        assert!(board_data(&conn, board_id)
            .unwrap()
            .cards
            .iter()
            .all(|c| c.id != card));
        restore_note(&conn, note).unwrap();
        assert!(board_data(&conn, board_id)
            .unwrap()
            .cards
            .iter()
            .any(|c| c.id == card));
    }

    #[test]
    fn permanent_delete_purges_cards() {
        let conn = open_memory().unwrap();
        let (_, col) = default_col(&conn);
        let note = create_note(&conn, None, "n", "").unwrap();
        create_card(&conn, col, note).unwrap();
        delete_note(&conn, note).unwrap();
        delete_forever(&conn, note).unwrap();
        let cards: i64 = conn
            .query_row("SELECT COUNT(*) FROM cards", [], |r| r.get(0))
            .unwrap();
        assert_eq!(cards, 0);
    }

    #[test]
    fn deleting_board_removes_columns_and_cards() {
        let conn = open_memory().unwrap();
        let (board_id, col) = default_col(&conn);
        let note = create_note(&conn, None, "n", "").unwrap();
        create_card(&conn, col, note).unwrap();
        delete_board(&conn, board_id).unwrap();
        assert!(list_boards(&conn).unwrap().is_empty());
        let cards: i64 = conn
            .query_row("SELECT COUNT(*) FROM cards", [], |r| r.get(0))
            .unwrap();
        assert_eq!(cards, 0);
    }

    #[test]
    fn board_note_is_separate_from_tree_and_promoted_when_card_removed() {
        let conn = open_memory().unwrap();
        let (board_id, col) = default_col(&conn);
        let note = create_board_note(&conn, col).unwrap();
        let meta = list_tree(&conn)
            .unwrap()
            .into_iter()
            .find(|n| n.id == note)
            .unwrap();
        assert!(meta.board_only);
        assert_eq!(meta.title, "新任务");
        let card = board_data(&conn, board_id)
            .unwrap()
            .cards
            .into_iter()
            .find(|c| c.note_id == note)
            .unwrap()
            .id;
        delete_card(&conn, card).unwrap();
        let meta = list_tree(&conn)
            .unwrap()
            .into_iter()
            .find(|n| n.id == note)
            .unwrap();
        assert!(!meta.board_only);
    }

    #[test]
    fn deleting_column_promotes_orphan_board_notes() {
        let conn = open_memory().unwrap();
        let (_, col) = default_col(&conn);
        let note = create_board_note(&conn, col).unwrap();
        delete_column(&conn, col).unwrap();
        let meta = list_tree(&conn)
            .unwrap()
            .into_iter()
            .find(|n| n.id == note)
            .unwrap();
        assert!(!meta.board_only);
    }

    #[test]
    fn retrieve_scores_title_and_deep_content() {
        let conn = open_memory().unwrap();
        let title = create_note(&conn, None, "项目复盘", "普通内容").unwrap();
        let deep = create_note(
            &conn,
            None,
            "长笔记",
            &format!("{}结论：项目延期", "内容".repeat(500)),
        )
        .unwrap();
        let hits = retrieve(&conn, &["项目".into()], 6).unwrap();
        assert_eq!(hits.len(), 2);
        assert!(hits.iter().any(|h| h.id == title));
        assert!(hits.iter().any(|h| h.id == deep));
    }
    #[test]
    fn migration_backfills_stable_uids_and_hidden_flag() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE notes(id INTEGER PRIMARY KEY AUTOINCREMENT, parent_id INTEGER, title TEXT NOT NULL DEFAULT '', content TEXT NOT NULL DEFAULT '', created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL, deleted_at INTEGER, trash_root INTEGER, board_only INTEGER NOT NULL DEFAULT 0);
             CREATE TABLE boards(id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL, position INTEGER NOT NULL DEFAULT 0);
             CREATE TABLE columns(id INTEGER PRIMARY KEY AUTOINCREMENT, board_id INTEGER NOT NULL, name TEXT NOT NULL, position INTEGER NOT NULL DEFAULT 0);
             CREATE TABLE cards(id INTEGER PRIMARY KEY AUTOINCREMENT, column_id INTEGER NOT NULL, note_id INTEGER NOT NULL, position INTEGER NOT NULL DEFAULT 0);
             CREATE TABLE settings(key TEXT PRIMARY KEY, value TEXT NOT NULL);
             INSERT INTO notes(parent_id,title,content,created_at,updated_at) VALUES(NULL,'旧笔记','正文',1,1);
             INSERT INTO boards(name,position) VALUES('旧看板',0);
             INSERT INTO columns(board_id,name,position) VALUES(1,'旧列',0);
             INSERT INTO cards(column_id,note_id,position) VALUES(1,1,0);",
        )
        .unwrap();
        prepare(&conn).unwrap();
        let note = list_tree(&conn).unwrap().pop().unwrap();
        assert!(!note.uid.is_empty());
        assert_eq!(note.ai_visibility, "inherit");
        assert!(note.ai_visible);
        let boards = list_boards(&conn).unwrap();
        assert!(!boards[0].uid.is_empty());
        let data = board_data(&conn, boards[0].id).unwrap();
        assert!(!data.columns[0].uid.is_empty());
        assert!(!data.cards[0].uid.is_empty());
        // 再次 prepare 不应改变已有 uid。
        let old_uid = note.uid.clone();
        prepare(&conn).unwrap();
        assert_eq!(list_tree(&conn).unwrap()[0].uid, old_uid);
    }

    #[test]
    fn external_note_is_hidden_from_library_and_cleaned_on_reopen() {
        let conn = open_memory().unwrap();
        let id = open_or_create_external_note(&conn, "临时", "外部内容", "C:/tmp/temp.md").unwrap();
        let meta = list_tree(&conn)
            .unwrap()
            .into_iter()
            .find(|n| n.id == id)
            .unwrap();
        assert_eq!(meta.external_path.as_deref(), Some("C:/tmp/temp.md"));
        assert!(meta.ai_visible);
        assert!(!list_tree_for_ai(&conn)
            .unwrap()
            .iter()
            .any(|n| n.id == id));
        assert!(list_notes_for_export(&conn)
            .unwrap()
            .iter()
            .all(|n| n.id != id));
        assert!(get_note_for_ai(&conn, id).unwrap().is_none());
        assert!(search_for_ai(&conn, "外部内容").unwrap().is_empty());
        assert!(search(&conn, "外部内容").unwrap().is_empty());
        assert!(get_note(&conn, id).unwrap().unwrap().external_path.is_some());

        let same = open_or_create_external_note(&conn, "临时", "更新内容", "C:/tmp/temp.md").unwrap();
        assert_eq!(same, id);
        assert_eq!(get_note(&conn, id).unwrap().unwrap().content, "更新内容");

        // 重新打开数据库不会清掉当次会话的外部笔记，启动清理才会。
        test_prepare(&conn).unwrap();
        assert!(get_note(&conn, id).unwrap().is_some());
        cleanup_external_notes(&conn).unwrap();
        assert!(get_note(&conn, id).unwrap().is_none());
    }

    #[test]
    fn ai_visibility_private_subtree_exceptions_move_recompute_and_redaction() {
        let conn = open_memory().unwrap();
        let visible = mk(&conn, "公开", None);
        let private_root = mk(&conn, "私密区", None);
        let hidden_child = mk(&conn, "继承隐藏", Some(private_root));
        let allowed_child = mk(&conn, "单笔记可见", Some(private_root));
        let grandchild = mk(&conn, "孙笔记", Some(allowed_child));
        let denied = mk(&conn, "单笔记隐藏", None);
        set_note_ai_visibility(&conn, private_root, "private").unwrap();
        set_note_ai_visibility(&conn, allowed_child, "allow").unwrap();
        set_note_ai_visibility(&conn, denied, "deny").unwrap();

        let tree = list_tree(&conn).unwrap();
        let by_id = |id: i64| tree.iter().find(|n| n.id == id).unwrap();
        assert!(by_id(visible).ai_visible);
        assert!(!by_id(private_root).ai_visible);
        assert!(!by_id(hidden_child).ai_visible);
        assert!(by_id(allowed_child).ai_visible);
        assert!(!by_id(grandchild).ai_visible);
        assert!(!by_id(denied).ai_visible);
        for note in &tree {
            assert_eq!(
                is_note_hidden_effective(&conn, note.id).unwrap(),
                !note.ai_visible,
                "note {}",
                note.id
            );
            assert_eq!(
                get_note(&conn, note.id).unwrap().unwrap().ai_visible,
                note.ai_visible
            );
        }
        let ai_tree = list_tree_for_ai(&conn).unwrap();
        assert!(!ai_tree.iter().any(|n| n.id == private_root));
        assert!(!ai_tree.iter().any(|n| n.id == hidden_child));
        assert!(!ai_tree.iter().any(|n| n.id == denied));
        let allowed_meta = ai_tree.iter().find(|n| n.id == allowed_child).unwrap();
        assert_eq!(allowed_meta.parent_id, None); // 隐藏父级 ID 不泄露
        assert!(get_note_for_ai(&conn, private_root).unwrap().is_none());
        assert!(get_note_for_ai(&conn, hidden_child).unwrap().is_none());
        assert!(get_note_for_ai(&conn, denied).unwrap().is_none());
        assert!(get_note_for_ai(&conn, allowed_child).unwrap().is_some());

        let content = format!(
            "公开内容 [私密](note:{private_root}) [隐藏子](note:{hidden_child}) [普通](note:{visible})"
        );
        update_note(&conn, visible, "公开", &content).unwrap();
        let ai_note = get_note_for_ai(&conn, visible).unwrap().unwrap();
        assert!(!ai_note.content.contains("私密"));
        assert!(!ai_note.content.contains("隐藏子"));
        assert!(ai_note.content.contains("[已隐藏笔记]"));
        assert!(!ai_note.content.contains("[已隐藏笔记])"));
        assert!(ai_note.content.contains(&format!("[普通](note:{visible})")));
        assert!(search_for_ai(&conn, "私密").unwrap().is_empty());
        assert!(retrieve_for_ai(&conn, &["私密".into()], 5).unwrap().is_empty());
        assert!(backlinks_for_ai(&conn, private_root).unwrap().is_empty());

        // 节点移出私密区后自动重新计算可见性。
        move_note(&conn, hidden_child, None).unwrap();
        assert!(list_tree(&conn)
            .unwrap()
            .iter()
            .find(|n| n.id == hidden_child)
            .unwrap()
            .ai_visible);

        let board = list_boards(&conn).unwrap()[0].id;
        let col = board_data(&conn, board).unwrap().columns[0].id;
        create_card(&conn, col, visible).unwrap();
        create_card(&conn, col, allowed_child).unwrap();
        create_card(&conn, col, denied).unwrap();
        let ai_board = board_data_for_ai(&conn, board).unwrap();
        assert_eq!(ai_board.cards.len(), 2);
        assert!(ai_board.cards.iter().any(|c| c.note_id == allowed_child));
        assert!(!ai_board.cards.iter().any(|c| c.note_id == denied));

        let ctx = study_notes_context_info(&conn, private_root).unwrap();
        assert!(ctx.root_hidden);
        let study_root = mk(&conn, "学习", None);
        update_note(
            &conn,
            study_root,
            "学习",
            &format!("链接 [私密](note:{private_root})"),
        )
        .unwrap();
        create_note(&conn, Some(study_root), "公开子", "子内容").unwrap();
        create_note(&conn, Some(study_root), "隐藏子", "不应出现").unwrap();
        let secret_child = list_tree(&conn)
            .unwrap()
            .into_iter()
            .find(|n| n.title == "隐藏子")
            .unwrap();
        set_note_ai_visibility(&conn, secret_child.id, "deny").unwrap();
        let ctx = study_notes_context_info(&conn, study_root).unwrap();
        assert!(!ctx.root_hidden);
        assert!(ctx.hidden_excluded >= 1);
        assert!(!ctx.content.contains("不应出现"));
        assert!(ctx.content.contains("链接 [已隐藏笔记]"));
    }

}
