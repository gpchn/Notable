use crate::db;
use crate::sync_merge::{self, SyncChangeSet, SyncPayload};
use crate::AppState;
use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Key, Nonce};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use std::time::Duration;
use tauri::State;

const CLOUD_TOKEN_USER: &str = "cloud_token";
const CLOUD_BACKUP_KEY_USER: &str = "cloud_backup_key";
const DEFAULT_CLOUD_SERVER_URL: &str = "https://notable.252123.xyz";
const BLOB_MAGIC: &[u8; 5] = b"NTBK1";

#[derive(Serialize)]
pub struct CloudStatus {
    pub server_url: String,
    pub email: String,
    pub logged_in: bool,
    pub last_backup_at: i64,
    pub verification_required: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct CloudSnapshot {
    pub id: String,
    pub size_bytes: i64,
    pub sha256: String,
    pub created_at: i64,
    #[serde(default)]
    pub version: i64,
}

#[derive(Deserialize)]
struct SyncStateResponse {
    version: i64,
    snapshot_id: Option<String>,
    #[serde(default)]
    snapshot_seq: i64,
    #[serde(default)]
    change_count: i64,
    #[serde(default)]
    change_bytes: i64,
    #[serde(default)]
    updated_at: Option<i64>,
}

#[derive(Deserialize)]
struct ChangeListResponse {
    changes: Vec<ChangeMeta>,
}

#[derive(Deserialize)]
struct ChangeMeta {
    seq: i64,
}

#[derive(Deserialize)]
struct ChangeUploadResponse {
    seq: i64,
    created_at: i64,
}

#[derive(Serialize)]
pub struct CloudSyncResult {
    pub applied: bool,
    pub conflicts: usize,
    pub pushed: bool,
    pub version: i64,
    pub last_backup_at: i64,
}

enum PushOutcome {
    Success { version: i64 },
    Conflict,
}

struct SyncBusyGuard<'a>(&'a std::sync::atomic::AtomicBool);

impl Drop for SyncBusyGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, std::sync::atomic::Ordering::SeqCst);
    }
}

const COMPACT_CHANGE_COUNT: i64 = 50;
const COMPACT_CHANGE_BYTES: i64 = 20 * 1024 * 1024;
const QUOTA_CACHE_TTL_MS: i64 = 5 * 60 * 1000;

#[derive(Deserialize)]
struct AuthResponse {
    device_token: String,
    user: AuthUser,
}

#[derive(Deserialize)]
struct AuthUser {
    email: String,
}

#[derive(Deserialize)]
struct SnapshotList {
    snapshots: Vec<CloudSnapshot>,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct AiQuotaItem {
    pub label: String,
    pub value: String,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct AiQuota {
    pub provider: String,
    pub kind: String,
    pub currency: Option<String>,
    pub balance: Option<String>,
    pub items: Vec<AiQuotaItem>,
    pub used: Option<i64>,
    pub limit: Option<i64>,
    pub remaining: Option<i64>,
    pub period: Option<String>,
    pub reset_at: Option<i64>,
    pub checked_at: i64,
}

fn quota_item(label: &str, value: &str) -> Option<AiQuotaItem> {
    let value = value.trim();
    if value.is_empty() {
        None
    } else {
        Some(AiQuotaItem {
            label: label.to_string(),
            value: value.to_string(),
        })
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn amount_text(value: Option<&serde_json::Value>) -> Option<String> {
    match value? {
        serde_json::Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_string()),
        serde_json::Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

pub(crate) fn clear_quota_cache(conn: &Connection) -> Result<(), String> {
    conn.execute("DELETE FROM settings WHERE key LIKE 'ai_quota_cache_%'", [])
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn get_ai_quota(
    state: State<'_, AppState>,
    provider: String,
    force: Option<bool>,
) -> Result<AiQuota, String> {
    let provider = provider.trim().to_ascii_lowercase();
    let force = force.unwrap_or(false);
    let cache_key = format!("ai_quota_cache_{provider}");
    if !force {
        let cached = {
            let conn = state.conn()?;
            db::get_setting(&conn, &cache_key)
        };
        if let Some(raw) = cached {
            if let Ok(quota) = serde_json::from_str::<AiQuota>(&raw) {
                if now_ms().saturating_sub(quota.checked_at) < QUOTA_CACHE_TTL_MS {
                    return Ok(quota);
                }
            }
        }
    }
    let checked_at = now_ms();
    let quota = fetch_ai_quota(&state, &provider, checked_at).await?;
    {
        let conn = state.conn()?;
        let raw = serde_json::to_string(&quota).map_err(|e| e.to_string())?;
        db::set_setting(&conn, &cache_key, &raw).map_err(|e| e.to_string())?;
    }
    Ok(quota)
}

async fn fetch_ai_quota(
    state: &AppState,
    provider: &str,
    checked_at: i64,
) -> Result<AiQuota, String> {
    let client = client()?;
    match provider {
        "notable" => {
            let (server_url, token) = cloud_session(state)?;
            let resp = client
                .get(format!("{server_url}/v1/me/quota"))
                .bearer_auth(&token)
                .send()
                .await
                .map_err(|e| format!("查询 Notable AI 额度失败：{e}"))?;
            let status = resp.status();
            let text = resp.text().await.map_err(|e| e.to_string())?;
            if !status.is_success() {
                return Err(server_error_text(status, &text));
            }
            let value: serde_json::Value =
                serde_json::from_str(&text).map_err(|e| format!("额度响应格式无效：{e}"))?;
            Ok(AiQuota {
                provider: "notable".into(),
                kind: "tokens".into(),
                currency: None,
                balance: None,
                items: Vec::new(),
                used: value.get("used").and_then(|v| v.as_i64()),
                limit: value.get("limit").and_then(|v| v.as_i64()),
                remaining: value.get("remaining").and_then(|v| v.as_i64()),
                period: value
                    .get("period")
                    .and_then(|v| v.as_str())
                    .map(str::to_string),
                reset_at: value.get("reset_at").and_then(|v| v.as_i64()),
                checked_at,
            })
        }
        "deepseek" => {
            let key = crate::ai_key("deepseek")
                .ok_or_else(|| "请先配置 DeepSeek API Key".to_string())?;
            let resp = client
                .get("https://api.deepseek.com/user/balance")
                .bearer_auth(&key)
                .send()
                .await
                .map_err(|e| format!("查询 DeepSeek 额度失败：{e}"))?;
            let status = resp.status();
            let text = resp.text().await.map_err(|e| e.to_string())?;
            if !status.is_success() {
                return Err(server_error_text(status, &text));
            }
            let value: serde_json::Value =
                serde_json::from_str(&text).map_err(|e| format!("余额响应格式无效：{e}"))?;
            let info = value
                .get("balance_infos")
                .and_then(|v| v.as_array())
                .and_then(|items| items.first())
                .ok_or_else(|| "DeepSeek 未返回余额信息".to_string())?;
            let currency = info
                .get("currency")
                .and_then(|v| v.as_str())
                .unwrap_or("CNY")
                .to_string();
            let balance = amount_text(info.get("total_balance")).unwrap_or_else(|| "0".into());
            let topped = amount_text(info.get("topped_up_balance")).unwrap_or_default();
            let granted = amount_text(info.get("granted_balance")).unwrap_or_default();
            let items = [quota_item("充值", &topped), quota_item("赠送", &granted)]
                .into_iter()
                .flatten()
                .collect();
            Ok(AiQuota {
                provider: "deepseek".into(),
                kind: "balance".into(),
                currency: Some(currency),
                balance: Some(balance),
                items,
                used: None,
                limit: None,
                remaining: None,
                period: None,
                reset_at: None,
                checked_at,
            })
        }
        "moonshot" => {
            let key = crate::ai_key("moonshot")
                .ok_or_else(|| "请先配置 Kimi / Moonshot API Key".to_string())?;
            let base_url = {
                let conn = state.conn()?;
                crate::ai_defaults(&conn).1
            };
            let international = base_url.contains("moonshot.ai");
            let endpoint = if international {
                "https://api.moonshot.ai/v1/users/me/balance"
            } else {
                "https://api.moonshot.cn/v1/users/me/balance"
            };
            let resp = client
                .get(endpoint)
                .bearer_auth(&key)
                .send()
                .await
                .map_err(|e| format!("查询 Kimi / Moonshot 余额失败：{e}"))?;
            let status = resp.status();
            let text = resp.text().await.map_err(|e| e.to_string())?;
            if !status.is_success() {
                if status == reqwest::StatusCode::UNAUTHORIZED
                    || status == reqwest::StatusCode::FORBIDDEN
                {
                    return Err("Kimi / Moonshot API Key 无效或已过期".into());
                }
                return Err(server_error_text(status, &text));
            }
            let value: serde_json::Value =
                serde_json::from_str(&text).map_err(|e| format!("余额响应格式无效：{e}"))?;
            if value.get("status").and_then(|v| v.as_bool()) == Some(false)
                || value
                    .get("code")
                    .and_then(|v| v.as_i64())
                    .is_some_and(|code| code != 0)
            {
                let message = value
                    .pointer("/error/message")
                    .and_then(|v| v.as_str())
                    .or_else(|| value.get("message").and_then(|v| v.as_str()))
                    .unwrap_or("查询 Kimi / Moonshot 余额失败");
                return Err(message.to_string());
            }
            let data = value
                .get("data")
                .filter(|v| v.is_object())
                .ok_or_else(|| "Kimi / Moonshot 未返回余额信息".to_string())?;
            let balance = amount_text(data.get("available_balance"))
                .ok_or_else(|| "Kimi / Moonshot 余额字段缺失".to_string())?;
            let cash = amount_text(data.get("cash_balance")).unwrap_or_default();
            let voucher = amount_text(data.get("voucher_balance")).unwrap_or_default();
            let items = [quota_item("现金", &cash), quota_item("代金券", &voucher)]
                .into_iter()
                .flatten()
                .collect();
            Ok(AiQuota {
                provider: "moonshot".into(),
                kind: "balance".into(),
                currency: Some(if international { "USD" } else { "CNY" }.into()),
                balance: Some(balance),
                items,
                used: None,
                limit: None,
                remaining: None,
                period: None,
                reset_at: None,
                checked_at,
            })
        }
        "openrouter" => {
            let key = crate::ai_key("openrouter")
                .ok_or_else(|| "请先配置 OpenRouter API Key".to_string())?;
            let resp = client
                .get("https://openrouter.ai/api/v1/credits")
                .bearer_auth(&key)
                .send()
                .await
                .map_err(|e| format!("查询 OpenRouter 余额失败：{e}"))?;
            let status = resp.status();
            let text = resp.text().await.map_err(|e| e.to_string())?;
            if !status.is_success() {
                if status == reqwest::StatusCode::UNAUTHORIZED
                    || status == reqwest::StatusCode::FORBIDDEN
                {
                    return Err("OpenRouter API Key 无效或无权查询余额（组织账户可能需要管理 Key）"
                        .into());
                }
                return Err(server_error_text(status, &text));
            }
            let value: serde_json::Value =
                serde_json::from_str(&text).map_err(|e| format!("余额响应格式无效：{e}"))?;
            let parse_num = |key: &str| -> Option<f64> {
                let v = value.pointer(&format!("/data/{key}"))?;
                match v {
                    serde_json::Value::Number(n) => n.as_f64(),
                    serde_json::Value::String(s) => s.trim().parse::<f64>().ok(),
                    _ => None,
                }
            };
            let credits = parse_num("total_credits")
                .ok_or_else(|| "OpenRouter 未返回额度信息".to_string())?;
            let usage = parse_num("total_usage").unwrap_or(0.0);
            let items = vec![
                AiQuotaItem {
                    label: "总额度".into(),
                    value: format!("{credits:.2}"),
                },
                AiQuotaItem {
                    label: "已用".into(),
                    value: format!("{usage:.2}"),
                },
            ];
            Ok(AiQuota {
                provider: "openrouter".into(),
                kind: "balance".into(),
                currency: Some("USD".into()),
                balance: Some(format!("{:.2}", credits - usage)),
                items,
                used: None,
                limit: None,
                remaining: None,
                period: None,
                reset_at: None,
                checked_at,
            })
        }
        _ => Err("当前提供商暂不支持查询额度".into()),
    }
}

fn key_entry() -> Result<keyring::Entry, String> {
    keyring::Entry::new("notable", CLOUD_TOKEN_USER).map_err(|e| e.to_string())
}

pub(crate) fn stored_token() -> Option<String> {
    key_entry()
        .ok()
        .and_then(|entry| entry.get_password().ok())
        .map(|token| token.trim().to_string())
        .filter(|token| !token.is_empty())
}

fn backup_key_entry() -> Result<keyring::Entry, String> {
    keyring::Entry::new("notable", CLOUD_BACKUP_KEY_USER).map_err(|e| e.to_string())
}

fn stored_backup_key() -> Option<String> {
    backup_key_entry()
        .ok()
        .and_then(|entry| entry.get_password().ok())
        .and_then(|key| db::normalize_key_hex(&key).ok())
}

fn ensure_backup_key() -> Result<String, String> {
    if let Some(key) = stored_backup_key() {
        return Ok(key);
    }
    let key = random_hex(32)?;
    backup_key_entry()?
        .set_password(&key)
        .map_err(|e| e.to_string())?;
    Ok(key)
}

fn store_token(token: &str) -> Result<(), String> {
    key_entry()?
        .set_password(token)
        .map_err(|e| e.to_string())
}

fn clear_token() {
    if let Ok(entry) = key_entry() {
        let _ = entry.delete_credential();
    }
}

fn normalize_server_url(url: &str) -> Result<String, String> {
    let url = url.trim().trim_end_matches('/').to_string();
    if url.is_empty() {
        return Err("请填写服务器地址".into());
    }
    if !url.starts_with("http://") && !url.starts_with("https://") {
        return Err("服务器地址需以 http:// 或 https:// 开头".into());
    }
    Ok(url)
}

fn client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(8))
        .timeout(Duration::from_secs(120))
        .build()
        .map_err(|e| e.to_string())
}

fn html_title(body: &str) -> Option<String> {
    let lower = body.to_ascii_lowercase();
    let start = lower.find("<title")?;
    let open_end = lower[start..].find('>')? + start + 1;
    let close = lower[open_end..].find("</title>")? + open_end;
    let title = body[open_end..close]
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let title: String = title.chars().take(120).collect();
    (!title.is_empty()).then_some(title)
}

fn server_error_text(status: reqwest::StatusCode, body: &str) -> String {
    let trimmed = body.trim();
    if let Some(message) = serde_json::from_str::<serde_json::Value>(trimmed)
        .ok()
        .and_then(|v| v.get("error").and_then(|e| e.as_str()).map(str::to_string))
    {
        return message;
    }
    if trimmed.starts_with('<') {
        return match html_title(trimmed) {
            Some(title) => format!("服务器返回 {}：{}", status.as_u16(), title),
            None => format!("服务器返回 {}（响应不是 JSON）", status.as_u16()),
        };
    }
    let message: String = trimmed.chars().take(200).collect();
    if message.is_empty() {
        format!("服务器返回 {}", status.as_u16())
    } else {
        message
    }
}

async fn parse_json_response<T: serde::de::DeserializeOwned>(
    resp: reqwest::Response,
) -> Result<T, String> {
    let status = resp.status();
    let text = resp.text().await.map_err(|e| e.to_string())?;
    if !status.is_success() {
        return Err(server_error_text(status, &text));
    }
    serde_json::from_str(&text).map_err(|e| format!("服务器返回格式无效：{e}"))
}

fn stored_server_url(conn: &Connection) -> String {
    db::get_setting(conn, "cloud_server_url")
        .map(|url| url.trim().trim_end_matches('/').to_string())
        .filter(|url| !url.is_empty())
        .unwrap_or_else(|| DEFAULT_CLOUD_SERVER_URL.to_string())
}

fn cloud_status_from_state(state: &AppState) -> Result<CloudStatus, String> {
    let conn = state.conn()?;
    Ok(CloudStatus {
        server_url: stored_server_url(&conn),
        email: db::get_setting(&conn, "cloud_email").unwrap_or_default(),
        logged_in: stored_token().is_some(),
        last_backup_at: db::get_setting(&conn, "cloud_last_backup_at")
            .and_then(|v| v.parse::<i64>().ok())
            .unwrap_or(0),
        verification_required: false,
    })
}

fn cloud_session(state: &AppState) -> Result<(String, String), String> {
    let server_url = {
        let conn = state.conn()?;
        stored_server_url(&conn)
    };
    let token = stored_token().ok_or_else(|| "请先登录云服务".to_string())?;
    Ok((normalize_server_url(&server_url)?, token))
}

#[tauri::command]
pub fn cloud_status(state: State<AppState>) -> Result<CloudStatus, String> {
    cloud_status_from_state(&state)
}

async fn auth_request(
    state: &AppState,
    server_url: &str,
    email: &str,
    password: &str,
    register: bool,
    code: Option<&str>,
) -> Result<CloudStatus, String> {
    let server_url = normalize_server_url(server_url)?;
    let email = email.trim().to_string();
    if email.is_empty() || password.is_empty() {
        return Err("请填写邮箱和密码".into());
    }
    let endpoint = if register {
        "/v1/auth/register"
    } else {
        "/v1/auth/login"
    };
    let mut payload = serde_json::json!({
        "email": email,
        "password": password,
        "device_name": "Notable Desktop"
    });
    if let Some(code) = code.map(str::trim).filter(|code| !code.is_empty()) {
        payload["code"] = serde_json::Value::String(code.to_string());
    }
    let resp = client()?
        .post(format!("{server_url}{endpoint}"))
        .json(&payload)
        .send()
        .await
        .map_err(|e| format!("无法连接服务器：{e}"))?;
    let value: serde_json::Value = parse_json_response(resp).await?;
    if value.get("verification_required").and_then(|v| v.as_bool()) == Some(true) {
        let mut status = cloud_status_from_state(state)?;
        status.server_url = server_url;
        status.email = email;
        status.logged_in = false;
        status.verification_required = true;
        return Ok(status);
    }
    let auth: AuthResponse =
        serde_json::from_value(value).map_err(|e| format!("服务器返回格式无效：{e}"))?;
    store_token(&auth.device_token)?;
    {
        let conn = state.conn()?;
        let previous_server = stored_server_url(&conn);
        let previous_email = db::get_setting(&conn, "cloud_email").unwrap_or_default();
        if !previous_email.is_empty()
            && (previous_server != server_url || previous_email != auth.user.email)
        {
            conn.execute("DELETE FROM sync_base", [])
                .map_err(|e| e.to_string())?;
            conn.execute("DELETE FROM sync_tombstones", [])
                .map_err(|e| e.to_string())?;
            conn.execute(
                "DELETE FROM settings WHERE key IN ('cloud_sync_version', 'cloud_last_backup_at')",
                [],
            )
            .map_err(|e| e.to_string())?;
        }
        db::set_setting(&conn, "cloud_server_url", &server_url).map_err(|e| e.to_string())?;
        db::set_setting(&conn, "cloud_email", &auth.user.email).map_err(|e| e.to_string())?;
        clear_quota_cache(&conn)?;
    }
    cloud_status_from_state(state)
}

#[tauri::command]
pub async fn cloud_register(
    state: State<'_, AppState>,
    server_url: String,
    email: String,
    password: String,
    code: Option<String>,
) -> Result<CloudStatus, String> {
    auth_request(&state, &server_url, &email, &password, true, code.as_deref()).await
}

#[tauri::command]
pub async fn cloud_login(
    state: State<'_, AppState>,
    server_url: String,
    email: String,
    password: String,
) -> Result<CloudStatus, String> {
    auth_request(&state, &server_url, &email, &password, false, None).await
}

#[tauri::command]
pub fn cloud_logout(state: State<AppState>) -> Result<CloudStatus, String> {
    clear_token();
    {
        let conn = state.conn()?;
        clear_quota_cache(&conn)?;
    }
    cloud_status_from_state(&state)
}

#[tauri::command]
pub fn cloud_get_token(state: State<AppState>) -> Result<String, String> {
    drop(state.conn()?);
    stored_token().ok_or_else(|| "请先登录云服务".to_string())
}

#[tauri::command]
pub fn cloud_get_backup_key(state: State<AppState>) -> Result<String, String> {
    drop(state.conn()?);
    ensure_backup_key()
}

#[tauri::command]
pub fn cloud_import_backup_key(state: State<AppState>, key: String) -> Result<(), String> {
    drop(state.conn()?);
    let key = db::normalize_key_hex(&key)?;
    let previous = stored_backup_key();
    backup_key_entry()?
        .set_password(&key)
        .map_err(|e| e.to_string())?;
    if previous.as_deref() != Some(key.as_str()) {
        let conn = state.conn()?;
        conn.execute("DELETE FROM sync_base", [])
            .map_err(|e| e.to_string())?;
        conn.execute(
            "DELETE FROM settings WHERE key IN ('cloud_sync_version', 'cloud_last_backup_at')",
            [],
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn hex_decode(hex: &str) -> Result<Vec<u8>, String> {
    let bytes = hex.as_bytes();
    if !bytes.len().is_multiple_of(2) {
        return Err("密钥格式无效".into());
    }
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.chunks(2) {
        let text = std::str::from_utf8(pair).map_err(|_| "密钥格式无效".to_string())?;
        out.push(u8::from_str_radix(text, 16).map_err(|_| "密钥格式无效".to_string())?);
    }
    Ok(out)
}

fn key_bytes_from_hex(key_hex: &str) -> Result<[u8; 32], String> {
    let raw = hex_decode(key_hex)?;
    if raw.len() != 32 {
        return Err("备份密钥格式无效".into());
    }
    let mut key = [0u8; 32];
    key.copy_from_slice(&raw);
    Ok(key)
}

fn encrypt_blob(key: &[u8; 32], plaintext: &[u8]) -> Result<Vec<u8>, String> {
    let mut nonce = [0u8; 12];
    getrandom::getrandom(&mut nonce).map_err(|e| e.to_string())?;
    let cipher = Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(key));
    let ciphertext = cipher
        .encrypt(Nonce::from_slice(&nonce), plaintext)
        .map_err(|_| "加密快照失败".to_string())?;
    let mut blob = Vec::with_capacity(BLOB_MAGIC.len() + nonce.len() + ciphertext.len());
    blob.extend_from_slice(BLOB_MAGIC);
    blob.extend_from_slice(&nonce);
    blob.extend_from_slice(&ciphertext);
    Ok(blob)
}

fn decrypt_blob(key: &[u8; 32], blob: &[u8]) -> Result<Vec<u8>, String> {
    if blob.len() <= BLOB_MAGIC.len() + 12 || &blob[..BLOB_MAGIC.len()] != BLOB_MAGIC {
        return Err("快照格式无效".into());
    }
    let nonce = &blob[BLOB_MAGIC.len()..BLOB_MAGIC.len() + 12];
    let ciphertext = &blob[BLOB_MAGIC.len() + 12..];
    let cipher = Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(key));
    cipher
        .decrypt(Nonce::from_slice(nonce), ciphertext)
        .map_err(|_| "云同步密钥不匹配或同步数据已损坏".to_string())
}

fn decrypt_backup(blob: &[u8]) -> Result<Vec<u8>, String> {
    let hex = stored_backup_key()
        .ok_or_else(|| "未找到云同步密钥，请先导入同步密钥".to_string())?;
    let key = key_bytes_from_hex(&hex)?;
    decrypt_blob(&key, blob)
}

fn random_hex(bytes: usize) -> Result<String, String> {
    let mut buf = vec![0u8; bytes];
    getrandom::getrandom(&mut buf).map_err(|e| e.to_string())?;
    Ok(buf.iter().map(|b| format!("{b:02x}")).collect())
}

fn local_sync_version(state: &AppState) -> Result<i64, String> {
    let conn = state.conn()?;
    Ok(db::get_setting(&conn, "cloud_sync_version")
        .and_then(|value| value.trim().parse::<i64>().ok())
        .unwrap_or(0))
}

fn last_backup_at(state: &AppState) -> Result<i64, String> {
    let conn = state.conn()?;
    Ok(db::get_setting(&conn, "cloud_last_backup_at")
        .and_then(|value| value.trim().parse::<i64>().ok())
        .unwrap_or(0))
}

async fn fetch_sync_state(
    server_url: &str,
    token: &str,
) -> Result<SyncStateResponse, String> {
    let resp = client()?
        .get(format!("{server_url}/v1/sync/state"))
        .bearer_auth(token)
        .send()
        .await
        .map_err(|e| format!("获取同步状态失败：{e}"))?;
    parse_json_response(resp).await
}

async fn download_change_blob(
    server_url: &str,
    token: &str,
    seq: i64,
) -> Result<reqwest::Response, String> {
    let resp = client()?
        .get(format!("{server_url}/v1/sync/changes/{seq}"))
        .bearer_auth(token)
        .send()
        .await
        .map_err(|e| format!("下载同步变更失败：{e}"))?;
    let status = resp.status();
    if !status.is_success() {
        let text = resp.text().await.unwrap_or_default();
        return Err(server_error_text(status, &text));
    }
    Ok(resp)
}

async fn apply_remote_change(
    state: &AppState,
    seq: i64,
    blob: &[u8],
) -> Result<sync_merge::MergeOutcome, String> {
    let plain = decrypt_backup(blob)?;
    let changes: SyncChangeSet =
        serde_json::from_slice(&plain).map_err(|e| format!("同步变更格式错误：{e}"))?;
    if changes.format != sync_merge::SYNC_CHANGE_FORMAT {
        return Err(format!("不支持的同步变更格式：{}", changes.format));
    }
    let payload = sync_merge::change_set_payload(&changes);
    let conn = state.conn()?;
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    let outcome = sync_merge::merge_remote_tx(&tx, &payload)?;
    let mut base = sync_merge::read_base(&tx)?;
    sync_merge::apply_change_set_to_base(&mut base, &changes);
    sync_merge::write_base_tx(&tx, &base)?;
    db::set_setting(&tx, "cloud_sync_version", &seq.to_string())
        .map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(outcome)
}

async fn apply_remote_snapshot(
    state: &AppState,
    server_url: &str,
    token: &str,
    snapshot_id: &str,
    seq: i64,
) -> Result<sync_merge::MergeOutcome, String> {
    let resp = download_snapshot_bytes(server_url, token, snapshot_id).await?;
    let blob = resp.bytes().await.map_err(|e| e.to_string())?;
    let plain = decrypt_backup(&blob)?;
    let payload: SyncPayload =
        serde_json::from_slice(&plain).map_err(|e| format!("同步快照格式错误：{e}"))?;
    let conn = state.conn()?;
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    let outcome = sync_merge::merge_remote_tx(&tx, &payload)?;
    sync_merge::write_base_tx(&tx, &sync_merge::payload_hashes(&payload))?;
    db::set_setting(&tx, "cloud_sync_version", &seq.to_string())
        .map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(outcome)
}

async fn pull_remote(
    state: &AppState,
    server_url: &str,
    token: &str,
) -> Result<(sync_merge::MergeOutcome, SyncStateResponse), String> {
    let mut applied = false;
    let mut conflicts = 0usize;
    for _ in 0..64 {
        let remote = fetch_sync_state(server_url, token).await?;
        let mut local_version = local_sync_version(state)?;
        if remote.version < local_version {
            // 云端被重置或回退，清空本地基线后按新协议从头同步。
            let conn = state.conn()?;
            conn.execute("DELETE FROM sync_base", [])
                .map_err(|e| e.to_string())?;
            db::set_setting(&conn, "cloud_sync_version", "0")
                .map_err(|e| e.to_string())?;
            local_version = 0;
        }
        if local_version >= remote.version {
            let outcome = sync_merge::MergeOutcome {
                applied,
                conflicts,
            };
            return Ok((outcome, remote));
        }
        if local_version < remote.snapshot_seq {
            let snapshot_id = remote
                .snapshot_id
                .clone()
                .filter(|id| !id.is_empty())
                .ok_or_else(|| "云端缺少当前同步快照".to_string())?;
            let outcome = apply_remote_snapshot(
                state,
                server_url,
                token,
                &snapshot_id,
                remote.snapshot_seq,
            )
            .await?;
            applied |= outcome.applied;
            conflicts += outcome.conflicts;
            local_version = remote.snapshot_seq;
        }
        if local_version < remote.version {
            let resp = client()?
                .get(format!(
                    "{server_url}/v1/sync/changes?since={local_version}"
                ))
                .bearer_auth(token)
                .send()
                .await
                .map_err(|e| format!("获取同步变更列表失败：{e}"))?;
            let list: ChangeListResponse = parse_json_response(resp).await?;
            if list.changes.is_empty() {
                continue;
            }
            for meta in list.changes {
                if meta.seq <= local_version {
                    continue;
                }
                if meta.seq > remote.version {
                    break;
                }
                let resp = download_change_blob(server_url, token, meta.seq).await?;
                let blob = resp.bytes().await.map_err(|e| e.to_string())?;
                let outcome = apply_remote_change(state, meta.seq, &blob).await?;
                applied |= outcome.applied;
                conflicts += outcome.conflicts;
                local_version = meta.seq;
                if local_version >= remote.version {
                    break;
                }
            }
        }
        if local_version >= remote.version {
            if applied {
                let stamp = remote.updated_at.unwrap_or_else(now_ms);
                let conn = state.conn()?;
                db::set_setting(&conn, "cloud_last_backup_at", &stamp.to_string())
                    .map_err(|e| e.to_string())?;
            }
            let outcome = sync_merge::MergeOutcome {
                applied,
                conflicts,
            };
            return Ok((outcome, remote));
        }
    }
    Err("拉取同步变更失败，请稍后重试".into())
}

async fn push_snapshot(
    state: &AppState,
    server_url: &str,
    token: &str,
) -> Result<PushOutcome, String> {
    let backup_key = key_bytes_from_hex(&ensure_backup_key()?)?;
    let (local_version, payload) = {
        let conn = state.conn()?;
        let version = db::get_setting(&conn, "cloud_sync_version")
            .and_then(|value| value.trim().parse::<i64>().ok())
            .unwrap_or(0);
        let payload = sync_merge::collect_payload(&conn)?;
        (version, payload)
    };
    let plain = serde_json::to_vec(&payload).map_err(|e| e.to_string())?;
    let blob = encrypt_blob(&backup_key, &plain)?;
    let resp = client()?
        .post(format!("{server_url}/v1/snapshots"))
        .bearer_auth(token)
        .header(reqwest::header::CONTENT_TYPE, "application/octet-stream")
        .header("x-base-version", local_version.to_string())
        .body(blob)
        .send()
        .await
        .map_err(|e| format!("上传同步快照失败：{e}"))?;
    if resp.status() == reqwest::StatusCode::CONFLICT {
        return Ok(PushOutcome::Conflict);
    }
    let snapshot: CloudSnapshot = parse_json_response(resp).await?;
    let hashes = sync_merge::payload_hashes(&payload);
    {
        let conn = state.conn()?;
        let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
        db::set_setting(
            &tx,
            "cloud_last_backup_at",
            &snapshot.created_at.to_string(),
        )
        .map_err(|e| e.to_string())?;
        sync_merge::write_base_tx(&tx, &hashes)?;
        db::set_setting(&tx, "cloud_sync_version", &snapshot.version.to_string())
            .map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
    }
    Ok(PushOutcome::Success {
        version: snapshot.version,
    })
}

async fn push_changes(
    state: &AppState,
    server_url: &str,
    token: &str,
) -> Result<PushOutcome, String> {
    let backup_key = key_bytes_from_hex(&ensure_backup_key()?)?;
    let (local_version, changes, hashes) = {
        let conn = state.conn()?;
        let version = db::get_setting(&conn, "cloud_sync_version")
            .and_then(|value| value.trim().parse::<i64>().ok())
            .unwrap_or(0);
        let (changes, hashes) = sync_merge::build_local_changes(&conn)?;
        (version, changes, hashes)
    };
    if changes.changes.is_empty() {
        return Err("没有可上传的本地变更".into());
    }
    let plain = serde_json::to_vec(&changes).map_err(|e| e.to_string())?;
    let blob = encrypt_blob(&backup_key, &plain)?;
    let resp = client()?
        .post(format!("{server_url}/v1/sync/changes"))
        .bearer_auth(token)
        .header(reqwest::header::CONTENT_TYPE, "application/octet-stream")
        .header("x-base-version", local_version.to_string())
        .body(blob)
        .send()
        .await
        .map_err(|e| format!("上传同步变更失败：{e}"))?;
    if resp.status() == reqwest::StatusCode::CONFLICT {
        return Ok(PushOutcome::Conflict);
    }
    let result: ChangeUploadResponse = parse_json_response(resp).await?;
    {
        let conn = state.conn()?;
        let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
        db::set_setting(
            &tx,
            "cloud_last_backup_at",
            &result.created_at.to_string(),
        )
        .map_err(|e| e.to_string())?;
        sync_merge::write_base_tx(&tx, &hashes)?;
        db::set_setting(&tx, "cloud_sync_version", &result.seq.to_string())
            .map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
    }
    Ok(PushOutcome::Success {
        version: result.seq,
    })
}

#[tauri::command]
pub async fn cloud_sync(
    state: State<'_, AppState>,
    force: Option<bool>,
) -> Result<CloudSyncResult, String> {
    if state
        .cloud_sync_busy
        .compare_exchange(
            false,
            true,
            std::sync::atomic::Ordering::SeqCst,
            std::sync::atomic::Ordering::SeqCst,
        )
        .is_err()
    {
        return Err("正在同步，请稍候".into());
    }
    let _busy = SyncBusyGuard(&state.cloud_sync_busy);
    let (server_url, token) = cloud_session(&state)?;
    let force = force.unwrap_or(false);
    let mut applied = false;
    let mut conflicts = 0usize;
    let mut pushed = false;
    let mut version = local_sync_version(&state)?;
    for attempt in 0..4 {
        let (outcome, remote) = pull_remote(&state, &server_url, &token).await?;
        if outcome.applied {
            applied = true;
        }
        conflicts += outcome.conflicts;
        version = remote.version;
        let needs_push = if attempt == 0 && force {
            true
        } else {
            let conn = state.conn()?;
            sync_merge::local_needs_push(&conn)?
        };
        if !needs_push {
            break;
        }
        let changes_empty = {
            let conn = state.conn()?;
            let (changes, _) = sync_merge::build_local_changes(&conn)?;
            changes.changes.is_empty()
        };
        let use_snapshot = force
            || remote.change_count >= COMPACT_CHANGE_COUNT
            || remote.change_bytes >= COMPACT_CHANGE_BYTES
            || changes_empty;
        let result = if use_snapshot {
            push_snapshot(&state, &server_url, &token).await?
        } else {
            push_changes(&state, &server_url, &token).await?
        };
        match result {
            PushOutcome::Conflict => {
                if attempt == 3 {
                    return Err("同步版本连续冲突，请稍后重试".into());
                }
            }
            PushOutcome::Success {
                version: new_version,
            } => {
                pushed = true;
                version = new_version;
                break;
            }
        }
    }
    let last_backup_at = last_backup_at(&state)?;
    Ok(CloudSyncResult {
        applied,
        conflicts,
        pushed,
        version,
        last_backup_at,
    })
}

#[tauri::command]
pub async fn cloud_list_snapshots(state: State<'_, AppState>) -> Result<Vec<CloudSnapshot>, String> {
    let (server_url, token) = cloud_session(&state)?;
    let resp = client()?
        .get(format!("{server_url}/v1/snapshots"))
        .bearer_auth(&token)
        .send()
        .await
        .map_err(|e| format!("获取快照列表失败：{e}"))?;
    let list: SnapshotList = parse_json_response(resp).await?;
    Ok(list.snapshots)
}

#[tauri::command]
pub async fn cloud_delete_snapshot(state: State<'_, AppState>, id: String) -> Result<(), String> {
    let (server_url, token) = cloud_session(&state)?;
    let resp = client()?
        .delete(format!("{server_url}/v1/snapshots/{id}"))
        .bearer_auth(&token)
        .send()
        .await
        .map_err(|e| format!("删除快照失败：{e}"))?;
    if !resp.status().is_success() {
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        return Err(server_error_text(status, &text));
    }
    Ok(())
}

async fn download_snapshot_bytes(
    server_url: &str,
    token: &str,
    id: &str,
) -> Result<reqwest::Response, String> {
    let resp = client()?
        .get(format!("{server_url}/v1/snapshots/{id}"))
        .bearer_auth(token)
        .send()
        .await
        .map_err(|e| format!("下载快照失败：{e}"))?;
    let status = resp.status();
    if !status.is_success() {
        let text = resp.text().await.unwrap_or_default();
        return Err(server_error_text(status, &text));
    }
    Ok(resp)
}



#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backup_blob_roundtrip_and_rejects_wrong_key() {
        let key = key_bytes_from_hex(&"0123456789abcdef".repeat(4)).unwrap();
        let other = key_bytes_from_hex(&"fedcba9876543210".repeat(4)).unwrap();
        let plain = b"notable encrypted sync payload";
        let blob = encrypt_blob(&key, plain).unwrap();
        assert!(blob.starts_with(BLOB_MAGIC));
        assert!(!blob.windows(plain.len()).any(|w| w == plain));
        assert_eq!(decrypt_blob(&key, &blob).unwrap(), plain.as_slice());
        assert!(decrypt_blob(&other, &blob).is_err());
        let mut tampered = blob.clone();
        tampered[20] ^= 1;
        assert!(decrypt_blob(&key, &tampered).is_err());
        assert!(decrypt_blob(&key, b"bad").is_err());
    }

    #[test]
    fn default_cloud_server_url_used_when_unset() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        crate::db::test_prepare(&conn).unwrap();
        assert_eq!(stored_server_url(&conn), DEFAULT_CLOUD_SERVER_URL);
        crate::db::set_setting(&conn, "cloud_server_url", "https://example.com/").unwrap();
        assert_eq!(stored_server_url(&conn), "https://example.com");
    }

    #[test]
    fn server_url_normalization_and_rejections() {
        assert_eq!(
            normalize_server_url(" https://example.com/ ").unwrap(),
            "https://example.com"
        );
        assert!(normalize_server_url("example.com").is_err());
        assert!(normalize_server_url("").is_err());
        assert_eq!(hex_decode("00ff10").unwrap(), vec![0, 255, 16]);
        assert!(hex_decode("0").is_err());
    }
}
