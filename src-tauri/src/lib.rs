// MSVC 链接器会输出“正在创建库 .dll.lib / .exp”，这是 cdylib 的正常产物，不是错误。
#![allow(linker_messages)]
mod db;

use rusqlite::Connection;
use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;
use tauri::{Emitter, Manager, State};
use tauri_plugin_opener::OpenerExt;

pub struct AppState {
    pub db: Mutex<Connection>,
}

#[derive(serde::Serialize, Clone)]
struct AiConfig {
    base_url: String,
    model: String,
    has_key: bool,
}

#[derive(serde::Serialize, Clone)]
struct DataLocationInfo {
    location: String,
    path: String,
    app_dir: String,
    install_dir: String,
}

#[derive(serde::Deserialize, serde::Serialize, Clone)]
struct ChatMessage {
    role: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    content: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tool_calls: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tool_call_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    name: Option<String>,
}

#[derive(serde::Serialize)]
struct AiToolCall {
    id: String,
    name: String,
    arguments: String,
}

#[derive(serde::Serialize)]
struct AiToolResponse {
    content: String,
    tool_calls: Vec<AiToolCall>,
}

const KEY_SERVICE: &str = "notable";
const KEY_USER: &str = "ai_api_key";
const EXA_KEY_USER: &str = "exa_api_key";
const DEFAULT_AI_BASE: &str = "https://api.deepseek.com/v1";
const DEFAULT_AI_MODEL: &str = "deepseek-chat";

fn normalize_base_url(url: &str) -> String {
    let url = url.trim().trim_end_matches('/');
    url.strip_suffix("/chat/completions")
        .unwrap_or(url)
        .to_string()
}

fn ai_setting(conn: &Connection, key: &str, default: &str) -> String {
    db::get_setting(conn, key)
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| default.to_string())
}

fn ai_defaults(conn: &Connection) -> (String, String) {
    (
        normalize_base_url(&ai_setting(conn, "ai_base_url", DEFAULT_AI_BASE)),
        ai_setting(conn, "ai_model", DEFAULT_AI_MODEL),
    )
}

fn key_entry_for(user: &str) -> Result<keyring::Entry, String> {
    keyring::Entry::new(KEY_SERVICE, user).map_err(|e| e.to_string())
}

fn key_entry() -> Result<keyring::Entry, String> {
    key_entry_for(KEY_USER)
}

fn exa_key_entry() -> Result<keyring::Entry, String> {
    key_entry_for(EXA_KEY_USER)
}

// 统一处理数据库加锁和 rusqlite 错误转换，各 command 只声明参数与调用。
macro_rules! cmd {
    ($name:ident($($arg:ident: $ty:ty),*) -> $ret:ty => |$conn:ident| $body:expr) => {
        #[tauri::command]
        fn $name(state: State<AppState>, $($arg: $ty),*) -> Result<$ret, String> {
            let $conn = state.db.lock().map_err(|e| e.to_string())?;
            $body.map_err(|e| e.to_string())
        }
    };
}

cmd!(list_tree() -> Vec<db::NoteMeta> => |conn| db::list_tree(&conn));
cmd!(get_note(id: i64) -> Option<db::Note> => |conn| db::get_note(&conn, id));
cmd!(create_note(parent_id: Option<i64>, title: String, content: String) -> i64 => |conn|
    db::create_note(&conn, parent_id, &title, &content));
cmd!(create_board_note(column_id: i64) -> i64 => |conn| db::create_board_note(&conn, column_id));
cmd!(update_note(id: i64, title: String, content: String) -> () => |conn| db::update_note(&conn, id, &title, &content));
cmd!(rename_note(id: i64, title: String) -> () => |conn| db::rename_note(&conn, id, &title));
cmd!(move_note(id: i64, parent_id: Option<i64>) -> () => |conn| db::move_note(&conn, id, parent_id));
cmd!(delete_note(id: i64) -> () => |conn| db::delete_note(&conn, id));
cmd!(list_trash() -> Vec<db::NoteMeta> => |conn| db::list_trash(&conn));
cmd!(restore_note(id: i64) -> () => |conn| db::restore_note(&conn, id));
cmd!(delete_forever(id: i64) -> () => |conn| db::delete_forever(&conn, id));
cmd!(empty_trash() -> () => |conn| db::empty_trash(&conn));
cmd!(search_notes(q: String) -> Vec<db::SearchHit> => |conn| db::search(&conn, &q));
cmd!(retrieve_notes(terms: Vec<String>) -> Vec<db::Hit> => |conn| db::retrieve(&conn, &terms, 6));
cmd!(backlinks(id: i64) -> Vec<db::NoteMeta> => |conn| db::backlinks(&conn, id));

cmd!(list_boards() -> Vec<db::Board> => |conn| db::list_boards(&conn));
cmd!(create_board(name: String) -> i64 => |conn| db::create_board(&conn, &name));
cmd!(rename_board(id: i64, name: String) -> () => |conn| db::rename_board(&conn, id, &name));
cmd!(delete_board(id: i64) -> () => |conn| db::delete_board(&conn, id));
cmd!(board_data(board_id: i64) -> db::BoardData => |conn| db::board_data(&conn, board_id));
cmd!(create_column(board_id: i64, name: String) -> i64 => |conn| db::create_column(&conn, board_id, &name));
cmd!(rename_column(id: i64, name: String) -> () => |conn| db::rename_column(&conn, id, &name));
cmd!(delete_column(id: i64) -> () => |conn| db::delete_column(&conn, id));
cmd!(create_card(column_id: i64, note_id: i64) -> i64 => |conn| db::create_card(&conn, column_id, note_id));
cmd!(move_card(card_id: i64, column_id: i64, before_card_id: Option<i64>) -> () => |conn|
    db::move_card(&conn, card_id, column_id, before_card_id));
cmd!(delete_card(id: i64) -> () => |conn| db::delete_card(&conn, id));

cmd!(graph_data() -> db::GraphData => |conn| db::graph_data(&conn));
cmd!(list_chat_sessions() -> Vec<db::ChatSession> => |conn| db::list_chat_sessions(&conn));
cmd!(create_chat_session(title: String) -> i64 => |conn| db::create_chat_session(&conn, &title));
cmd!(rename_chat_session(id: i64, title: String) -> () => |conn| db::rename_chat_session(&conn, id, &title));
cmd!(delete_chat_session(id: i64) -> () => |conn| db::delete_chat_session(&conn, id));
cmd!(list_chat_messages(session_id: i64) -> Vec<db::StoredMessage> => |conn| db::list_chat_messages(&conn, session_id));
cmd!(add_chat_message(session_id: i64, role: String, content: String, sources: Option<serde_json::Value>) -> i64 => |conn| {
    let sources = sources.unwrap_or_else(|| serde_json::json!([])).to_string();
    db::add_chat_message(&conn, session_id, &role, &content, &sources)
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
cmd!(add_study_message(session_id: i64, role: String, content: String, sources: Option<serde_json::Value>) -> i64 => |conn| {
    let sources = sources.unwrap_or_else(|| serde_json::json!([])).to_string();
    db::add_study_message(&conn, session_id, &role, &content, &sources)
});
cmd!(study_notes_context(root_note_id: i64) -> String => |conn| db::study_notes_context(&conn, root_note_id));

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

#[tauri::command]
async fn web_search(state: State<'_, AppState>, query: String) -> Result<Vec<WebSource>, String> {
    let query = query.trim();
    if query.is_empty() {
        return Ok(Vec::new());
    }
    let query = truncate_chars(query, 200);
    let exa_key = {
        let conn = state.db.lock().map_err(|e| e.to_string())?;
        if db::get_setting(&conn, "exa_search_enabled").as_deref() == Some("1") {
            exa_key_entry().ok().and_then(|e| e.get_password().ok())
        } else {
            None
        }
    };
    if let Some(key) = exa_key {
        if let Ok(client) = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(6))
            .timeout(Duration::from_secs(20))
            .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0 Safari/537.36")
            .build()
        {
            if let Ok(results) = exa_search(&client, &query, &key).await {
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
    let (base_url, model) = ai_defaults(&*state.db.lock().map_err(|e| e.to_string())?);
    let has_key = key_entry()
        .ok()
        .and_then(|e| e.get_password().ok())
        .is_some();
    Ok(AiConfig {
        base_url,
        model,
        has_key,
    })
}

#[tauri::command]
fn save_ai_config(state: State<AppState>, base_url: String, model: String) -> Result<(), String> {
    let base_url = normalize_base_url(&base_url);
    let model = model.trim().to_string();
    if base_url.is_empty() {
        return Err("接口地址不能为空".into());
    }
    if model.is_empty() {
        return Err("模型不能为空".into());
    }
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    db::set_setting(&conn, "ai_base_url", &base_url).map_err(|e| e.to_string())?;
    db::set_setting(&conn, "ai_model", &model).map_err(|e| e.to_string())
}

#[tauri::command]
fn save_api_key(key: String) -> Result<(), String> {
    let entry = key_entry()?;
    if key.trim().is_empty() {
        let _ = entry.delete_credential();
    } else {
        entry.set_password(key.trim()).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[derive(serde::Serialize)]
struct SearchConfig {
    exa_enabled: bool,
    exa_has_key: bool,
}

#[tauri::command]
fn get_search_config(state: State<AppState>) -> Result<SearchConfig, String> {
    let exa_enabled = {
        let conn = state.db.lock().map_err(|e| e.to_string())?;
        db::get_setting(&conn, "exa_search_enabled").as_deref() == Some("1")
    };
    let exa_has_key = exa_key_entry()
        .ok()
        .and_then(|e| e.get_password().ok())
        .is_some();
    Ok(SearchConfig {
        exa_enabled,
        exa_has_key,
    })
}

#[tauri::command]
fn save_search_config(state: State<AppState>, exa_enabled: bool) -> Result<(), String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    db::set_setting(
        &conn,
        "exa_search_enabled",
        if exa_enabled { "1" } else { "0" },
    )
    .map_err(|e| e.to_string())
}

#[tauri::command]
fn save_exa_api_key(key: String) -> Result<(), String> {
    let entry = exa_key_entry()?;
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
        std::fs::copy(source, target).map_err(|e| format!("移动数据库失败：{e}"))?;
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
        let mut guard = state.db.lock().map_err(|e| e.to_string())?;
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
            match db::open(&source_db) {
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
        let new_conn = match db::open(&target_db) {
            Ok(conn) => conn,
            Err(err) => {
                if had_source && target_db.exists() && !source_db.exists() {
                    let _ = move_database_file(&target_db, &source_db);
                }
                match db::open(&source_db) {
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
            let restored = db::open(&source_db).map_err(|e| e.to_string())?;
            *guard = restored;
            return Err(format!("保存存储位置设置失败：{err}"));
        }
        drop(guard);
    } else if target_location != current_location {
        write_data_location(&app_dir, &target_location)?;
    }
    Ok(data_location_info(&app_dir, &install, &target_location))
}

#[derive(serde::Serialize)]
struct ExportResult {
    count: usize,
    tree_count: usize,
    board_count: usize,
    directory: String,
}

fn sanitize_filename_with_fallback(title: &str, fallback: &str) -> String {
    let cleaned: String = title
        .chars()
        .filter(|c| !c.is_control() && !matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|'))
        .collect();
    let trimmed = cleaned.trim().trim_end_matches('.').trim();
    let mut base: String = if trimmed.is_empty() {
        fallback.to_string()
    } else {
        trimmed.chars().take(80).collect()
    };
    while base.ends_with('.') || base.ends_with(' ') {
        base.pop();
    }
    if base.is_empty() {
        base = fallback.to_string();
    }
    let upper = base.to_ascii_uppercase();
    let reserved = matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ((upper.starts_with("COM") || upper.starts_with("LPT"))
            && upper.len() == 4
            && upper.as_bytes()[3].is_ascii_digit());
    if reserved {
        base.push('_');
    }
    base
}

fn sanitize_markdown_filename(title: &str) -> String {
    sanitize_filename_with_fallback(title, "未命名笔记")
}

fn unique_export_base_with_fallback(
    dir: &Path,
    title: &str,
    fallback: &str,
    used: &mut HashSet<String>,
) -> String {
    let base = sanitize_filename_with_fallback(title, fallback);
    let mut n = 1;
    loop {
        let candidate = if n == 1 {
            base.clone()
        } else {
            format!("{base} ({n})")
        };
        let key = candidate.to_lowercase();
        if !used.contains(&key)
            && !dir.join(format!("{candidate}.md")).exists()
            && !dir.join(&candidate).exists()
        {
            used.insert(key);
            return candidate;
        }
        n += 1;
    }
}

fn unique_export_base(dir: &Path, title: &str, used: &mut HashSet<String>) -> String {
    unique_export_base_with_fallback(dir, title, "未命名笔记", used)
}

fn write_export_level(
    dir: &Path,
    parent: Option<i64>,
    notes_by_id: &HashMap<i64, db::ExportNote>,
    children: &HashMap<Option<i64>, Vec<i64>>,
    visited: &mut HashSet<i64>,
    done: &mut usize,
    total: usize,
    progress: &mut dyn FnMut(usize, usize),
) -> Result<usize, String> {
    let Some(ids) = children.get(&parent) else {
        return Ok(0);
    };
    let mut used = HashSet::new();
    let mut count = 0;
    for &id in ids {
        if !visited.insert(id) {
            continue;
        }
        let Some(note) = notes_by_id.get(&id) else {
            continue;
        };
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let base = unique_export_base(dir, &note.title, &mut used);
        std::fs::write(dir.join(format!("{base}.md")), &note.content)
            .map_err(|e| format!("写入 {} 失败：{e}", note.title))?;
        count += 1;
        *done += 1;
        progress(*done, total);
        if children
            .get(&Some(id))
            .map(|v| !v.is_empty())
            .unwrap_or(false)
        {
            let child_dir = dir.join(&base);
            std::fs::create_dir_all(&child_dir).map_err(|e| e.to_string())?;
            count += write_export_level(
                &child_dir,
                Some(id),
                notes_by_id,
                children,
                visited,
                done,
                total,
                progress,
            )?;
        }
    }
    Ok(count)
}

fn export_notes_markdown(
    conn: &Connection,
    destination: &Path,
    progress: &mut dyn FnMut(usize, usize),
) -> Result<ExportResult, String> {
    if !destination.is_dir() {
        return Err("导出目录不存在".into());
    }
    let notes = db::list_notes_for_export(conn).map_err(|e| e.to_string())?;
    let mut notes_by_id = HashMap::new();
    for note in notes {
        notes_by_id.insert(note.id, note);
    }
    let notes_dir = destination.join("笔记树");
    let boards_dir = destination.join("看板");
    std::fs::create_dir_all(&notes_dir).map_err(|e| e.to_string())?;

    let mut children: HashMap<Option<i64>, Vec<i64>> = HashMap::new();
    for (id, note) in &notes_by_id {
        if note.board_only {
            continue;
        }
        let parent = match note.parent_id {
            Some(pid)
                if pid != *id
                    && notes_by_id
                        .get(&pid)
                        .map(|p| !p.board_only)
                        .unwrap_or(false) =>
            {
                Some(pid)
            }
            _ => None,
        };
        children.entry(parent).or_default().push(*id);
    }
    for list in children.values_mut() {
        list.sort_by(|a, b| {
            let ta = notes_by_id.get(a).map(|n| n.title.as_str()).unwrap_or("");
            let tb = notes_by_id.get(b).map(|n| n.title.as_str()).unwrap_or("");
            ta.cmp(tb).then_with(|| a.cmp(b))
        });
    }
    let tree_count = notes_by_id.values().filter(|n| !n.board_only).count();
    let boards = db::list_boards(conn).map_err(|e| e.to_string())?;
    let mut board_plans = Vec::new();
    let mut board_count = 0;
    for board in &boards {
        let data = db::board_data(conn, board.id).map_err(|e| e.to_string())?;
        for column in &data.columns {
            let card_count = data
                .cards
                .iter()
                .filter(|c| c.column_id == column.id && notes_by_id.contains_key(&c.note_id))
                .count();
            board_count += card_count;
        }
        board_plans.push((board.id, data));
    }
    let total = tree_count + board_count;
    let mut done = 0;
    progress(0, total);

    let mut visited = HashSet::new();
    let tree_count = write_export_level(
        &notes_dir,
        None,
        &notes_by_id,
        &children,
        &mut visited,
        &mut done,
        total,
        progress,
    )?;

    let mut board_count = 0;
    if !boards.is_empty() {
        std::fs::create_dir_all(&boards_dir).map_err(|e| e.to_string())?;
        let mut board_used = HashSet::new();
        for (board_id, data) in board_plans {
            let board = boards
                .iter()
                .find(|b| b.id == board_id)
                .ok_or_else(|| "看板不存在".to_string())?;
            let board_base = unique_export_base_with_fallback(
                &boards_dir,
                &board.name,
                "未命名看板",
                &mut board_used,
            );
            let board_dir = boards_dir.join(&board_base);
            std::fs::create_dir_all(&board_dir).map_err(|e| e.to_string())?;
            let mut column_used = HashSet::new();
            for column in &data.columns {
                let column_base = unique_export_base_with_fallback(
                    &board_dir,
                    &column.name,
                    "未命名列",
                    &mut column_used,
                );
                let column_dir = board_dir.join(&column_base);
                std::fs::create_dir_all(&column_dir).map_err(|e| e.to_string())?;
                let mut card_used = HashSet::new();
                for card in data.cards.iter().filter(|c| c.column_id == column.id) {
                    let Some(note) = notes_by_id.get(&card.note_id) else {
                        continue;
                    };
                    let base = unique_export_base(&column_dir, &note.title, &mut card_used);
                    std::fs::write(column_dir.join(format!("{base}.md")), &note.content)
                        .map_err(|e| format!("写入 {} 失败：{e}", note.title))?;
                    board_count += 1;
                    done += 1;
                    progress(done, total);
                }
            }
        }
    }

    Ok(ExportResult {
        count: tree_count + board_count,
        tree_count,
        board_count,
        directory: destination.to_string_lossy().to_string(),
    })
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
fn export_markdown(
    app: tauri::AppHandle,
    state: State<AppState>,
    destination: String,
) -> Result<ExportResult, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    export_notes_markdown(
        &conn,
        &PathBuf::from(destination),
        &mut |done, total| {
            let _ = app.emit(
                "export-progress",
                serde_json::json!({ "done": done, "total": total }),
            );
        },
    )
}

#[tauri::command]
fn import_markdown(state: State<AppState>, paths: Vec<String>) -> Result<usize, String> {
    let notes = collect_markdown_notes(&paths)?;
    let conn = state.db.lock().map_err(|e| e.to_string())?;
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

async fn chat_completion(
    state: &State<'_, AppState>,
    messages: Vec<ChatMessage>,
    tools: Option<serde_json::Value>,
) -> Result<serde_json::Value, String> {
    let (base_url, model) = {
        let conn = state.db.lock().map_err(|e| e.to_string())?;
        ai_defaults(&conn)
    };
    let key = key_entry()?
        .get_password()
        .map_err(|_| "未配置 AI API Key，请点左下角「设置」填写。".to_string())?;
    let mut body = serde_json::json!({ "model": model, "messages": messages, "temperature": 0.3 });
    if let Some(tools) = tools {
        if tools.as_array().map(|a| !a.is_empty()).unwrap_or(false) {
            body["tools"] = tools;
            body["tool_choice"] = serde_json::json!("auto");
        }
    }
    let resp = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(60))
        .build()
        .map_err(|e| e.to_string())?
        .post(format!("{base_url}/chat/completions"))
        .bearer_auth(key)
        .json(&body)
        .send()
        .await
        .map_err(|e| format!("请求失败：{e}"))?;
    let status = resp.status();
    let text = resp.text().await.map_err(|e| e.to_string())?;
    if !status.is_success() {
        return Err(format!("AI 接口错误 {status}：{text}"));
    }
    serde_json::from_str(&text).map_err(|e| e.to_string())
}

#[tauri::command]
async fn ai_chat(state: State<'_, AppState>, messages: Vec<ChatMessage>) -> Result<String, String> {
    let v = chat_completion(&state, messages, None).await?;
    v["choices"][0]["message"]["content"]
        .as_str()
        .map(|s| s.to_string())
        .ok_or_else(|| "AI 返回格式异常".to_string())
}

fn parse_tool_response(v: &serde_json::Value) -> Result<AiToolResponse, String> {
    let message = &v["choices"][0]["message"];
    if !message.is_object() {
        return Err("AI 返回格式异常".to_string());
    }
    let content = message["content"].as_str().unwrap_or("").to_string();
    let mut tool_calls = Vec::new();
    if let Some(items) = message["tool_calls"].as_array() {
        for (i, item) in items.iter().enumerate() {
            let name = item["function"]["name"].as_str().unwrap_or("").to_string();
            if name.is_empty() {
                continue;
            }
            let id = item["id"]
                .as_str()
                .map(|s| s.to_string())
                .unwrap_or_else(|| format!("call_{i}"));
            let raw_args = &item["function"]["arguments"];
            let arguments = if let Some(s) = raw_args.as_str() {
                s.to_string()
            } else if raw_args.is_object() {
                raw_args.to_string()
            } else {
                "{}".to_string()
            };
            tool_calls.push(AiToolCall {
                id,
                name,
                arguments,
            });
        }
    }
    Ok(AiToolResponse {
        content,
        tool_calls,
    })
}

#[tauri::command]
async fn ai_chat_tools(
    state: State<'_, AppState>,
    messages: Vec<ChatMessage>,
    tools: Option<serde_json::Value>,
) -> Result<AiToolResponse, String> {
    let v = chat_completion(&state, messages, tools).await?;
    parse_tool_response(&v)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.set_focus();
            }
        }))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let app_dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
            std::fs::create_dir_all(&app_dir).map_err(|e| e.to_string())?;
            let install = install_dir()?;
            let location = read_data_location(&app_dir);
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
                    let _ = move_database_file(&other_db, &target_db);
                }
            }
            let conn = match db::open(&target_db) {
                Ok(conn) => conn,
                Err(err) if location == "install" => {
                    let fallback = app_dir.join("notable.db");
                    let conn = db::open(&fallback)
                        .map_err(|e| format!("打开安装目录数据库失败：{err}；回退失败：{e}"))?;
                    let _ = write_data_location(&app_dir, "app");
                    conn
                }
                Err(err) => return Err(err.to_string().into()),
            };
            app.manage(AppState {
                db: Mutex::new(conn),
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            list_tree,
            get_note,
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
            retrieve_notes,
            backlinks,
            list_boards,
            create_board,
            rename_board,
            delete_board,
            board_data,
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
            save_exa_api_key,
            get_data_location,
            set_data_location,
            export_markdown,
            import_markdown,
            open_external,
            open_data_dir,
            ai_chat,
            ai_chat_tools,
            graph_data,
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
            image_search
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
            normalize_base_url("  https://api.deepseek.com/v1/  "),
            "https://api.deepseek.com/v1"
        );
        assert_eq!(
            normalize_base_url("https://api.deepseek.com/v1/chat/completions"),
            "https://api.deepseek.com/v1"
        );
        assert_eq!(
            normalize_base_url("https://api.deepseek.com/v1/chat/completions/"),
            "https://api.deepseek.com/v1"
        );
        assert_eq!(
            normalize_base_url("https://api.deepseek.com/v1///"),
            "https://api.deepseek.com/v1"
        );
        assert_eq!(normalize_base_url(""), "");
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
        let (base, model) = ai_defaults(&conn);
        assert_eq!(base, "https://example.com/v1");
        assert_eq!(model, "my-model");
    }

    #[test]
    fn ai_defaults_falls_back_when_settings_missing() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("CREATE TABLE settings(key TEXT PRIMARY KEY, value TEXT NOT NULL);")
            .unwrap();
        let (base, model) = ai_defaults(&conn);
        assert_eq!(base, DEFAULT_AI_BASE);
        assert_eq!(model, DEFAULT_AI_MODEL);
        db::set_setting(&conn, "ai_model", "  ").unwrap();
        assert_eq!(ai_defaults(&conn).1, DEFAULT_AI_MODEL);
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
        let parsed = parse_tool_response(&v).unwrap();
        assert_eq!(parsed.content, "hi");
        assert_eq!(parsed.tool_calls.len(), 2);
        assert_eq!(parsed.tool_calls[0].id, "c1");
        assert_eq!(parsed.tool_calls[0].name, "list_notes");
        assert_eq!(parsed.tool_calls[0].arguments, "{}");
        assert_eq!(parsed.tool_calls[1].id, "call_2");
        assert_eq!(parsed.tool_calls[1].name, "read_note");
        assert_eq!(parsed.tool_calls[1].arguments, "{}");

        let no_content = serde_json::json!({"choices":[{"message":{}}]});
        let parsed = parse_tool_response(&no_content).unwrap();
        assert_eq!(parsed.content, "");
        assert!(parsed.tool_calls.is_empty());
        assert!(parse_tool_response(&serde_json::json!({"choices": []})).is_err());
        assert!(parse_tool_response(&serde_json::json!({})).is_err());

        let object_args = serde_json::json!({
            "choices": [{"message": {"tool_calls": [
                {"id": "o1", "function": {"name": "create_note", "arguments": {"title": "x"}}},
                {"id": "o2", "function": {"name": "list_notes", "arguments": null}}
            ]}}]
        });
        let parsed = parse_tool_response(&object_args).unwrap();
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
    fn markdown_export_and_import_helpers_preserve_hierarchy_and_content() {
        let root = std::env::temp_dir().join(format!(
            "notable_md_test_{}_{}",
            std::process::id(),
            db::now_ms()
        ));
        let export_dir = root.join("export");
        std::fs::create_dir_all(&export_dir).unwrap();
        let conn = db::open(&root.join("source.db")).unwrap();
        let parent = db::create_note(&conn, None, "父笔记", "父内容").unwrap();
        db::create_note(&conn, Some(parent), "子笔记", "子内容").unwrap();
        db::create_note(&conn, None, "同名", "第一篇").unwrap();
        db::create_note(&conn, None, "同名", "第二篇").unwrap();
        let mut progress_events = Vec::new();
        let board = db::create_board(&conn, "看板A").unwrap();
        let column = db::create_column(&conn, board, "待办").unwrap();
        let board_note = db::create_board_note(&conn, column).unwrap();
        db::update_note(&conn, board_note, "看板任务", "任务内容").unwrap();
        let result = export_notes_markdown(&conn, &export_dir, &mut |done, total| {
            progress_events.push((done, total));
        })
        .unwrap();
        assert_eq!(result.count, 5);
        assert_eq!(result.tree_count, 4);
        assert_eq!(result.board_count, 1);
        assert_eq!(progress_events.first(), Some(&(0, 5)));
        assert_eq!(progress_events.last(), Some(&(5, 5)));
        let notes_dir = export_dir.join("笔记树");
        let boards_dir = export_dir.join("看板");
        assert_eq!(std::fs::read_to_string(notes_dir.join("父笔记.md")).unwrap(), "父内容");
        assert_eq!(
            std::fs::read_to_string(notes_dir.join("父笔记").join("子笔记.md")).unwrap(),
            "子内容"
        );
        assert_eq!(std::fs::read_to_string(notes_dir.join("同名.md")).unwrap(), "第一篇");
        assert_eq!(std::fs::read_to_string(notes_dir.join("同名 (2).md")).unwrap(), "第二篇");
        assert_eq!(
            std::fs::read_to_string(boards_dir.join("看板A").join("待办").join("看板任务.md")).unwrap(),
            "任务内容"
        );
        assert!(!notes_dir.join("看板任务.md").exists());

        let paths = vec![
            notes_dir.join("父笔记.md").to_string_lossy().to_string(),
            notes_dir.join("同名.md").to_string_lossy().to_string(),
        ];
        let parsed = collect_markdown_notes(&paths).unwrap();
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].0, "父笔记");
        assert_eq!(parsed[0].1, "父内容");
        assert_eq!(parsed[1].0, "同名");
        let target = db::open(&root.join("target.db")).unwrap();
        let ids = db::import_notes(&target, &parsed).unwrap();
        assert_eq!(ids.len(), 2);
        assert_eq!(db::get_note(&target, ids[1]).unwrap().unwrap().title, "同名");

        assert_eq!(sanitize_markdown_filename("a/b:c*?\""), "abc");
        assert_eq!(sanitize_markdown_filename("  "), "未命名笔记");
        assert_eq!(sanitize_markdown_filename("CON"), "CON_");
        assert!(collect_markdown_notes(&[]).is_err());
        assert!(collect_markdown_notes(&[export_dir.join("笔记树").join("父笔记.md").to_string_lossy().to_string()]).is_ok());
        let bad = root.join("bad.txt");
        std::fs::write(&bad, "x").unwrap();
        assert!(collect_markdown_notes(&[bad.to_string_lossy().to_string()]).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

}
