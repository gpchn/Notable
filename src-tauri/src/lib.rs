// MSVC 链接器会输出“正在创建库 .dll.lib / .exp”，这是 cdylib 的正常产物，不是错误。
#![allow(linker_messages)]
mod db;

use rusqlite::Connection;
use std::sync::Mutex;
use std::time::Duration;
use tauri::{Manager, State};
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

fn key_entry() -> Result<keyring::Entry, String> {
    keyring::Entry::new(KEY_SERVICE, KEY_USER).map_err(|e| e.to_string())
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

#[tauri::command]
async fn web_search(query: String) -> Result<Vec<WebSource>, String> {
    let query = query.trim();
    if query.is_empty() {
        return Ok(Vec::new());
    }
    let query = truncate_chars(query, 200);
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

#[tauri::command]
fn open_data_dir(app: tauri::AppHandle) -> Result<(), String> {
    let dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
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
        .map_err(|_| "未配置 AI API Key，请点左下角「AI 设置」填写。".to_string())?;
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
        .setup(|app| {
            let dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let conn = db::open(&dir.join("notable.db")).map_err(|e| e.to_string())?;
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
}
