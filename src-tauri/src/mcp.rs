use crate::db;
use crate::AppState;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU16, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};

const CONFIRM_TIMEOUT_SECS: u64 = 120;
const MAX_BODY: usize = 2 * 1024 * 1024;

struct PendingWrite {
    sender: mpsc::Sender<Value>,
    claimed: bool,
}

pub struct McpState {
    enabled: AtomicBool,
    write_enabled: AtomicBool,
    port: AtomicU16,
    server_started: Mutex<bool>,
    token: Mutex<String>,
    pending: Mutex<HashMap<String, PendingWrite>>,
    request_seq: AtomicU64,
    sessions: Mutex<HashMap<String, String>>,
    client_pending: Mutex<HashMap<String, String>>,
}

impl McpState {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            enabled: AtomicBool::new(false),
            write_enabled: AtomicBool::new(false),
            port: AtomicU16::new(0),
            server_started: Mutex::new(false),
            token: Mutex::new(String::new()),
            pending: Mutex::new(HashMap::new()),
            request_seq: AtomicU64::new(1),
            sessions: Mutex::new(HashMap::new()),
            client_pending: Mutex::new(HashMap::new()),
        })
    }
}

#[derive(Serialize)]
pub struct McpConfig {
    pub enabled: bool,
    pub write_enabled: bool,
    pub port: u16,
    pub token: String,
    pub http_url: String,
    pub stdio_config: String,
}

fn app_dir_from_env() -> Option<PathBuf> {
    if let Ok(appdata) = std::env::var("APPDATA") {
        if !appdata.is_empty() {
            return Some(PathBuf::from(appdata).join("com.notable.app"));
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        if !home.is_empty() {
            return Some(PathBuf::from(home).join(".config").join("com.notable.app"));
        }
    }
    None
}

fn discovery_path(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
    Ok(dir.join("mcp.json"))
}

fn write_discovery(app: &AppHandle) -> Result<(), String> {
    let state = app.state::<AppState>();
    let port = state.mcp.port.load(Ordering::SeqCst);
    if port == 0 {
        return Ok(());
    }
    let token = state
        .mcp
        .token
        .lock()
        .map_err(|e| e.to_string())?
        .clone();
    let dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let payload = json!({ "port": port, "token": token, "pid": std::process::id() });
    let path = dir.join("mcp.json");
    let tmp = dir.join("mcp.json.tmp");
    std::fs::write(&tmp, serde_json::to_vec(&payload).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &path).map_err(|e| e.to_string())?;
    Ok(())
}

fn clear_discovery(app: &AppHandle) {
    if let Ok(path) = discovery_path(app) {
        let _ = std::fs::remove_file(path);
    }
}

fn ensure_token_locked(conn: &rusqlite::Connection) -> Result<String, String> {
    if let Some(token) = db::get_setting(conn, "mcp_token") {
        if !token.trim().is_empty() {
            return Ok(token);
        }
    }
    let a = db::new_uid(conn).map_err(|e| e.to_string())?;
    let b = db::new_uid(conn).map_err(|e| e.to_string())?;
    let token = format!("{a}{b}").replace('-', "");
    db::set_setting(conn, "mcp_token", &token).map_err(|e| e.to_string())?;
    Ok(token)
}

fn start_server(app: &AppHandle) -> Result<(), String> {
    let state = app.state::<AppState>();
    {
        let mut started = state.mcp.server_started.lock().map_err(|e| e.to_string())?;
        if *started {
            return Ok(());
        }
        let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
        let port = listener.local_addr().map_err(|e| e.to_string())?.port();
        state.mcp.port.store(port, Ordering::SeqCst);
        *started = true;
        let app_handle = app.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { continue };
                let handle = app_handle.clone();
                std::thread::spawn(move || {
                    let _ = handle_http(stream, &handle);
                });
            }
        });
    }
    Ok(())
}

pub fn init_from_settings(app: &AppHandle) -> Result<(), String> {
    let enabled;
    let write_enabled;
    {
        let state = app.state::<AppState>();
        let conn = state.conn()?;
        enabled = db::get_setting(&conn, "mcp_enabled")
            .map(|v| v == "1")
            .unwrap_or(false);
        write_enabled = db::get_setting(&conn, "mcp_write_enabled")
            .map(|v| v == "1")
            .unwrap_or(false);
        let token = if enabled {
            ensure_token_locked(&conn)?
        } else {
            db::get_setting(&conn, "mcp_token").unwrap_or_default()
        };
        drop(conn);
        *state.mcp.token.lock().map_err(|e| e.to_string())? = token;
        state.mcp.write_enabled.store(write_enabled, Ordering::SeqCst);
    }
    if enabled {
        let state = app.state::<AppState>();
        state.mcp.enabled.store(true, Ordering::SeqCst);
        start_server(app)?;
        write_discovery(app)?;
    }
    Ok(())
}

pub fn get_config(app: &AppHandle) -> Result<McpConfig, String> {
    let state = app.state::<AppState>();
    let (enabled, write_enabled, token) = {
        let conn = state.conn()?;
        let token = ensure_token_locked(&conn)?;
        let enabled = db::get_setting(&conn, "mcp_enabled")
            .map(|v| v == "1")
            .unwrap_or(false);
        let write_enabled = db::get_setting(&conn, "mcp_write_enabled")
            .map(|v| v == "1")
            .unwrap_or(false);
        (enabled, write_enabled, token)
    };
    state
        .mcp
        .write_enabled
        .store(write_enabled, Ordering::SeqCst);
    *state.mcp.token.lock().map_err(|e| e.to_string())? = token.clone();
    let port = state.mcp.port.load(Ordering::SeqCst);
    let exe = std::env::current_exe()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|_| "Notable.exe".to_string());
    let stdio_config = serde_json::to_string_pretty(&json!({
        "mcpServers": {
            "notable": {
                "command": exe,
                "args": ["--mcp"]
            }
        }
    }))
    .map_err(|e| e.to_string())?;
    Ok(McpConfig {
        enabled,
        write_enabled,
        port,
        token: token.clone(),
        http_url: if port > 0 {
            format!("http://127.0.0.1:{port}/mcp")
        } else {
            String::new()
        },
        stdio_config,
    })
}

pub fn set_write_enabled(app: &AppHandle, enabled: bool) -> Result<McpConfig, String> {
    {
        let state = app.state::<AppState>();
        let conn = state.conn()?;
        db::set_setting(
            &conn,
            "mcp_write_enabled",
            if enabled { "1" } else { "0" },
        )
        .map_err(|e| e.to_string())?;
        state.mcp.write_enabled.store(enabled, Ordering::SeqCst);
    }
    get_config(app)
}

pub fn set_enabled(app: &AppHandle, enabled: bool) -> Result<McpConfig, String> {
    {
        let state = app.state::<AppState>();
        let conn = state.conn()?;
        db::set_setting(&conn, "mcp_enabled", if enabled { "1" } else { "0" })
            .map_err(|e| e.to_string())?;
        let token = ensure_token_locked(&conn)?;
        drop(conn);
        *state.mcp.token.lock().map_err(|e| e.to_string())? = token;
    }
    let state = app.state::<AppState>();
    state.mcp.enabled.store(enabled, Ordering::SeqCst);
    if enabled {
        start_server(app)?;
        write_discovery(app)?;
    } else {
        clear_discovery(app);
    }
    get_config(app)
}

pub fn regenerate_token(app: &AppHandle) -> Result<McpConfig, String> {
    let state = app.state::<AppState>();
    {
        let conn = state.conn()?;
        let a = db::new_uid(&conn).map_err(|e| e.to_string())?;
        let b = db::new_uid(&conn).map_err(|e| e.to_string())?;
        let token = format!("{a}{b}").replace('-', "");
        db::set_setting(&conn, "mcp_token", &token).map_err(|e| e.to_string())?;
        drop(conn);
        *state.mcp.token.lock().map_err(|e| e.to_string())? = token;
    }
    if state.mcp.enabled.load(Ordering::SeqCst) {
        write_discovery(app)?;
    }
    get_config(app)
}

pub fn claim_write(state: &McpState, request_id: &str) -> bool {
    let Ok(mut pending) = state.pending.lock() else {
        return false;
    };
    let Some(entry) = pending.get_mut(request_id) else {
        return false;
    };
    if entry.claimed {
        return false;
    }
    entry.claimed = true;
    true
}

pub fn resolve_write(state: &McpState, request_id: &str, result: Value) {
    let entry = state
        .pending
        .lock()
        .ok()
        .and_then(|mut pending| pending.remove(request_id));
    if let Some(entry) = entry {
        let _ = entry.sender.send(result);
    }
}

// ---------- tools ----------

fn tools_json(write_enabled: bool) -> Value {
    let uid = json!({ "type": "string", "description": "稳定 UUID（notable_id）" });
    let mut tools = json!([
        {
            "name": "list_notes",
            "description": "列出对 AI 可见的活跃笔记（UUID、标题、父笔记 UUID）。",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        },
        {
            "name": "search_notes",
            "description": "按关键词搜索对 AI 可见的笔记标题与正文。",
            "inputSchema": {
                "type": "object",
                "properties": { "query": { "type": "string" } },
                "required": ["query"],
                "additionalProperties": false
            }
        },
        {
            "name": "read_note",
            "description": "读取指定 UUID 笔记的标题、正文、直接子笔记和反链。",
            "inputSchema": {
                "type": "object",
                "properties": { "note_uid": uid },
                "required": ["note_uid"],
                "additionalProperties": false
            }
        },
        {
            "name": "backlinks",
            "description": "查询指向指定笔记 UUID 的反链。",
            "inputSchema": {
                "type": "object",
                "properties": { "note_uid": uid },
                "required": ["note_uid"],
                "additionalProperties": false
            }
        },
        {
            "name": "list_boards",
            "description": "列出所有看板（UUID 与名称）。",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        },
        {
            "name": "get_board",
            "description": "读取指定看板的列和卡片；不传 board_uid 时返回全部看板。",
            "inputSchema": {
                "type": "object",
                "properties": { "board_uid": uid },
                "additionalProperties": false
            }
        },
        {
            "name": "graph",
            "description": "返回对 AI 可见笔记的图谱节点和链接。",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        },
        {
            "name": "create_note",
            "description": "新建笔记（需要用户在 Notable 中确认）；可指定父笔记 UUID。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "title": { "type": "string" },
                    "content": { "type": "string" },
                    "parent_uid": uid
                },
                "required": ["title", "content"],
                "additionalProperties": false
            }
        },
        {
            "name": "append_note",
            "description": "向笔记末尾追加内容（需要用户确认）。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "note_uid": uid,
                    "content": { "type": "string" }
                },
                "required": ["note_uid", "content"],
                "additionalProperties": false
            }
        },
        {
            "name": "overwrite_note",
            "description": "修改笔记标题或覆盖正文（需要用户确认，至少提供 title 或 content）。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "note_uid": uid,
                    "title": { "type": "string" },
                    "content": { "type": "string" }
                },
                "required": ["note_uid"],
                "additionalProperties": false
            }
        },
        {
            "name": "create_board",
            "description": "新建看板（需要用户确认）。",
            "inputSchema": {
                "type": "object",
                "properties": { "name": { "type": "string" } },
                "required": ["name"],
                "additionalProperties": false
            }
        },
        {
            "name": "rename_board",
            "description": "重命名看板（需要用户确认）。",
            "inputSchema": {
                "type": "object",
                "properties": { "board_uid": uid, "name": { "type": "string" } },
                "required": ["board_uid", "name"],
                "additionalProperties": false
            }
        },
        {
            "name": "delete_board",
            "description": "删除看板及其列和卡片（需要用户确认；卡片笔记会移入回收站）。",
            "inputSchema": {
                "type": "object",
                "properties": { "board_uid": uid },
                "required": ["board_uid"],
                "additionalProperties": false
            }
        },
        {
            "name": "create_column",
            "description": "在看板中新建列（需要用户确认）。",
            "inputSchema": {
                "type": "object",
                "properties": { "board_uid": uid, "name": { "type": "string" } },
                "required": ["board_uid", "name"],
                "additionalProperties": false
            }
        },
        {
            "name": "rename_column",
            "description": "重命名看板列（需要用户确认）。",
            "inputSchema": {
                "type": "object",
                "properties": { "column_uid": uid, "name": { "type": "string" } },
                "required": ["column_uid", "name"],
                "additionalProperties": false
            }
        },
        {
            "name": "delete_column",
            "description": "删除看板列及其中卡片（需要用户确认；卡片笔记会移入回收站）。",
            "inputSchema": {
                "type": "object",
                "properties": { "column_uid": uid },
                "required": ["column_uid"],
                "additionalProperties": false
            }
        },
        {
            "name": "create_card",
            "description": "把已有笔记添加为看板卡片（需要用户确认）。",
            "inputSchema": {
                "type": "object",
                "properties": { "column_uid": uid, "note_uid": uid },
                "required": ["column_uid", "note_uid"],
                "additionalProperties": false
            }
        },
        {
            "name": "delete_card",
            "description": "从看板移除卡片（需要用户确认；不删除笔记本身）。",
            "inputSchema": {
                "type": "object",
                "properties": { "card_uid": uid },
                "required": ["card_uid"],
                "additionalProperties": false
            }
        },
        {
            "name": "move_card",
            "description": "移动卡片到指定列，可选插到另一张卡片之前（需要用户确认）。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "card_uid": uid,
                    "column_uid": uid,
                    "before_card_uid": uid
                },
                "required": ["card_uid", "column_uid"],
                "additionalProperties": false
            }
        }
    ]);
    if !write_enabled {
        let read_only = [
            "list_notes",
            "search_notes",
            "read_note",
            "backlinks",
            "list_boards",
            "get_board",
            "graph",
        ];
        if let Some(items) = tools.as_array_mut() {
            items.retain(|tool| {
                tool["name"]
                    .as_str()
                    .map(|name| read_only.contains(&name))
                    .unwrap_or(false)
            });
        }
    }
    tools
}

type NoteIdMaps = (HashMap<i64, String>, HashMap<String, i64>);

fn id_maps(conn: &rusqlite::Connection) -> Result<NoteIdMaps, String> {
    let notes = db::list_notes_for_export(conn).map_err(|e| e.to_string())?;
    let mut id_to_uid = HashMap::new();
    let mut uid_to_id = HashMap::new();
    for n in notes {
        id_to_uid.insert(n.id, n.uid.clone());
        uid_to_id.insert(n.uid, n.id);
    }
    Ok((id_to_uid, uid_to_id))
}

fn note_by_uid_for_ai(
    conn: &rusqlite::Connection,
    uid: &str,
) -> Result<Option<db::Note>, String> {
    let id: Option<i64> = conn
        .query_row(
            "SELECT id FROM notes WHERE uid=?1 AND deleted_at IS NULL",
            rusqlite::params![uid],
            |r| r.get(0),
        )
        .ok();
    match id {
        Some(id) => db::get_note_for_ai(conn, id).map_err(|e| e.to_string()),
        None => Ok(None),
    }
}

fn read_tool(
    conn: &rusqlite::Connection,
    name: &str,
    args: &Value,
) -> Result<Value, String> {
    let visible_notes = db::list_tree_for_ai(conn).map_err(|e| e.to_string())?;
    let id_to_uid: HashMap<i64, String> = visible_notes
        .iter()
        .map(|n| (n.id, n.uid.clone()))
        .collect();
    match name {
        "list_notes" => {
            let notes = db::list_tree_for_ai(conn).map_err(|e| e.to_string())?;
            let items: Vec<Value> = notes
                .iter()
                .map(|n| {
                    json!({
                        "uid": n.uid,
                        "title": n.title,
                        "parent_uid": n.parent_id.and_then(|pid| id_to_uid.get(&pid).cloned()),
                        "board_only": n.board_only
                    })
                })
                .collect();
            Ok(json!({ "total": items.len(), "notes": items }))
        }
        "search_notes" => {
            let query = args.get("query").and_then(Value::as_str).unwrap_or("").trim();
            if query.is_empty() {
                return Err("query 不能为空".into());
            }
            let hits = db::search_for_ai(conn, query).map_err(|e| e.to_string())?;
            let items: Vec<Value> = hits
                .iter()
                .filter_map(|h| {
                    id_to_uid.get(&h.id).map(|uid| {
                        json!({ "uid": uid, "title": h.title, "snippet": h.snippet })
                    })
                })
                .collect();
            Ok(json!({ "query": query, "total": items.len(), "hits": items }))
        }
        "read_note" => {
            let uid = args.get("note_uid").and_then(Value::as_str).unwrap_or("");
            let Some(note) = note_by_uid_for_ai(conn, uid)? else {
                return Err("笔记不存在或不可访问".into());
            };
            let flat = db::list_tree_for_ai(conn).map_err(|e| e.to_string())?;
            let children: Vec<Value> = flat
                .iter()
                .filter(|n| n.parent_id == Some(note.id))
                .map(|n| json!({ "uid": n.uid, "title": n.title }))
                .collect();
            let backlinks: Vec<Value> = db::backlinks_for_ai(conn, note.id)
                .map_err(|e| e.to_string())?
                .into_iter()
                .map(|n| json!({ "uid": n.uid, "title": n.title }))
                .collect();
            Ok(json!({
                "uid": note.uid,
                "title": note.title,
                "parent_uid": note.parent_id.and_then(|pid| id_to_uid.get(&pid).cloned()),
                "content": note.content,
                "children": children,
                "backlinks": backlinks
            }))
        }
        "backlinks" => {
            let uid = args.get("note_uid").and_then(Value::as_str).unwrap_or("");
            let Some(note) = note_by_uid_for_ai(conn, uid)? else {
                return Err("笔记不存在或不可访问".into());
            };
            let items: Vec<Value> = db::backlinks_for_ai(conn, note.id)
                .map_err(|e| e.to_string())?
                .into_iter()
                .map(|n| json!({ "uid": n.uid, "title": n.title }))
                .collect();
            Ok(json!({ "uid": note.uid, "backlinks": items }))
        }
        "list_boards" => {
            let boards = db::list_boards(conn).map_err(|e| e.to_string())?;
            let items: Vec<Value> = boards
                .iter()
                .map(|b| json!({ "uid": b.uid, "name": b.name }))
                .collect();
            Ok(json!({ "boards": items }))
        }
        "get_board" => {
            let wanted_uid = args.get("board_uid").and_then(Value::as_str);
            let boards = db::list_boards(conn).map_err(|e| e.to_string())?;
            let wanted: Vec<_> = boards
                .iter()
                .filter(|b| wanted_uid.map(|u| u == b.uid).unwrap_or(true))
                .collect();
            if wanted.is_empty() {
                return Err("看板不存在".into());
            }
            let mut out = Vec::new();
            for board in wanted {
                let data = db::board_data_for_ai(conn, board.id).map_err(|e| e.to_string())?;
                let col_uid: HashMap<i64, String> =
                    data.columns.iter().map(|c| (c.id, c.uid.clone())).collect();
                let columns: Vec<Value> = data
                    .columns
                    .iter()
                    .map(|c| json!({ "uid": c.uid, "name": c.name }))
                    .collect();
                let cards: Vec<Value> = data
                    .cards
                    .iter()
                    .filter_map(|c| {
                        id_to_uid.get(&c.note_id).map(|nuid| {
                            json!({
                                "uid": c.uid,
                                "column_uid": col_uid.get(&c.column_id).cloned().unwrap_or_default(),
                                "note_uid": nuid,
                                "title": c.title
                            })
                        })
                    })
                    .collect();
                out.push(json!({ "uid": board.uid, "name": board.name, "columns": columns, "cards": cards }));
            }
            Ok(json!({ "boards": out }))
        }
        "graph" => {
            let graph = db::graph_data_for_ai(conn).map_err(|e| e.to_string())?;
            let nodes: Vec<Value> = graph
                .nodes
                .iter()
                .map(|n| {
                    json!({
                        "uid": n.uid,
                        "title": n.title,
                        "parent_uid": n.parent_id.and_then(|pid| id_to_uid.get(&pid).cloned()),
                        "board_only": n.board_only
                    })
                })
                .collect();
            let links: Vec<Value> = graph
                .links
                .iter()
                .filter_map(|l| {
                    Some(json!({
                        "from_uid": id_to_uid.get(&l.source)?,
                        "to_uid": id_to_uid.get(&l.target)?
                    }))
                })
                .collect();
            Ok(json!({ "nodes": nodes, "links": links }))
        }
        _ => Err(format!("未知工具：{name}")),
    }
}

fn find_uid(conn: &rusqlite::Connection, table: &str, uid: &str) -> Result<Option<i64>, String> {
    let sql = format!("SELECT id FROM {table} WHERE uid=?1");
    Ok(conn
        .query_row(&sql, rusqlite::params![uid], |r| r.get::<_, i64>(0))
        .ok())
}

fn require_visible_note_id(conn: &rusqlite::Connection, uid: &str) -> Result<i64, String> {
    let Some(note) = note_by_uid_for_ai(conn, uid)? else {
        return Err("笔记不存在或不可访问".into());
    };
    Ok(note.id)
}

fn map_write_args(
    conn: &rusqlite::Connection,
    name: &str,
    args: &Value,
) -> Result<Value, String> {
    let uid = |key: &str| args.get(key).and_then(Value::as_str).unwrap_or("").trim();
    let str_or_empty = |key: &str| args.get(key).and_then(Value::as_str).unwrap_or("");
    let optional_str = |key: &str| {
        args.get(key)
            .and_then(Value::as_str)
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    };
    match name {
        "create_note" => {
            let parent_id = match optional_str("parent_uid") {
                Some(parent_uid) => Some(require_visible_note_id(conn, &parent_uid)?),
                None => None,
            };
            Ok(json!({
                "title": str_or_empty("title"),
                "content": str_or_empty("content"),
                "parent_id": parent_id
            }))
        }
        "append_note" => {
            let note_id = require_visible_note_id(conn, uid("note_uid"))?;
            Ok(json!({ "note_id": note_id, "content": str_or_empty("content") }))
        }
        "overwrite_note" => {
            let note_id = require_visible_note_id(conn, uid("note_uid"))?;
            let mut out = json!({ "note_id": note_id });
            if let Some(title) = args.get("title").and_then(Value::as_str) {
                out["title"] = json!(title);
            }
            if let Some(content) = args.get("content").and_then(Value::as_str) {
                out["content"] = json!(content);
            }
            Ok(out)
        }
        "create_board" => Ok(json!({ "name": str_or_empty("name") })),
        "rename_board" => {
            let board_id = find_uid(conn, "boards", uid("board_uid"))?
                .ok_or_else(|| "看板不存在".to_string())?;
            Ok(json!({ "board_id": board_id, "name": str_or_empty("name") }))
        }
        "delete_board" => {
            let board_id = find_uid(conn, "boards", uid("board_uid"))?
                .ok_or_else(|| "看板不存在".to_string())?;
            Ok(json!({ "board_id": board_id }))
        }
        "create_column" => {
            let board_id = find_uid(conn, "boards", uid("board_uid"))?
                .ok_or_else(|| "看板不存在".to_string())?;
            Ok(json!({ "board_id": board_id, "name": str_or_empty("name") }))
        }
        "rename_column" => {
            let column_id = find_uid(conn, "columns", uid("column_uid"))?
                .ok_or_else(|| "列不存在".to_string())?;
            Ok(json!({ "column_id": column_id, "name": str_or_empty("name") }))
        }
        "delete_column" => {
            let column_id = find_uid(conn, "columns", uid("column_uid"))?
                .ok_or_else(|| "列不存在".to_string())?;
            Ok(json!({ "column_id": column_id }))
        }
        "create_card" => {
            let column_id = find_uid(conn, "columns", uid("column_uid"))?
                .ok_or_else(|| "列不存在".to_string())?;
            let note_id = require_visible_note_id(conn, uid("note_uid"))?;
            Ok(json!({ "column_id": column_id, "note_id": note_id }))
        }
        "delete_card" => {
            let card_id = find_uid(conn, "cards", uid("card_uid"))?
                .ok_or_else(|| "卡片不存在".to_string())?;
            let note_id: Option<i64> = conn
                .query_row(
                    "SELECT note_id FROM cards WHERE id=?1",
                    rusqlite::params![card_id],
                    |r| r.get(0),
                )
                .ok();
            if let Some(nid) = note_id {
                if db::is_note_hidden_effective(conn, nid).map_err(|e| e.to_string())? {
                    return Err("卡片不存在".into());
                }
            }
            Ok(json!({ "card_id": card_id }))
        }
        "move_card" => {
            let card_id = find_uid(conn, "cards", uid("card_uid"))?
                .ok_or_else(|| "卡片不存在".to_string())?;
            let note_id: Option<i64> = conn
                .query_row(
                    "SELECT note_id FROM cards WHERE id=?1",
                    rusqlite::params![card_id],
                    |r| r.get(0),
                )
                .ok();
            if let Some(nid) = note_id {
                if db::is_note_hidden_effective(conn, nid).map_err(|e| e.to_string())? {
                    return Err("卡片不存在".into());
                }
            }
            let column_id = find_uid(conn, "columns", uid("column_uid"))?
                .ok_or_else(|| "列不存在".to_string())?;
            let mut out = json!({ "card_id": card_id, "column_id": column_id });
            if let Some(before_uid) = optional_str("before_card_uid") {
                let before_id = find_uid(conn, "cards", &before_uid)?
                    .ok_or_else(|| "目标卡片不存在".to_string())?;
                out["before_card_id"] = json!(before_id);
            }
            Ok(out)
        }
        _ => Err(format!("未知写入工具：{name}")),
    }
}

fn map_result_ids_to_uids(conn: &rusqlite::Connection, result: &mut Value) -> Result<(), String> {
    let (id_to_uid, _) = id_maps(conn)?;
    let Some(obj) = result.as_object_mut() else {
        return Ok(());
    };
    let mut mapped = Vec::new();
    for key in ["note_id", "parent_id"] {
        if let Some(id) = obj.get(key).and_then(Value::as_i64) {
            if let Some(uid) = id_to_uid.get(&id) {
                let new_key = if key == "note_id" { "note_uid" } else { "parent_uid" };
                mapped.push((key, new_key, uid.clone()));
            }
        }
    }
    if let Some(id) = obj.get("board_id").and_then(Value::as_i64) {
        let uid: Option<String> = conn
            .query_row(
                "SELECT uid FROM boards WHERE id=?1",
                rusqlite::params![id],
                |r| r.get(0),
            )
            .ok();
        if let Some(uid) = uid {
            mapped.push(("board_id", "board_uid", uid));
        }
    }
    if let Some(id) = obj.get("column_id").and_then(Value::as_i64) {
        let uid: Option<String> = conn
            .query_row(
                "SELECT uid FROM columns WHERE id=?1",
                rusqlite::params![id],
                |r| r.get(0),
            )
            .ok();
        if let Some(uid) = uid {
            mapped.push(("column_id", "column_uid", uid));
        }
    }
    if let Some(id) = obj.get("card_id").and_then(Value::as_i64) {
        let uid: Option<String> = conn
            .query_row(
                "SELECT uid FROM cards WHERE id=?1",
                rusqlite::params![id],
                |r| r.get(0),
            )
            .ok();
        if let Some(uid) = uid {
            mapped.push(("card_id", "card_uid", uid));
        }
    }
    for (old_key, new_key, uid) in mapped {
        obj.remove(old_key);
        obj.insert(new_key.to_string(), Value::String(uid));
    }
    obj.retain(|key, _| !key.ends_with("_id"));
    Ok(())
}

fn call_tool(
    app: &AppHandle,
    client: &str,
    cancel_key: &str,
    name: &str,
    args: &Value,
) -> Result<Value, String> {
    let read_only = matches!(
        name,
        "list_notes" | "search_notes" | "read_note" | "backlinks" | "list_boards" | "get_board" | "graph"
    );
    if read_only {
        let state = app.state::<AppState>();
        let conn = state.conn()?;
        return read_tool(&conn, name, args);
    }
    let write_names = [
        "create_note",
        "append_note",
        "overwrite_note",
        "create_board",
        "rename_board",
        "delete_board",
        "create_column",
        "rename_column",
        "delete_column",
        "create_card",
        "delete_card",
        "move_card",
    ];
    if !write_names.contains(&name) {
        return Err(format!("未知工具：{name}"));
    }
    let state = app.state::<AppState>();
    if !state.mcp.write_enabled.load(Ordering::SeqCst) {
        return Err("MCP 当前为只读模式，请在 Notable 设置中开启写权限".into());
    }
    let mapped = {
        let conn = state.conn()?;
        map_write_args(&conn, name, args)?
    };
    let request_id = format!(
        "mcp-{}-{}",
        std::process::id(),
        state.mcp.request_seq.fetch_add(1, Ordering::SeqCst)
    );
    let (tx, rx) = mpsc::channel();
    {
        let mut map = state
            .mcp
            .client_pending
            .lock()
            .map_err(|e| e.to_string())?;
        let mut pending = state.mcp.pending.lock().map_err(|e| e.to_string())?;
        map.insert(cancel_key.to_string(), request_id.clone());
        pending.insert(
            request_id.clone(),
            PendingWrite {
                sender: tx,
                claimed: false,
            },
        );
    }
    let still_pending = state
        .mcp
        .pending
        .lock()
        .map_err(|e| e.to_string())?
        .contains_key(&request_id);
    if !still_pending {
        if let Ok(mut map) = state.mcp.client_pending.lock() {
            if map.get(cancel_key).map(String::as_str) == Some(request_id.as_str()) {
                map.remove(cancel_key);
            }
        }
        return Err("请求已取消".into());
    }
    let _ = app.emit(
        "mcp-write-request",
        json!({
            "request_id": request_id,
            "client": client,
            "tool": name,
            "args": mapped,
            "timeout_ms": CONFIRM_TIMEOUT_SECS * 1000
        }),
    );
    let response = match rx.recv_timeout(Duration::from_secs(CONFIRM_TIMEOUT_SECS)) {
        Ok(v) => Some(v),
        Err(mpsc::RecvTimeoutError::Timeout) => {
            let mut pending = state.mcp.pending.lock().map_err(|e| e.to_string())?;
            let claimed = pending.get(&request_id).map(|e| e.claimed).unwrap_or(false);
            if claimed {
                drop(pending);
                rx.recv_timeout(Duration::from_secs(10)).ok()
            } else {
                // 超时与前端确认并发时，必须在锁内移除以拒绝之后的 claim。
                pending.remove(&request_id);
                None
            }
        }
        Err(mpsc::RecvTimeoutError::Disconnected) => None,
    };
    if let Ok(mut pending) = state.mcp.pending.lock() {
        pending.remove(&request_id);
    }
    if let Ok(mut map) = state.mcp.client_pending.lock() {
        if map.get(cancel_key).map(String::as_str) == Some(request_id.as_str()) {
            map.remove(cancel_key);
        }
    }
    let Some(mut response) = response else {
        return Err("等待用户确认超时，操作已取消".into());
    };
    if let Some(err) = response.get("error").and_then(Value::as_str) {
        return Err(err.to_string());
    }
    {
        let conn = state.conn()?;
        map_result_ids_to_uids(&conn, &mut response)?;
    }
    Ok(response)
}

// ---------- HTTP / JSON-RPC ----------

struct HttpRequest {
    method: String,
    path: String,
    headers: HashMap<String, String>,
    body: Vec<u8>,
}

fn read_http_request(stream: &mut TcpStream) -> Result<HttpRequest, String> {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(15)));
    let mut buf = Vec::new();
    let mut tmp = [0u8; 4096];
    let header_end;
    loop {
        let n = stream.read(&mut tmp).map_err(|e| e.to_string())?;
        if n == 0 {
            return Err("连接已关闭".into());
        }
        buf.extend_from_slice(&tmp[..n]);
        if buf.len() > MAX_BODY + 65536 {
            return Err("请求过大".into());
        }
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            header_end = pos + 4;
            break;
        }
    }
    let header_text = String::from_utf8_lossy(&buf[..header_end]).to_string();
    let mut lines = header_text.split("\r\n");
    let first = lines.next().unwrap_or("");
    let mut parts = first.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let path = parts.next().unwrap_or("").to_string();
    let mut headers = HashMap::new();
    for line in lines {
        if line.is_empty() {
            continue;
        }
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }
    let content_length: usize = headers
        .get("content-length")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    if content_length > MAX_BODY {
        return Err("请求过大".into());
    }
    let mut body = buf[header_end..].to_vec();
    while body.len() < content_length {
        let n = stream.read(&mut tmp).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&tmp[..n]);
    }
    body.truncate(content_length);
    Ok(HttpRequest {
        method,
        path,
        headers,
        body,
    })
}

fn write_http_response(
    stream: &mut TcpStream,
    status: &str,
    headers: &[(&str, String)],
    body: &[u8],
) {
    let mut out = format!(
        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n",
        body.len()
    );
    for (k, v) in headers {
        out.push_str(&format!("{k}: {v}\r\n"));
    }
    if !headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("Content-Type")) {
        out.push_str("Content-Type: application/json\r\n");
    }
    out.push_str("\r\n");
    let _ = stream.write_all(out.as_bytes());
    let _ = stream.write_all(body);
    let _ = stream.flush();
}

fn rpc_result(id: Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

fn rpc_error(id: Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

fn allowed_origin(origin: &str) -> bool {
    matches!(
        origin,
        "http://localhost:1420"
            | "http://tauri.localhost"
            | "https://tauri.localhost"
            | "tauri://localhost"
    )
}

fn handle_http(mut stream: TcpStream, app: &AppHandle) -> Result<(), String> {
    let req = read_http_request(&mut stream)?;
    let state = app.state::<AppState>();
    if !state.mcp.enabled.load(Ordering::SeqCst) {
        write_http_response(
            &mut stream,
            "503 Service Unavailable",
            &[],
            br#"{"error":"MCP disabled"}"#,
        );
        return Ok(());
    }
    let port = state.mcp.port.load(Ordering::SeqCst);
    if let Some(host) = req.headers.get("host") {
        let host_l = host.to_ascii_lowercase();
        if host_l != format!("127.0.0.1:{port}") && host_l != format!("localhost:{port}") {
            write_http_response(&mut stream, "403 Forbidden", &[], b"{}");
            return Ok(());
        }
    }
    if let Some(origin) = req.headers.get("origin") {
        if !allowed_origin(origin) {
            write_http_response(&mut stream, "403 Forbidden", &[], b"{}");
            return Ok(());
        }
    }
    let token = state.mcp.token.lock().map_err(|e| e.to_string())?.clone();
    let auth_ok = req
        .headers
        .get("authorization")
        .map(|v| v.trim() == format!("Bearer {token}"))
        .unwrap_or(false);
    if !auth_ok {
        write_http_response(
            &mut stream,
            "401 Unauthorized",
            &[("WWW-Authenticate", "Bearer".to_string())],
            b"{}",
        );
        return Ok(());
    }
    if req.method != "POST" || req.path != "/mcp" {
        let status = if req.method == "GET" || req.method == "DELETE" {
            "405 Method Not Allowed"
        } else {
            "404 Not Found"
        };
        write_http_response(&mut stream, status, &[], b"{}");
        return Ok(());
    }
    let payload: Value = match serde_json::from_slice(&req.body) {
        Ok(v) => v,
        Err(_) => {
            let resp = rpc_error(Value::Null, -32700, "Parse error");
            write_http_response(
                &mut stream,
                "400 Bad Request",
                &[],
                resp.to_string().as_bytes(),
            );
            return Ok(());
        }
    };
    let response = handle_jsonrpc(app, &req.headers, &payload);
    match response {
        Some((value, session_id)) => {
            let mut headers = Vec::new();
            if let Some(sid) = session_id {
                headers.push(("Mcp-Session-Id", sid));
            }
            write_http_response(
                &mut stream,
                "200 OK",
                &headers,
                value.to_string().as_bytes(),
            );
        }
        None => {
            write_http_response(&mut stream, "202 Accepted", &[], b"");
        }
    }
    Ok(())
}

fn handle_jsonrpc(
    app: &AppHandle,
    headers: &HashMap<String, String>,
    payload: &Value,
) -> Option<(Value, Option<String>)> {
    let method = payload.get("method").and_then(Value::as_str).unwrap_or("");
    let id = payload.get("id").cloned();
    let params = payload.get("params").cloned().unwrap_or_else(|| json!({}));
    let session_in = headers.get("mcp-session-id").cloned();
    let state = app.state::<AppState>();
    if method == "initialize" {
        let client = params
            .get("clientInfo")
            .and_then(|c| c.get("name"))
            .and_then(Value::as_str)
            .unwrap_or("MCP client")
            .to_string();
        let session_id = {
            let conn = state.conn().ok()?;
            db::new_uid(&conn).ok()?
        };
        if let Ok(mut sessions) = state.mcp.sessions.lock() {
            sessions.insert(session_id.clone(), client);
        }
        let requested = params
            .get("protocolVersion")
            .and_then(Value::as_str)
            .unwrap_or("2025-03-26");
        let protocol = if requested.starts_with("2024-11-05")
            || requested.starts_with("2025-03-26")
            || requested.starts_with("2025-06-18")
        {
            requested.to_string()
        } else {
            "2025-03-26".to_string()
        };
        let result = json!({
            "protocolVersion": protocol,
            "capabilities": { "tools": { "listChanged": false } },
            "serverInfo": { "name": "notable", "version": env!("CARGO_PKG_VERSION") }
        });
        return Some((rpc_result(id.unwrap_or(Value::Null), result), Some(session_id)));
    }
    if method == "notifications/cancelled" {
        let client_req = params
            .get("requestId")
            .map(Value::to_string)
            .unwrap_or_default();
        let key = format!("{}|{}", session_in.clone().unwrap_or_default(), client_req);
        let internal = state
            .mcp
            .client_pending
            .lock()
            .ok()
            .and_then(|mut map| map.remove(&key));
        if let Some(internal) = internal {
            let removed = state
                .mcp
                .pending
                .lock()
                .ok()
                .map(|mut pending| match pending.get(&internal) {
                    Some(entry) if entry.claimed => false,
                    Some(_) => {
                        pending.remove(&internal);
                        true
                    }
                    None => false,
                })
                .unwrap_or(false);
            if removed {
                let _ = app.emit("mcp-write-cancel", json!({ "request_id": internal }));
            }
        }
        return None;
    }
    // notifications（initialized 等）没有 id，不返回 JSON-RPC 响应。
    id.as_ref()?;
    let id = id.unwrap_or(Value::Null);
    let client = session_in
        .as_deref()
        .and_then(|sid| {
            state
                .mcp
                .sessions
                .lock()
                .ok()
                .and_then(|s| s.get(sid).cloned())
        })
        .unwrap_or_else(|| "MCP client".to_string());
    let result = match method {
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({
            "tools": tools_json(state.mcp.write_enabled.load(Ordering::SeqCst))
        })),
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
            if !args.is_object() {
                Err("arguments 必须是对象".to_string())
            } else {
                let cancel_key = format!("{}|{}", session_in.clone().unwrap_or_default(), id);
                call_tool(app, &client, &cancel_key, name, &args)
            }
        }
        _ => Err(format!("Method not found: {method}")),
    };
    match result {
        Ok(value) => {
            let result_value = if method == "tools/call" {
                json!({
                    "content": [{ "type": "text", "text": serde_json::to_string(&value).unwrap_or_else(|_| "{}".into()) }],
                    "isError": false
                })
            } else {
                value
            };
            Some((rpc_result(id, result_value), None))
        }
        Err(message) => {
            if method == "tools/call" {
                Some((
                    rpc_result(
                        id,
                        json!({
                            "content": [{ "type": "text", "text": message }],
                            "isError": true
                        }),
                    ),
                    None,
                ))
            } else {
                Some((rpc_error(id, -32601, &message), None))
            }
        }
    }
}

// ---------- stdio bridge ----------

struct Discovery {
    port: u16,
    token: String,
}

fn read_discovery() -> Option<Discovery> {
    let dir = app_dir_from_env()?;
    let raw = std::fs::read_to_string(dir.join("mcp.json")).ok()?;
    let value: Value = serde_json::from_str(&raw).ok()?;
    let port = value.get("port")?.as_u64()? as u16;
    let token = value.get("token")?.as_str()?.to_string();
    Some(Discovery { port, token })
}

fn http_post(
    discovery: &Discovery,
    body_line: &str,
    session_id: Option<&str>,
) -> Result<(Option<String>, Option<String>), String> {
    let mut stream = TcpStream::connect(("127.0.0.1", discovery.port))
        .map_err(|_| "请先打开 Notable 并在设置中启用 MCP".to_string())?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(CONFIRM_TIMEOUT_SECS + 15)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(15)));
    let mut req = format!(
        "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nAccept: application/json, text/event-stream\r\nConnection: close\r\nContent-Length: {}\r\n",
        discovery.port,
        discovery.token,
        body_line.len()
    );
    if let Some(sid) = session_id {
        req.push_str(&format!("Mcp-Session-Id: {sid}\r\n"));
    }
    req.push_str("\r\n");
    req.push_str(body_line);
    stream.write_all(req.as_bytes()).map_err(|e| e.to_string())?;
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&raw).to_string();
    let Some((head, body)) = text.split_once("\r\n\r\n") else {
        return Err("MCP 服务返回格式异常".into());
    };
    let status = head.lines().next().unwrap_or("");
    if !status.contains(" 200 ") && !status.contains(" 202 ") {
        return Err(format!("MCP 请求失败：{status}"));
    }
    let mut new_session = None;
    for line in head.lines().skip(1) {
        if let Some((k, v)) = line.split_once(':') {
            if k.eq_ignore_ascii_case("mcp-session-id") {
                new_session = Some(v.trim().to_string());
            }
        }
    }
    let body = body.trim().to_string();
    Ok((new_session, if body.is_empty() { None } else { Some(body) }))
}

pub fn run_bridge() -> i32 {
    use std::io::{BufRead, BufReader, Write as IoWrite};
    use std::sync::{Arc, Mutex};
    let stdin = std::io::stdin();
    let stdout = Arc::new(Mutex::new(std::io::stdout()));
    let session_id = Arc::new(Mutex::new(None::<String>));
    let reader = BufReader::new(stdin.lock());
    let mut workers = Vec::new();
    for line in reader.lines() {
        let Ok(line) = line else { break };
        let line = line.trim().to_string();
        if line.is_empty() {
            continue;
        }
        let parsed: Value = match serde_json::from_str(&line) {
            Ok(v) => v,
            Err(_) => continue,
        };
        let session_id = Arc::clone(&session_id);
        let stdout = Arc::clone(&stdout);
        workers.push(std::thread::spawn(move || {
            let has_id = parsed.get("id").is_some();
            let sid = session_id.lock().ok().and_then(|guard| guard.clone());
            let result = match read_discovery() {
                Some(discovery) => http_post(&discovery, &line, sid.as_deref()),
                None => Err("请先打开 Notable 并在设置中启用 MCP".to_string()),
            };
            let write_line = |text: &str| {
                if let Ok(mut out) = stdout.lock() {
                    let _ = writeln!(out, "{text}");
                    let _ = out.flush();
                }
            };
            match result {
                Ok((new_session, body)) => {
                    if let Some(sid) = new_session {
                        if let Ok(mut guard) = session_id.lock() {
                            *guard = Some(sid);
                        }
                    }
                    if let Some(body) = body {
                        write_line(&body);
                    } else if has_id {
                        let id = parsed.get("id").cloned().unwrap_or(Value::Null);
                        let err = rpc_error(id, -32000, "MCP 服务未返回响应");
                        write_line(&err.to_string());
                    }
                }
                Err(message) => {
                    if has_id {
                        let id = parsed.get("id").cloned().unwrap_or(Value::Null);
                        let err = rpc_error(id, -32000, &message);
                        write_line(&err.to_string());
                    }
                }
            }
        }));
    }
    for worker in workers {
        let _ = worker.join();
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::Connection;

    fn mem() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        db::test_prepare(&conn).unwrap();
        conn
    }

    #[test]
    fn mcp_tools_use_uuid_and_do_not_expose_dangerous_operations() {
        let read_only = tools_json(false);
        let read_names: Vec<String> = read_only
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap().to_string())
            .collect();
        for expected in ["list_notes", "search_notes", "read_note", "backlinks", "get_board", "graph"] {
            assert!(read_names.iter().any(|n| n == expected), "missing {expected}");
        }
        for write in ["create_note", "append_note", "overwrite_note", "move_card"] {
            assert!(!read_names.iter().any(|n| n == write), "write tool leaked: {write}");
        }

        let tools = tools_json(true);
        let names: Vec<String> = tools
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap().to_string())
            .collect();
        for expected in [
            "list_notes",
            "search_notes",
            "read_note",
            "backlinks",
            "get_board",
            "create_note",
            "move_card",
        ] {
            assert!(names.iter().any(|n| n == expected), "missing {expected}");
        }
        for forbidden in [
            "delete_note",
            "delete_forever",
            "empty_trash",
            "export_markdown",
            "import_markdown",
            "study_notes_context",
        ] {
            assert!(!names.iter().any(|n| n == forbidden));
        }
        let create_note = tools
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == "create_note")
            .unwrap();
        assert!(create_note["inputSchema"]["properties"].get("parent_uid").is_some());
        assert!(create_note["inputSchema"]["properties"].get("parent_id").is_none());
    }

    #[test]
    fn mcp_maps_uuid_arguments_and_rejects_hidden_notes() {
        let conn = mem();
        let visible = db::create_note(&conn, None, "公开", "内容").unwrap();
        let hidden = db::create_note(&conn, None, "秘密", "内容").unwrap();
        db::set_note_ai_visibility(&conn, hidden, "private").unwrap();
        let notes = db::list_notes_for_export(&conn).unwrap();
        let visible_uid = notes.iter().find(|n| n.id == visible).unwrap().uid.clone();
        let hidden_uid = notes.iter().find(|n| n.id == hidden).unwrap().uid.clone();

        let mapped = map_write_args(
            &conn,
            "append_note",
            &json!({ "note_uid": visible_uid, "content": "追加" }),
        )
        .unwrap();
        assert_eq!(mapped["note_id"], visible);
        assert!(map_write_args(
            &conn,
            "append_note",
            &json!({ "note_uid": hidden_uid, "content": "x" })
        )
        .is_err());

        let listed = read_tool(&conn, "list_notes", &json!({})).unwrap();
        let uids: Vec<&str> = listed["notes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|n| n["uid"].as_str().unwrap())
            .collect();
        assert!(uids.contains(&visible_uid.as_str()));
        assert!(!uids.contains(&hidden_uid.as_str()));
        assert!(read_tool(&conn, "read_note", &json!({ "note_uid": hidden_uid })).is_err());
        assert!(allowed_origin("http://localhost:1420"));
        assert!(!allowed_origin("https://evil.example"));
    }
    #[test]
    fn permission_matrix_mcp_never_exposes_hidden_notes() {
        let conn = mem();
        let token = "PM_MCP_TOKEN_9b2c";
        let visible = db::create_note(&conn, None, "公开入口", "公开正文").unwrap();
        let hidden = db::create_note(&conn, None, "秘密标题XYZ", &format!("{token} 私密内容")).unwrap();
        let hidden_child = db::create_note(&conn, Some(hidden), "继承隐藏", &format!("{token} 子内容")).unwrap();
        let allowed = db::create_note(&conn, Some(hidden), "例外可见", "可见正文").unwrap();
        db::set_note_ai_visibility(&conn, hidden, "private").unwrap();
        db::set_note_ai_visibility(&conn, allowed, "allow").unwrap();
        db::update_note(
            &conn,
            visible,
            "公开入口",
            &format!("链接 [秘密](note:{hidden}) 和 [隐藏子](note:{hidden_child}) 和 [可见](note:{allowed})"),
        )
        .unwrap();
        let board = db::list_boards(&conn).unwrap()[0].id;
        let col = db::board_data(&conn, board).unwrap().columns[0].id;
        db::create_card(&conn, col, visible).unwrap();
        let hidden_card = db::create_card(&conn, col, hidden).unwrap();

        let notes = db::list_notes_for_export(&conn).unwrap();
        let uid_of = |id: i64| notes.iter().find(|n| n.id == id).unwrap().uid.clone();
        let visible_uid = uid_of(visible);
        let hidden_uid = uid_of(hidden);
        let child_uid = uid_of(hidden_child);
        let allowed_uid = uid_of(allowed);
        let board_uid = db::list_boards(&conn).unwrap()[0].uid.clone();
        let col_uid = db::board_data(&conn, board).unwrap().columns[0].uid.clone();
        let hidden_card_uid: String = conn
            .query_row(
                "SELECT uid FROM cards WHERE id=?1",
                rusqlite::params![hidden_card],
                |r| r.get(0),
            )
            .unwrap();

        let listed = serde_json::to_string(&read_tool(&conn, "list_notes", &json!({})).unwrap()).unwrap();
        assert!(listed.contains(&visible_uid) && listed.contains(&allowed_uid));
        assert!(!listed.contains(&hidden_uid) && !listed.contains(&child_uid));
        let searched = read_tool(&conn, "search_notes", &json!({ "query": token })).unwrap();
        assert!(searched["hits"].as_array().unwrap().is_empty());
        let graph = serde_json::to_string(&read_tool(&conn, "graph", &json!({})).unwrap()).unwrap();
        assert!(!graph.contains(&hidden_uid) && !graph.contains(&child_uid));
        let board_json = serde_json::to_string(
            &read_tool(&conn, "get_board", &json!({ "board_uid": board_uid })).unwrap(),
        )
        .unwrap();
        assert!(board_json.contains(&visible_uid));
        assert!(!board_json.contains(&hidden_uid) && !board_json.contains(&hidden_card_uid));
        assert!(read_tool(&conn, "read_note", &json!({ "note_uid": hidden_uid })).is_err());
        assert!(read_tool(&conn, "read_note", &json!({ "note_uid": child_uid })).is_err());
        let visible_read = serde_json::to_string(
            &read_tool(&conn, "read_note", &json!({ "note_uid": visible_uid })).unwrap(),
        )
        .unwrap();
        assert!(!visible_read.contains(token));
        assert!(!visible_read.contains("秘密标题XYZ"));
        assert!(visible_read.contains("已隐藏笔记"));
        assert!(read_tool(&conn, "backlinks", &json!({ "note_uid": hidden_uid })).is_err());

        for (name, args) in [
            ("append_note", json!({ "note_uid": hidden_uid, "content": "篡改" })),
            ("overwrite_note", json!({ "note_uid": child_uid, "content": "篡改" })),
            ("create_note", json!({ "title": "子", "content": "x", "parent_uid": hidden_uid })),
            ("create_card", json!({ "column_uid": col_uid, "note_uid": hidden_uid })),
            ("move_card", json!({ "card_uid": hidden_card_uid, "column_uid": col_uid })),
            ("delete_card", json!({ "card_uid": hidden_card_uid })),
        ] {
            assert!(
                map_write_args(&conn, name, &args).is_err(),
                "hidden write should be rejected for {name}"
            );
        }
        assert!(map_write_args(
            &conn,
            "append_note",
            &json!({ "note_uid": visible_uid, "content": "允许" })
        )
        .is_ok());
    }

    #[test]
    fn bridge_http_post_forwards_auth_and_session_and_reads_response() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = [0u8; 4096];
            let n = stream.read(&mut buf).unwrap();
            let request = String::from_utf8_lossy(&buf[..n]).to_string();
            assert!(request.contains("POST /mcp HTTP/1.1"));
            assert!(request.contains("Authorization: Bearer tok123"));
            assert!(request.contains("Mcp-Session-Id: sess-old"));
            let body = r#"{"jsonrpc":"2.0","id":1,"result":{}}"#;
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nMcp-Session-Id: sess-new\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            stream.write_all(response.as_bytes()).unwrap();
        });
        let discovery = Discovery {
            port,
            token: "tok123".to_string(),
        };
        let (session, body) = http_post(
            &discovery,
            r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#,
            Some("sess-old"),
        )
        .unwrap();
        assert_eq!(session.as_deref(), Some("sess-new"));
        assert!(body.unwrap().contains(r#""result":{}"#));
        server.join().unwrap();
    }

}
