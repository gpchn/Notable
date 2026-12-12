// MSVC 链接器会输出“正在创建库 .dll.lib / .exp”，这是 cdylib 的正常产物，不是错误。
#![allow(linker_messages)]

mod db;

use std::sync::Mutex;
use std::time::Duration;

use rusqlite::Connection;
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
    content: String,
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

fn key_entry() -> Result<keyring::Entry, String> {
    keyring::Entry::new(KEY_SERVICE, KEY_USER).map_err(|e| e.to_string())
}

#[tauri::command]
fn list_tree(state: State<AppState>) -> Result<Vec<db::NoteMeta>, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    db::list_tree(&conn).map_err(|e| e.to_string())
}

#[tauri::command]
fn get_note(state: State<AppState>, id: i64) -> Result<Option<db::Note>, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    db::get_note(&conn, id).map_err(|e| e.to_string())
}

#[tauri::command]
fn create_note(
    state: State<AppState>,
    parent_id: Option<i64>,
    title: String,
    content: String,
) -> Result<i64, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    db::create_note(&conn, parent_id, &title, &content).map_err(|e| e.to_string())
}

#[tauri::command]
fn create_board_note(state: State<AppState>, column_id: i64) -> Result<i64, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    db::create_board_note(&conn, column_id).map_err(|e| e.to_string())
}

#[tauri::command]
fn update_note(
    state: State<AppState>,
    id: i64,
    title: String,
    content: String,
) -> Result<(), String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    db::update_note(&conn, id, &title, &content).map_err(|e| e.to_string())
}

#[tauri::command]
fn rename_note(state: State<AppState>, id: i64, title: String) -> Result<(), String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    db::rename_note(&conn, id, &title).map_err(|e| e.to_string())
}

#[tauri::command]
fn move_note(state: State<AppState>, id: i64, parent_id: Option<i64>) -> Result<(), String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    db::move_note(&conn, id, parent_id)
}

#[tauri::command]
fn delete_note(state: State<AppState>, id: i64) -> Result<(), String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    db::delete_note(&conn, id).map_err(|e| e.to_string())
}

#[tauri::command]
fn list_trash(state: State<AppState>) -> Result<Vec<db::NoteMeta>, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    db::list_trash(&conn).map_err(|e| e.to_string())
}

#[tauri::command]
fn restore_note(state: State<AppState>, id: i64) -> Result<(), String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    db::restore_note(&conn, id).map_err(|e| e.to_string())
}

#[tauri::command]
fn delete_forever(state: State<AppState>, id: i64) -> Result<(), String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    db::delete_forever(&conn, id).map_err(|e| e.to_string())
}

#[tauri::command]
fn empty_trash(state: State<AppState>) -> Result<(), String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    db::empty_trash(&conn).map_err(|e| e.to_string())
}

#[tauri::command]
fn search_notes(state: State<AppState>, q: String) -> Result<Vec<db::SearchHit>, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    db::search(&conn, &q).map_err(|e| e.to_string())
}

#[tauri::command]
fn retrieve_notes(state: State<AppState>, terms: Vec<String>) -> Result<Vec<db::Hit>, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    db::retrieve(&conn, &terms, 6).map_err(|e| e.to_string())
}

#[tauri::command]
fn backlinks(state: State<AppState>, id: i64) -> Result<Vec<db::NoteMeta>, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    db::backlinks(&conn, id).map_err(|e| e.to_string())
}

#[tauri::command]
fn list_boards(state: State<AppState>) -> Result<Vec<db::Board>, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    db::list_boards(&conn).map_err(|e| e.to_string())
}

#[tauri::command]
fn create_board(state: State<AppState>, name: String) -> Result<i64, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    db::create_board(&conn, &name).map_err(|e| e.to_string())
}

#[tauri::command]
fn rename_board(state: State<AppState>, id: i64, name: String) -> Result<(), String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    db::rename_board(&conn, id, &name).map_err(|e| e.to_string())
}

#[tauri::command]
fn delete_board(state: State<AppState>, id: i64) -> Result<(), String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    db::delete_board(&conn, id).map_err(|e| e.to_string())
}

#[tauri::command]
fn board_data(state: State<AppState>, board_id: i64) -> Result<db::BoardData, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    db::board_data(&conn, board_id).map_err(|e| e.to_string())
}

#[tauri::command]
fn create_column(state: State<AppState>, board_id: i64, name: String) -> Result<i64, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    db::create_column(&conn, board_id, &name).map_err(|e| e.to_string())
}

#[tauri::command]
fn rename_column(state: State<AppState>, id: i64, name: String) -> Result<(), String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    db::rename_column(&conn, id, &name).map_err(|e| e.to_string())
}

#[tauri::command]
fn delete_column(state: State<AppState>, id: i64) -> Result<(), String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    db::delete_column(&conn, id).map_err(|e| e.to_string())
}

#[tauri::command]
fn create_card(state: State<AppState>, column_id: i64, note_id: i64) -> Result<i64, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    db::create_card(&conn, column_id, note_id).map_err(|e| e.to_string())
}

#[tauri::command]
fn move_card(
    state: State<AppState>,
    card_id: i64,
    column_id: i64,
    before_card_id: Option<i64>,
) -> Result<(), String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    db::move_card(&conn, card_id, column_id, before_card_id).map_err(|e| e.to_string())
}

#[tauri::command]
fn delete_card(state: State<AppState>, id: i64) -> Result<(), String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    db::delete_card(&conn, id).map_err(|e| e.to_string())
}

#[tauri::command]
fn get_ai_config(state: State<AppState>) -> Result<AiConfig, String> {
    let (base_url, model) = {
        let conn = state.db.lock().map_err(|e| e.to_string())?;
        (
            normalize_base_url(&ai_setting(&conn, "ai_base_url", DEFAULT_AI_BASE)),
            ai_setting(&conn, "ai_model", DEFAULT_AI_MODEL),
        )
    };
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
    db::set_setting(&conn, "ai_model", &model).map_err(|e| e.to_string())?;
    Ok(())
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

#[tauri::command]
fn open_external(app: tauri::AppHandle, url: String) -> Result<(), String> {
    let url = url.trim();
    let lower = url.to_lowercase();
    if !(lower.starts_with("http://") || lower.starts_with("https://")) {
        return Err("只支持 http/https 链接".into());
    }
    app.opener()
        .open_url(url.to_string(), None::<&str>)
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

#[tauri::command]
async fn ai_chat(state: State<'_, AppState>, messages: Vec<ChatMessage>) -> Result<String, String> {
    let (base_url, model) = {
        let conn = state.db.lock().map_err(|e| e.to_string())?;
        (
            normalize_base_url(&ai_setting(&conn, "ai_base_url", DEFAULT_AI_BASE)),
            ai_setting(&conn, "ai_model", DEFAULT_AI_MODEL),
        )
    };

    let key = key_entry()?
        .get_password()
        .map_err(|_| "未配置 AI API Key，请点左下角「AI 设置」填写。".to_string())?;

    let url = format!("{base_url}/chat/completions");
    let body = serde_json::json!({
        "model": model,
        "messages": messages,
        "temperature": 0.3
    });

    let resp = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(60))
        .build()
        .map_err(|e| e.to_string())?
        .post(url.as_str())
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

    let v: serde_json::Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    v["choices"][0]["message"]["content"]
        .as_str()
        .map(|s| s.to_string())
        .ok_or_else(|| "AI 返回格式异常".to_string())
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
            ai_chat
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
