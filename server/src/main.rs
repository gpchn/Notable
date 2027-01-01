use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::Argon2;
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use futures_util::StreamExt;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::path::{Path as FsPath, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::sync::mpsc;

const DEFAULT_DAILY_TOKEN_QUOTA: i64 = 1_000_000;
const DEFAULT_SNAPSHOT_RETENTION: usize = 10;

#[derive(Clone)]
struct AppState {
    inner: Arc<Inner>,
}

struct Inner {
    db: Mutex<Connection>,
    blobs_dir: PathBuf,
    max_upload: usize,
    admin_token: String,
    ai_upstream: Mutex<Option<AiUpstream>>,
}

#[derive(Clone)]
struct AiUpstream {
    base_url: String,
    api_key: Option<String>,
    client: reqwest::Client,
}

fn build_ai_client() -> reqwest::Client {
    reqwest::Client::builder()
        .connect_timeout(std::time::Duration::from_secs(10))
        .timeout(std::time::Duration::from_secs(180))
        .build()
        .expect("初始化 AI 代理客户端失败")
}

fn get_setting(conn: &Connection, key: &str) -> Option<String> {
    conn.query_row(
        "SELECT value FROM settings WHERE key = ?1",
        params![key],
        |r| r.get(0),
    )
    .optional()
    .ok()
    .flatten()
}

fn set_setting(conn: &Connection, key: &str, value: &str) -> Result<(), String> {
    conn.execute(
        "INSERT INTO settings(key, value) VALUES(?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )
    .map(|_| ())
    .map_err(|e| e.to_string())
}

fn daily_token_quota(conn: &Connection) -> i64 {
    get_setting(conn, "daily_token_quota")
        .and_then(|v| v.parse::<i64>().ok())
        .filter(|v| *v > 0)
        .unwrap_or(DEFAULT_DAILY_TOKEN_QUOTA)
}

fn snapshot_retention(conn: &Connection) -> usize {
    get_setting(conn, "snapshot_retention")
        .and_then(|v| v.parse::<usize>().ok())
        .map(|v| v.max(1))
        .unwrap_or(DEFAULT_SNAPSHOT_RETENTION)
}

fn registration_allowed(conn: &Connection) -> bool {
    get_setting(conn, "allow_registration")
        .map(|v| v != "0")
        .unwrap_or(true)
}

fn load_ai_upstream(conn: &Connection) -> Option<AiUpstream> {
    let base_url = get_setting(conn, "ai_base_url")
        .map(|v| v.trim().trim_end_matches('/').to_string())
        .filter(|v| !v.is_empty())?;
    let api_key = get_setting(conn, "ai_api_key")
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty());
    Some(AiUpstream {
        base_url,
        api_key,
        client: build_ai_client(),
    })
}

impl AppState {
    #[cfg(test)]
    fn new(data_dir: &FsPath, max_upload: usize, retention: usize) -> Result<Self, String> {
        Self::new_with_ai(data_dir, max_upload, retention, None)
    }

    fn new_with_ai(
        data_dir: &FsPath,
        max_upload: usize,
        retention: usize,
        ai_upstream: Option<AiUpstream>,
    ) -> Result<Self, String> {
        std::fs::create_dir_all(data_dir).map_err(|e| e.to_string())?;
        let blobs_dir = data_dir.join("blobs");
        std::fs::create_dir_all(&blobs_dir).map_err(|e| e.to_string())?;
        let conn = Connection::open(data_dir.join("server.db")).map_err(|e| e.to_string())?;
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             PRAGMA foreign_keys=ON;
             CREATE TABLE IF NOT EXISTS users(
               id INTEGER PRIMARY KEY AUTOINCREMENT,
               email TEXT NOT NULL UNIQUE COLLATE NOCASE,
               password_hash TEXT NOT NULL,
               created_at INTEGER NOT NULL
             );
             CREATE TABLE IF NOT EXISTS devices(
               id INTEGER PRIMARY KEY AUTOINCREMENT,
               user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
               name TEXT NOT NULL DEFAULT '',
               token_hash TEXT NOT NULL UNIQUE,
               created_at INTEGER NOT NULL,
               last_seen_at INTEGER NOT NULL
             );
             CREATE TABLE IF NOT EXISTS snapshots(
               id TEXT PRIMARY KEY,
               user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
               device_id INTEGER NOT NULL,
               size_bytes INTEGER NOT NULL,
               sha256 TEXT NOT NULL,
               created_at INTEGER NOT NULL,
               blob_path TEXT NOT NULL
             );
             CREATE INDEX IF NOT EXISTS idx_snapshots_user ON snapshots(user_id, created_at DESC);
             CREATE TABLE IF NOT EXISTS settings(
               key TEXT PRIMARY KEY,
               value TEXT NOT NULL
             );
             CREATE TABLE IF NOT EXISTS ai_usage(
               user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
               day TEXT NOT NULL,
               tokens INTEGER NOT NULL DEFAULT 0,
               requests INTEGER NOT NULL DEFAULT 0,
               PRIMARY KEY(user_id, day)
             );",
        )
        .map_err(|e| e.to_string())?;
        if get_setting(&conn, "snapshot_retention").is_none() {
            set_setting(&conn, "snapshot_retention", &retention.max(1).to_string())?;
        }
        if get_setting(&conn, "daily_token_quota").is_none() {
            set_setting(&conn, "daily_token_quota", &DEFAULT_DAILY_TOKEN_QUOTA.to_string())?;
        }
        if get_setting(&conn, "allow_registration").is_none() {
            set_setting(&conn, "allow_registration", "1")?;
        }
        if get_setting(&conn, "ai_base_url").is_none() {
            if let Some(ai) = &ai_upstream {
                set_setting(&conn, "ai_base_url", ai.base_url.trim_end_matches('/'))?;
                set_setting(&conn, "ai_api_key", ai.api_key.as_deref().unwrap_or(""))?;
            }
        }
        let loaded_upstream = load_ai_upstream(&conn);
        let admin_token = match std::env::var("NOTABLE_ADMIN_TOKEN")
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
        {
            Some(token) => token,
            None => match get_setting(&conn, "admin_token").filter(|v| !v.trim().is_empty()) {
                Some(token) => token,
                None => {
                    let token = random_hex(24).map_err(|e| e.message)?;
                    set_setting(&conn, "admin_token", &token)?;
                    token
                }
            },
        };
        Ok(Self {
            inner: Arc::new(Inner {
                db: Mutex::new(conn),
                blobs_dir,
                max_upload,
                admin_token,
                ai_upstream: Mutex::new(loaded_upstream),
            }),
        })
    }
}

struct ApiError {
    status: StatusCode,
    message: String,
}

impl ApiError {
    fn new(status: StatusCode, message: impl Into<String>) -> Self {
        Self {
            status,
            message: message.into(),
        }
    }
    fn bad(message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, message)
    }
    fn unauthorized() -> Self {
        Self::new(StatusCode::UNAUTHORIZED, "未登录或令牌无效")
    }
    fn not_found() -> Self {
        Self::new(StatusCode::NOT_FOUND, "未找到")
    }
    fn internal(err: impl std::fmt::Display) -> Self {
        Self::new(StatusCode::INTERNAL_SERVER_ERROR, err.to_string())
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.status, Json(json!({ "error": self.message }))).into_response()
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn random_hex(bytes: usize) -> Result<String, ApiError> {
    let mut buf = vec![0u8; bytes];
    getrandom::getrandom(&mut buf).map_err(|e| ApiError::internal(format!("随机数生成失败：{e}")))?;
    Ok(buf.iter().map(|b| format!("{b:02x}")).collect())
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn hash_password(password: &str) -> Result<String, ApiError> {
    let mut salt_bytes = [0u8; 16];
    getrandom::getrandom(&mut salt_bytes)
        .map_err(|e| ApiError::internal(format!("随机盐生成失败：{e}")))?;
    let salt = SaltString::encode_b64(&salt_bytes)
        .map_err(|e| ApiError::internal(format!("盐编码失败：{e}")))?;
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|hash| hash.to_string())
        .map_err(|e| ApiError::internal(format!("密码哈希失败：{e}")))
}

fn verify_password(password: &str, hash: &str) -> bool {
    PasswordHash::new(hash)
        .ok()
        .and_then(|parsed| Argon2::default().verify_password(password.as_bytes(), &parsed).ok())
        .is_some()
}

fn normalize_email(email: &str) -> Result<String, ApiError> {
    let email = email.trim().to_lowercase();
    if email.is_empty() || email.len() > 254 || !email.contains('@') || email.starts_with('@') || email.ends_with('@') {
        return Err(ApiError::bad("邮箱格式无效"));
    }
    Ok(email)
}

fn validate_password(password: &str) -> Result<(), ApiError> {
    if password.len() < 8 || password.len() > 256 {
        return Err(ApiError::bad("密码长度需为 8–256 个字符"));
    }
    Ok(())
}

fn create_device(conn: &Connection, user_id: i64, name: &str) -> Result<String, ApiError> {
    let token = random_hex(32)?;
    let now = now_ms();
    conn.execute(
        "INSERT INTO devices(user_id, name, token_hash, created_at, last_seen_at) VALUES(?1, ?2, ?3, ?4, ?4)",
        params![user_id, name.chars().take(80).collect::<String>(), sha256_hex(token.as_bytes()), now],
    )
    .map_err(ApiError::internal)?;
    Ok(token)
}

struct AuthInfo {
    user_id: i64,
    device_id: i64,
    email: String,
}

fn authenticate(state: &AppState, headers: &HeaderMap) -> Result<AuthInfo, ApiError> {
    let token = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .ok_or_else(ApiError::unauthorized)?;
    let conn = state.inner.db.lock().map_err(ApiError::internal)?;
    let row: Option<(i64, i64, String)> = conn
        .query_row(
            "SELECT d.id, d.user_id, u.email FROM devices d JOIN users u ON u.id = d.user_id WHERE d.token_hash = ?1",
            params![sha256_hex(token.as_bytes())],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()
        .map_err(ApiError::internal)?;
    let Some((device_id, user_id, email)) = row else {
        return Err(ApiError::unauthorized());
    };
    let _ = conn.execute(
        "UPDATE devices SET last_seen_at = ?1 WHERE id = ?2",
        params![now_ms(), device_id],
    );
    Ok(AuthInfo {
        user_id,
        device_id,
        email,
    })
}

#[derive(Deserialize)]
struct AuthRequest {
    email: String,
    password: String,
    #[serde(default)]
    device_name: String,
}

async fn register(
    State(state): State<AppState>,
    Json(req): Json<AuthRequest>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let email = normalize_email(&req.email)?;
    validate_password(&req.password)?;
    let password_hash = hash_password(&req.password)?;
    let conn = state.inner.db.lock().map_err(ApiError::internal)?;
    if !registration_allowed(&conn) {
        return Err(ApiError::new(StatusCode::FORBIDDEN, "服务端已关闭注册"));
    }
    let created = conn.execute(
        "INSERT INTO users(email, password_hash, created_at) VALUES(?1, ?2, ?3)",
        params![email, password_hash, now_ms()],
    );
    if let Err(err) = created {
        if matches!(err, rusqlite::Error::SqliteFailure(e, _) if e.code == rusqlite::ErrorCode::ConstraintViolation) {
            return Err(ApiError::new(StatusCode::CONFLICT, "该邮箱已注册"));
        }
        return Err(ApiError::internal(err));
    }
    let user_id = conn.last_insert_rowid();
    let token = create_device(&conn, user_id, &req.device_name)?;
    Ok(Json(json!({
        "user": { "id": user_id, "email": email },
        "device_token": token
    })))
}

async fn login(
    State(state): State<AppState>,
    Json(req): Json<AuthRequest>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let email = normalize_email(&req.email)?;
    let conn = state.inner.db.lock().map_err(ApiError::internal)?;
    let row: Option<(i64, String)> = conn
        .query_row(
            "SELECT id, password_hash FROM users WHERE email = ?1",
            params![email],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(ApiError::internal)?;
    let Some((user_id, password_hash)) = row else {
        return Err(ApiError::new(StatusCode::UNAUTHORIZED, "邮箱或密码错误"));
    };
    if !verify_password(&req.password, &password_hash) {
        return Err(ApiError::new(StatusCode::UNAUTHORIZED, "邮箱或密码错误"));
    }
    let token = create_device(&conn, user_id, &req.device_name)?;
    Ok(Json(json!({
        "user": { "id": user_id, "email": email },
        "device_token": token
    })))
}

async fn me(State(state): State<AppState>, headers: HeaderMap) -> Result<Json<serde_json::Value>, ApiError> {
    let auth = authenticate(&state, &headers)?;
    Ok(Json(json!({
        "user": { "id": auth.user_id, "email": auth.email },
        "device_id": auth.device_id
    })))
}

async fn health() -> Json<serde_json::Value> {
    Json(json!({ "status": "ok" }))
}

#[derive(Serialize, Deserialize, Clone, Debug)]
struct CloudSnapshot {
    id: String,
    size_bytes: i64,
    sha256: String,
    created_at: i64,
}

fn cleanup_old_snapshots(state: &AppState, conn: &Connection, user_id: i64) -> Result<(), ApiError> {
    let retention = snapshot_retention(conn) as i64;
    let mut stmt = conn
        .prepare("SELECT id, blob_path FROM snapshots WHERE user_id = ?1 ORDER BY created_at DESC, rowid DESC LIMIT -1 OFFSET ?2")
        .map_err(ApiError::internal)?;
    let old: Vec<(String, String)> = stmt
        .query_map(params![user_id, retention], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .map_err(ApiError::internal)?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(ApiError::internal)?;
    drop(stmt);
    for (id, blob_path) in old {
        conn.execute("DELETE FROM snapshots WHERE id = ?1", params![id])
            .map_err(ApiError::internal)?;
        let _ = std::fs::remove_file(state.inner.blobs_dir.join(blob_path));
    }
    Ok(())
}

async fn upload_snapshot(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<CloudSnapshot>, ApiError> {
    let auth = authenticate(&state, &headers)?;
    if body.is_empty() {
        return Err(ApiError::bad("快照内容为空"));
    }
    if body.len() > state.inner.max_upload {
        return Err(ApiError::new(StatusCode::PAYLOAD_TOO_LARGE, "快照超过大小限制"));
    }
    let id = random_hex(12)?;
    let rel_path = format!("{}/{}.bin", auth.user_id, id);
    let dir = state.inner.blobs_dir.join(auth.user_id.to_string());
    tokio::fs::create_dir_all(&dir)
        .await
        .map_err(|e| ApiError::internal(format!("创建存储目录失败：{e}")))?;
    tokio::fs::write(state.inner.blobs_dir.join(&rel_path), &body)
        .await
        .map_err(|e| ApiError::internal(format!("写入快照失败：{e}")))?;
    let sha256 = sha256_hex(&body);
    let created_at = now_ms();
    let size_bytes = body.len() as i64;
    let result = (|| -> Result<(), ApiError> {
        let conn = state.inner.db.lock().map_err(ApiError::internal)?;
        conn.execute(
            "INSERT INTO snapshots(id, user_id, device_id, size_bytes, sha256, created_at, blob_path) VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![id, auth.user_id, auth.device_id, size_bytes, sha256, created_at, rel_path],
        )
        .map_err(ApiError::internal)?;
        cleanup_old_snapshots(&state, &conn, auth.user_id)?;
        Ok(())
    })();
    if let Err(err) = result {
        let _ = std::fs::remove_file(state.inner.blobs_dir.join(&rel_path));
        return Err(err);
    }
    Ok(Json(CloudSnapshot {
        id,
        size_bytes,
        sha256,
        created_at,
    }))
}

async fn list_snapshots(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, ApiError> {
    let auth = authenticate(&state, &headers)?;
    let conn = state.inner.db.lock().map_err(ApiError::internal)?;
    let mut stmt = conn
        .prepare("SELECT id, size_bytes, sha256, created_at FROM snapshots WHERE user_id = ?1 ORDER BY created_at DESC, rowid DESC")
        .map_err(ApiError::internal)?;
    let snapshots: Vec<CloudSnapshot> = stmt
        .query_map(params![auth.user_id], |r| {
            Ok(CloudSnapshot {
                id: r.get(0)?,
                size_bytes: r.get(1)?,
                sha256: r.get(2)?,
                created_at: r.get(3)?,
            })
        })
        .map_err(ApiError::internal)?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(ApiError::internal)?;
    Ok(Json(json!({ "snapshots": snapshots })))
}

async fn download_snapshot(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Response, ApiError> {
    let auth = authenticate(&state, &headers)?;
    let (rel_path, sha256): (String, String) = {
        let conn = state.inner.db.lock().map_err(ApiError::internal)?;
        conn.query_row(
            "SELECT blob_path, sha256 FROM snapshots WHERE id = ?1 AND user_id = ?2",
            params![id, auth.user_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(ApiError::internal)?
        .ok_or_else(ApiError::not_found)?
    };
    let bytes = tokio::fs::read(state.inner.blobs_dir.join(rel_path))
        .await
        .map_err(|_| ApiError::not_found())?;
    let mut response = Response::new(axum::body::Body::from(bytes));
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        header::HeaderValue::from_static("application/octet-stream"),
    );
    if let Ok(value) = header::HeaderValue::from_str(&sha256) {
        response.headers_mut().insert("x-content-sha256", value);
    }
    Ok(response)
}

async fn delete_snapshot(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let auth = authenticate(&state, &headers)?;
    let conn = state.inner.db.lock().map_err(ApiError::internal)?;
    let rel_path: Option<String> = conn
        .query_row(
            "SELECT blob_path FROM snapshots WHERE id = ?1 AND user_id = ?2",
            params![id, auth.user_id],
            |r| r.get(0),
        )
        .optional()
        .map_err(ApiError::internal)?;
    let Some(rel_path) = rel_path else {
        return Err(ApiError::not_found());
    };
    conn.execute("DELETE FROM snapshots WHERE id = ?1", params![id])
        .map_err(ApiError::internal)?;
    let _ = std::fs::remove_file(state.inner.blobs_dir.join(rel_path));
    Ok(StatusCode::NO_CONTENT)
}

fn estimate_tokens(request_len: usize, response_len: usize) -> i64 {
    (((request_len + response_len) / 4).max(1)) as i64
}

fn tokens_from_usage(value: &Value) -> Option<i64> {
    let usage = value.get("usage")?;
    if !usage.is_object() {
        return None;
    }
    if let Some(total) = usage.get("total_tokens").and_then(Value::as_i64) {
        if total > 0 {
            return Some(total);
        }
    }
    let prompt = usage.get("prompt_tokens").and_then(Value::as_i64).unwrap_or(0);
    let completion = usage
        .get("completion_tokens")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    let total = prompt + completion;
    (total > 0).then_some(total)
}

fn tokens_from_sse_line(line: &[u8]) -> Option<i64> {
    let line = std::str::from_utf8(line).ok()?.trim();
    let data = line.strip_prefix("data:")?.trim();
    if data.is_empty() || data == "[DONE]" {
        return None;
    }
    let value: Value = serde_json::from_str(data).ok()?;
    tokens_from_usage(&value)
}

fn record_ai_usage(state: &AppState, user_id: i64, tokens: i64) {
    if let Ok(conn) = state.inner.db.lock() {
        let _ = conn.execute(
            "INSERT INTO ai_usage(user_id, day, tokens, requests) VALUES(?1, date('now'), ?2, 1)
             ON CONFLICT(user_id, day) DO UPDATE SET tokens = tokens + excluded.tokens, requests = requests + excluded.requests",
            params![user_id, tokens.max(0)],
        );
    }
}

fn used_tokens_today(conn: &Connection, user_id: i64) -> i64 {
    conn.query_row(
        "SELECT tokens FROM ai_usage WHERE user_id = ?1 AND day = date('now')",
        params![user_id],
        |r| r.get(0),
    )
    .optional()
    .ok()
    .flatten()
    .unwrap_or(0)
}

fn next_reset_at(conn: &Connection) -> i64 {
    conn.query_row(
        "SELECT CAST(strftime('%s', 'now', 'start of day', '+1 day') AS INTEGER) * 1000",
        [],
        |r| r.get(0),
    )
    .unwrap_or(0)
}

async fn my_quota(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    let auth = authenticate(&state, &headers)?;
    let conn = state.inner.db.lock().map_err(ApiError::internal)?;
    let used = used_tokens_today(&conn, auth.user_id);
    let limit = daily_token_quota(&conn);
    Ok(Json(json!({
        "used": used,
        "limit": limit,
        "remaining": (limit - used).max(0),
        "period": "day",
        "reset_at": next_reset_at(&conn)
    })))
}

async fn ai_chat_completions(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, ApiError> {
    let auth = authenticate(&state, &headers)?;
    let upstream = state
        .inner
        .ai_upstream
        .lock()
        .map_err(ApiError::internal)?
        .clone()
        .ok_or_else(|| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "服务端未配置 AI 代理上游"))?;
    {
        let conn = state.inner.db.lock().map_err(ApiError::internal)?;
        let used = used_tokens_today(&conn, auth.user_id);
        let limit = daily_token_quota(&conn);
        if used >= limit {
            return Err(ApiError::new(
                StatusCode::TOO_MANY_REQUESTS,
                format!("今日 Notable AI 额度已用完（{used}/{limit} tokens），明日重置"),
            ));
        }
    }
    let is_stream = serde_json::from_slice::<Value>(&body)
        .ok()
        .and_then(|v| v.get("stream").and_then(Value::as_bool))
        .unwrap_or(false);
    let request_len = body.len();
    let url = format!("{}/chat/completions", upstream.base_url.trim_end_matches('/'));
    let mut request = upstream
        .client
        .post(&url)
        .header(header::CONTENT_TYPE, "application/json")
        .body(body);
    if let Some(key) = &upstream.api_key {
        request = request.bearer_auth(key);
    }
    let upstream_resp = request
        .send()
        .await
        .map_err(|e| ApiError::new(StatusCode::BAD_GATEWAY, format!("AI 上游请求失败：{e}")))?;
    let status = upstream_resp.status();
    let content_type = upstream_resp.headers().get(header::CONTENT_TYPE).cloned();
    if !status.is_success() {
        let bytes = upstream_resp
            .bytes()
            .await
            .map_err(|e| ApiError::new(StatusCode::BAD_GATEWAY, format!("读取 AI 上游响应失败：{e}")))?;
        let mut response = Response::new(axum::body::Body::from(bytes));
        *response.status_mut() = status;
        if let Some(ct) = content_type {
            response.headers_mut().insert(header::CONTENT_TYPE, ct);
        }
        return Ok(response);
    }
    if !is_stream {
        let bytes = upstream_resp
            .bytes()
            .await
            .map_err(|e| ApiError::new(StatusCode::BAD_GATEWAY, format!("读取 AI 上游响应失败：{e}")))?;
        let tokens = serde_json::from_slice::<Value>(&bytes)
            .ok()
            .and_then(|v| tokens_from_usage(&v))
            .unwrap_or_else(|| estimate_tokens(request_len, bytes.len()));
        record_ai_usage(&state, auth.user_id, tokens);
        let mut response = Response::new(axum::body::Body::from(bytes));
        *response.status_mut() = status;
        if let Some(ct) = content_type {
            response.headers_mut().insert(header::CONTENT_TYPE, ct);
        }
        return Ok(response);
    }
    let (tx, rx) = mpsc::channel::<Result<Bytes, std::io::Error>>(16);
    let task_state = state.clone();
    let user_id = auth.user_id;
    tokio::spawn(async move {
        let mut stream = upstream_resp.bytes_stream();
        let mut pending: Vec<u8> = Vec::new();
        let mut total_len = 0usize;
        let mut usage_tokens: Option<i64> = None;
        while let Some(item) = stream.next().await {
            match item {
                Ok(chunk) => {
                    total_len += chunk.len();
                    pending.extend_from_slice(&chunk);
                    while let Some(pos) = pending.iter().position(|&b| b == b'\n') {
                        let line: Vec<u8> = pending.drain(..=pos).collect();
                        let line = &line[..line.len().saturating_sub(1)];
                        if let Some(tokens) = tokens_from_sse_line(line) {
                            usage_tokens = Some(tokens);
                        }
                    }
                    if pending.len() > 256 * 1024 {
                        pending.clear();
                    }
                    if tx.send(Ok(chunk)).await.is_err() {
                        break;
                    }
                }
                Err(err) => {
                    let _ = tx
                        .send(Err(std::io::Error::other(err.to_string())))
                        .await;
                    break;
                }
            }
        }
        if let Some(tokens) = tokens_from_sse_line(&pending) {
            usage_tokens = Some(tokens);
        }
        let tokens = usage_tokens.unwrap_or_else(|| estimate_tokens(request_len, total_len));
        record_ai_usage(&task_state, user_id, tokens);
    });
    let stream = futures_util::stream::unfold(rx, |mut rx| async move {
        rx.recv().await.map(|item| (item, rx))
    });
    let mut response = Response::new(axum::body::Body::from_stream(stream));
    *response.status_mut() = status;
    if let Some(ct) = content_type {
        response.headers_mut().insert(header::CONTENT_TYPE, ct);
    }
    Ok(response)
}

fn authenticate_admin(state: &AppState, headers: &HeaderMap) -> Result<(), ApiError> {
    let token = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .ok_or_else(ApiError::unauthorized)?;
    if token == state.inner.admin_token {
        Ok(())
    } else {
        Err(ApiError::new(StatusCode::UNAUTHORIZED, "管理令牌无效"))
    }
}

async fn admin_page() -> Html<&'static str> {
    Html(include_str!("admin.html"))
}

fn admin_overview_value(state: &AppState) -> Result<Value, ApiError> {
    let conn = state.inner.db.lock().map_err(ApiError::internal)?;
    let mut stmt = conn
        .prepare(
            "SELECT u.id, u.email, u.created_at,
               (SELECT COUNT(*) FROM devices d WHERE d.user_id = u.id),
               (SELECT COUNT(*) FROM snapshots s WHERE s.user_id = u.id),
               COALESCE((SELECT tokens FROM ai_usage a WHERE a.user_id = u.id AND a.day = date('now')), 0),
               COALESCE((SELECT requests FROM ai_usage a WHERE a.user_id = u.id AND a.day = date('now')), 0)
             FROM users u ORDER BY u.id",
        )
        .map_err(ApiError::internal)?;
    let users: Vec<Value> = stmt
        .query_map([], |r| {
            Ok(json!({
                "id": r.get::<_, i64>(0)?,
                "email": r.get::<_, String>(1)?,
                "created_at": r.get::<_, i64>(2)?,
                "devices": r.get::<_, i64>(3)?,
                "snapshots": r.get::<_, i64>(4)?,
                "tokens_today": r.get::<_, i64>(5)?,
                "requests_today": r.get::<_, i64>(6)?,
            }))
        })
        .map_err(ApiError::internal)?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(ApiError::internal)?;
    drop(stmt);
    let (user_count, device_count, snapshot_count, tokens_today): (i64, i64, i64, i64) = conn
        .query_row(
            "SELECT (SELECT COUNT(*) FROM users),
                    (SELECT COUNT(*) FROM devices),
                    (SELECT COUNT(*) FROM snapshots),
                    (SELECT COALESCE(SUM(tokens), 0) FROM ai_usage WHERE day = date('now'))",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .map_err(ApiError::internal)?;
    Ok(json!({
        "settings": {
            "ai_base_url": get_setting(&conn, "ai_base_url").unwrap_or_default(),
            "has_ai_api_key": get_setting(&conn, "ai_api_key").map(|v| !v.trim().is_empty()).unwrap_or(false),
            "daily_token_quota": daily_token_quota(&conn),
            "snapshot_retention": snapshot_retention(&conn),
            "allow_registration": registration_allowed(&conn),
        },
        "stats": {
            "users": user_count,
            "devices": device_count,
            "snapshots": snapshot_count,
            "tokens_today": tokens_today,
        },
        "users": users,
    }))
}

async fn admin_overview(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    authenticate_admin(&state, &headers)?;
    Ok(Json(admin_overview_value(&state)?))
}

#[derive(Deserialize)]
struct AdminSettingsUpdate {
    ai_base_url: String,
    #[serde(default)]
    ai_api_key: Option<String>,
    #[serde(default)]
    clear_ai_api_key: bool,
    #[serde(default)]
    daily_token_quota: Option<i64>,
    #[serde(default)]
    snapshot_retention: Option<i64>,
    #[serde(default)]
    allow_registration: Option<bool>,
}

async fn admin_update_settings(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<AdminSettingsUpdate>,
) -> Result<Json<Value>, ApiError> {
    authenticate_admin(&state, &headers)?;
    let base_url = req.ai_base_url.trim().trim_end_matches('/').to_string();
    if !base_url.is_empty()
        && !base_url.starts_with("http://")
        && !base_url.starts_with("https://")
    {
        return Err(ApiError::bad("AI 上游地址需以 http:// 或 https:// 开头"));
    }
    if req.daily_token_quota.is_some_and(|q| q <= 0) {
        return Err(ApiError::bad("每日 Token 额度必须大于 0"));
    }
    if req.snapshot_retention.is_some_and(|r| r <= 0) {
        return Err(ApiError::bad("快照保留数量必须大于 0"));
    }
    {
        let conn = state.inner.db.lock().map_err(ApiError::internal)?;
        set_setting(&conn, "ai_base_url", &base_url).map_err(ApiError::internal)?;
        if req.clear_ai_api_key {
            set_setting(&conn, "ai_api_key", "").map_err(ApiError::internal)?;
        } else if let Some(key) = req.ai_api_key.as_deref().map(str::trim).filter(|k| !k.is_empty()) {
            set_setting(&conn, "ai_api_key", key).map_err(ApiError::internal)?;
        }
        if let Some(quota) = req.daily_token_quota {
            set_setting(&conn, "daily_token_quota", &quota.to_string()).map_err(ApiError::internal)?;
        }
        if let Some(retention) = req.snapshot_retention {
            set_setting(&conn, "snapshot_retention", &retention.to_string())
                .map_err(ApiError::internal)?;
        }
        if let Some(allow) = req.allow_registration {
            set_setting(&conn, "allow_registration", if allow { "1" } else { "0" })
                .map_err(ApiError::internal)?;
        }
        let loaded = load_ai_upstream(&conn);
        *state.inner.ai_upstream.lock().map_err(ApiError::internal)? = loaded;
    }
    Ok(Json(admin_overview_value(&state)?))
}

async fn admin_delete_user(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    authenticate_admin(&state, &headers)?;
    {
        let conn = state.inner.db.lock().map_err(ApiError::internal)?;
        let changed = conn
            .execute("DELETE FROM users WHERE id = ?1", params![id])
            .map_err(ApiError::internal)?;
        if changed == 0 {
            return Err(ApiError::not_found());
        }
    }
    let _ = std::fs::remove_dir_all(state.inner.blobs_dir.join(id.to_string()));
    Ok(StatusCode::NO_CONTENT)
}

fn app(state: AppState) -> Router {
    let max_upload = state.inner.max_upload;
    Router::new()
        .route("/health", get(health))
        .route("/v1/auth/register", post(register))
        .route("/v1/auth/login", post(login))
        .route("/v1/me", get(me))
        .route("/v1/me/quota", get(my_quota))
        .route("/v1/snapshots", get(list_snapshots).post(upload_snapshot))
        .route("/v1/snapshots/:id", get(download_snapshot).delete(delete_snapshot))
        .route("/v1/ai/chat/completions", post(ai_chat_completions))
        .route("/admin", get(admin_page))
        .route("/admin/api/overview", get(admin_overview))
        .route("/admin/api/settings", put(admin_update_settings))
        .route("/admin/api/users/:id", delete(admin_delete_user))
        .layer(DefaultBodyLimit::max(max_upload))
        .with_state(state)
}

#[tokio::main]
async fn main() {
    let bind = std::env::var("NOTABLE_BIND").unwrap_or_else(|_| "127.0.0.1:8787".to_string());
    let data_dir = std::env::var("NOTABLE_DATA_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("data"));
    let max_upload = std::env::var("NOTABLE_MAX_SNAPSHOT_BYTES")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(100 * 1024 * 1024);
    let retention = std::env::var("NOTABLE_SNAPSHOT_RETENTION")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(10);
    let ai_upstream = std::env::var("NOTABLE_AI_BASE_URL")
        .ok()
        .map(|base_url| AiUpstream {
            base_url: base_url.trim_end_matches('/').to_string(),
            api_key: std::env::var("NOTABLE_AI_API_KEY")
                .ok()
                .map(|key| key.trim().to_string())
                .filter(|key| !key.is_empty()),
            client: reqwest::Client::builder()
                .connect_timeout(std::time::Duration::from_secs(10))
                .timeout(std::time::Duration::from_secs(180))
                .build()
                .expect("初始化 AI 代理客户端失败"),
        });
    let state = AppState::new_with_ai(&data_dir, max_upload, retention, ai_upstream)
        .expect("初始化服务端数据失败");
    let listener = tokio::net::TcpListener::bind(&bind)
        .await
        .expect("绑定监听地址失败");
    println!("notable-server listening on http://{bind}");
    println!("admin UI: http://{bind}/admin");
    if std::env::var("NOTABLE_ADMIN_TOKEN")
        .ok()
        .map(|v| v.trim().is_empty())
        .unwrap_or(true)
    {
        println!("admin token: {}", state.inner.admin_token);
    }
    axum::serve(listener, app(state))
        .await
        .expect("服务运行失败");
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::Request;
    use tower::ServiceExt;

    fn temp_state(name: &str) -> (AppState, PathBuf) {
        let dir = std::env::temp_dir().join(format!(
            "notable_server_test_{name}_{}_{}",
            std::process::id(),
            now_ms()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        (AppState::new(&dir, 1024 * 1024, 10).unwrap(), dir)
    }

    async fn read_json(resp: Response) -> serde_json::Value {
        let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        serde_json::from_slice(&bytes).unwrap()
    }

    async fn request(
        router: &Router,
        method: &str,
        uri: &str,
        token: Option<&str>,
        body: Body,
    ) -> Response {
        let mut builder = Request::builder().method(method).uri(uri);
        if let Some(token) = token {
            builder = builder.header("authorization", format!("Bearer {token}"));
        }
        if method == "POST" && !uri.ends_with("/snapshots") {
            builder = builder.header("content-type", "application/json");
        }
        router
            .clone()
            .oneshot(builder.body(body).unwrap())
            .await
            .unwrap()
    }

    async fn register_user(router: &Router, email: &str) -> String {
        let resp = request(
            router,
            "POST",
            "/v1/auth/register",
            None,
            Body::from(json!({ "email": email, "password": "password123", "device_name": "test" }).to_string()),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::OK);
        read_json(resp).await["device_token"].as_str().unwrap().to_string()
    }

    #[tokio::test]
    async fn auth_register_login_and_me() {
        let (state, dir) = temp_state("auth");
        let router = app(state);
        let token = register_user(&router, "A@Example.com").await;
        let me = request(&router, "GET", "/v1/me", Some(&token), Body::empty()).await;
        assert_eq!(me.status(), StatusCode::OK);
        assert_eq!(read_json(me).await["user"]["email"], "a@example.com");

        let dup = request(
            &router,
            "POST",
            "/v1/auth/register",
            None,
            Body::from(json!({ "email": "a@example.com", "password": "password123" }).to_string()),
        )
        .await;
        assert_eq!(dup.status(), StatusCode::CONFLICT);

        let wrong = request(
            &router,
            "POST",
            "/v1/auth/login",
            None,
            Body::from(json!({ "email": "a@example.com", "password": "wrongpass" }).to_string()),
        )
        .await;
        assert_eq!(wrong.status(), StatusCode::UNAUTHORIZED);

        let login = request(
            &router,
            "POST",
            "/v1/auth/login",
            None,
            Body::from(json!({ "email": "a@example.com", "password": "password123" }).to_string()),
        )
        .await;
        assert_eq!(login.status(), StatusCode::OK);
        assert!(read_json(login).await["device_token"].as_str().is_some());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn snapshots_roundtrip_and_isolated_per_user() {
        let (state, dir) = temp_state("snapshots");
        let router = app(state);
        let alice = register_user(&router, "alice@example.com").await;
        let bob = register_user(&router, "bob@example.com").await;

        let payload = b"encrypted-blob-bytes".to_vec();
        let up = request(&router, "POST", "/v1/snapshots", Some(&alice), Body::from(payload.clone())).await;
        assert_eq!(up.status(), StatusCode::OK);
        let snap = read_json(up).await;
        let id = snap["id"].as_str().unwrap().to_string();
        assert_eq!(snap["size_bytes"], payload.len() as i64);
        assert_eq!(snap["sha256"], sha256_hex(&payload));

        let list = request(&router, "GET", "/v1/snapshots", Some(&alice), Body::empty()).await;
        let list_json = read_json(list).await;
        assert_eq!(list_json["snapshots"].as_array().unwrap().len(), 1);

        let down = request(&router, "GET", &format!("/v1/snapshots/{id}"), Some(&alice), Body::empty()).await;
        assert_eq!(down.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(down.into_body(), usize::MAX).await.unwrap();
        assert_eq!(bytes.as_ref(), payload.as_slice());

        let bob_list = request(&router, "GET", "/v1/snapshots", Some(&bob), Body::empty()).await;
        assert_eq!(read_json(bob_list).await["snapshots"].as_array().unwrap().len(), 0);
        let bob_down = request(&router, "GET", &format!("/v1/snapshots/{id}"), Some(&bob), Body::empty()).await;
        assert_eq!(bob_down.status(), StatusCode::NOT_FOUND);
        let bob_del = request(&router, "DELETE", &format!("/v1/snapshots/{id}"), Some(&bob), Body::empty()).await;
        assert_eq!(bob_del.status(), StatusCode::NOT_FOUND);

        let no_auth = request(&router, "GET", "/v1/snapshots", None, Body::empty()).await;
        assert_eq!(no_auth.status(), StatusCode::UNAUTHORIZED);

        let del = request(&router, "DELETE", &format!("/v1/snapshots/{id}"), Some(&alice), Body::empty()).await;
        assert_eq!(del.status(), StatusCode::NO_CONTENT);
        let list = request(&router, "GET", "/v1/snapshots", Some(&alice), Body::empty()).await;
        assert_eq!(read_json(list).await["snapshots"].as_array().unwrap().len(), 0);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn ai_proxy_requires_auth_and_forwards_to_upstream() {
        let upstream = Router::new().route(
            "/v1/chat/completions",
            post(|Json(_payload): Json<serde_json::Value>| async {
                Json(json!({ "choices": [{ "message": { "role": "assistant", "content": "ok" } }] }))
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, upstream).await;
        });
        let dir = std::env::temp_dir().join(format!(
            "notable_server_test_ai_{}_{}",
            std::process::id(),
            now_ms()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let ai = AiUpstream {
            base_url: format!("http://{addr}/v1"),
            api_key: Some("upstream-secret".into()),
            client: reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(10))
                .build()
                .unwrap(),
        };
        let state = AppState::new_with_ai(&dir, 1024 * 1024, 10, Some(ai)).unwrap();
        let router = app(state);
        let token = register_user(&router, "ai@example.com").await;

        let unauth = request(
            &router,
            "POST",
            "/v1/ai/chat/completions",
            None,
            Body::from("{}"),
        )
        .await;
        assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);

        let resp = request(
            &router,
            "POST",
            "/v1/ai/chat/completions",
            Some(&token),
            Body::from(json!({ "model": "m", "messages": [] }).to_string()),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::OK);
        let value = read_json(resp).await;
        assert_eq!(value["choices"][0]["message"]["content"], "ok");

        let quota = request(&router, "GET", "/v1/me/quota", Some(&token), Body::empty()).await;
        assert_eq!(quota.status(), StatusCode::OK);
        let quota_value = read_json(quota).await;
        assert!(quota_value["used"].as_i64().unwrap() > 0);
        assert_eq!(quota_value["limit"], DEFAULT_DAILY_TOKEN_QUOTA);
        assert_eq!(
            quota_value["remaining"].as_i64().unwrap(),
            DEFAULT_DAILY_TOKEN_QUOTA - quota_value["used"].as_i64().unwrap()
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn admin_ui_requires_token_and_can_update_settings_and_delete_users() {
        let dir = std::env::temp_dir().join(format!(
            "notable_server_test_admin_{}_{}",
            std::process::id(),
            now_ms()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let state = AppState::new(&dir, 1024 * 1024, 10).unwrap();
        let admin_token = state.inner.admin_token.clone();
        let router = app(state);

        let page = router
            .clone()
            .oneshot(Request::builder().uri("/admin").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(page.status(), StatusCode::OK);
        let html = axum::body::to_bytes(page.into_body(), usize::MAX).await.unwrap();
        assert!(String::from_utf8_lossy(&html).contains("Notable Server"));

        let unauth = request(&router, "GET", "/admin/api/overview", None, Body::empty()).await;
        assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);

        let overview = request(
            &router,
            "GET",
            "/admin/api/overview",
            Some(&admin_token),
            Body::empty(),
        )
        .await;
        assert_eq!(overview.status(), StatusCode::OK);
        let value = read_json(overview).await;
        assert_eq!(value["settings"]["daily_token_quota"], DEFAULT_DAILY_TOKEN_QUOTA);

        let update = Request::builder()
            .method("PUT")
            .uri("/admin/api/settings")
            .header("authorization", format!("Bearer {admin_token}"))
            .header("content-type", "application/json")
            .body(Body::from(
                json!({
                    "ai_base_url": "https://example.com/v1",
                    "ai_api_key": "secret",
                    "daily_token_quota": 5000,
                    "snapshot_retention": 3,
                    "allow_registration": false
                })
                .to_string(),
            ))
            .unwrap();
        let updated = router.clone().oneshot(update).await.unwrap();
        assert_eq!(updated.status(), StatusCode::OK);
        let updated_value = read_json(updated).await;
        assert_eq!(updated_value["settings"]["daily_token_quota"], 5000);
        assert_eq!(updated_value["settings"]["snapshot_retention"], 3);
        assert_eq!(updated_value["settings"]["allow_registration"], false);
        assert_eq!(updated_value["settings"]["has_ai_api_key"], true);

        let blocked = request(
            &router,
            "POST",
            "/v1/auth/register",
            None,
            Body::from(json!({ "email": "blocked@example.com", "password": "password123" }).to_string()),
        )
        .await;
        assert_eq!(blocked.status(), StatusCode::FORBIDDEN);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn snapshot_retention_keeps_latest() {
        let dir = std::env::temp_dir().join(format!(
            "notable_server_test_retention_{}_{}",
            std::process::id(),
            now_ms()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let state = AppState::new(&dir, 1024 * 1024, 2).unwrap();
        let router = app(state);
        let token = register_user(&router, "ret@example.com").await;
        for i in 0..4 {
            let resp = request(
                &router,
                "POST",
                "/v1/snapshots",
                Some(&token),
                Body::from(format!("snapshot-{i}")),
            )
            .await;
            assert_eq!(resp.status(), StatusCode::OK);
        }
        let list = request(&router, "GET", "/v1/snapshots", Some(&token), Body::empty()).await;
        let list_json = read_json(list).await;
        let items = list_json["snapshots"].as_array().unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0]["sha256"], sha256_hex(b"snapshot-3"));
        let _ = std::fs::remove_dir_all(dir);
    }
}
