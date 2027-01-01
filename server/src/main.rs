use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::Argon2;
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path, Query, Request, State};
use axum::http::{header, HeaderMap, Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use futures_util::StreamExt;
use lettre::message::Mailbox;
use lettre::transport::smtp::authentication::Credentials;
use lettre::transport::smtp::client::{Tls, TlsParameters};
use lettre::{Message, SmtpTransport, Transport};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::{Path as FsPath, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::sync::mpsc;

const DEFAULT_DAILY_TOKEN_QUOTA: i64 = 1_000_000;
const DEFAULT_SNAPSHOT_RETENTION: usize = 10;
const MAX_AI_COMPLETION_TOKENS: i64 = 16_384;
const SYNC_PROTOCOL_VERSION: &str = "3";

#[derive(Clone)]
struct SmtpConfig {
    host: String,
    port: u16,
    security: String,
    username: String,
    password: String,
    from: String,
}

fn smtp_config(conn: &Connection) -> Result<SmtpConfig, String> {
    let host = get_setting(conn, "smtp_host")
        .unwrap_or_default()
        .trim()
        .to_string();
    if host.is_empty() {
        return Err("未配置 SMTP 服务器".into());
    }
    let port = get_setting(conn, "smtp_port")
        .and_then(|v| v.trim().parse::<u16>().ok())
        .filter(|p| *p > 0)
        .unwrap_or(465);
    let security = match get_setting(conn, "smtp_security")
        .unwrap_or_else(|| "tls".to_string())
        .trim()
        .to_ascii_lowercase()
        .as_str()
    {
        "starttls" => "starttls",
        "none" => "none",
        _ => "tls",
    }
    .to_string();
    let username = get_setting(conn, "smtp_user")
        .unwrap_or_default()
        .trim()
        .to_string();
    let password = get_setting(conn, "smtp_pass").unwrap_or_default();
    let from = get_setting(conn, "smtp_from")
        .unwrap_or_default()
        .trim()
        .to_string();
    let from = if from.is_empty() { username.clone() } else { from };
    if from.is_empty() {
        return Err("未配置发件人地址".into());
    }
    Ok(SmtpConfig {
        host,
        port,
        security,
        username,
        password,
        from,
    })
}

fn email_verification_enabled(conn: &Connection) -> bool {
    get_setting(conn, "email_verification_enabled")
        .map(|v| v == "1")
        .unwrap_or(false)
}

fn verification_code() -> Result<String, ApiError> {
    let mut bytes = [0u8; 4];
    getrandom::getrandom(&mut bytes)
        .map_err(|e| ApiError::internal(format!("随机验证码生成失败：{e}")))?;
    let value = u32::from_le_bytes(bytes) % 1_000_000;
    Ok(format!("{value:06}"))
}

fn send_verification_code(config: &SmtpConfig, to: &str, code: &str) -> Result<(), String> {
    let mut builder = SmtpTransport::builder_dangerous(&config.host).port(config.port);
    builder = match config.security.as_str() {
        "starttls" => {
            let tls_params = TlsParameters::new(config.host.clone())
                .map_err(|e| format!("SMTP TLS 配置失败：{e}"))?;
            builder.tls(Tls::Required(tls_params))
        }
        "none" => builder,
        _ => {
            let tls_params = TlsParameters::new(config.host.clone())
                .map_err(|e| format!("SMTP TLS 配置失败：{e}"))?;
            builder.tls(Tls::Wrapper(tls_params))
        }
    };
    if !config.username.is_empty() {
        builder = builder.credentials(Credentials::new(
            config.username.clone(),
            config.password.clone(),
        ));
    }
    let mailer = builder.build();
    let from: Mailbox = config
        .from
        .parse()
        .map_err(|e| format!("发件人地址无效：{e}"))?;
    let to: Mailbox = to.parse().map_err(|e| format!("收件人地址无效：{e}"))?;
    let email = Message::builder()
        .from(from)
        .to(to)
        .subject("Notable 邮箱验证码")
        .body(format!(
            "你的 Notable 注册验证码是：{code}\n\n验证码 10 分钟内有效，请勿转发给他人。"
        ))
        .map_err(|e| format!("构建验证邮件失败：{e}"))?;
    mailer
        .send(&email)
        .map_err(|e| format!("发送验证码邮件失败：{e}"))?;
    Ok(())
}

fn ensure_column(
    conn: &Connection,
    table: &str,
    column: &str,
    decl: &str,
) -> Result<(), String> {
    let mut stmt = conn
        .prepare(&format!("PRAGMA table_info({table})"))
        .map_err(|e| e.to_string())?;
    let columns: Vec<String> = stmt
        .query_map([], |r| r.get(1))
        .map_err(|e| e.to_string())?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| e.to_string())?;
    drop(stmt);
    if !columns.iter().any(|name| name == column) {
        conn.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {column} {decl};"))
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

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
    ai_inflight: Mutex<HashMap<i64, i64>>,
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

fn user_daily_token_quota(conn: &Connection, user_id: i64) -> i64 {
    let override_quota: Option<i64> = conn
        .query_row(
            "SELECT daily_token_quota FROM users WHERE id = ?1",
            params![user_id],
            |r| r.get::<_, Option<i64>>(0),
        )
        .optional()
        .ok()
        .flatten()
        .flatten();
    match override_quota {
        Some(quota) if quota > 0 => quota,
        _ => daily_token_quota(conn),
    }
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
               blob_path TEXT NOT NULL,
               version INTEGER NOT NULL DEFAULT 0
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
             );
             CREATE TABLE IF NOT EXISTS email_verifications(
               email TEXT PRIMARY KEY,
               code_hash TEXT NOT NULL,
               expires_at INTEGER NOT NULL,
               sent_at INTEGER NOT NULL,
               attempts INTEGER NOT NULL DEFAULT 0
             );
             CREATE TABLE IF NOT EXISTS sync_state(
               user_id INTEGER PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
               version INTEGER NOT NULL DEFAULT 0,
               snapshot_id TEXT,
               snapshot_seq INTEGER NOT NULL DEFAULT 0,
               updated_at INTEGER NOT NULL DEFAULT 0
             );
             CREATE TABLE IF NOT EXISTS sync_changes(
               user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
               seq INTEGER NOT NULL,
               device_id TEXT NOT NULL,
               size_bytes INTEGER NOT NULL,
               sha256 TEXT NOT NULL,
               created_at INTEGER NOT NULL,
               blob_path TEXT NOT NULL,
               PRIMARY KEY(user_id, seq)
             );",
        )
        .map_err(|e| e.to_string())?;
        ensure_column(&conn, "users", "daily_token_quota", "INTEGER")?;
        ensure_column(&conn, "email_verifications", "attempts", "INTEGER NOT NULL DEFAULT 0")?;
        if get_setting(&conn, "sync_protocol_version").as_deref() != Some(SYNC_PROTOCOL_VERSION) {
            conn.execute_batch(
                "DROP TABLE IF EXISTS sync_state;
                 DROP TABLE IF EXISTS sync_changes;
                 DROP TABLE IF EXISTS snapshots;
                 CREATE TABLE snapshots(
                   id TEXT PRIMARY KEY,
                   user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
                   device_id INTEGER NOT NULL,
                   size_bytes INTEGER NOT NULL,
                   sha256 TEXT NOT NULL,
                   created_at INTEGER NOT NULL,
                   blob_path TEXT NOT NULL,
                   version INTEGER NOT NULL DEFAULT 0
                 );
                 CREATE INDEX IF NOT EXISTS idx_snapshots_user ON snapshots(user_id, created_at DESC);
                 CREATE TABLE sync_state(
                   user_id INTEGER PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
                   version INTEGER NOT NULL DEFAULT 0,
                   snapshot_id TEXT,
                   snapshot_seq INTEGER NOT NULL DEFAULT 0,
                   updated_at INTEGER NOT NULL DEFAULT 0
                 );
                 CREATE TABLE sync_changes(
                   user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
                   seq INTEGER NOT NULL,
                   device_id TEXT NOT NULL,
                   size_bytes INTEGER NOT NULL,
                   sha256 TEXT NOT NULL,
                   created_at INTEGER NOT NULL,
                   blob_path TEXT NOT NULL,
                   PRIMARY KEY(user_id, seq)
                 );",
            )
            .map_err(|e| e.to_string())?;
            let _ = std::fs::remove_dir_all(&blobs_dir);
            std::fs::create_dir_all(&blobs_dir).map_err(|e| e.to_string())?;
            set_setting(&conn, "sync_protocol_version", SYNC_PROTOCOL_VERSION)?;
        }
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
                ai_inflight: Mutex::new(HashMap::new()),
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
        eprintln!("internal error: {err}");
        Self::new(StatusCode::INTERNAL_SERVER_ERROR, "服务器内部错误")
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
    let chars = password.chars().count();
    if chars < 8 || chars > 256 {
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
    #[serde(default)]
    code: Option<String>,
}

async fn register(
    State(state): State<AppState>,
    Json(req): Json<AuthRequest>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let email = normalize_email(&req.email)?;
    validate_password(&req.password)?;
    let provided_code = req
        .code
        .as_deref()
        .map(str::trim)
        .filter(|code| !code.is_empty())
        .map(str::to_string);
    let smtp_to_send = {
        let conn = state.inner.db.lock().map_err(ApiError::internal)?;
        if !registration_allowed(&conn) {
            return Err(ApiError::new(StatusCode::FORBIDDEN, "服务端已关闭注册"));
        }
        let exists: Option<i64> = conn
            .query_row(
                "SELECT id FROM users WHERE email = ?1",
                params![email],
                |r| r.get(0),
            )
            .optional()
            .map_err(ApiError::internal)?;
        if exists.is_some() {
            return Err(ApiError::new(StatusCode::CONFLICT, "该邮箱已注册"));
        }
        if email_verification_enabled(&conn) && provided_code.is_none() {
            let now = now_ms();
            let last_sent: Option<i64> = conn
                .query_row(
                    "SELECT sent_at FROM email_verifications WHERE email = ?1",
                    params![email],
                    |r| r.get(0),
                )
                .optional()
                .map_err(ApiError::internal)?;
            if last_sent.is_some_and(|sent_at| now - sent_at < 60_000) {
                return Err(ApiError::new(
                    StatusCode::TOO_MANY_REQUESTS,
                    "验证码发送过于频繁，请稍后再试",
                ));
            }
            let config = smtp_config(&conn).map_err(ApiError::bad)?;
            conn.execute(
                "INSERT INTO email_verifications(email, code_hash, expires_at, sent_at, attempts)
                 VALUES(?1, '', 0, ?2, 0)
                 ON CONFLICT(email) DO UPDATE SET code_hash='', expires_at=0, sent_at=excluded.sent_at, attempts=0",
                params![email, now],
            )
            .map_err(ApiError::internal)?;
            Some(config)
        } else {
            None
        }
    };
    if let Some(config) = smtp_to_send {
        let code = verification_code()?;
        let to = email.clone();
        let code_for_send = code.clone();
        let sent = tokio::task::spawn_blocking(move || {
            send_verification_code(&config, &to, &code_for_send)
        })
        .await
        .map_err(ApiError::internal)?;
        let conn = state.inner.db.lock().map_err(ApiError::internal)?;
        if let Err(err) = sent {
            let _ = conn.execute(
                "DELETE FROM email_verifications WHERE email = ?1 AND code_hash = ''",
                params![email],
            );
            return Err(ApiError::new(StatusCode::BAD_GATEWAY, err));
        }
        let now = now_ms();
        conn.execute(
            "UPDATE email_verifications SET code_hash = ?2, expires_at = ?3
             WHERE email = ?1 AND code_hash = ''",
            params![email, sha256_hex(code.as_bytes()), now + 10 * 60 * 1000],
        )
        .map_err(ApiError::internal)?;
        return Ok(Json(json!({ "verification_required": true })));
    }
    let password_hash = hash_password(&req.password)?;
    let conn = state.inner.db.lock().map_err(ApiError::internal)?;
    let tx = conn.unchecked_transaction().map_err(ApiError::internal)?;
    if email_verification_enabled(&tx) {
        let code = provided_code.unwrap_or_default();
        let row: Option<(String, i64, i64)> = tx
            .query_row(
                "SELECT code_hash, expires_at, attempts FROM email_verifications WHERE email = ?1",
                params![email],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .map_err(ApiError::internal)?;
        let Some((code_hash, expires_at, attempts)) = row else {
            return Err(ApiError::bad("请先获取邮箱验证码"));
        };
        if now_ms() > expires_at {
            let _ = tx.execute(
                "DELETE FROM email_verifications WHERE email = ?1",
                params![email],
            );
            tx.commit().map_err(ApiError::internal)?;
            return Err(ApiError::bad("验证码已过期，请重新获取"));
        }
        if code_hash != sha256_hex(code.as_bytes()) {
            if attempts + 1 >= 5 {
                let _ = tx.execute(
                    "DELETE FROM email_verifications WHERE email = ?1",
                    params![email],
                );
            } else {
                let _ = tx.execute(
                    "UPDATE email_verifications SET attempts = attempts + 1 WHERE email = ?1",
                    params![email],
                );
            }
            tx.commit().map_err(ApiError::internal)?;
            return Err(ApiError::bad("验证码错误"));
        }
        tx.execute(
            "DELETE FROM email_verifications WHERE email = ?1",
            params![email],
        )
        .map_err(ApiError::internal)?;
    }
    let created = tx.execute(
        "INSERT INTO users(email, password_hash, created_at) VALUES(?1, ?2, ?3)",
        params![email, password_hash, now_ms()],
    );
    if let Err(err) = created {
        if matches!(err, rusqlite::Error::SqliteFailure(e, _) if e.code == rusqlite::ErrorCode::ConstraintViolation) {
            return Err(ApiError::new(StatusCode::CONFLICT, "该邮箱已注册"));
        }
        return Err(ApiError::internal(err));
    }
    let user_id = tx.last_insert_rowid();
    let token = create_device(&tx, user_id, &req.device_name)?;
    tx.commit().map_err(ApiError::internal)?;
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

async fn sync_state_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    let auth = authenticate(&state, &headers)?;
    let conn = state.inner.db.lock().map_err(ApiError::internal)?;
    let (version, snapshot_id, snapshot_seq, updated_at) =
        sync_state_info(&conn, auth.user_id)?;
    let (change_count, change_bytes): (i64, i64) = conn
        .query_row(
            "SELECT COUNT(*), COALESCE(SUM(size_bytes), 0) FROM sync_changes WHERE user_id = ?1",
            params![auth.user_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .map_err(ApiError::internal)?;
    Ok(Json(json!({
        "version": version,
        "snapshot_id": snapshot_id,
        "snapshot_seq": snapshot_seq,
        "updated_at": updated_at,
        "change_count": change_count,
        "change_bytes": change_bytes
    })))
}

#[derive(Serialize, Deserialize, Clone, Debug)]
struct CloudSnapshot {
    id: String,
    size_bytes: i64,
    sha256: String,
    created_at: i64,
    #[serde(default)]
    version: i64,
}

fn sync_state_info(
    conn: &Connection,
    user_id: i64,
) -> Result<(i64, Option<String>, i64, i64), ApiError> {
    let row: Option<(i64, Option<String>, i64, i64)> = conn
        .query_row(
            "SELECT version, snapshot_id, snapshot_seq, updated_at FROM sync_state WHERE user_id = ?1",
            params![user_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()
        .map_err(ApiError::internal)?;
    Ok(row.unwrap_or((0, None, 0, 0)))
}

fn is_current_sync_snapshot(conn: &Connection, user_id: i64, id: &str) -> Result<bool, ApiError> {
    let (_, snapshot_id, _, _) = sync_state_info(conn, user_id)?;
    Ok(snapshot_id.as_deref() == Some(id))
}

fn cleanup_old_snapshots(conn: &Connection, user_id: i64) -> Result<Vec<String>, ApiError> {
    let retention = snapshot_retention(conn) as i64;
    let mut stmt = conn
        .prepare("SELECT id, blob_path FROM snapshots WHERE user_id = ?1 ORDER BY version DESC, rowid DESC LIMIT -1 OFFSET ?2")
        .map_err(ApiError::internal)?;
    let old: Vec<(String, String)> = stmt
        .query_map(params![user_id, retention], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .map_err(ApiError::internal)?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(ApiError::internal)?;
    drop(stmt);
    let mut paths = Vec::new();
    for (id, blob_path) in old {
        conn.execute("DELETE FROM snapshots WHERE id = ?1", params![id])
            .map_err(ApiError::internal)?;
        paths.push(blob_path);
    }
    Ok(paths)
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
    let base_version = headers
        .get("x-base-version")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<i64>().ok())
        .ok_or_else(|| ApiError::bad("缺少同步版本"))?;
    {
        let conn = state.inner.db.lock().map_err(ApiError::internal)?;
        let (current_version, _, _, _) = sync_state_info(&conn, auth.user_id)?;
        if base_version != current_version {
            return Err(ApiError::new(
                StatusCode::CONFLICT,
                "同步版本冲突，请重试",
            ));
        }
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
    let result = (|| -> Result<(i64, Vec<String>, Vec<String>), ApiError> {
        let conn = state.inner.db.lock().map_err(ApiError::internal)?;
        let (current_version, _, _, _) = sync_state_info(&conn, auth.user_id)?;
        if base_version != current_version {
            return Err(ApiError::new(
                StatusCode::CONFLICT,
                "同步版本冲突，请重试",
            ));
        }
        let new_version = current_version + 1;
        let tx = conn.unchecked_transaction().map_err(ApiError::internal)?;
        tx.execute(
            "INSERT INTO snapshots(id, user_id, device_id, size_bytes, sha256, created_at, blob_path, version)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                id,
                auth.user_id,
                auth.device_id,
                size_bytes,
                sha256,
                created_at,
                rel_path,
                new_version
            ],
        )
        .map_err(ApiError::internal)?;
        tx.execute(
            "INSERT INTO sync_state(user_id, version, snapshot_id, snapshot_seq, updated_at) VALUES(?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(user_id) DO UPDATE SET version=excluded.version, snapshot_id=excluded.snapshot_id, snapshot_seq=excluded.snapshot_seq, updated_at=excluded.updated_at",
            params![auth.user_id, new_version, id, new_version, created_at],
        )
        .map_err(ApiError::internal)?;
        let change_paths: Vec<String> = {
            let mut stmt = tx
                .prepare("SELECT blob_path FROM sync_changes WHERE user_id = ?1 AND seq <= ?2")
                .map_err(ApiError::internal)?;
            let rows = stmt
                .query_map(params![auth.user_id, new_version], |r| r.get(0))
                .map_err(ApiError::internal)?;
            rows.collect::<rusqlite::Result<Vec<String>>>()
                .map_err(ApiError::internal)?
        };
        tx.execute(
            "DELETE FROM sync_changes WHERE user_id = ?1 AND seq <= ?2",
            params![auth.user_id, new_version],
        )
        .map_err(ApiError::internal)?;
        let old_snapshot_paths = cleanup_old_snapshots(&tx, auth.user_id)?;
        tx.commit().map_err(ApiError::internal)?;
        Ok((new_version, change_paths, old_snapshot_paths))
    })();
    let (version, change_paths, old_snapshot_paths) = match result {
        Ok(value) => value,
        Err(err) => {
            let _ = std::fs::remove_file(state.inner.blobs_dir.join(&rel_path));
            return Err(err);
        }
    };
    for change_path in change_paths {
        let _ = std::fs::remove_file(state.inner.blobs_dir.join(change_path));
    }
    for old_path in old_snapshot_paths {
        let _ = std::fs::remove_file(state.inner.blobs_dir.join(old_path));
    }
    Ok(Json(CloudSnapshot {
        id,
        size_bytes,
        sha256,
        created_at,
        version,
    }))
}

#[derive(Serialize, Clone, Debug)]
struct CloudChangeMeta {
    seq: i64,
    size_bytes: i64,
    sha256: String,
    created_at: i64,
}

async fn upload_sync_change(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<Value>, ApiError> {
    let auth = authenticate(&state, &headers)?;
    if body.is_empty() {
        return Err(ApiError::bad("同步变更内容为空"));
    }
    if body.len() > state.inner.max_upload {
        return Err(ApiError::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            "同步变更超过大小限制",
        ));
    }
    let base_version = headers
        .get("x-base-version")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<i64>().ok())
        .ok_or_else(|| ApiError::bad("缺少同步版本"))?;
    {
        let conn = state.inner.db.lock().map_err(ApiError::internal)?;
        let (current_version, _, _, _) = sync_state_info(&conn, auth.user_id)?;
        if base_version != current_version {
            return Err(ApiError::new(
                StatusCode::CONFLICT,
                "同步版本冲突，请重试",
            ));
        }
        let (count, bytes): (i64, i64) = conn
            .query_row(
                "SELECT COUNT(*), COALESCE(SUM(size_bytes), 0) FROM sync_changes WHERE user_id = ?1",
                params![auth.user_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(ApiError::internal)?;
        if count >= 200 || bytes.saturating_add(body.len() as i64) > 500 * 1024 * 1024 {
            return Err(ApiError::new(
                StatusCode::PAYLOAD_TOO_LARGE,
                "同步变更日志过大，请先上传同步快照",
            ));
        }
    }
    let id = random_hex(12)?;
    let rel_path = format!("{}/changes/{}.bin", auth.user_id, id);
    let dir = state.inner.blobs_dir.join(format!("{}/changes", auth.user_id));
    tokio::fs::create_dir_all(&dir)
        .await
        .map_err(|e| ApiError::internal(format!("创建存储目录失败：{e}")))?;
    tokio::fs::write(state.inner.blobs_dir.join(&rel_path), &body)
        .await
        .map_err(|e| ApiError::internal(format!("写入同步变更失败：{e}")))?;
    let sha256 = sha256_hex(&body);
    let created_at = now_ms();
    let size_bytes = body.len() as i64;
    let result = (|| -> Result<i64, ApiError> {
        let conn = state.inner.db.lock().map_err(ApiError::internal)?;
        let (current_version, _, _, _) = sync_state_info(&conn, auth.user_id)?;
        if base_version != current_version {
            return Err(ApiError::new(
                StatusCode::CONFLICT,
                "同步版本冲突，请重试",
            ));
        }
        let new_version = current_version + 1;
        let tx = conn.unchecked_transaction().map_err(ApiError::internal)?;
        tx.execute(
            "INSERT INTO sync_changes(user_id, seq, device_id, size_bytes, sha256, created_at, blob_path)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                auth.user_id,
                new_version,
                auth.device_id,
                size_bytes,
                sha256,
                created_at,
                rel_path
            ],
        )
        .map_err(ApiError::internal)?;
        tx.execute(
            "INSERT INTO sync_state(user_id, version, updated_at) VALUES(?1, ?2, ?3)
             ON CONFLICT(user_id) DO UPDATE SET version=excluded.version, updated_at=excluded.updated_at",
            params![auth.user_id, new_version, created_at],
        )
        .map_err(ApiError::internal)?;
        tx.commit().map_err(ApiError::internal)?;
        Ok(new_version)
    })();
    let version = match result {
        Ok(version) => version,
        Err(err) => {
            let _ = std::fs::remove_file(state.inner.blobs_dir.join(&rel_path));
            return Err(err);
        }
    };
    Ok(Json(json!({
        "seq": version,
        "version": version,
        "size_bytes": size_bytes,
        "sha256": sha256,
        "created_at": created_at
    })))
}

async fn list_sync_changes(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(params): Query<HashMap<String, String>>,
) -> Result<Json<Value>, ApiError> {
    let auth = authenticate(&state, &headers)?;
    let since = params
        .get("since")
        .and_then(|v| v.trim().parse::<i64>().ok())
        .unwrap_or(0);
    let conn = state.inner.db.lock().map_err(ApiError::internal)?;
    let mut stmt = conn
        .prepare(
            "SELECT seq, size_bytes, sha256, created_at FROM sync_changes
             WHERE user_id = ?1 AND seq > ?2 ORDER BY seq ASC LIMIT 100",
        )
        .map_err(ApiError::internal)?;
    let changes: Vec<CloudChangeMeta> = stmt
        .query_map(params![auth.user_id, since], |r| {
            Ok(CloudChangeMeta {
                seq: r.get(0)?,
                size_bytes: r.get(1)?,
                sha256: r.get(2)?,
                created_at: r.get(3)?,
            })
        })
        .map_err(ApiError::internal)?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(ApiError::internal)?;
    Ok(Json(json!({ "changes": changes })))
}

async fn read_opened_blob(file: std::fs::File) -> Result<Vec<u8>, ApiError> {
    tokio::task::spawn_blocking(move || {
        let mut file = file;
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(&mut file, &mut bytes).map(|_| bytes)
    })
    .await
    .map_err(ApiError::internal)?
    .map_err(|_| ApiError::not_found())
}

async fn download_sync_change(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(seq): Path<i64>,
) -> Result<Response, ApiError> {
    let auth = authenticate(&state, &headers)?;
    let (file, sha256): (std::fs::File, String) = {
        let conn = state.inner.db.lock().map_err(ApiError::internal)?;
        let (rel_path, sha256): (String, String) = conn
            .query_row(
                "SELECT blob_path, sha256 FROM sync_changes WHERE user_id = ?1 AND seq = ?2",
                params![auth.user_id, seq],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(ApiError::internal)?
            .ok_or_else(ApiError::not_found)?;
        let file = std::fs::File::open(state.inner.blobs_dir.join(rel_path))
            .map_err(|_| ApiError::not_found())?;
        (file, sha256)
    };
    let bytes = read_opened_blob(file).await?;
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

async fn list_snapshots(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, ApiError> {
    let auth = authenticate(&state, &headers)?;
    let conn = state.inner.db.lock().map_err(ApiError::internal)?;
    let mut stmt = conn
        .prepare("SELECT id, size_bytes, sha256, created_at, version FROM snapshots WHERE user_id = ?1 ORDER BY created_at DESC, rowid DESC")
        .map_err(ApiError::internal)?;
    let snapshots: Vec<CloudSnapshot> = stmt
        .query_map(params![auth.user_id], |r| {
            Ok(CloudSnapshot {
                id: r.get(0)?,
                size_bytes: r.get(1)?,
                sha256: r.get(2)?,
                created_at: r.get(3)?,
                version: r.get(4)?,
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
    let (file, sha256): (std::fs::File, String) = {
        let conn = state.inner.db.lock().map_err(ApiError::internal)?;
        let (rel_path, sha256): (String, String) = conn
            .query_row(
                "SELECT blob_path, sha256 FROM snapshots WHERE id = ?1 AND user_id = ?2",
                params![id, auth.user_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(ApiError::internal)?
            .ok_or_else(ApiError::not_found)?;
        let file = std::fs::File::open(state.inner.blobs_dir.join(rel_path))
            .map_err(|_| ApiError::not_found())?;
        (file, sha256)
    };
    let bytes = read_opened_blob(file).await?;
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
    if is_current_sync_snapshot(&conn, auth.user_id, &id)? {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "不能删除当前同步快照，请先删除旧快照",
        ));
    }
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

struct AiReservation {
    state: AppState,
    user_id: i64,
    tokens: i64,
}

impl Drop for AiReservation {
    fn drop(&mut self) {
        if let Ok(mut map) = self.state.inner.ai_inflight.lock() {
            let remove = if let Some(value) = map.get_mut(&self.user_id) {
                *value = (*value - self.tokens).max(0);
                *value == 0
            } else {
                false
            };
            if remove {
                map.remove(&self.user_id);
            }
        }
    }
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
    let limit = user_daily_token_quota(&conn, auth.user_id);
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
    let configured_model = {
        let conn = state.inner.db.lock().map_err(ApiError::internal)?;
        get_setting(&conn, "ai_model")
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
    }
    .ok_or_else(|| {
        ApiError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "服务端未配置 AI 模型，请在管理后台设置",
        )
    })?;
    let mut value: Value = serde_json::from_slice(&body)
        .map_err(|_| ApiError::bad("AI 请求体格式无效"))?;
    if !value.is_object() {
        return Err(ApiError::bad("AI 请求体格式无效"));
    }
    value["model"] = Value::String(configured_model);
    let prompt_estimate = estimate_tokens(body.len(), 0);
    let completion_budget = {
        let conn = state.inner.db.lock().map_err(ApiError::internal)?;
        let used = used_tokens_today(&conn, auth.user_id);
        let limit = user_daily_token_quota(&conn, auth.user_id);
        let reserved = state
            .inner
            .ai_inflight
            .lock()
            .map_err(ApiError::internal)?
            .get(&auth.user_id)
            .copied()
            .unwrap_or(0);
        if used >= limit {
            return Err(ApiError::new(
                StatusCode::TOO_MANY_REQUESTS,
                format!("今日 Notable AI 额度已用完（{used}/{limit} tokens），明日重置"),
            ));
        }
        let remaining = limit - used - reserved;
        if remaining <= 0 {
            return Err(ApiError::new(
                StatusCode::TOO_MANY_REQUESTS,
                format!("当前有 AI 请求正在占用今日额度（已用 {used}/{limit} tokens），请稍后重试"),
            ));
        }
        if prompt_estimate >= remaining {
            return Err(ApiError::new(
                StatusCode::TOO_MANY_REQUESTS,
                format!("本次请求预计需要约 {prompt_estimate} tokens，当前可用额度不足（已用 {used}/{limit}，预留 {reserved}），请提高每日额度或缩短上下文"),
            ));
        }
        let requested = value
            .get("max_tokens")
            .and_then(Value::as_i64)
            .filter(|v| *v > 0)
            .unwrap_or(MAX_AI_COMPLETION_TOKENS)
            .min(MAX_AI_COMPLETION_TOKENS);
        requested.min((remaining - prompt_estimate).max(1))
    };
    value["max_tokens"] = json!(completion_budget);
    let forward_body = Bytes::from(serde_json::to_vec(&value).map_err(ApiError::internal)?);
    let reservation_tokens = prompt_estimate + completion_budget;
    {
        let mut map = state
            .inner
            .ai_inflight
            .lock()
            .map_err(ApiError::internal)?;
        *map.entry(auth.user_id).or_insert(0) += reservation_tokens;
    }
    let reservation = AiReservation {
        state: state.clone(),
        user_id: auth.user_id,
        tokens: reservation_tokens,
    };
    let is_stream = value
        .get("stream")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let request_len = forward_body.len();
    let url = format!("{}/chat/completions", upstream.base_url.trim_end_matches('/'));
    let mut request = upstream
        .client
        .post(&url)
        .header(header::CONTENT_TYPE, "application/json")
        .body(forward_body);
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
        drop(reservation);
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
        let _reservation = reservation;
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

fn constant_time_eq(a: &str, b: &str) -> bool {
    let a = a.as_bytes();
    let b = b.as_bytes();
    let mut diff = a.len() ^ b.len();
    let len = a.len().max(b.len());
    for i in 0..len {
        diff |= a.get(i).copied().unwrap_or(0) as usize ^ b.get(i).copied().unwrap_or(0) as usize;
    }
    diff == 0
}

fn authenticate_admin(state: &AppState, headers: &HeaderMap) -> Result<(), ApiError> {
    let token = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .ok_or_else(ApiError::unauthorized)?;
    if constant_time_eq(token, &state.inner.admin_token) {
        Ok(())
    } else {
        Err(ApiError::new(StatusCode::UNAUTHORIZED, "管理令牌无效"))
    }
}

async fn preauth_large_uploads(
    State(state): State<AppState>,
    request: Request,
    next: Next,
) -> Result<Response, ApiError> {
    if request.method() == Method::POST
        && matches!(
            request.uri().path(),
            "/v1/snapshots" | "/v1/sync/changes" | "/v1/ai/chat/completions"
        )
    {
        let headers = request.headers().clone();
        authenticate(&state, &headers)?;
    }
    Ok(next.run(request).await)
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
               COALESCE((SELECT requests FROM ai_usage a WHERE a.user_id = u.id AND a.day = date('now')), 0),
               u.daily_token_quota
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
                "daily_token_quota": r.get::<_, Option<i64>>(7)?,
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
            "ai_model": get_setting(&conn, "ai_model").unwrap_or_default(),
            "has_ai_api_key": get_setting(&conn, "ai_api_key").map(|v| !v.trim().is_empty()).unwrap_or(false),
            "daily_token_quota": daily_token_quota(&conn),
            "snapshot_retention": snapshot_retention(&conn),
            "allow_registration": registration_allowed(&conn),
            "email_verification_enabled": email_verification_enabled(&conn),
            "smtp_host": get_setting(&conn, "smtp_host").unwrap_or_default(),
            "smtp_port": get_setting(&conn, "smtp_port").and_then(|v| v.parse::<u16>().ok()).unwrap_or(465),
            "smtp_security": get_setting(&conn, "smtp_security").unwrap_or_else(|| "tls".to_string()),
            "smtp_user": get_setting(&conn, "smtp_user").unwrap_or_default(),
            "smtp_from": get_setting(&conn, "smtp_from").unwrap_or_default(),
            "has_smtp_pass": get_setting(&conn, "smtp_pass").map(|v| !v.is_empty()).unwrap_or(false),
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
    #[serde(default)]
    ai_base_url: Option<String>,
    #[serde(default)]
    ai_model: Option<String>,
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
    #[serde(default)]
    email_verification_enabled: Option<bool>,
    #[serde(default)]
    smtp_host: Option<String>,
    #[serde(default)]
    smtp_port: Option<u16>,
    #[serde(default)]
    smtp_security: Option<String>,
    #[serde(default)]
    smtp_user: Option<String>,
    #[serde(default)]
    smtp_pass: Option<String>,
    #[serde(default)]
    clear_smtp_pass: bool,
    #[serde(default)]
    smtp_from: Option<String>,
}

async fn admin_update_settings(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<AdminSettingsUpdate>,
) -> Result<Json<Value>, ApiError> {
    authenticate_admin(&state, &headers)?;
    if req.daily_token_quota.is_some_and(|q| q <= 0) {
        return Err(ApiError::bad("每日 Token 额度必须大于 0"));
    }
    if req.snapshot_retention.is_some_and(|r| r <= 0) {
        return Err(ApiError::bad("快照保留数量必须大于 0"));
    }
    if req.smtp_port == Some(0) {
        return Err(ApiError::bad("SMTP 端口无效"));
    }
    if let Some(security) = req.smtp_security.as_deref() {
        if !matches!(security.trim().to_ascii_lowercase().as_str(), "tls" | "starttls" | "none") {
            return Err(ApiError::bad("SMTP 加密方式无效"));
        }
    }
    {
        let conn = state.inner.db.lock().map_err(ApiError::internal)?;
        let tx = conn.unchecked_transaction().map_err(ApiError::internal)?;
        let mut base_url = get_setting(&tx, "ai_base_url").unwrap_or_default();
        if let Some(value) = req.ai_base_url.as_deref() {
            base_url = value.trim().trim_end_matches('/').to_string();
        }
        if !base_url.is_empty()
            && !base_url.starts_with("http://")
            && !base_url.starts_with("https://")
        {
            return Err(ApiError::bad("AI 上游地址需以 http:// 或 https:// 开头"));
        }
        let mut ai_model = get_setting(&tx, "ai_model").unwrap_or_default();
        if let Some(value) = req.ai_model.as_deref() {
            ai_model = value.trim().to_string();
        }
        if !base_url.is_empty() && ai_model.is_empty() {
            return Err(ApiError::bad("配置 AI 上游时必须填写 AI 模型"));
        }
        let mut verification_enabled = email_verification_enabled(&tx);
        if let Some(value) = req.email_verification_enabled {
            verification_enabled = value;
        }
        let mut smtp_host = get_setting(&tx, "smtp_host").unwrap_or_default();
        if let Some(value) = req.smtp_host.as_deref() {
            smtp_host = value.trim().to_string();
        }
        let mut smtp_user = get_setting(&tx, "smtp_user").unwrap_or_default();
        if let Some(value) = req.smtp_user.as_deref() {
            smtp_user = value.trim().to_string();
        }
        let mut smtp_from = get_setting(&tx, "smtp_from").unwrap_or_default();
        if let Some(value) = req.smtp_from.as_deref() {
            smtp_from = value.trim().to_string();
        }
        if response_needs_smtp(verification_enabled, &smtp_host, &smtp_user, &smtp_from) {
            return Err(ApiError::bad(
                "启用邮箱验证前请配置 SMTP 服务器和发件人地址",
            ));
        }
        set_setting(&tx, "ai_base_url", &base_url).map_err(ApiError::internal)?;
        set_setting(&tx, "ai_model", &ai_model).map_err(ApiError::internal)?;
        if req.clear_ai_api_key {
            set_setting(&tx, "ai_api_key", "").map_err(ApiError::internal)?;
        } else if let Some(key) = req.ai_api_key.as_deref().map(str::trim).filter(|k| !k.is_empty()) {
            set_setting(&tx, "ai_api_key", key).map_err(ApiError::internal)?;
        }
        if let Some(quota) = req.daily_token_quota {
            set_setting(&tx, "daily_token_quota", &quota.to_string()).map_err(ApiError::internal)?;
        }
        if let Some(retention) = req.snapshot_retention {
            set_setting(&tx, "snapshot_retention", &retention.to_string())
                .map_err(ApiError::internal)?;
        }
        if let Some(allow) = req.allow_registration {
            set_setting(&tx, "allow_registration", if allow { "1" } else { "0" })
                .map_err(ApiError::internal)?;
        }
        if let Some(enabled) = req.email_verification_enabled {
            set_setting(
                &tx,
                "email_verification_enabled",
                if enabled { "1" } else { "0" },
            )
            .map_err(ApiError::internal)?;
        }
        if let Some(host) = req.smtp_host.as_deref() {
            set_setting(&tx, "smtp_host", host.trim()).map_err(ApiError::internal)?;
        }
        if let Some(port) = req.smtp_port {
            set_setting(&tx, "smtp_port", &port.to_string()).map_err(ApiError::internal)?;
        }
        if let Some(security) = req.smtp_security.as_deref() {
            let security = security.trim().to_ascii_lowercase();
            set_setting(&tx, "smtp_security", &security).map_err(ApiError::internal)?;
        }
        if let Some(user) = req.smtp_user.as_deref() {
            set_setting(&tx, "smtp_user", user.trim()).map_err(ApiError::internal)?;
        }
        if req.clear_smtp_pass {
            set_setting(&tx, "smtp_pass", "").map_err(ApiError::internal)?;
        } else if let Some(pass) = req.smtp_pass.as_deref().filter(|p| !p.is_empty()) {
            set_setting(&tx, "smtp_pass", pass).map_err(ApiError::internal)?;
        }
        if let Some(from) = req.smtp_from.as_deref() {
            set_setting(&tx, "smtp_from", from.trim()).map_err(ApiError::internal)?;
        }
        tx.commit().map_err(ApiError::internal)?;
        let loaded = load_ai_upstream(&conn);
        *state.inner.ai_upstream.lock().map_err(ApiError::internal)? = loaded;
    }
    Ok(Json(admin_overview_value(&state)?))
}

fn response_needs_smtp(enabled: bool, host: &str, user: &str, from: &str) -> bool {
    enabled && (host.trim().is_empty() || (from.trim().is_empty() && user.trim().is_empty()))
}

#[derive(Deserialize)]
struct AdminCreateUser {
    email: String,
    password: String,
    #[serde(default)]
    daily_token_quota: Option<i64>,
}

async fn admin_create_user(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<AdminCreateUser>,
) -> Result<Json<Value>, ApiError> {
    authenticate_admin(&state, &headers)?;
    let email = normalize_email(&req.email)?;
    validate_password(&req.password)?;
    if req.daily_token_quota.is_some_and(|q| q <= 0) {
        return Err(ApiError::bad("每日 Token 额度必须大于 0"));
    }
    let password_hash = hash_password(&req.password)?;
    {
        let conn = state.inner.db.lock().map_err(ApiError::internal)?;
        let result = conn.execute(
            "INSERT INTO users(email, password_hash, created_at, daily_token_quota) VALUES(?1, ?2, ?3, ?4)",
            params![email, password_hash, now_ms(), req.daily_token_quota],
        );
        if let Err(err) = result {
            if matches!(err, rusqlite::Error::SqliteFailure(e, _) if e.code == rusqlite::ErrorCode::ConstraintViolation) {
                return Err(ApiError::new(StatusCode::CONFLICT, "该邮箱已注册"));
            }
            return Err(ApiError::internal(err));
        }
    }
    Ok(Json(admin_overview_value(&state)?))
}

#[derive(Deserialize)]
struct AdminUpdateUser {
    #[serde(default)]
    email: Option<String>,
    #[serde(default)]
    password: Option<String>,
    #[serde(default)]
    daily_token_quota: Option<i64>,
}

async fn admin_update_user(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Json(req): Json<AdminUpdateUser>,
) -> Result<Json<Value>, ApiError> {
    authenticate_admin(&state, &headers)?;
    let email = match req.email.as_deref() {
        Some(value) => Some(normalize_email(value)?),
        None => None,
    };
    let password_hash = match req.password.as_deref().filter(|p| !p.is_empty()) {
        Some(password) => {
            validate_password(password)?;
            Some(hash_password(password)?)
        }
        None => None,
    };
    if req.daily_token_quota.is_some_and(|q| q < 0) {
        return Err(ApiError::bad("每日 Token 额度无效"));
    }
    {
        let conn = state.inner.db.lock().map_err(ApiError::internal)?;
        let tx = conn.unchecked_transaction().map_err(ApiError::internal)?;
        let exists: Option<i64> = tx
            .query_row("SELECT id FROM users WHERE id = ?1", params![id], |r| r.get(0))
            .optional()
            .map_err(ApiError::internal)?;
        if exists.is_none() {
            return Err(ApiError::not_found());
        }
        if let Some(email) = email {
            let result = tx.execute(
                "UPDATE users SET email = ?2 WHERE id = ?1",
                params![id, email],
            );
            if let Err(err) = result {
                if matches!(err, rusqlite::Error::SqliteFailure(e, _) if e.code == rusqlite::ErrorCode::ConstraintViolation) {
                    return Err(ApiError::new(StatusCode::CONFLICT, "该邮箱已注册"));
                }
                return Err(ApiError::internal(err));
            }
        }
        if let Some(hash) = password_hash {
            tx.execute(
                "UPDATE users SET password_hash = ?2 WHERE id = ?1",
                params![id, hash],
            )
            .map_err(ApiError::internal)?;
            tx.execute("DELETE FROM devices WHERE user_id = ?1", params![id])
                .map_err(ApiError::internal)?;
        }
        if let Some(quota) = req.daily_token_quota {
            let value = if quota == 0 { None } else { Some(quota) };
            tx.execute(
                "UPDATE users SET daily_token_quota = ?2 WHERE id = ?1",
                params![id, value],
            )
            .map_err(ApiError::internal)?;
        }
        tx.commit().map_err(ApiError::internal)?;
    }
    Ok(Json(admin_overview_value(&state)?))
}

async fn admin_list_user_snapshots(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    authenticate_admin(&state, &headers)?;
    let conn = state.inner.db.lock().map_err(ApiError::internal)?;
    let exists: Option<i64> = conn
        .query_row("SELECT id FROM users WHERE id = ?1", params![id], |r| r.get(0))
        .optional()
        .map_err(ApiError::internal)?;
    if exists.is_none() {
        return Err(ApiError::not_found());
    }
    let mut stmt = conn
        .prepare("SELECT id, size_bytes, sha256, created_at, version FROM snapshots WHERE user_id = ?1 ORDER BY created_at DESC, rowid DESC")
        .map_err(ApiError::internal)?;
    let snapshots: Vec<CloudSnapshot> = stmt
        .query_map(params![id], |r| {
            Ok(CloudSnapshot {
                id: r.get(0)?,
                size_bytes: r.get(1)?,
                sha256: r.get(2)?,
                created_at: r.get(3)?,
                version: r.get(4)?,
            })
        })
        .map_err(ApiError::internal)?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(ApiError::internal)?;
    Ok(Json(json!({ "snapshots": snapshots })))
}

async fn admin_delete_snapshot(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    authenticate_admin(&state, &headers)?;
    let rel_path: Option<String> = {
        let conn = state.inner.db.lock().map_err(ApiError::internal)?;
        let row: Option<(String, i64)> = conn
            .query_row(
                "SELECT blob_path, user_id FROM snapshots WHERE id = ?1",
                params![id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(ApiError::internal)?;
        let Some((rel_path, user_id)) = row else {
            return Err(ApiError::not_found());
        };
        if is_current_sync_snapshot(&conn, user_id, &id)? {
            return Err(ApiError::new(
                StatusCode::CONFLICT,
                "不能删除当前同步快照",
            ));
        }
        conn.execute("DELETE FROM snapshots WHERE id = ?1", params![id])
            .map_err(ApiError::internal)?;
        Some(rel_path)
    };
    if let Some(rel_path) = rel_path {
        let _ = std::fs::remove_file(state.inner.blobs_dir.join(rel_path));
    }
    Ok(StatusCode::NO_CONTENT)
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
        .route("/v1/sync/state", get(sync_state_handler))
        .route(
            "/v1/sync/changes",
            get(list_sync_changes).post(upload_sync_change),
        )
        .route("/v1/sync/changes/:seq", get(download_sync_change))
        .route("/v1/snapshots", get(list_snapshots).post(upload_snapshot))
        .route("/v1/snapshots/:id", get(download_snapshot).delete(delete_snapshot))
        .route("/v1/ai/chat/completions", post(ai_chat_completions))
        .route("/admin", get(admin_page))
        .route("/admin/api/overview", get(admin_overview))
        .route("/admin/api/settings", put(admin_update_settings))
        .route("/admin/api/users", post(admin_create_user))
        .route(
            "/admin/api/users/:id",
            put(admin_update_user).delete(admin_delete_user),
        )
        .route("/admin/api/users/:id/snapshots", get(admin_list_user_snapshots))
        .route("/admin/api/snapshots/:id", delete(admin_delete_snapshot))
        .layer(DefaultBodyLimit::max(max_upload))
        .layer(middleware::from_fn_with_state(
            state.clone(),
            preauth_large_uploads,
        ))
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
        request_with_header(router, method, uri, token, body, None).await
    }

    async fn request_with_header(
        router: &Router,
        method: &str,
        uri: &str,
        token: Option<&str>,
        body: Body,
        extra: Option<(&str, &str)>,
    ) -> Response {
        let mut builder = Request::builder().method(method).uri(uri);
        if let Some(token) = token {
            builder = builder.header("authorization", format!("Bearer {token}"));
        }
        if let Some((name, value)) = extra {
            builder = builder.header(name, value);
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
        let up = request_with_header(
            &router,
            "POST",
            "/v1/snapshots",
            Some(&alice),
            Body::from(payload.clone()),
            Some(("x-base-version", "0")),
        )
        .await;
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

        let del_current =
            request(&router, "DELETE", &format!("/v1/snapshots/{id}"), Some(&alice), Body::empty())
                .await;
        assert_eq!(del_current.status(), StatusCode::CONFLICT);

        let up2 = request_with_header(
            &router,
            "POST",
            "/v1/snapshots",
            Some(&alice),
            Body::from("second"),
            Some(("x-base-version", "1")),
        )
        .await;
        assert_eq!(up2.status(), StatusCode::OK);
        let old_del =
            request(&router, "DELETE", &format!("/v1/snapshots/{id}"), Some(&alice), Body::empty())
                .await;
        assert_eq!(old_del.status(), StatusCode::NO_CONTENT);
        let list = request(&router, "GET", "/v1/snapshots", Some(&alice), Body::empty()).await;
        assert_eq!(read_json(list).await["snapshots"].as_array().unwrap().len(), 1);
        let state_res = request(&router, "GET", "/v1/sync/state", Some(&alice), Body::empty()).await;
        let state_json = read_json(state_res).await;
        assert_eq!(state_json["version"], 2);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn snapshot_upload_rejects_stale_base_version() {
        let (state, dir) = temp_state("sync_version");
        let router = app(state);
        let token = register_user(&router, "sync@example.com").await;
        let first = request_with_header(
            &router,
            "POST",
            "/v1/snapshots",
            Some(&token),
            Body::from("v1"),
            Some(("x-base-version", "0")),
        )
        .await;
        assert_eq!(first.status(), StatusCode::OK);
        assert_eq!(read_json(first).await["version"], 1);
        let stale = request_with_header(
            &router,
            "POST",
            "/v1/snapshots",
            Some(&token),
            Body::from("stale"),
            Some(("x-base-version", "0")),
        )
        .await;
        assert_eq!(stale.status(), StatusCode::CONFLICT);
        let fresh = request_with_header(
            &router,
            "POST",
            "/v1/snapshots",
            Some(&token),
            Body::from("v2"),
            Some(("x-base-version", "1")),
        )
        .await;
        assert_eq!(fresh.status(), StatusCode::OK);
        assert_eq!(read_json(fresh).await["version"], 2);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn sync_changes_append_list_download_and_compact_with_snapshot() {
        let (state, dir) = temp_state("sync_changes");
        let router = app(state);
        let token = register_user(&router, "changes@example.com").await;
        let other = register_user(&router, "other@example.com").await;

        let first = request_with_header(
            &router,
            "POST",
            "/v1/sync/changes",
            Some(&token),
            Body::from("c1"),
            Some(("x-base-version", "0")),
        )
        .await;
        assert_eq!(first.status(), StatusCode::OK);
        assert_eq!(read_json(first).await["seq"], 1);

        let stale = request_with_header(
            &router,
            "POST",
            "/v1/sync/changes",
            Some(&token),
            Body::from("bad"),
            Some(("x-base-version", "0")),
        )
        .await;
        assert_eq!(stale.status(), StatusCode::CONFLICT);

        let second = request_with_header(
            &router,
            "POST",
            "/v1/sync/changes",
            Some(&token),
            Body::from("c2"),
            Some(("x-base-version", "1")),
        )
        .await;
        assert_eq!(second.status(), StatusCode::OK);
        assert_eq!(read_json(second).await["seq"], 2);

        let state_json = read_json(
            request(&router, "GET", "/v1/sync/state", Some(&token), Body::empty()).await,
        )
        .await;
        assert_eq!(state_json["version"], 2);
        assert_eq!(state_json["snapshot_seq"], 0);
        assert_eq!(state_json["change_count"], 2);
        assert_eq!(state_json["change_bytes"], 4);

        let listed = read_json(
            request(
                &router,
                "GET",
                "/v1/sync/changes?since=0",
                Some(&token),
                Body::empty(),
            )
            .await,
        )
        .await;
        assert_eq!(listed["changes"].as_array().unwrap().len(), 2);
        let listed = read_json(
            request(
                &router,
                "GET",
                "/v1/sync/changes?since=1",
                Some(&token),
                Body::empty(),
            )
            .await,
        )
        .await;
        assert_eq!(listed["changes"].as_array().unwrap().len(), 1);
        assert_eq!(listed["changes"][0]["seq"], 2);

        let downloaded =
            request(&router, "GET", "/v1/sync/changes/1", Some(&token), Body::empty()).await;
        assert_eq!(downloaded.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(downloaded.into_body(), usize::MAX)
            .await
            .unwrap();
        assert_eq!(bytes.as_ref(), b"c1");
        let forbidden_other =
            request(&router, "GET", "/v1/sync/changes/1", Some(&other), Body::empty()).await;
        assert_eq!(forbidden_other.status(), StatusCode::NOT_FOUND);

        let snap = request_with_header(
            &router,
            "POST",
            "/v1/snapshots",
            Some(&token),
            Body::from("snapshot"),
            Some(("x-base-version", "2")),
        )
        .await;
        assert_eq!(snap.status(), StatusCode::OK);
        assert_eq!(read_json(snap).await["version"], 3);

        let state_json = read_json(
            request(&router, "GET", "/v1/sync/state", Some(&token), Body::empty()).await,
        )
        .await;
        assert_eq!(state_json["version"], 3);
        assert_eq!(state_json["snapshot_seq"], 3);
        assert_eq!(state_json["change_count"], 0);
        let gone =
            request(&router, "GET", "/v1/sync/changes/1", Some(&token), Body::empty()).await;
        assert_eq!(gone.status(), StatusCode::NOT_FOUND);
        let listed = read_json(
            request(
                &router,
                "GET",
                "/v1/sync/changes?since=1",
                Some(&token),
                Body::empty(),
            )
            .await,
        )
        .await;
        assert_eq!(listed["changes"].as_array().unwrap().len(), 0);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn ai_proxy_requires_auth_and_forwards_to_upstream() {
        let upstream = Router::new().route(
            "/v1/chat/completions",
            post(|Json(payload): Json<serde_json::Value>| async move {
                let model = payload
                    .get("model")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                Json(json!({ "choices": [{ "message": { "role": "assistant", "content": model } }] }))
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
        let admin_token = state.inner.admin_token.clone();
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

        let no_model = request(
            &router,
            "POST",
            "/v1/ai/chat/completions",
            Some(&token),
            Body::from(json!({ "model": "m", "messages": [] }).to_string()),
        )
        .await;
        assert_eq!(no_model.status(), StatusCode::SERVICE_UNAVAILABLE);

        let update = Request::builder()
            .method("PUT")
            .uri("/admin/api/settings")
            .header("authorization", format!("Bearer {admin_token}"))
            .header("content-type", "application/json")
            .body(Body::from(
                json!({
                    "ai_base_url": format!("http://{addr}/v1"),
                    "ai_model": "server-model"
                })
                .to_string(),
            ))
            .unwrap();
        let updated = router.clone().oneshot(update).await.unwrap();
        assert_eq!(updated.status(), StatusCode::OK);
        let resp = request(
            &router,
            "POST",
            "/v1/ai/chat/completions",
            Some(&token),
            Body::from(json!({ "model": "client-model", "messages": [] }).to_string()),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::OK);
        let value = read_json(resp).await;
        assert_eq!(value["choices"][0]["message"]["content"], "server-model");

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
                    "ai_model": "test-model",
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
        assert_eq!(updated_value["settings"]["ai_model"], "test-model");

        let blocked = request(
            &router,
            "POST",
            "/v1/auth/register",
            None,
            Body::from(json!({ "email": "blocked@example.com", "password": "password123" }).to_string()),
        )
        .await;
        assert_eq!(blocked.status(), StatusCode::FORBIDDEN);

        let create = Request::builder()
            .method("POST")
            .uri("/admin/api/users")
            .header("authorization", format!("Bearer {admin_token}"))
            .header("content-type", "application/json")
            .body(Body::from(
                json!({
                    "email": "managed@example.com",
                    "password": "password123",
                    "daily_token_quota": 1234
                })
                .to_string(),
            ))
            .unwrap();
        let created = router.clone().oneshot(create).await.unwrap();
        assert_eq!(created.status(), StatusCode::OK);
        let created_value = read_json(created).await;
        let managed = created_value["users"]
            .as_array()
            .unwrap()
            .iter()
            .find(|u| u["email"] == "managed@example.com")
            .unwrap();
        let managed_id = managed["id"].as_i64().unwrap();
        assert_eq!(managed["daily_token_quota"], 1234);

        let login = request(
            &router,
            "POST",
            "/v1/auth/login",
            None,
            Body::from(json!({ "email": "managed@example.com", "password": "password123" }).to_string()),
        )
        .await;
        assert_eq!(login.status(), StatusCode::OK);
        let managed_token = read_json(login).await["device_token"].as_str().unwrap().to_string();
        let quota = request(&router, "GET", "/v1/me/quota", Some(&managed_token), Body::empty()).await;
        assert_eq!(read_json(quota).await["limit"], 1234);

        let update_user = Request::builder()
            .method("PUT")
            .uri(format!("/admin/api/users/{managed_id}"))
            .header("authorization", format!("Bearer {admin_token}"))
            .header("content-type", "application/json")
            .body(Body::from(json!({ "daily_token_quota": 0 }).to_string()))
            .unwrap();
        let updated_user = router.clone().oneshot(update_user).await.unwrap();
        assert_eq!(updated_user.status(), StatusCode::OK);
        let quota = request(&router, "GET", "/v1/me/quota", Some(&managed_token), Body::empty()).await;
        assert_eq!(read_json(quota).await["limit"], 5000);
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
            let base = i.to_string();
            let resp = request_with_header(
                &router,
                "POST",
                "/v1/snapshots",
                Some(&token),
                Body::from(format!("snapshot-{i}")),
                Some(("x-base-version", &base)),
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
