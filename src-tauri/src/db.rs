use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;

#[derive(Serialize, Clone)]
pub struct NoteMeta {
    pub id: i64,
    pub parent_id: Option<i64>,
    pub title: String,
    pub updated_at: i64,
    pub board_only: bool,
}

#[derive(Serialize, Clone)]
pub struct Note {
    pub id: i64,
    pub parent_id: Option<i64>,
    pub title: String,
    pub content: String,
    pub updated_at: i64,
}

#[derive(Serialize)]
pub struct Hit {
    pub id: i64,
    pub title: String,
    pub content: String,
    pub updated_at: i64,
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
    pub name: String,
}

#[derive(Serialize)]
pub struct Column {
    pub id: i64,
    pub board_id: i64,
    pub name: String,
    pub position: i64,
}

#[derive(Serialize)]
pub struct Card {
    pub id: i64,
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
           board_only INTEGER NOT NULL DEFAULT 0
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
           position INTEGER NOT NULL DEFAULT 0
         );
         CREATE TABLE IF NOT EXISTS columns(
           id INTEGER PRIMARY KEY AUTOINCREMENT,
           board_id INTEGER NOT NULL REFERENCES boards(id) ON DELETE CASCADE,
           name TEXT NOT NULL,
           position INTEGER NOT NULL DEFAULT 0
         );
         CREATE TABLE IF NOT EXISTS cards(
           id INTEGER PRIMARY KEY AUTOINCREMENT,
           column_id INTEGER NOT NULL REFERENCES columns(id) ON DELETE CASCADE,
           note_id INTEGER NOT NULL,
           position INTEGER NOT NULL DEFAULT 0
         );
         CREATE TABLE IF NOT EXISTS settings(
           key TEXT PRIMARY KEY,
           value TEXT NOT NULL
         );";

fn prepare(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA foreign_keys=ON;")?;
    conn.execute_batch(SCHEMA)?;
    drop_legacy_tags(conn)?;
    ensure_board_only_column(conn)?;
    promote_orphan_board_notes(conn)?;
    detach_active_under_deleted(conn)?;
    ensure_defaults(conn)?;
    Ok(())
}

fn drop_legacy_tags(conn: &Connection) -> rusqlite::Result<()> {
    let has_tags: Option<String> = conn
        .query_row(
            "SELECT name FROM pragma_table_info('notes') WHERE name='tags'",
            [],
            |r| r.get(0),
        )
        .optional()?;
    if has_tags.is_some() {
        conn.execute("ALTER TABLE notes DROP COLUMN tags", [])?;
    }
    Ok(())
}

fn ensure_board_only_column(conn: &Connection) -> rusqlite::Result<()> {
    let has: Option<String> = conn
        .query_row(
            "SELECT name FROM pragma_table_info('notes') WHERE name='board_only'",
            [],
            |r| r.get(0),
        )
        .optional()?;
    if has.is_none() {
        conn.execute(
            "ALTER TABLE notes ADD COLUMN board_only INTEGER NOT NULL DEFAULT 0",
            [],
        )?;
    }
    Ok(())
}

fn promote_orphan_board_notes(conn: &Connection) -> rusqlite::Result<()> {
    // 看板专属笔记必须至少挂在一张卡片上；卡片被删光就让它回到普通笔记树。
    conn.execute(
        "UPDATE notes SET board_only=0
         WHERE board_only=1 AND id NOT IN (SELECT note_id FROM cards)",
        [],
    )?;
    Ok(())
}

fn detach_active_under_deleted(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE notes SET parent_id=NULL
         WHERE deleted_at IS NULL
           AND parent_id IN (SELECT id FROM notes WHERE deleted_at IS NOT NULL)",
        [],
    )?;
    Ok(())
}

pub fn open(path: &std::path::Path) -> rusqlite::Result<Connection> {
    let conn = Connection::open(path)?;
    prepare(&conn)?;
    Ok(conn)
}

#[cfg(test)]
fn open_memory() -> rusqlite::Result<Connection> {
    let conn = Connection::open_in_memory()?;
    prepare(&conn)?;
    Ok(conn)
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
        conn.execute(
            "INSERT INTO boards(name, position) VALUES('我的看板', 0)",
            [],
        )?;
        let bid = conn.last_insert_rowid();
        for (i, name) in ["待办", "进行中", "完成"].iter().enumerate() {
            conn.execute(
                "INSERT INTO columns(board_id, name, position) VALUES(?1, ?2, ?3)",
                params![bid, name, i as i64],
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
    conn.execute(
        "INSERT INTO settings(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
        params![key, value],
    )?;
    Ok(())
}

pub fn list_tree(conn: &Connection) -> rusqlite::Result<Vec<NoteMeta>> {
    let mut stmt = conn.prepare(
        "SELECT id, parent_id, title, updated_at, board_only FROM notes WHERE deleted_at IS NULL ORDER BY updated_at DESC",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(NoteMeta {
            id: r.get(0)?,
            parent_id: r.get(1)?,
            title: r.get(2)?,
            updated_at: r.get(3)?,
            board_only: r.get::<_, i64>(4)? != 0,
        })
    })?;
    rows.collect()
}

pub fn get_note(conn: &Connection, id: i64) -> rusqlite::Result<Option<Note>> {
    conn.query_row(
        "SELECT id, parent_id, title, content, updated_at FROM notes WHERE id=?1 AND deleted_at IS NULL",
        params![id],
        |r| {
            Ok(Note {
                id: r.get(0)?,
                parent_id: r.get(1)?,
                title: r.get(2)?,
                content: r.get(3)?,
                updated_at: r.get(4)?,
            })
        },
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
        let deleted: Option<Option<i64>> = conn
            .query_row(
                "SELECT deleted_at FROM notes WHERE id=?1",
                params![pid],
                |r| r.get(0),
            )
            .optional()?;
        match deleted {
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
    tx.execute(
        "INSERT INTO notes(parent_id,title,content,created_at,updated_at) VALUES(?1,?2,?3,?4,?4)",
        params![parent_id, title, content, now],
    )?;
    let id = tx.last_insert_rowid();
    sync_links(&tx, id, content)?;
    tx.commit()?;
    Ok(id)
}

pub fn create_board_note(conn: &Connection, column_id: i64) -> rusqlite::Result<i64> {
    let now = now_ms();
    let tx = conn.unchecked_transaction()?;
    tx.execute(
        "INSERT INTO notes(parent_id,title,content,created_at,updated_at,board_only)
         VALUES(NULL,'新任务','',?1,?1,1)",
        params![now],
    )?;
    let id = tx.last_insert_rowid();
    tx.execute(
        "INSERT INTO cards(column_id,note_id,position)
         VALUES(?1,?2,(SELECT COALESCE(MAX(position),-1)+1 FROM cards WHERE column_id=?1))",
        params![column_id, id],
    )?;
    tx.commit()?;
    Ok(id)
}

pub fn update_note(conn: &Connection, id: i64, title: &str, content: &str) -> rusqlite::Result<()> {
    let tx = conn.unchecked_transaction()?;
    tx.execute(
        "UPDATE notes SET title=?2, content=?3, updated_at=?4 WHERE id=?1",
        params![id, title, content, now_ms()],
    )?;
    sync_links(&tx, id, content)?;
    tx.commit()?;
    Ok(())
}

pub fn rename_note(conn: &Connection, id: i64, title: &str) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE notes SET title=?2, updated_at=?3 WHERE id=?1",
        params![id, title, now_ms()],
    )?;
    Ok(())
}

pub fn move_note(conn: &Connection, id: i64, new_parent: Option<i64>) -> Result<(), String> {
    if new_parent == Some(id) {
        return Err("不能移动到自身下".into());
    }
    if let Some(pid) = new_parent {
        let deleted: Option<Option<i64>> = conn
            .query_row(
                "SELECT deleted_at FROM notes WHERE id=?1",
                params![pid],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        match deleted {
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

pub fn delete_note(conn: &Connection, id: i64) -> rusqlite::Result<()> {
    conn.execute(
        "WITH RECURSIVE sub(id) AS (
           SELECT id FROM notes WHERE id=?1
           UNION ALL
           SELECT n.id FROM notes n JOIN sub s ON n.parent_id = s.id WHERE n.deleted_at IS NULL
         )
         UPDATE notes SET deleted_at=?2, trash_root=?1 WHERE id IN (SELECT id FROM sub)",
        params![id, now_ms()],
    )?;
    Ok(())
}

pub fn list_trash(conn: &Connection) -> rusqlite::Result<Vec<NoteMeta>> {
    let mut stmt = conn.prepare(
        "SELECT id, parent_id, title, updated_at, board_only FROM notes WHERE deleted_at IS NOT NULL AND id=trash_root ORDER BY deleted_at DESC",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(NoteMeta {
            id: r.get(0)?,
            parent_id: r.get(1)?,
            title: r.get(2)?,
            updated_at: r.get(3)?,
            board_only: r.get::<_, i64>(4)? != 0,
        })
    })?;
    rows.collect()
}

pub fn restore_note(conn: &Connection, id: i64) -> rusqlite::Result<()> {
    // 如果父级还在回收站，先把这个根挂到根级，避免之后清空回收站时级联删掉它。
    conn.execute(
        "WITH RECURSIVE sub(id) AS (
           SELECT id FROM notes WHERE trash_root=?1
           UNION ALL
           SELECT n.id FROM notes n JOIN sub s ON n.parent_id = s.id
           WHERE n.trash_root=?1
         )
         UPDATE notes SET deleted_at=NULL, trash_root=NULL,
           parent_id=CASE
             WHEN parent_id IS NOT NULL
               AND parent_id NOT IN (SELECT id FROM sub)
               AND parent_id IN (SELECT id FROM notes WHERE deleted_at IS NOT NULL)
             THEN NULL
             ELSE parent_id
           END
         WHERE id IN (SELECT id FROM sub)",
        params![id],
    )?;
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
    // 物理删除，外键级联清掉整棵子树和出链。
    // 但子树里可能有“另一次删除”的回收站条目，它们不能跟着消失：
    // 先把这些节点挂到根级，只级联本次删除的 trash_root。
    let tx = conn.unchecked_transaction()?;
    tx.execute(
        "WITH RECURSIVE sub(id) AS (
           SELECT id FROM notes WHERE id=?1
           UNION ALL
           SELECT n.id FROM notes n JOIN sub s ON n.parent_id=s.id
         )
         UPDATE notes SET parent_id=NULL
         WHERE id IN (SELECT id FROM sub)
           AND (deleted_at IS NULL OR trash_root IS NULL OR trash_root<>?1)",
        params![id],
    )?;
    tx.execute("DELETE FROM notes WHERE id=?1", params![id])?;
    purge_orphan_cards(&tx)?;
    tx.commit()
}

pub fn empty_trash(conn: &Connection) -> rusqlite::Result<()> {
    let tx = conn.unchecked_transaction()?;
    tx.execute(
        "DELETE FROM notes WHERE deleted_at IS NOT NULL AND id=trash_root",
        [],
    )?;
    purge_orphan_cards(&tx)?;
    tx.commit()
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
                ELSE substr(content, 1, 140) END,
           updated_at
         FROM notes
         WHERE deleted_at IS NULL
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

pub fn retrieve(conn: &Connection, terms: &[String], limit: usize) -> rusqlite::Result<Vec<Hit>> {
    let mut stmt =
        conn.prepare("SELECT id, title, content, updated_at FROM notes WHERE deleted_at IS NULL")?;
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

    // 只按“是否命中”计分，再乘以 IDF；不再按出现次数累加，
    // 否则反复出现的“我想/讨论”会压过只出现一次的稀有词。
    let mut df = vec![0usize; terms.len()];
    let mut candidates: Vec<(i64, i64, Vec<bool>, Vec<bool>)> = Vec::new();
    for (id, title, content, updated_at) in &notes {
        let lower_title = title.to_lowercase();
        let lower_content = content.to_lowercase();
        let mut present = Vec::with_capacity(terms.len());
        let mut in_title = Vec::with_capacity(terms.len());
        let mut any = false;
        for (i, term) in terms.iter().enumerate() {
            if term.is_empty() {
                present.push(false);
                in_title.push(false);
                continue;
            }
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

    let total = notes.len() as f64;
    let mut scored: Vec<(f64, i64, i64)> = Vec::new();
    for (id, updated_at, present, in_title) in candidates {
        let mut score = 0.0;
        for (i, hit) in present.iter().enumerate() {
            if !*hit {
                continue;
            }
            let idf = ((total + 1.0) / (df[i] as f64 + 1.0)).ln() + 1.0;
            score += idf * if in_title[i] { 1.5 } else { 1.0 };
        }
        scored.push((score, updated_at, id));
    }
    scored.sort_by(|a, b| {
        b.0.partial_cmp(&a.0)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| b.1.cmp(&a.1))
    });
    scored.truncate(limit);

    let mut result = Vec::new();
    for (_, _, id) in scored {
        if let Some(note) = get_note(conn, id)? {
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
    let mut stmt = conn.prepare(
        "SELECT n.id, n.parent_id, n.title, n.updated_at, n.board_only
         FROM links l JOIN notes n ON n.id=l.from_id
         WHERE l.to_id=?1 AND n.deleted_at IS NULL
         ORDER BY n.updated_at DESC",
    )?;
    let rows = stmt.query_map(params![id], |r| {
        Ok(NoteMeta {
            id: r.get(0)?,
            parent_id: r.get(1)?,
            title: r.get(2)?,
            updated_at: r.get(3)?,
            board_only: r.get::<_, i64>(4)? != 0,
        })
    })?;
    rows.collect()
}

fn parse_links(content: &str) -> Vec<i64> {
    let mut ids = Vec::new();
    let mut rest = content;
    while let Some(start) = rest.find("[[") {
        let after = &rest[start + 2..];
        if let Some(end) = after.find("]]") {
            if let Some((id_part, _)) = after[..end].split_once(':') {
                if let Ok(id) = id_part.trim().parse::<i64>() {
                    ids.push(id);
                }
            }
            rest = &after[end + 2..];
        } else {
            break;
        }
    }

    // 标准 Markdown 内链：[标题](note:123)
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

fn sync_links(conn: &Connection, from_id: i64, content: &str) -> rusqlite::Result<()> {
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
    let mut stmt = conn.prepare("SELECT id, name FROM boards ORDER BY position, id")?;
    let rows = stmt.query_map([], |r| {
        Ok(Board {
            id: r.get(0)?,
            name: r.get(1)?,
        })
    })?;
    rows.collect()
}

pub fn create_board(conn: &Connection, name: &str) -> rusqlite::Result<i64> {
    conn.execute(
        "INSERT INTO boards(name, position) VALUES(?1, (SELECT COALESCE(MAX(position),-1)+1 FROM boards))",
        params![name],
    )?;
    Ok(conn.last_insert_rowid())
}

pub fn rename_board(conn: &Connection, id: i64, name: &str) -> rusqlite::Result<()> {
    conn.execute("UPDATE boards SET name=?2 WHERE id=?1", params![id, name])?;
    Ok(())
}

pub fn delete_board(conn: &Connection, id: i64) -> rusqlite::Result<()> {
    let tx = conn.unchecked_transaction()?;
    tx.execute("DELETE FROM boards WHERE id=?1", params![id])?;
    promote_orphan_board_notes(&tx)?;
    tx.commit()
}

pub fn board_data(conn: &Connection, board_id: i64) -> rusqlite::Result<BoardData> {
    let mut cstmt = conn.prepare(
        "SELECT id, board_id, name, position FROM columns WHERE board_id=?1 ORDER BY position, id",
    )?;
    let columns = cstmt
        .query_map(params![board_id], |r| {
            Ok(Column {
                id: r.get(0)?,
                board_id: r.get(1)?,
                name: r.get(2)?,
                position: r.get(3)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    let mut kstmt = conn.prepare(
        "SELECT c.id, c.column_id, c.note_id, c.position, n.title
         FROM cards c JOIN notes n ON n.id=c.note_id AND n.deleted_at IS NULL
         WHERE c.column_id IN (SELECT id FROM columns WHERE board_id=?1)
         ORDER BY c.position, c.id",
    )?;
    let cards = kstmt
        .query_map(params![board_id], |r| {
            Ok(Card {
                id: r.get(0)?,
                column_id: r.get(1)?,
                note_id: r.get(2)?,
                position: r.get(3)?,
                title: r.get(4)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    Ok(BoardData { columns, cards })
}

pub fn create_column(conn: &Connection, board_id: i64, name: &str) -> rusqlite::Result<i64> {
    conn.execute(
        "INSERT INTO columns(board_id, name, position) VALUES(?1, ?2, (SELECT COALESCE(MAX(position),-1)+1 FROM columns WHERE board_id=?1))",
        params![board_id, name],
    )?;
    Ok(conn.last_insert_rowid())
}

pub fn rename_column(conn: &Connection, id: i64, name: &str) -> rusqlite::Result<()> {
    conn.execute("UPDATE columns SET name=?2 WHERE id=?1", params![id, name])?;
    Ok(())
}

pub fn delete_column(conn: &Connection, id: i64) -> rusqlite::Result<()> {
    let tx = conn.unchecked_transaction()?;
    tx.execute("DELETE FROM columns WHERE id=?1", params![id])?;
    promote_orphan_board_notes(&tx)?;
    tx.commit()
}

pub fn create_card(conn: &Connection, column_id: i64, note_id: i64) -> rusqlite::Result<i64> {
    conn.execute(
        "INSERT INTO cards(column_id, note_id, position) VALUES(?1, ?2, (SELECT COALESCE(MAX(position),-1)+1 FROM cards WHERE column_id=?1))",
        params![column_id, note_id],
    )?;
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
    tx.execute("DELETE FROM cards WHERE id=?1", params![id])?;
    promote_orphan_board_notes(&tx)?;
    tx.commit()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drops_legacy_tags_column() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE notes(
               id INTEGER PRIMARY KEY AUTOINCREMENT,
               parent_id INTEGER,
               title TEXT NOT NULL DEFAULT '',
               content TEXT NOT NULL DEFAULT '',
               tags TEXT NOT NULL DEFAULT '',
               created_at INTEGER NOT NULL,
               updated_at INTEGER NOT NULL,
               deleted_at INTEGER,
               trash_root INTEGER
             );",
        )
        .unwrap();
        drop_legacy_tags(&conn).unwrap();
        let has_tags: Option<String> = conn
            .query_row(
                "SELECT name FROM pragma_table_info('notes') WHERE name='tags'",
                [],
                |r| r.get(0),
            )
            .optional()
            .unwrap();
        assert!(has_tags.is_none());
    }

    #[test]
    fn parse_internal_links() {
        assert_eq!(
            parse_links("a [[12:标题]] b [[3:x]] [[bad]] [[4]] [y](note:5) [z](note:abc)"),
            vec![3, 5, 12]
        );
    }

    #[test]
    fn recursive_trash_and_restore() {
        let conn = open_memory().unwrap();
        let a = create_note(&conn, None, "A", "").unwrap();
        let b = create_note(&conn, Some(a), "B", "").unwrap();
        let c = create_note(&conn, Some(b), "C", "").unwrap();

        // 不能把父笔记移进自己的子孙
        assert!(move_note(&conn, a, Some(c)).is_err());

        delete_note(&conn, a).unwrap();
        assert!(get_note(&conn, a).unwrap().is_none());
        assert!(get_note(&conn, b).unwrap().is_none());
        assert!(get_note(&conn, c).unwrap().is_none());
        assert_eq!(list_trash(&conn).unwrap().len(), 1);

        restore_note(&conn, a).unwrap();
        assert!(get_note(&conn, a).unwrap().is_some());
        assert!(get_note(&conn, b).unwrap().is_some());
        assert!(get_note(&conn, c).unwrap().is_some());
    }

    #[test]
    fn move_keeps_children() {
        let conn = open_memory().unwrap();
        let a = create_note(&conn, None, "A", "").unwrap();
        let b = create_note(&conn, Some(a), "B", "").unwrap();
        let d = create_note(&conn, None, "D", "").unwrap();
        move_note(&conn, b, Some(d)).unwrap();
        let nb = get_note(&conn, b).unwrap().unwrap();
        assert_eq!(nb.parent_id, Some(d));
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
        let boards = list_boards(&conn).unwrap();
        let board_id = boards[0].id;
        let data = board_data(&conn, board_id).unwrap();
        let col1 = data.columns[0].id;
        let col2 = data.columns[1].id;

        let note = create_note(&conn, None, "n", "").unwrap();
        let c1 = create_card(&conn, col1, note).unwrap();
        let c2 = create_card(&conn, col1, note).unwrap();
        let c3 = create_card(&conn, col1, note).unwrap();

        move_card(&conn, c3, col1, Some(c1)).unwrap();
        let data = board_data(&conn, board_id).unwrap();
        let col1_ids: Vec<i64> = data
            .cards
            .iter()
            .filter(|c| c.column_id == col1)
            .map(|c| c.id)
            .collect();
        assert_eq!(col1_ids, vec![c3, c1, c2]);

        move_card(&conn, c1, col2, None).unwrap();
        let data = board_data(&conn, board_id).unwrap();
        let col2_ids: Vec<i64> = data
            .cards
            .iter()
            .filter(|c| c.column_id == col2)
            .map(|c| c.id)
            .collect();
        assert_eq!(col2_ids, vec![c1]);
    }

    #[test]
    fn backlinks_track_saved_links() {
        let conn = open_memory().unwrap();
        let target = create_note(&conn, None, "目标", "").unwrap();
        let src = create_note(&conn, None, "来源", "").unwrap();
        update_note(&conn, src, "来源", &format!("见 [[{}:目标]]", target)).unwrap();
        let bl = backlinks(&conn, target).unwrap();
        assert_eq!(bl.len(), 1);
        assert_eq!(bl[0].id, src);
    }

    #[test]
    fn partial_restore_detaches_and_survives_empty_trash() {
        let conn = open_memory().unwrap();
        let a = create_note(&conn, None, "A", "").unwrap();
        let b = create_note(&conn, Some(a), "B", "").unwrap();
        let c = create_note(&conn, Some(b), "C", "").unwrap();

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
        let a = create_note(&conn, None, "A", "").unwrap();
        let b = create_note(&conn, Some(a), "B", "").unwrap();
        let c = create_note(&conn, Some(b), "C", "").unwrap();

        delete_note(&conn, c).unwrap();
        delete_note(&conn, b).unwrap();
        delete_note(&conn, a).unwrap();
        assert_eq!(list_trash(&conn).unwrap().len(), 3);

        delete_forever(&conn, a).unwrap();
        assert!(get_note(&conn, b).unwrap().is_none());
        let trash = list_trash(&conn).unwrap();
        assert_eq!(trash.len(), 2);
        assert!(trash.iter().any(|t| t.id == b));
        assert!(trash.iter().any(|t| t.id == c));

        restore_note(&conn, c).unwrap();
        assert!(get_note(&conn, c).unwrap().is_some());
    }

    #[test]
    fn cannot_create_or_move_under_trashed_parent() {
        let conn = open_memory().unwrap();
        let a = create_note(&conn, None, "A", "").unwrap();
        let b = create_note(&conn, None, "B", "").unwrap();
        delete_note(&conn, a).unwrap();

        assert!(create_note(&conn, Some(a), "child", "").is_err());
        assert!(move_note(&conn, b, Some(a)).is_err());
    }

    #[test]
    fn restore_keeps_parent_when_parent_is_active() {
        let conn = open_memory().unwrap();
        let a = create_note(&conn, None, "A", "").unwrap();
        let b = create_note(&conn, Some(a), "B", "").unwrap();
        delete_note(&conn, b).unwrap();
        restore_note(&conn, b).unwrap();
        assert_eq!(get_note(&conn, b).unwrap().unwrap().parent_id, Some(a));
    }

    #[test]
    fn restore_does_not_revive_separately_trashed_child() {
        let conn = open_memory().unwrap();
        let a = create_note(&conn, None, "A", "").unwrap();
        let b = create_note(&conn, Some(a), "B", "").unwrap();
        let c = create_note(&conn, Some(b), "C", "").unwrap();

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
        let boards = list_boards(&conn).unwrap();
        let board_id = boards[0].id;
        let col = board_data(&conn, board_id).unwrap().columns[0].id;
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
        let boards = list_boards(&conn).unwrap();
        let board_id = boards[0].id;
        let col = board_data(&conn, board_id).unwrap().columns[0].id;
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
        let boards = list_boards(&conn).unwrap();
        let board_id = boards[0].id;
        let col = board_data(&conn, board_id).unwrap().columns[0].id;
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
        let board_id = list_boards(&conn).unwrap()[0].id;
        let col = board_data(&conn, board_id).unwrap().columns[0].id;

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
        let board_id = list_boards(&conn).unwrap()[0].id;
        let col = board_data(&conn, board_id).unwrap().columns[0].id;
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
    fn prepare_adds_board_only_column() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE notes(
               id INTEGER PRIMARY KEY AUTOINCREMENT,
               parent_id INTEGER,
               title TEXT NOT NULL DEFAULT '',
               content TEXT NOT NULL DEFAULT '',
               created_at INTEGER NOT NULL,
               updated_at INTEGER NOT NULL,
               deleted_at INTEGER,
               trash_root INTEGER
             );",
        )
        .unwrap();
        prepare(&conn).unwrap();
        let has: Option<String> = conn
            .query_row(
                "SELECT name FROM pragma_table_info('notes') WHERE name='board_only'",
                [],
                |r| r.get(0),
            )
            .optional()
            .unwrap();
        assert!(has.is_some());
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
    fn prepare_detaches_active_children_of_trashed_parents() {
        let conn = open_memory().unwrap();
        let a = create_note(&conn, None, "A", "").unwrap();
        let b = create_note(&conn, Some(a), "B", "").unwrap();
        conn.execute(
            "UPDATE notes SET deleted_at=1, trash_root=?2 WHERE id=?1",
            params![a, a],
        )
        .unwrap();
        detach_active_under_deleted(&conn).unwrap();
        assert_eq!(get_note(&conn, b).unwrap().unwrap().parent_id, None);
    }
}
