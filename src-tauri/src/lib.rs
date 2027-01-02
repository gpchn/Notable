// MSVC 链接器会输出“正在创建库 .dll.lib / .exp”，这是 cdylib 的正常产物，不是错误。
#![allow(linker_messages)]
mod ai;
mod cloud;
mod db;
mod package;
mod sync_merge;
mod mcp;

use ai::{AiToolResponse, ChatMessage};
use rusqlite::Connection;
use std::collections::HashMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{Emitter, Manager, State};
use tauri_plugin_opener::OpenerExt;

pub struct AppState {
    pub db: Mutex<Connection>,
    pub mcp: Arc<mcp::McpState>,
    pub pending_cli_open: Mutex<Option<String>>,
    pub db_locked: Mutex<Option<String>>,
    pub db_key: Mutex<String>,
    pub db_path: Mutex<PathBuf>,
    pub cloud_sync_busy: std::sync::atomic::AtomicBool,
}

impl AppState {
    pub fn conn(&self) -> Result<std::sync::MutexGuard<'_, Connection>, String> {
        let locked = self.db_locked.lock().map_err(|e| e.to_string())?;
        if let Some(msg) = locked.as_ref() {
            return Err(msg.clone());
        }
        drop(locked);
        self.db.lock().map_err(|e| e.to_string())
    }
}

#[derive(serde::Serialize, Clone)]
struct AiConfig {
    provider: String,
    base_url: String,
    model: String,
    has_key: bool,
    key_required: bool,
}

#[derive(serde::Serialize, Clone)]
struct DataLocationInfo {
    location: String,
    path: String,
    app_dir: String,
    install_dir: String,
}

const KEY_SERVICE: &str = "notable";
const EXA_KEY_USER: &str = "exa_api_key";
const DB_KEY_USER: &str = "db_encryption_key";
const DB_LOCKED_PREFIX: &str = "数据库已锁定";
const DEFAULT_AI_PROVIDER: &str = "notable";
const DEFAULT_AI_BASE: &str = "https://notable.252123.xyz/v1/ai";
const DEFAULT_AI_MODEL: &str = "deepseek-chat";

fn ai_setting(conn: &Connection, key: &str, default: &str) -> String {
    db::get_setting(conn, key)
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| default.to_string())
}

fn ai_defaults(conn: &Connection) -> (String, String, String) {
    let provider = ai::normalize_provider(&ai_setting(
        conn,
        "ai_provider",
        DEFAULT_AI_PROVIDER,
    ))
    .unwrap_or_else(|_| DEFAULT_AI_PROVIDER.to_string());
    (
        provider,
        ai::normalize_base_url(&ai_setting(conn, "ai_base_url", DEFAULT_AI_BASE)),
        ai_setting(conn, "ai_model", DEFAULT_AI_MODEL),
    )
}

fn key_entry_for(user: &str) -> Result<keyring::Entry, String> {
    keyring::Entry::new(KEY_SERVICE, user).map_err(|e| e.to_string())
}

fn stored_db_key() -> Option<String> {
    db_key_entry()
        .ok()
        .and_then(|entry| entry.get_password().ok())
        .and_then(|key| db::normalize_key_hex(&key).ok())
}

fn db_key_entry() -> Result<keyring::Entry, String> {
    key_entry_for(DB_KEY_USER)
}

fn store_db_key(key: &str) -> Result<(), String> {
    db_key_entry()?
        .set_password(key)
        .map_err(|e| e.to_string())
}

fn open_secure_database(path: &Path) -> Result<(Connection, String), String> {
    let kind = db::detect_file_kind(path);
    let key = match kind {
        db::DbFileKind::Encrypted => stored_db_key().ok_or_else(|| {
            format!("{DB_LOCKED_PREFIX}：未找到数据库密钥，请输入恢复密钥解锁。")
        })?,
        db::DbFileKind::Missing | db::DbFileKind::Plaintext => match stored_db_key() {
            Some(key) => key,
            None => {
                let key = db::generate_key_hex()?;
                store_db_key(&key)?;
                key
            }
        },
    };
    if kind == db::DbFileKind::Plaintext {
        db::encrypt_plaintext_database(path, &key)?;
    }
    match db::open_encrypted(path, &key) {
        Ok(conn) => Ok((conn, key)),
        Err(err) => {
            if kind == db::DbFileKind::Encrypted {
                Err(format!(
                    "{DB_LOCKED_PREFIX}：数据库密钥无效或凭据不可用，请输入恢复密钥解锁。（{err}）"
                ))
            } else {
                Err(err.to_string())
            }
        }
    }
}

fn ai_key_entry(provider: &str) -> Result<keyring::Entry, String> {
    key_entry_for(&format!("ai_api_key_{provider}"))
}

fn ai_key(provider: &str) -> Option<String> {
    if provider == "notable" {
        return cloud::stored_token();
    }
    ai_key_entry(provider)
        .ok()
        .and_then(|e| e.get_password().ok())
        .map(|key| key.trim().to_string())
        .filter(|key| !key.is_empty())
}

fn normalize_search_provider(provider: &str) -> Result<String, String> {
    match provider.trim().to_ascii_lowercase().as_str() {
        "bing" | "exa" | "tavily" | "brave" | "serper" | "searxng" => {
            Ok(provider.trim().to_ascii_lowercase())
        }
        other => Err(format!("不支持的搜索提供商：{other}")),
    }
}

fn search_key_required(provider: &str) -> bool {
    matches!(provider, "exa" | "tavily" | "brave" | "serper")
}

fn search_key_entry(provider: &str) -> Result<keyring::Entry, String> {
    let provider = normalize_search_provider(provider)?;
    let user = if provider == "exa" {
        EXA_KEY_USER.to_string()
    } else {
        format!("search_api_key_{provider}")
    };
    key_entry_for(&user)
}

fn search_api_key(provider: &str) -> Option<String> {
    search_key_entry(provider)
        .ok()
        .and_then(|entry| entry.get_password().ok())
        .map(|key| key.trim().to_string())
        .filter(|key| !key.is_empty())
}

fn current_search_provider(conn: &Connection) -> String {
    if let Some(provider) = db::get_setting(conn, "search_provider") {
        if let Ok(provider) = normalize_search_provider(&provider) {
            return provider;
        }
    }
    if db::get_setting(conn, "exa_search_enabled").as_deref() == Some("1") {
        "exa".to_string()
    } else {
        "bing".to_string()
    }
}

// 统一处理数据库加锁和 rusqlite 错误转换，各 command 只声明参数与调用。
macro_rules! cmd {
    ($name:ident($($arg:ident: $ty:ty),*) -> $ret:ty => |$conn:ident| $body:expr) => {
        #[tauri::command]
        fn $name(state: State<AppState>, $($arg: $ty),*) -> Result<$ret, String> {
            let $conn = state.conn()?;
            $body.map_err(|e| e.to_string())
        }
    };
}

cmd!(list_tree() -> Vec<db::NoteMeta> => |conn| db::list_tree(&conn));
cmd!(list_tree_for_ai() -> Vec<db::NoteMeta> => |conn| db::list_tree_for_ai(&conn));
cmd!(get_note(id: i64) -> Option<db::Note> => |conn| db::get_note(&conn, id));
cmd!(get_note_for_ai(id: i64) -> Option<db::Note> => |conn| db::get_note_for_ai(&conn, id));
cmd!(set_note_ai_visibility(id: i64, visibility: String) -> () => |conn| db::set_note_ai_visibility(&conn, id, &visibility));
cmd!(create_note(parent_id: Option<i64>, title: String, content: String) -> i64 => |conn|
    db::create_note(&conn, parent_id, &title, &content));
cmd!(create_board_note(column_id: i64) -> i64 => |conn| db::create_board_note(&conn, column_id));
cmd!(rename_note(id: i64, title: String) -> () => |conn| db::rename_note(&conn, id, &title));
cmd!(move_note(id: i64, parent_id: Option<i64>) -> () => |conn| db::move_note(&conn, id, parent_id));
cmd!(delete_note(id: i64) -> () => |conn| db::delete_note(&conn, id));
cmd!(list_trash() -> Vec<db::NoteMeta> => |conn| db::list_trash(&conn));
cmd!(restore_note(id: i64) -> () => |conn| db::restore_note(&conn, id));
cmd!(delete_forever(id: i64) -> () => |conn| db::delete_forever(&conn, id));
cmd!(empty_trash() -> () => |conn| db::empty_trash(&conn));
cmd!(search_notes(q: String) -> Vec<db::SearchHit> => |conn| db::search(&conn, &q));
cmd!(search_notes_for_ai(q: String) -> Vec<db::SearchHit> => |conn| db::search_for_ai(&conn, &q));
cmd!(retrieve_notes(terms: Vec<String>) -> Vec<db::Hit> => |conn| db::retrieve(&conn, &terms, 6));
cmd!(retrieve_notes_for_ai(terms: Vec<String>) -> Vec<db::Hit> => |conn| db::retrieve_for_ai(&conn, &terms, 6));
cmd!(backlinks(id: i64) -> Vec<db::NoteMeta> => |conn| db::backlinks(&conn, id));
cmd!(backlinks_for_ai(id: i64) -> Vec<db::NoteMeta> => |conn| db::backlinks_for_ai(&conn, id));

cmd!(list_boards() -> Vec<db::Board> => |conn| db::list_boards(&conn));
cmd!(create_board(name: String) -> i64 => |conn| db::create_board(&conn, &name));
cmd!(rename_board(id: i64, name: String) -> () => |conn| db::rename_board(&conn, id, &name));
cmd!(delete_board(id: i64) -> () => |conn| db::delete_board(&conn, id));
cmd!(board_data(board_id: i64) -> db::BoardData => |conn| db::board_data(&conn, board_id));
cmd!(board_data_for_ai(board_id: i64) -> db::BoardData => |conn| db::board_data_for_ai(&conn, board_id));
cmd!(create_column(board_id: i64, name: String) -> i64 => |conn| db::create_column(&conn, board_id, &name));
cmd!(rename_column(id: i64, name: String) -> () => |conn| db::rename_column(&conn, id, &name));
cmd!(delete_column(id: i64) -> () => |conn| db::delete_column(&conn, id));
cmd!(create_card(column_id: i64, note_id: i64) -> i64 => |conn| db::create_card(&conn, column_id, note_id));
cmd!(move_card(card_id: i64, column_id: i64, before_card_id: Option<i64>) -> () => |conn|
    db::move_card(&conn, card_id, column_id, before_card_id));
cmd!(delete_card(id: i64) -> () => |conn| db::delete_card(&conn, id));

cmd!(graph_data() -> db::GraphData => |conn| db::graph_data(&conn));
cmd!(graph_data_for_ai() -> db::GraphData => |conn| db::graph_data_for_ai(&conn));
cmd!(list_chat_sessions() -> Vec<db::ChatSession> => |conn| db::list_chat_sessions(&conn));
cmd!(create_chat_session(title: String) -> i64 => |conn| db::create_chat_session(&conn, &title));
cmd!(rename_chat_session(id: i64, title: String) -> () => |conn| db::rename_chat_session(&conn, id, &title));
cmd!(delete_chat_session(id: i64) -> () => |conn| db::delete_chat_session(&conn, id));
cmd!(list_chat_messages(session_id: i64) -> Vec<db::StoredMessage> => |conn| db::list_chat_messages(&conn, session_id));
cmd!(add_chat_message(session_id: i64, role: String, content: String, sources: Option<serde_json::Value>, thinking_ms: Option<i64>) -> i64 => |conn| {
    let sources = sources.unwrap_or_else(|| serde_json::json!([])).to_string();
    db::add_chat_message(&conn, session_id, &role, &content, &sources, thinking_ms.unwrap_or(0))
});

cmd!(truncate_chat_messages(session_id: i64, from_message_id: i64) -> () => |conn| db::truncate_chat_messages(&conn, session_id, from_message_id));
cmd!(truncate_study_messages(session_id: i64, from_message_id: i64) -> () => |conn| db::truncate_study_messages(&conn, session_id, from_message_id));

cmd!(list_study_sessions() -> Vec<db::StudySession> => |conn| db::list_study_sessions(&conn));
cmd!(create_study_session(title: String, goal: String, root_note_id: Option<i64>, web_search: bool) -> i64 => |conn|
    db::create_study_session(&conn, &title, &goal, root_note_id, web_search));
cmd!(rename_study_session(id: i64, title: String) -> () => |conn| db::rename_study_session(&conn, id, &title));
cmd!(delete_study_session(id: i64) -> () => |conn| db::delete_study_session(&conn, id));
cmd!(set_study_root_note(id: i64, root_note_id: i64) -> () => |conn| db::set_study_root_note(&conn, id, root_note_id));
cmd!(list_study_messages(session_id: i64) -> Vec<db::StoredMessage> => |conn| db::list_study_messages(&conn, session_id));
cmd!(add_study_message(session_id: i64, role: String, content: String, sources: Option<serde_json::Value>, thinking_ms: Option<i64>, progress: Option<i64>) -> i64 => |conn| {
    let sources = sources.unwrap_or_else(|| serde_json::json!([])).to_string();
    db::add_study_message(&conn, session_id, &role, &content, &sources, thinking_ms.unwrap_or(0), progress)
});
cmd!(study_notes_context(root_note_id: i64) -> db::StudyContext => |conn| db::study_notes_context_info(&conn, root_note_id));

#[derive(serde::Serialize)]
struct WebSource {
    title: String,
    url: String,
    snippet: String,
    content: String,
}

#[derive(serde::Serialize)]
struct ImageResult {
    url: String,
    thumbnail: String,
    title: String,
}

fn truncate_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    s.chars().take(max).collect::<String>() + "…"
}

fn url_encode(input: &str) -> String {
    let mut out = String::new();
    for b in input.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

fn decode_entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let bytes = s.as_bytes();
    let mut i = 0usize;
    while i < s.len() {
        if bytes[i] == b'&' {
            if let Some(rel) = s[i..].find(';') {
                let semi = i + rel;
                let entity = &s[i + 1..semi];
                let decoded = match entity {
                    "amp" => Some('&'),
                    "lt" => Some('<'),
                    "gt" => Some('>'),
                    "quot" => Some('"'),
                    "apos" => Some('\''),
                    "nbsp" => Some(' '),
                    _ => {
                        if let Some(rest) = entity.strip_prefix("#x").or_else(|| entity.strip_prefix("#X")) {
                            u32::from_str_radix(rest, 16).ok().and_then(char::from_u32)
                        } else if let Some(rest) = entity.strip_prefix('#') {
                            rest.parse::<u32>().ok().and_then(char::from_u32)
                        } else {
                            None
                        }
                    }
                };
                if let Some(ch) = decoded {
                    out.push(ch);
                    i = semi + 1;
                    continue;
                }
            }
        }
        let ch = s[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn find_tag_start(lower: &str, tag: &str) -> Option<usize> {
    let needle = format!("<{}", tag);
    let mut from = 0usize;
    while let Some(rel) = lower[from..].find(&needle) {
        let idx = from + rel;
        let after = lower[idx + needle.len()..].chars().next();
        if after.is_none() || matches!(after, Some(c) if c == '>' || c == '/' || c.is_whitespace()) {
            return Some(idx);
        }
        from = idx + needle.len();
    }
    None
}

fn find_tag_end(lower: &str, tag: &str, from: usize) -> Option<usize> {
    let needle = format!("</{}", tag);
    let mut start = from;
    while let Some(rel) = lower[start..].find(&needle) {
        let idx = start + rel;
        let after = lower[idx + needle.len()..].chars().next();
        if matches!(after, Some(c) if c == '>' || c.is_whitespace()) {
            if let Some(gt) = lower[idx..].find('>') {
                return Some(idx + gt + 1);
            }
        }
        start = idx + needle.len();
    }
    None
}

fn strip_tag_blocks(mut html: String, tag: &str) -> String {
    loop {
        let lower = html.to_ascii_lowercase();
        let Some(start) = find_tag_start(&lower, tag) else {
            break;
        };
        let Some(end) = find_tag_end(&lower, tag, start) else {
            html.truncate(start);
            break;
        };
        html.replace_range(start..end, " ");
    }
    html
}

fn clean_text(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut in_tag = false;
    for ch in input.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => {
                in_tag = false;
                out.push(' ');
            }
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    let decoded = decode_entities(&out);
    decoded.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn html_to_text(html: &str) -> String {
    let mut cleaned = html.to_string();
    for tag in ["script", "style", "noscript", "svg", "head"] {
        cleaned = strip_tag_blocks(cleaned, tag);
    }
    clean_text(&cleaned)
}

fn extract_xml_tag(block: &str, tag: &str) -> Option<String> {
    let lower = block.to_ascii_lowercase();
    let open = format!("<{}", tag);
    let start = lower.find(&open)?;
    let after = &block[start + open.len()..];
    let gt = after.find('>')?;
    let inner_start = start + open.len() + gt + 1;
    let close = format!("</{}", tag);
    let rel = lower[inner_start..].find(&close)?;
    let raw = block[inner_start..inner_start + rel].trim();
    let raw = raw
        .strip_prefix("<![CDATA[")
        .and_then(|s| s.strip_suffix("]]>"))
        .unwrap_or(raw);
    Some(raw.to_string())
}

fn parse_bing_rss(xml: &str) -> Vec<(String, String, String)> {
    let mut items = Vec::new();
    let mut pos = 0usize;
    while let Some(rel_start) = xml[pos..].find("<item>") {
        let start = pos + rel_start + 6;
        let Some(rel_end) = xml[start..].find("</item>") else {
            break;
        };
        let block = &xml[start..start + rel_end];
        pos = start + rel_end + 7;
        let title = extract_xml_tag(block, "title")
            .map(|s| clean_text(&s))
            .unwrap_or_default();
        let link = extract_xml_tag(block, "link")
            .map(|s| decode_entities(s.trim()))
            .unwrap_or_default();
        let desc = extract_xml_tag(block, "description")
            .map(|s| clean_text(&decode_entities(&s)))
            .unwrap_or_default();
        if link.starts_with("http://") || link.starts_with("https://") {
            items.push((title, link, desc));
        }
        if items.len() >= 5 {
            break;
        }
    }
    items
}

fn parse_bing_images(html: &str, limit: usize) -> Vec<ImageResult> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    while out.len() < limit {
        let Some(rel) = html[pos..].find("m=\"{&quot;") else {
            break;
        };
        let start = pos + rel + 3;
        let Some(end_rel) = html[start..].find('"') else {
            break;
        };
        let raw = &html[start..start + end_rel];
        pos = start + end_rel + 1;
        let decoded = decode_entities(raw);
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&decoded) else {
            continue;
        };
        let url = v["murl"].as_str().unwrap_or("").trim().to_string();
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            continue;
        }
        let thumb = v["turl"].as_str().unwrap_or("").trim().to_string();
        let title = v["t"].as_str().unwrap_or("").trim().to_string();
        out.push(ImageResult {
            url,
            thumbnail: if thumb.starts_with("http") {
                thumb
            } else {
                String::new()
            },
            title,
        });
    }
    out
}

#[tauri::command]
async fn image_search(query: String) -> Result<Vec<ImageResult>, String> {
    let query = query.trim();
    if query.is_empty() {
        return Ok(Vec::new());
    }
    let query = truncate_chars(query, 120);
    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(6))
        .timeout(Duration::from_secs(12))
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0 Safari/537.36")
        .build()
        .map_err(|e| e.to_string())?;
    let encoded = url_encode(&query);
    let urls = [
        format!("https://www.bing.com/images/search?q={}", encoded),
        format!("https://cn.bing.com/images/search?q={}", encoded),
    ];
    let mut last_err = String::from("没有返回图片结果");
    for url in urls {
        match client.get(&url).send().await {
            Ok(resp) if resp.status().is_success() => {
                let bytes = resp.bytes().await.unwrap_or_default();
                let limit = bytes.len().min(1_500_000);
                let html = String::from_utf8_lossy(&bytes[..limit]);
                let images = parse_bing_images(&html, 8);
                if !images.is_empty() {
                    return Ok(images);
                }
            }
            Ok(resp) => last_err = format!("图片搜索返回 {}", resp.status()),
            Err(e) => last_err = format!("图片搜索请求失败：{e}"),
        }
    }
    Err(last_err)
}

fn parse_exa_results(v: &serde_json::Value) -> Vec<WebSource> {
    let mut out = Vec::new();
    let Some(items) = v["results"].as_array() else {
        return out;
    };
    for item in items {
        let url = item["url"].as_str().unwrap_or("").trim();
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            continue;
        }
        let title = item["title"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(url);
        let text = item["text"]
            .as_str()
            .or_else(|| item["summary"].as_str())
            .or_else(|| item["snippet"].as_str())
            .map(|s| s.trim().to_string())
            .or_else(|| {
                item["highlights"].as_array().map(|list| {
                    list.iter()
                        .filter_map(|x| x.as_str())
                        .collect::<Vec<_>>()
                        .join("\n")
                })
            })
            .unwrap_or_default();
        out.push(WebSource {
            title: truncate_chars(title, 200),
            url: url.to_string(),
            snippet: truncate_chars(&text, 300),
            content: truncate_chars(&text, 1800),
        });
        if out.len() >= 4 {
            break;
        }
    }
    out
}

async fn exa_search(
    client: &reqwest::Client,
    query: &str,
    api_key: &str,
) -> Result<Vec<WebSource>, String> {
    let resp = client
        .post("https://api.exa.ai/search")
        .header("x-api-key", api_key)
        .json(&serde_json::json!({
            "query": query,
            "numResults": 4,
            "type": "auto",
            "contents": { "text": { "maxCharacters": 1200 } }
        }))
        .send()
        .await
        .map_err(|e| format!("Exa 请求失败：{e}"))?;
    let status = resp.status();
    let text = resp.text().await.map_err(|e| e.to_string())?;
    if !status.is_success() {
        return Err(format!("Exa 接口错误 {status}：{text}"));
    }
    let payload: serde_json::Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    Ok(parse_exa_results(&payload))
}

fn parse_text_results(
    value: &serde_json::Value,
    path: &[&str],
    url_key: &str,
    title_key: &str,
    text_keys: &[&str],
) -> Vec<WebSource> {
    let mut current = value;
    for key in path {
        let Some(next) = current.get(*key) else {
            return Vec::new();
        };
        current = next;
    }
    let Some(items) = current.as_array() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for item in items {
        let url = item[url_key].as_str().unwrap_or("").trim();
        if !is_allowed_external_url(url) {
            continue;
        }
        let title = item[title_key]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(url);
        let text = text_keys
            .iter()
            .find_map(|key| {
                item.get(*key)
                    .and_then(serde_json::Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
            })
            .unwrap_or("");
        out.push(WebSource {
            title: truncate_chars(title, 200),
            url: url.to_string(),
            snippet: truncate_chars(text, 300),
            content: truncate_chars(text, 1800),
        });
        if out.len() >= 4 {
            break;
        }
    }
    out
}

async fn tavily_search(
    client: &reqwest::Client,
    query: &str,
    api_key: &str,
) -> Result<Vec<WebSource>, String> {
    let resp = client
        .post("https://api.tavily.com/search")
        .header("Authorization", format!("Bearer {api_key}"))
        .json(&serde_json::json!({
            "api_key": api_key,
            "query": query,
            "max_results": 4,
            "search_depth": "basic"
        }))
        .send()
        .await
        .map_err(|e| format!("Tavily 请求失败：{e}"))?;
    let status = resp.status();
    let text = resp.text().await.map_err(|e| e.to_string())?;
    if !status.is_success() {
        return Err(format!("Tavily 接口错误 {status}：{text}"));
    }
    let payload: serde_json::Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    Ok(parse_text_results(
        &payload,
        &["results"],
        "url",
        "title",
        &["content", "raw_content"],
    ))
}

async fn brave_search(
    client: &reqwest::Client,
    query: &str,
    api_key: &str,
) -> Result<Vec<WebSource>, String> {
    let url = format!(
        "https://api.search.brave.com/res/v1/web/search?q={}&count=4",
        url_encode(query)
    );
    let resp = client
        .get(&url)
        .header("X-Subscription-Token", api_key)
        .header("Accept", "application/json")
        .send()
        .await
        .map_err(|e| format!("Brave 请求失败：{e}"))?;
    let status = resp.status();
    let text = resp.text().await.map_err(|e| e.to_string())?;
    if !status.is_success() {
        return Err(format!("Brave 接口错误 {status}：{text}"));
    }
    let payload: serde_json::Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    Ok(parse_text_results(
        &payload,
        &["web", "results"],
        "url",
        "title",
        &["description", "snippet"],
    ))
}

async fn serper_search(
    client: &reqwest::Client,
    query: &str,
    api_key: &str,
) -> Result<Vec<WebSource>, String> {
    let resp = client
        .post("https://google.serper.dev/search")
        .header("X-API-KEY", api_key)
        .json(&serde_json::json!({ "q": query, "num": 4 }))
        .send()
        .await
        .map_err(|e| format!("Serper 请求失败：{e}"))?;
    let status = resp.status();
    let text = resp.text().await.map_err(|e| e.to_string())?;
    if !status.is_success() {
        return Err(format!("Serper 接口错误 {status}：{text}"));
    }
    let payload: serde_json::Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    Ok(parse_text_results(
        &payload,
        &["organic"],
        "link",
        "title",
        &["snippet", "description"],
    ))
}

async fn searxng_search(
    client: &reqwest::Client,
    query: &str,
    base_url: &str,
    api_key: Option<&str>,
) -> Result<Vec<WebSource>, String> {
    let base = base_url.trim().trim_end_matches('/');
    if base.is_empty() || !is_allowed_external_url(base) {
        return Err("SearXNG 地址无效".into());
    }
    let url = format!("{base}/search?q={}&format=json", url_encode(query));
    let mut req = client.get(&url).header("Accept", "application/json");
    if let Some(key) = api_key.filter(|k| !k.trim().is_empty()) {
        req = req.bearer_auth(key.trim());
    }
    let resp = req
        .send()
        .await
        .map_err(|e| format!("SearXNG 请求失败：{e}"))?;
    let status = resp.status();
    let text = resp.text().await.map_err(|e| e.to_string())?;
    if !status.is_success() {
        return Err(format!("SearXNG 接口错误 {status}：{text}"));
    }
    let payload: serde_json::Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    Ok(parse_text_results(
        &payload,
        &["results"],
        "url",
        "title",
        &["content", "snippet"],
    ))
}

#[tauri::command]
async fn web_search(state: State<'_, AppState>, query: String) -> Result<Vec<WebSource>, String> {
    let query = query.trim();
    if query.is_empty() {
        return Ok(Vec::new());
    }
    let query = truncate_chars(query, 200);
    let (provider, base_url, api_key) = {
        let conn = state.conn()?;
        let provider = current_search_provider(&conn);
        let base_url = db::get_setting(&conn, "search_base_url").unwrap_or_default();
        let api_key = if provider == "bing" {
            None
        } else {
            search_api_key(&provider)
        };
        (provider, base_url, api_key)
    };
    if provider != "bing" {
        if let Ok(client) = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(6))
            .timeout(Duration::from_secs(20))
            .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0 Safari/537.36")
            .build()
        {
            let result = match provider.as_str() {
                "exa" => match api_key.as_deref() {
                    Some(key) => exa_search(&client, &query, key).await,
                    None => Err("缺少 Exa API Key".to_string()),
                },
                "tavily" => match api_key.as_deref() {
                    Some(key) => tavily_search(&client, &query, key).await,
                    None => Err("缺少 Tavily API Key".to_string()),
                },
                "brave" => match api_key.as_deref() {
                    Some(key) => brave_search(&client, &query, key).await,
                    None => Err("缺少 Brave Search API Key".to_string()),
                },
                "serper" => match api_key.as_deref() {
                    Some(key) => serper_search(&client, &query, key).await,
                    None => Err("缺少 Serper API Key".to_string()),
                },
                "searxng" => {
                    searxng_search(&client, &query, &base_url, api_key.as_deref()).await
                }
                _ => Err("未知搜索提供商".to_string()),
            };
            if let Ok(results) = result {
                if !results.is_empty() {
                    return Ok(results);
                }
            }
        }
    }
    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(6))
        .timeout(Duration::from_secs(12))
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0 Safari/537.36")
        .build()
        .map_err(|e| e.to_string())?;
    let encoded = url_encode(&query);
    let search_urls = [
        format!("https://www.bing.com/search?format=rss&q={}", encoded),
        format!("https://cn.bing.com/search?format=rss&q={}", encoded),
    ];
    let mut results = Vec::new();
    let mut last_err = String::from("联网搜索没有返回结果");
    for url in search_urls {
        match client.get(&url).send().await {
            Ok(resp) if resp.status().is_success() => {
                let text = resp.text().await.unwrap_or_default();
                let parsed = parse_bing_rss(&text);
                if !parsed.is_empty() {
                    results = parsed;
                    break;
                }
            }
            Ok(resp) => last_err = format!("搜索服务返回 {}", resp.status()),
            Err(e) => last_err = format!("搜索请求失败：{e}"),
        }
    }
    if results.is_empty() {
        return Err(last_err);
    }
    let mut sources = Vec::new();
    for (title, url, snippet) in results.into_iter().take(4) {
        let mut content = String::new();
        if sources.len() < 2 {
            if let Ok(resp) = client.get(&url).timeout(Duration::from_secs(6)).send().await {
                if resp.status().is_success() {
                    let bytes = resp.bytes().await.unwrap_or_default();
                    let limit = bytes.len().min(400_000);
                    let html = String::from_utf8_lossy(&bytes[..limit]);
                    content = truncate_chars(&html_to_text(&html), 1800);
                }
            }
        }
        sources.push(WebSource {
            title,
            url,
            snippet: truncate_chars(&snippet, 300),
            content,
        });
    }
    Ok(sources)
}

#[tauri::command]
fn get_ai_config(state: State<AppState>) -> Result<AiConfig, String> {
    let (provider, base_url, model) =
        ai_defaults(&*state.conn()?);
    let has_key = ai_key(&provider).is_some();
    let key_required = ai::requires_key(&provider);
    Ok(AiConfig {
        provider,
        base_url,
        model,
        has_key,
        key_required,
    })
}

#[tauri::command]
fn save_ai_config(
    state: State<AppState>,
    provider: String,
    base_url: String,
    model: String,
) -> Result<(), String> {
    let provider = ai::normalize_provider(&provider)?;
    let base_url = ai::normalize_base_url(&base_url);
    let model = model.trim().to_string();
    if base_url.is_empty() {
        return Err("接口地址不能为空".into());
    }
    if model.is_empty() {
        return Err("模型不能为空".into());
    }
    let conn = state.conn()?;
    db::set_setting(&conn, "ai_provider", &provider).map_err(|e| e.to_string())?;
    db::set_setting(&conn, "ai_base_url", &base_url).map_err(|e| e.to_string())?;
    db::set_setting(&conn, "ai_model", &model).map_err(|e| e.to_string())?;
    cloud::clear_quota_cache(&conn)
}

#[tauri::command]
fn save_api_key(
    state: State<AppState>,
    provider: String,
    key: String,
) -> Result<(), String> {
    let provider = ai::normalize_provider(&provider)?;
    if provider == "notable" {
        return Err("Notable AI 使用云访问令牌，无需单独配置 API Key".into());
    }
    let entry = ai_key_entry(&provider)?;
    if key.trim().is_empty() {
        let _ = entry.delete_credential();
    } else {
        entry.set_password(key.trim()).map_err(|e| e.to_string())?;
    }
    let conn = state.conn()?;
    cloud::clear_quota_cache(&conn)
}

#[derive(serde::Serialize)]
struct SearchConfig {
    provider: String,
    base_url: String,
    has_key: bool,
    key_required: bool,
}

#[tauri::command]
fn get_search_config(state: State<AppState>) -> Result<SearchConfig, String> {
    let (provider, base_url) = {
        let conn = state.conn()?;
        (
            current_search_provider(&conn),
            db::get_setting(&conn, "search_base_url").unwrap_or_default(),
        )
    };
    let key_required = search_key_required(&provider);
    let has_key = provider != "bing" && search_api_key(&provider).is_some();
    Ok(SearchConfig {
        provider,
        base_url,
        has_key,
        key_required,
    })
}

#[tauri::command]
fn save_search_config(
    state: State<AppState>,
    provider: String,
    base_url: String,
) -> Result<(), String> {
    let provider = normalize_search_provider(&provider)?;
    let mut base_url = base_url.trim().trim_end_matches('/').to_string();
    if provider == "searxng" {
        if base_url.is_empty() || !is_allowed_external_url(&base_url) {
            return Err("SearXNG 地址必须是有效的 http/https URL".into());
        }
    } else {
        base_url.clear();
    }
    let conn = state.conn()?;
    db::set_setting(&conn, "search_provider", &provider).map_err(|e| e.to_string())?;
    db::set_setting(&conn, "search_base_url", &base_url).map_err(|e| e.to_string())
}

#[tauri::command]
fn save_search_api_key(provider: String, key: String) -> Result<(), String> {
    let provider = normalize_search_provider(&provider)?;
    if provider == "bing" {
        return Err("Bing RSS 不需要 API Key".into());
    }
    let entry = search_key_entry(&provider)?;
    if key.trim().is_empty() {
        let _ = entry.delete_credential();
    } else {
        entry.set_password(key.trim()).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn is_allowed_external_url(url: &str) -> bool {
    let lower = url.trim().to_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://")
}

#[tauri::command]
fn open_external(app: tauri::AppHandle, url: String) -> Result<(), String> {
    if !is_allowed_external_url(&url) {
        return Err("只支持 http/https 链接".into());
    }
    app.opener()
        .open_url(url.trim().to_string(), None::<&str>)
        .map_err(|e| e.to_string())
}

const DATA_LOCATION_FILE: &str = "storage_location";

fn normalize_data_location(location: &str) -> Result<String, String> {
    match location.trim() {
        "app" => Ok("app".to_string()),
        "install" => Ok("install".to_string()),
        _ => Err("未知的数据存储位置".to_string()),
    }
}

fn install_dir() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    exe.parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| "无法获取安装目录".to_string())
}

fn app_data_dir(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    let dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir)
}

fn data_location_pref_path(app_dir: &Path) -> PathBuf {
    app_dir.join(DATA_LOCATION_FILE)
}

fn read_data_location(app_dir: &Path) -> String {
    match std::fs::read_to_string(data_location_pref_path(app_dir)) {
        Ok(text) if text.trim() == "install" => "install".to_string(),
        _ => "app".to_string(),
    }
}

fn write_data_location(app_dir: &Path, location: &str) -> Result<(), String> {
    std::fs::write(data_location_pref_path(app_dir), location).map_err(|e| e.to_string())
}

fn db_sidecar_path(path: &Path, suffix: &str) -> PathBuf {
    let mut name: OsString = path.as_os_str().to_os_string();
    name.push(suffix);
    PathBuf::from(name)
}

fn clear_db_sidecars(db_path: &Path) {
    let _ = std::fs::remove_file(db_sidecar_path(db_path, "-wal"));
    let _ = std::fs::remove_file(db_sidecar_path(db_path, "-shm"));
}

fn move_database_file(source: &Path, target: &Path) -> Result<(), String> {
    if source == target || !source.exists() {
        return Ok(());
    }
    if target.exists() {
        return Err(format!("目标目录已存在数据库文件：{}", target.display()));
    }
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    clear_db_sidecars(target);
    if std::fs::rename(source, target).is_err() {
        if let Err(e) = std::fs::copy(source, target) {
            let _ = std::fs::remove_file(target);
            clear_db_sidecars(target);
            return Err(format!("移动数据库失败：{e}"));
        }
        if let Err(e) = std::fs::remove_file(source) {
            let _ = std::fs::remove_file(target);
            clear_db_sidecars(target);
            return Err(format!("移动数据库失败：{e}"));
        }
    }
    clear_db_sidecars(source);
    clear_db_sidecars(target);
    Ok(())
}

fn data_location_info(app_dir: &Path, install_dir: &Path, location: &str) -> DataLocationInfo {
    let dir = if location == "install" {
        install_dir
    } else {
        app_dir
    };
    DataLocationInfo {
        location: location.to_string(),
        path: dir.to_string_lossy().to_string(),
        app_dir: app_dir.to_string_lossy().to_string(),
        install_dir: install_dir.to_string_lossy().to_string(),
    }
}

#[tauri::command]
fn get_data_location(app: tauri::AppHandle) -> Result<DataLocationInfo, String> {
    let app_dir = app_data_dir(&app)?;
    let install = install_dir()?;
    let location = read_data_location(&app_dir);
    Ok(data_location_info(&app_dir, &install, &location))
}

#[tauri::command]
fn set_data_location(
    app: tauri::AppHandle,
    state: State<AppState>,
    location: String,
) -> Result<DataLocationInfo, String> {
    let target_location = normalize_data_location(&location)?;
    let app_dir = app_data_dir(&app)?;
    let install = install_dir()?;
    let current_location = read_data_location(&app_dir);
    let target_dir = if target_location == "install" {
        install.clone()
    } else {
        app_dir.clone()
    };
    let source_dir = if current_location == "install" {
        install.clone()
    } else {
        app_dir.clone()
    };
    if target_location != current_location && source_dir != target_dir {
        std::fs::create_dir_all(&target_dir).map_err(|e| e.to_string())?;
        let source_db = source_dir.join("notable.db");
        let target_db = target_dir.join("notable.db");
        if target_db.exists() {
            return Err(format!(
                "目标目录已存在数据库文件：{}",
                target_db.display()
            ));
        }
        let key = state.db_key.lock().map_err(|e| e.to_string())?.clone();
        if key.is_empty() {
            return Err("数据库密钥不可用，无法迁移存储位置".into());
        }
        let mut guard = state.conn()?;
        guard
            .execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")
            .map_err(|e| e.to_string())?;
        let placeholder = Connection::open_in_memory().map_err(|e| e.to_string())?;
        let old = std::mem::replace(&mut *guard, placeholder);
        drop(old);
        let had_source = source_db.exists();
        let move_result = if had_source {
            move_database_file(&source_db, &target_db)
        } else {
            clear_db_sidecars(&target_db);
            Ok(())
        };
        if let Err(err) = move_result {
            match db::open_encrypted(&source_db, &key) {
                Ok(conn) => {
                    *guard = conn;
                    return Err(err);
                }
                Err(e) => {
                    *guard = Connection::open_in_memory().map_err(|e| e.to_string())?;
                    return Err(format!("{err}；恢复原数据库失败：{e}"));
                }
            }
        }
        let new_conn = match db::open_encrypted(&target_db, &key) {
            Ok(conn) => conn,
            Err(err) => {
                if had_source && target_db.exists() && !source_db.exists() {
                    let _ = move_database_file(&target_db, &source_db);
                }
                match db::open_encrypted(&source_db, &key) {
                    Ok(conn) => {
                        *guard = conn;
                        return Err(format!("打开新数据库失败：{err}"));
                    }
                    Err(e) => {
                        *guard = Connection::open_in_memory().map_err(|e| e.to_string())?;
                        return Err(format!(
                            "打开新数据库失败：{err}；恢复原数据库失败：{e}"
                        ));
                    }
                }
            }
        };
        *guard = new_conn;
        if let Err(err) = write_data_location(&app_dir, &target_location) {
            let placeholder2 = Connection::open_in_memory().map_err(|e| e.to_string())?;
            let new_old = std::mem::replace(&mut *guard, placeholder2);
            drop(new_old);
            if had_source && target_db.exists() && !source_db.exists() {
                let _ = move_database_file(&target_db, &source_db);
            }
            let restored = db::open_encrypted(&source_db, &key).map_err(|e| e.to_string())?;
            *guard = restored;
            return Err(format!("保存存储位置设置失败：{err}"));
        }
        drop(guard);
        *state.db_path.lock().map_err(|e| e.to_string())? = target_db;
    } else if target_location != current_location {
        write_data_location(&app_dir, &target_location)?;
    }
    Ok(data_location_info(&app_dir, &install, &target_location))
}

#[tauri::command]
fn unlock_database(
    app: tauri::AppHandle,
    state: State<AppState>,
    key: String,
) -> Result<(), String> {
    let key = db::normalize_key_hex(&key)?;
    let path = state.db_path.lock().map_err(|e| e.to_string())?.clone();
    let conn = db::open_encrypted(&path, &key)
        .map_err(|_| "恢复密钥无效，无法解锁数据库".to_string())?;
    db::cleanup_external_notes(&conn).map_err(|e| e.to_string())?;
    store_db_key(&key)?;
    *state.db_key.lock().map_err(|e| e.to_string())? = key;
    *state.db.lock().map_err(|e| e.to_string())? = conn;
    *state.db_locked.lock().map_err(|e| e.to_string())? = None;
    if let Err(err) = mcp::init_from_settings(&app) {
        eprintln!("MCP 初始化失败：{err}");
    }
    Ok(())
}

#[tauri::command]
fn get_database_recovery_key(state: State<AppState>) -> Result<String, String> {
    {
        let locked = state.db_locked.lock().map_err(|e| e.to_string())?;
        if let Some(msg) = locked.as_ref() {
            return Err(msg.clone());
        }
    }
    let key = state.db_key.lock().map_err(|e| e.to_string())?.clone();
    if key.is_empty() {
        return Err("数据库密钥不可用".into());
    }
    Ok(key)
}

fn collect_markdown_notes(paths: &[String]) -> Result<Vec<(String, String)>, String> {
    if paths.is_empty() {
        return Err("没有选择 Markdown 文件".into());
    }
    let mut out = Vec::new();
    for raw in paths {
        let path = PathBuf::from(raw);
        if !path.is_file() {
            return Err(format!("文件不存在：{}", path.display()));
        }
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if ext != "md" && ext != "markdown" {
            return Err(format!(
                "只支持导入 .md / .markdown 文件：{}",
                path.display()
            ));
        }
        let bytes = std::fs::read(&path).map_err(|e| format!("读取文件失败：{e}"))?;
        let content = String::from_utf8_lossy(&bytes)
            .trim_start_matches('\u{feff}')
            .to_string();
        let title = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let title = if title.is_empty() {
            "未命名笔记".to_string()
        } else {
            title
        };
        out.push((title, content));
    }
    Ok(out)
}

#[tauri::command]
async fn export_markdown(
    app: tauri::AppHandle,
    destination: String,
    exclude_private: Option<bool>,
) -> Result<package::ExportResult, String> {
    // 数据库快照在锁内快速取完，随后释放数据库锁并在后台线程写文件，避免大库导出卡住界面。
    let bundle = {
        let state = app.state::<AppState>();
        let conn = state.conn()?;
        package::collect_export_bundle(&conn, exclude_private.unwrap_or(false))?
    };
    let emit_app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut last_emit = Instant::now();
        let mut last_percent = u64::MAX;
        package::export_bundle(
            &bundle,
            &PathBuf::from(destination),
            &mut |done, total| {
                let percent = if total > 0 {
                    (done as u64 * 100) / total as u64
                } else {
                    0
                };
                let force = done == 0 || done == total;
                if force
                    || (percent != last_percent
                        && last_emit.elapsed() >= Duration::from_millis(60))
                {
                    last_percent = percent;
                    last_emit = Instant::now();
                    let _ = emit_app.emit(
                        "export-progress",
                        serde_json::json!({ "done": done, "total": total, "percent": percent }),
                    );
                }
            },
        )
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn preview_import_package(
    state: State<AppState>,
    source: String,
) -> Result<package::ImportPreview, String> {
    let conn = state.conn()?;
    package::preview_import(&conn, &PathBuf::from(source))
}

#[tauri::command]
fn apply_import_package(
    state: State<AppState>,
    source: String,
    resolutions: Option<HashMap<String, String>>,
) -> Result<package::ImportResult, String> {
    let conn = state.conn()?;
    package::apply_import(
        &conn,
        &PathBuf::from(source),
        &resolutions.unwrap_or_default(),
    )
}

#[tauri::command]
fn import_markdown(state: State<AppState>, paths: Vec<String>) -> Result<usize, String> {
    let notes = collect_markdown_notes(&paths)?;
    let conn = state.conn()?;
    let ids = db::import_notes(&conn, &notes).map_err(|e| e.to_string())?;
    Ok(ids.len())
}

#[tauri::command]
fn open_data_dir(app: tauri::AppHandle) -> Result<(), String> {
    let app_dir = app_data_dir(&app)?;
    let install = install_dir()?;
    let location = read_data_location(&app_dir);
    let dir = if location == "install" {
        install
    } else {
        app_dir
    };
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    app.opener()
        .open_path(dir.to_string_lossy().to_string(), None::<&str>)
        .map_err(|e| e.to_string())
}

struct AiSettings {
    protocol: ai::Protocol,
    base_url: String,
    model: String,
    key: Option<String>,
    omit_model: bool,
}

fn build_ai_body(
    settings: &AiSettings,
    messages: &[ChatMessage],
    tools: Option<&serde_json::Value>,
) -> serde_json::Value {
    let mut body = ai::build_request_body(settings.protocol, &settings.model, messages, tools);
    if settings.omit_model {
        if let Some(obj) = body.as_object_mut() {
            obj.remove("model");
        }
    }
    body
}

fn load_ai_settings(state: &State<'_, AppState>) -> Result<AiSettings, String> {
    let (provider, base_url, model) = {
        let conn = state.conn()?;
        ai_defaults(&conn)
    };
    let key = ai_key(&provider);
    if ai::requires_key(&provider) && key.is_none() {
        if provider == "notable" {
            return Err("Notable AI 需要先登录云服务，请到「设置 → 云服务（实验）」登录。".to_string());
        }
        return Err("未配置 AI API Key，请点左下角「设置」填写。".to_string());
    }
    Ok(AiSettings {
        protocol: ai::protocol_for(&provider),
        base_url,
        model,
        key,
        omit_model: provider == "notable",
    })
}

fn apply_ai_auth(
    request: reqwest::RequestBuilder,
    protocol: ai::Protocol,
    key: Option<&str>,
) -> reqwest::RequestBuilder {
    match protocol {
        ai::Protocol::Anthropic => request
            .header("x-api-key", key.unwrap_or_default())
            .header("anthropic-version", "2023-06-01"),
        ai::Protocol::Gemini => request.header("x-goog-api-key", key.unwrap_or_default()),
        ai::Protocol::OpenAi => match key {
            Some(key) => request.bearer_auth(key),
            None => request,
        },
    }
}

fn process_sse_line(
    line: &str,
    state: &mut ai::StreamState,
    app: &tauri::AppHandle,
    stream_id: &str,
) -> Result<bool, String> {
    let trimmed = line.trim();
    let Some(data) = trimmed.strip_prefix("data:") else {
        return Ok(false);
    };
    let data = data.trim();
    if data.is_empty() || data == "[DONE]" {
        return Ok(false);
    }
    let value: serde_json::Value =
        serde_json::from_str(data).map_err(|e| format!("AI 流式响应解析失败：{e}"))?;
    let delta = state.feed(&value)?;
    if let Some(content) = delta.content {
        let _ = app.emit(
            "ai-stream",
            serde_json::json!({ "id": stream_id, "delta": content }),
        );
    }
    if let Some(reasoning) = delta.reasoning {
        let _ = app.emit(
            "ai-stream",
            serde_json::json!({ "id": stream_id, "reasoning": reasoning }),
        );
    }
    Ok(true)
}

async fn stream_chat_completion(
    app: &tauri::AppHandle,
    stream_id: &str,
    settings: &AiSettings,
    messages: &[ChatMessage],
    tools: Option<&serde_json::Value>,
) -> Result<(AiToolResponse, bool), (String, bool)> {
    let url = ai::stream_endpoint(settings.protocol, &settings.base_url, &settings.model);
    let body = ai::build_stream_body(settings.protocol, build_ai_body(settings, messages, tools));
    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(120))
        .build()
        .map_err(|e| (e.to_string(), false))?;
    let request = apply_ai_auth(
        client.post(&url).json(&body),
        settings.protocol,
        settings.key.as_deref(),
    );
    let mut resp = request
        .send()
        .await
        .map_err(|e| (format!("请求失败：{e}"), false))?;
    let status = resp.status();
    if !status.is_success() {
        let text = resp.text().await.map_err(|e| (e.to_string(), false))?;
        let can_fallback =
            matches!(status.as_u16(), 400 | 404 | 405 | 415 | 422 | 501);
        return Err((format!("AI 接口错误 {status}：{text}"), can_fallback));
    }
    let is_json = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .map(|value| value.contains("application/json"))
        .unwrap_or(false);
    if is_json {
        let text = resp.text().await.map_err(|e| (e.to_string(), false))?;
        let value: serde_json::Value =
            serde_json::from_str(&text).map_err(|e| (e.to_string(), false))?;
        return ai::parse_response(settings.protocol, &value)
            .map(|result| (result, true))
            .map_err(|e| (e, false));
    }
    let mut state = ai::StreamState::new(settings.protocol);
    let mut buffer: Vec<u8> = Vec::new();
    let mut saw_event = false;
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| (format!("请求失败：{e}"), false))?
    {
        buffer.extend_from_slice(&chunk);
        while let Some(pos) = buffer.iter().position(|&byte| byte == b'\n') {
            let line: Vec<u8> = buffer.drain(..=pos).collect();
            let line = String::from_utf8_lossy(&line);
            match process_sse_line(&line, &mut state, app, stream_id) {
                Ok(event) => saw_event |= event,
                Err(message) => return Err((message, !saw_event)),
            }
        }
    }
    if !buffer.is_empty() {
        let line = String::from_utf8_lossy(&buffer);
        match process_sse_line(&line, &mut state, app, stream_id) {
            Ok(event) => saw_event |= event,
            Err(message) => return Err((message, !saw_event)),
        }
    }
    if !saw_event {
        return Err(("AI 流式响应为空".to_string(), true));
    }
    Ok((state.finish(), false))
}

async fn chat_completion(
    app: Option<&tauri::AppHandle>,
    stream_id: Option<&str>,
    state: &State<'_, AppState>,
    messages: Vec<ChatMessage>,
    tools: Option<serde_json::Value>,
) -> Result<AiToolResponse, String> {
    let settings = load_ai_settings(state)?;
    if let (Some(app), Some(stream_id)) = (
        app.filter(|_| stream_id.map(|id| !id.is_empty()).unwrap_or(false)),
        stream_id,
    ) {
        match stream_chat_completion(app, stream_id, &settings, &messages, tools.as_ref()).await {
            Ok((result, _)) => return Ok(result),
            Err((_, true)) => {}
            Err((message, false)) => return Err(message),
        }
        // 部分兼容接口不支持流式，静默回退到普通请求。
    }
    let url = ai::request_endpoint(settings.protocol, &settings.base_url, &settings.model);
    let body = build_ai_body(&settings, &messages, tools.as_ref());
    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(120))
        .build()
        .map_err(|e| e.to_string())?;
    let request = apply_ai_auth(
        client.post(&url).json(&body),
        settings.protocol,
        settings.key.as_deref(),
    );
    let resp = request
        .send()
        .await
        .map_err(|e| format!("请求失败：{e}"))?;
    let status = resp.status();
    let text = resp.text().await.map_err(|e| e.to_string())?;
    if !status.is_success() {
        return Err(format!("AI 接口错误 {status}：{text}"));
    }
    let value: serde_json::Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    ai::parse_response(settings.protocol, &value)
}

#[tauri::command]
async fn ai_chat(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    messages: Vec<ChatMessage>,
    stream_id: Option<String>,
) -> Result<String, String> {
    let response = chat_completion(
        Some(&app),
        stream_id.as_deref(),
        &state,
        messages,
        None,
    )
    .await?;
    Ok(response.content)
}

#[tauri::command]
async fn ai_chat_tools(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    messages: Vec<ChatMessage>,
    tools: Option<serde_json::Value>,
    stream_id: Option<String>,
) -> Result<AiToolResponse, String> {
    chat_completion(
        Some(&app),
        stream_id.as_deref(),
        &state,
        messages,
        tools,
    )
    .await
}

#[tauri::command]
fn get_mcp_config(app: tauri::AppHandle) -> Result<mcp::McpConfig, String> {
    mcp::get_config(&app)
}

#[tauri::command]
fn set_mcp_enabled(app: tauri::AppHandle, enabled: bool) -> Result<mcp::McpConfig, String> {
    mcp::set_enabled(&app, enabled)
}

#[tauri::command]
fn set_mcp_write_enabled(app: tauri::AppHandle, enabled: bool) -> Result<mcp::McpConfig, String> {
    mcp::set_write_enabled(&app, enabled)
}

#[tauri::command]
fn regenerate_mcp_token(app: tauri::AppHandle) -> Result<mcp::McpConfig, String> {
    mcp::regenerate_token(&app)
}

#[tauri::command]
fn claim_mcp_write(state: State<AppState>, request_id: String) -> bool {
    mcp::claim_write(&state.mcp, &request_id)
}

#[tauri::command]
fn resolve_mcp_write(state: State<AppState>, request_id: String, result: serde_json::Value) {
    mcp::resolve_write(&state.mcp, &request_id, result);
}

pub fn run_mcp_bridge() -> i32 {
    mcp::run_bridge()
}

fn write_file_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| "文件路径无效".to_string())?;
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("note.md");
    let tmp = parent.join(format!(".{name}.notable.tmp"));
    std::fs::write(&tmp, bytes).map_err(|e| format!("写入文件失败：{e}"))?;
    if let Err(err) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("写入文件失败：{err}"));
    }
    Ok(())
}

#[tauri::command]
fn update_note(
    state: State<AppState>,
    id: i64,
    title: String,
    content: String,
) -> Result<(), String> {
    let conn = state.conn()?;
    if let Some(path) = db::note_external_path(&conn, id).map_err(|e| e.to_string())? {
        let path = Path::new(&path);
        let has_bom = std::fs::read(path)
            .map(|bytes| bytes.starts_with(&[0xEF, 0xBB, 0xBF]))
            .unwrap_or(false);
        let mut bytes = Vec::with_capacity(content.len() + usize::from(has_bom) * 3);
        if has_bom {
            bytes.extend_from_slice(&[0xEF, 0xBB, 0xBF]);
        }
        bytes.extend_from_slice(content.as_bytes());
        write_file_atomic(path, &bytes)?;
    }
    db::update_note(&conn, id, &title, &content).map_err(|e| e.to_string())
}

fn parse_external_md_arg(args: &[String], cwd: &Path) -> Option<String> {
    for arg in args {
        if arg.starts_with('-') {
            continue;
        }
        let lower = arg.to_ascii_lowercase();
        if lower.ends_with(".exe") {
            continue;
        }
        let path = Path::new(arg);
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase());
        if !matches!(ext.as_deref(), Some("md") | Some("markdown")) {
            continue;
        }
        let full = if path.is_absolute() {
            path.to_path_buf()
        } else {
            cwd.join(path)
        };
        if full.is_file() {
            return Some(full.to_string_lossy().to_string());
        }
    }
    None
}

#[tauri::command]
fn take_cli_open_file(state: State<AppState>) -> Option<String> {
    state
        .pending_cli_open
        .lock()
        .ok()
        .and_then(|mut pending| pending.take())
}

#[tauri::command]
fn open_external_md(state: State<AppState>, path: String) -> Result<db::Note, String> {
    let input = PathBuf::from(&path);
    if !input.is_file() {
        return Err("文件不存在".into());
    }
    let ext = input
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase());
    if !matches!(ext.as_deref(), Some("md") | Some("markdown")) {
        return Err("只支持打开 .md / .markdown 文件".into());
    }
    let canonical = std::fs::canonicalize(&input).map_err(|e| format!("打开文件失败：{e}"))?;
    let bytes = std::fs::read(&canonical).map_err(|e| format!("读取文件失败：{e}"))?;
    let content = String::from_utf8(bytes)
        .map_err(|_| "只支持 UTF-8 编码的 Markdown 文件".to_string())?
        .trim_start_matches('\u{feff}')
        .to_string();
    let title = canonical
        .file_stem()
        .and_then(|s| s.to_str())
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .unwrap_or("未命名笔记")
        .to_string();
    let conn = state.conn()?;
    let id = db::open_or_create_external_note(
        &conn,
        &title,
        &content,
        &canonical.to_string_lossy(),
    )
    .map_err(|e| e.to_string())?;
    db::get_note(&conn, id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "打开文件失败".to_string())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, args, cwd| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.set_focus();
            }
            if let Some(path) = parse_external_md_arg(&args, Path::new(&cwd)) {
                if let Some(state) = app.try_state::<AppState>() {
                    if let Ok(mut pending) = state.pending_cli_open.lock() {
                        *pending = Some(path);
                    }
                }
                let _ = app.emit("open-external-file", serde_json::json!({}));
            }
        }))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let app_dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
            std::fs::create_dir_all(&app_dir).map_err(|e| e.to_string())?;
            let install = install_dir()?;
            let mut location = read_data_location(&app_dir);
            let target_dir = if location == "install" {
                &install
            } else {
                &app_dir
            };
            let other_dir = if location == "install" {
                &app_dir
            } else {
                &install
            };
            let target_db = target_dir.join("notable.db");
            if !target_db.exists() {
                let other_db = other_dir.join("notable.db");
                if other_db.exists() {
                    let _ = std::fs::create_dir_all(target_dir);
                    if move_database_file(&other_db, &target_db).is_err() {
                        location = if location == "install" { "app" } else { "install" }.to_string();
                        let _ = write_data_location(&app_dir, &location);
                    }
                }
            }
            let target_db = if location == "install" {
                install.join("notable.db")
            } else {
                app_dir.join("notable.db")
            };
            let (conn, key, locked_msg, active_path) = match open_secure_database(&target_db) {
                Ok((conn, key)) => (conn, key, None, target_db.clone()),
                Err(err) if err.starts_with(DB_LOCKED_PREFIX) => (
                    Connection::open_in_memory().map_err(|e| e.to_string())?,
                    String::new(),
                    Some(err),
                    target_db.clone(),
                ),
                Err(err) if location == "install" => {
                    let fallback = app_dir.join("notable.db");
                    match open_secure_database(&fallback) {
                        Ok((conn, key)) => {
                            let _ = write_data_location(&app_dir, "app");
                            (conn, key, None, fallback)
                        }
                        Err(e) if e.starts_with(DB_LOCKED_PREFIX) => {
                            let _ = write_data_location(&app_dir, "app");
                            (
                                Connection::open_in_memory().map_err(|e| e.to_string())?,
                                String::new(),
                                Some(e),
                                fallback,
                            )
                        }
                        Err(e) => {
                            return Err(format!("打开安装目录数据库失败：{err}；回退失败：{e}").into())
                        }
                    }
                }
                Err(err) => return Err(err.into()),
            };
            if locked_msg.is_none() {
                db::cleanup_external_notes(&conn).map_err(|e| e.to_string())?;
            }
            let initial_args: Vec<String> = std::env::args().collect();
            let initial_cwd = std::env::current_dir().unwrap_or_default();
            let pending_cli_open = parse_external_md_arg(&initial_args, &initial_cwd);
            let locked = locked_msg.is_some();
            app.manage(AppState {
                db: Mutex::new(conn),
                mcp: mcp::McpState::new(),
                pending_cli_open: Mutex::new(pending_cli_open),
                db_locked: Mutex::new(locked_msg),
                db_key: Mutex::new(key),
                db_path: Mutex::new(active_path),
                cloud_sync_busy: std::sync::atomic::AtomicBool::new(false),
            });
            if !locked {
                if let Err(err) = mcp::init_from_settings(app.handle()) {
                    eprintln!("MCP 初始化失败：{err}");
                }
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            list_tree,
            list_tree_for_ai,
            get_note,
            get_note_for_ai,
            set_note_ai_visibility,
            create_note,
            create_board_note,
            update_note,
            rename_note,
            move_note,
            delete_note,
            list_trash,
            restore_note,
            delete_forever,
            empty_trash,
            search_notes,
            search_notes_for_ai,
            retrieve_notes,
            retrieve_notes_for_ai,
            backlinks,
            backlinks_for_ai,
            list_boards,
            create_board,
            rename_board,
            delete_board,
            board_data,
            board_data_for_ai,
            create_column,
            rename_column,
            delete_column,
            create_card,
            move_card,
            delete_card,
            get_ai_config,
            save_ai_config,
            save_api_key,
            get_search_config,
            save_search_config,
            save_search_api_key,
            get_data_location,
            set_data_location,
            unlock_database,
            get_database_recovery_key,
            cloud::cloud_status,
            cloud::cloud_register,
            cloud::cloud_login,
            cloud::cloud_logout,
            cloud::cloud_get_token,
            cloud::cloud_get_backup_key,
            cloud::cloud_import_backup_key,
            cloud::cloud_list_snapshots,
            cloud::cloud_delete_snapshot,
            cloud::cloud_sync,
            cloud::get_ai_quota,
            export_markdown,
            preview_import_package,
            apply_import_package,
            import_markdown,
            open_external,
            open_data_dir,
            take_cli_open_file,
            open_external_md,
            ai_chat,
            ai_chat_tools,
            graph_data,
            graph_data_for_ai,
            list_chat_sessions,
            create_chat_session,
            rename_chat_session,
            delete_chat_session,
            list_chat_messages,
            add_chat_message,
            truncate_chat_messages,
            truncate_study_messages,
            list_study_sessions,
            create_study_session,
            rename_study_session,
            delete_study_session,
            set_study_root_note,
            list_study_messages,
            add_study_message,
            study_notes_context,
            web_search,
            image_search,
            get_mcp_config,
            set_mcp_enabled,
            set_mcp_write_enabled,
            regenerate_mcp_token,
            claim_mcp_write,
            resolve_mcp_write
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::Connection;

    #[test]
    fn normalize_base_url_trims_slashes_and_endpoint_suffix() {
        assert_eq!(
            ai::normalize_base_url("  https://api.deepseek.com/v1/  "),
            "https://api.deepseek.com/v1"
        );
        assert_eq!(
            ai::normalize_base_url("https://api.deepseek.com/v1/chat/completions"),
            "https://api.deepseek.com/v1"
        );
        assert_eq!(
            ai::normalize_base_url("https://api.deepseek.com/v1/chat/completions/"),
            "https://api.deepseek.com/v1"
        );
        assert_eq!(
            ai::normalize_base_url("https://api.anthropic.com/v1/messages/"),
            "https://api.anthropic.com/v1"
        );
        assert_eq!(
            ai::normalize_base_url("https://api.deepseek.com/v1///"),
            "https://api.deepseek.com/v1"
        );
        assert_eq!(ai::normalize_base_url(""), "");
    }

    #[test]
    fn ai_settings_use_defaults_for_missing_or_blank_values() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("CREATE TABLE settings(key TEXT PRIMARY KEY, value TEXT NOT NULL);")
            .unwrap();
        assert_eq!(
            ai_setting(&conn, "ai_base_url", DEFAULT_AI_BASE),
            DEFAULT_AI_BASE
        );
        db::set_setting(&conn, "ai_base_url", "   ").unwrap();
        assert_eq!(
            ai_setting(&conn, "ai_base_url", DEFAULT_AI_BASE),
            DEFAULT_AI_BASE
        );
        db::set_setting(&conn, "ai_base_url", " https://example.com/v1/ ").unwrap();
        assert_eq!(
            ai_setting(&conn, "ai_base_url", DEFAULT_AI_BASE),
            " https://example.com/v1/ "
        );
        db::set_setting(&conn, "ai_model", "my-model").unwrap();
        db::set_setting(&conn, "ai_provider", " anthropic ").unwrap();
        let (provider, base, model) = ai_defaults(&conn);
        assert_eq!(provider, "anthropic");
        assert_eq!(base, "https://example.com/v1");
        assert_eq!(model, "my-model");
    }

    #[test]
    fn ai_defaults_falls_back_when_settings_missing() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("CREATE TABLE settings(key TEXT PRIMARY KEY, value TEXT NOT NULL);")
            .unwrap();
        let (provider, base, model) = ai_defaults(&conn);
        assert_eq!(provider, DEFAULT_AI_PROVIDER);
        assert_eq!(base, DEFAULT_AI_BASE);
        assert_eq!(model, DEFAULT_AI_MODEL);
        db::set_setting(&conn, "ai_model", "  ").unwrap();
        assert_eq!(ai_defaults(&conn).2, DEFAULT_AI_MODEL);
    }

    #[test]
    fn url_encode_encodes_spaces_and_unicode() {
        assert_eq!(url_encode("a b"), "a%20b");
        assert_eq!(url_encode("Rust+所有权"), "Rust%2B%E6%89%80%E6%9C%89%E6%9D%83");
    }

    #[test]
    fn parse_bing_rss_extracts_cleaned_items() {
        let xml = r#"<rss><channel><item>
          <title><![CDATA[Rust 所有权 &amp; 借用]]></title>
          <link>https://example.com/rust?x=1&amp;y=2</link>
          <description>&lt;p&gt;Rust &amp; 内存安全&lt;/p&gt;</description>
        </item><item>
          <title>Second</title>
          <link>https://example.com/2</link>
          <description>desc</description>
        </item></channel></rss>"#;
        let items = parse_bing_rss(xml);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].0, "Rust 所有权 & 借用");
        assert_eq!(items[0].1, "https://example.com/rust?x=1&y=2");
        assert_eq!(items[0].2, "Rust & 内存安全");
        assert_eq!(items[1].0, "Second");
    }

    #[test]
    fn parse_bing_images_extracts_iusc_json() {
        let html = r#"<a class="iusc" m="{&quot;murl&quot;:&quot;https://img.example.com/a.jpg&quot;,&quot;turl&quot;:&quot;https://ts4.mm.bing.net/a?x=1&amp;y=2&quot;,&quot;t&quot;:&quot;示例图片&quot;}"></a><a class="iusc" m="{&quot;murl&quot;:&quot;https://img.example.com/b.png&quot;,&quot;turl&quot;:&quot;&quot;,&quot;t&quot;:&quot;第二张&quot;}"></a>"#;
        let images = parse_bing_images(html, 8);
        assert_eq!(images.len(), 2);
        assert_eq!(images[0].url, "https://img.example.com/a.jpg");
        assert_eq!(images[0].thumbnail, "https://ts4.mm.bing.net/a?x=1&y=2");
        assert_eq!(images[0].title, "示例图片");
        assert_eq!(images[1].url, "https://img.example.com/b.png");
    }

    #[test]
    fn html_to_text_drops_scripts_styles_and_head() {
        let html = "<html><head><title>t</title></head><body><style>x{}</style><script>bad()</script><h1>标题</h1><p>Hello &amp; 世界</p></body></html>";
        assert_eq!(html_to_text(html), "标题 Hello & 世界");
        assert_eq!(html_to_text("<header>保留</header>"), "保留");
    }

    #[test]
    fn decode_entities_handles_named_numeric_unknown_and_incomplete() {
        assert_eq!(
            decode_entities("&lt;a&gt; &amp; &quot;b&quot; &apos;c&apos; &nbsp;"),
            "<a> & \"b\" 'c'  "
        );
        assert_eq!(decode_entities("&#65;&#x42;&#X43;"), "ABC");
        assert_eq!(decode_entities("&#xZZ;&#999999999;&unknown;"), "&#xZZ;&#999999999;&unknown;");
        assert_eq!(decode_entities("unterminated &amp"), "unterminated &amp");
        assert_eq!(decode_entities("中文&#x4E2D;文"), "中文中文");
        assert_eq!(decode_entities(""), "");
    }

    #[test]
    fn truncate_chars_respects_char_boundaries() {
        assert_eq!(truncate_chars("abc", 3), "abc");
        assert_eq!(truncate_chars("abcd", 3), "abc…");
        assert_eq!(truncate_chars("你好世界", 2), "你好…");
        assert_eq!(truncate_chars("", 4), "");
        assert_eq!(truncate_chars("abc", 0), "…");
    }

    #[test]
    fn clean_text_and_strip_tag_blocks_edge_cases() {
        assert_eq!(clean_text("<p>Hello <b>World</b></p>"), "Hello World");
        assert_eq!(clean_text("  a   b  &amp;  c "), "a b & c");
        assert_eq!(clean_text("open<tag never closed"), "open");
        let nested = "<script>a<script>b</script>ok".to_string();
        let stripped = strip_tag_blocks(nested, "script");
        assert_eq!(stripped.trim(), "ok");
        let unclosed = "<style>hidden".to_string();
        assert_eq!(strip_tag_blocks(unclosed, "style"), "");
    }

    #[test]
    fn html_to_text_strips_noscript_svg_and_decodes_entities() {
        let html = "<header>保</header><noscript>no</noscript><svg><text>vec</text></svg><p>A &lt; B</p>";
        assert_eq!(html_to_text(html), "保 A < B");
    }

    #[test]
    fn extract_xml_tag_handles_cdata_missing_and_whitespace() {
        assert_eq!(extract_xml_tag("<item><title><![CDATA[hello]]></title></item>", "title").as_deref(), Some("hello"));
        assert_eq!(extract_xml_tag("<item><title> t </title></item>", "title").as_deref(), Some("t"));
        assert_eq!(extract_xml_tag("<item><title>unclosed</title></item>", "link"), None);
        assert_eq!(extract_xml_tag("<item><title>no close", "title"), None);
    }

    #[test]
    fn parse_bing_rss_filters_links_and_limits_five_items() {
        let mut xml = String::from("<rss><channel>");
        for i in 0..8 {
            xml.push_str(&format!(
                "<item><title>T{}</title><link>ftp://bad{}</link><description>D</description></item>",
                i, i
            ));
        }
        for i in 0..8 {
            xml.push_str(&format!(
                "<item><title>Good{}</title><link>https://example.com/{}</link><description>desc{}</description></item>",
                i, i, i
            ));
        }
        xml.push_str("</channel></rss>");
        let items = parse_bing_rss(&xml);
        assert_eq!(items.len(), 5);
        assert_eq!(items[0].1, "https://example.com/0");
        assert_eq!(parse_bing_rss("no items"), Vec::new());
        assert_eq!(parse_bing_rss("<item><title>x</title>"), Vec::new());
    }

    #[test]
    fn parse_bing_images_skips_bad_entries_and_respects_limit() {
        let html = r#"<a m="{&quot;murl&quot;:&quot;ftp://bad&quot;,&quot;turl&quot;:&quot;x&quot;,&quot;t&quot;:&quot;bad&quot;}"></a>
<a m="not-json"></a>
<a m="{&quot;murl&quot;:&quot; https://img.test/1.jpg &quot;,&quot;turl&quot;:&quot;/rel.jpg&quot;,&quot;t&quot;:&quot; one &quot;}"></a>
<a m="{&quot;murl&quot;:&quot;https://img.test/2.jpg&quot;,&quot;turl&quot;:&quot;https://img.test/t2.jpg&quot;}"></a>"#;
        let images = parse_bing_images(html, 1);
        assert_eq!(images.len(), 1);
        assert_eq!(images[0].url, "https://img.test/1.jpg");
        assert_eq!(images[0].thumbnail, "");
        assert_eq!(images[0].title, "one");
        let all = parse_bing_images(html, 8);
        assert_eq!(all.len(), 2);
        assert_eq!(all[1].url, "https://img.test/2.jpg");
        assert_eq!(all[1].title, "");
        assert_eq!(parse_bing_images("", 8).len(), 0);
    }

    #[test]
    fn external_url_guard_only_allows_http_and_https() {
        assert!(is_allowed_external_url("http://example.com"));
        assert!(is_allowed_external_url("  HTTPS://Example.com/a  "));
        assert!(!is_allowed_external_url("javascript:alert(1)"));
        assert!(!is_allowed_external_url("file:///C:/secret"));
        assert!(!is_allowed_external_url("mailto:a@b.com"));
        assert!(!is_allowed_external_url(""));
        assert!(!is_allowed_external_url("ftp://example.com"));
    }

    #[test]
    fn parse_tool_response_extracts_content_calls_and_defaults() {
        let v = serde_json::json!({
            "choices": [{
                "message": {
                    "content": "hi",
                    "tool_calls": [
                        {"id": "c1", "function": {"name": "list_notes", "arguments": "{}"}},
                        {"function": {"name": "", "arguments": "{}"}},
                        {"function": {"name": "read_note"}}
                    ]
                }
            }]
        });
        let parsed = ai::parse_openai_response(&v).unwrap();
        assert_eq!(parsed.content, "hi");
        assert_eq!(parsed.tool_calls.len(), 2);
        assert_eq!(parsed.tool_calls[0].id, "c1");
        assert_eq!(parsed.tool_calls[0].name, "list_notes");
        assert_eq!(parsed.tool_calls[0].arguments, "{}");
        assert_eq!(parsed.tool_calls[1].id, "call_2");
        assert_eq!(parsed.tool_calls[1].name, "read_note");
        assert_eq!(parsed.tool_calls[1].arguments, "{}");

        let no_content = serde_json::json!({"choices":[{"message":{}}]});
        let parsed = ai::parse_openai_response(&no_content).unwrap();
        assert_eq!(parsed.content, "");
        assert!(parsed.tool_calls.is_empty());
        assert!(ai::parse_openai_response(&serde_json::json!({"choices": []})).is_err());
        assert!(ai::parse_openai_response(&serde_json::json!({})).is_err());

        let object_args = serde_json::json!({
            "choices": [{"message": {"tool_calls": [
                {"id": "o1", "function": {"name": "create_note", "arguments": {"title": "x"}}},
                {"id": "o2", "function": {"name": "list_notes", "arguments": null}}
            ]}}]
        });
        let parsed = ai::parse_openai_response(&object_args).unwrap();
        assert_eq!(parsed.tool_calls[0].arguments, "{\"title\":\"x\"}");
        assert_eq!(parsed.tool_calls[1].arguments, "{}");
    }

    #[test]
    fn data_location_normalize_and_pref_roundtrip() {
        assert_eq!(normalize_data_location("app").unwrap(), "app");
        assert_eq!(normalize_data_location(" install ").unwrap(), "install");
        assert!(normalize_data_location("other").is_err());
        let dir = std::env::temp_dir().join(format!(
            "notable_loc_test_{}_{}",
            std::process::id(),
            db::now_ms()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(read_data_location(&dir), "app");
        write_data_location(&dir, "install").unwrap();
        assert_eq!(read_data_location(&dir), "install");
        write_data_location(&dir, "app").unwrap();
        assert_eq!(read_data_location(&dir), "app");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn move_database_file_moves_sidecars_and_refuses_overwrite() {
        let root = std::env::temp_dir().join(format!(
            "notable_move_test_{}_{}",
            std::process::id(),
            db::now_ms()
        ));
        let source_dir = root.join("source");
        let target_dir = root.join("target");
        std::fs::create_dir_all(&source_dir).unwrap();
        std::fs::create_dir_all(&target_dir).unwrap();
        let source = source_dir.join("notable.db");
        let target = target_dir.join("notable.db");
        std::fs::write(&source, b"db-content").unwrap();
        std::fs::write(db_sidecar_path(&source, "-wal"), b"wal").unwrap();
        std::fs::write(db_sidecar_path(&source, "-shm"), b"shm").unwrap();
        move_database_file(&source, &target).unwrap();
        assert!(!source.exists());
        assert_eq!(std::fs::read(&target).unwrap(), b"db-content");
        assert!(!db_sidecar_path(&source, "-wal").exists());
        assert!(!db_sidecar_path(&source, "-shm").exists());

        std::fs::write(&source, b"new-content").unwrap();
        assert!(move_database_file(&source, &target).is_err());
        assert_eq!(std::fs::read(&source).unwrap(), b"new-content");
        assert_eq!(std::fs::read(&target).unwrap(), b"db-content");

        // 源和目标相同或源不存在时安全返回
        move_database_file(&target, &target).unwrap();
        move_database_file(&source_dir.join("missing.db"), &target_dir.join("x.db")).unwrap();
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn data_location_info_reports_current_path() {
        let app = Path::new("C:\\app-data");
        let install = Path::new("C:\\install");
        let info = data_location_info(app, install, "install");
        assert_eq!(info.location, "install");
        assert_eq!(info.path, "C:\\install");
        assert_eq!(info.app_dir, "C:\\app-data");
        assert_eq!(info.install_dir, "C:\\install");
        let info = data_location_info(app, install, "app");
        assert_eq!(info.path, "C:\\app-data");
    }

    #[test]
    fn parse_exa_results_maps_text_summary_highlights_and_skips_invalid_urls() {
        let payload = serde_json::json!({
            "results": [
                {"title": "A", "url": "https://a.test", "text": "hello"},
                {"title": "  ", "url": "https://b.test", "summary": "sum"},
                {"url": "ftp://bad.test", "text": "skip"},
                {"url": "https://c.test", "highlights": ["h1", "h2"]},
                {"url": "https://d.test", "text": "d"}
            ]
        });
        let results = parse_exa_results(&payload);
        assert_eq!(results.len(), 4);
        assert_eq!(results[0].title, "A");
        assert_eq!(results[0].url, "https://a.test");
        assert_eq!(results[0].content, "hello");
        assert_eq!(results[1].title, "https://b.test");
        assert_eq!(results[1].snippet, "sum");
        assert_eq!(results[2].snippet, "h1\nh2");
        assert_eq!(results[3].url, "https://d.test");
        assert!(parse_exa_results(&serde_json::json!({})).is_empty());
    }

    #[test]
    fn search_providers_normalize_and_parse_common_result_shapes() {
        for provider in ["bing", "exa", "tavily", "brave", "serper", "searxng"] {
            assert_eq!(normalize_search_provider(provider).unwrap(), provider);
        }
        assert_eq!(normalize_search_provider(" BRAVE ").unwrap(), "brave");
        assert!(normalize_search_provider("unknown").is_err());
        assert!(!search_key_required("bing"));
        assert!(!search_key_required("searxng"));
        assert!(search_key_required("tavily"));
        assert!(search_key_required("serper"));

        let brave = serde_json::json!({
            "web": { "results": [
                {"title": "Brave", "url": "https://brave.test", "description": "desc"},
                {"title": "Bad", "url": "ftp://bad.test", "description": "skip"}
            ]}
        });
        let results = parse_text_results(&brave, &["web", "results"], "url", "title", &["description"]);
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].url, "https://brave.test");
        assert_eq!(results[0].snippet, "desc");
        assert_eq!(results[0].content, "desc");

        let serper = serde_json::json!({
            "organic": [{"title": "Serper", "link": "https://serper.test", "snippet": "snip"}]
        });
        let results = parse_text_results(&serper, &["organic"], "link", "title", &["snippet"]);
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].url, "https://serper.test");

        let searxng = serde_json::json!({
            "results": [{"title": "", "url": "https://searx.test", "content": "searx content"}]
        });
        let results = parse_text_results(&searxng, &["results"], "url", "title", &["content"]);
        assert_eq!(results[0].title, "https://searx.test");
        assert_eq!(results[0].content, "searx content");
        assert!(parse_text_results(&serde_json::json!({}), &["results"], "url", "title", &["content"]).is_empty());
    }

    #[test]
    fn external_markdown_import_reads_files_and_rejects_bad_extensions() {
        let root = std::env::temp_dir().join(format!(
            "notable_md_test_{}_{}",
            std::process::id(),
            db::now_ms()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let md = root.join("父笔记.md");
        std::fs::write(&md, "父内容").unwrap();
        let parsed = collect_markdown_notes(&[md.to_string_lossy().to_string()]).unwrap();
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].0, "父笔记");
        assert_eq!(parsed[0].1, "父内容");
        assert!(collect_markdown_notes(&[]).is_err());
        let bad = root.join("bad.txt");
        std::fs::write(&bad, "x").unwrap();
        assert!(collect_markdown_notes(&[bad.to_string_lossy().to_string()]).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn external_md_cli_argument_and_atomic_write_work() {
        let root = std::env::temp_dir().join(format!(
            "notable_cli_test_{}_{}",
            std::process::id(),
            db::now_ms()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let md = root.join("临时.md");
        std::fs::write(&md, "旧内容").unwrap();
        let args = vec![
            "Notable.exe".to_string(),
            "--unused".to_string(),
            "临时.md".to_string(),
        ];
        let parsed = parse_external_md_arg(&args, &root).unwrap();
        assert!(Path::new(&parsed).ends_with("临时.md"));
        let txt = root.join("not-md.txt");
        std::fs::write(&txt, "x").unwrap();
        assert!(parse_external_md_arg(
            &["Notable.exe".to_string(), "not-md.txt".to_string()],
            &root
        )
        .is_none());
        assert!(parse_external_md_arg(
            &["Notable.exe".to_string(), "missing.md".to_string()],
            &root
        )
        .is_none());
        write_file_atomic(&md, "新内容".as_bytes()).unwrap();
        assert_eq!(std::fs::read_to_string(&md).unwrap(), "新内容");
        let _ = std::fs::remove_dir_all(&root);
    }
}
