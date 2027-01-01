use crate::db;
use crate::package;
use crate::AppState;
use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Key, Nonce};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::Cursor;
use std::time::Duration;
use tauri::State;

const CLOUD_TOKEN_USER: &str = "cloud_token";
const BLOB_MAGIC: &[u8; 5] = b"NTBK1";

#[derive(Serialize)]
pub struct CloudStatus {
    pub server_url: String,
    pub email: String,
    pub logged_in: bool,
    pub last_backup_at: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct CloudSnapshot {
    pub id: String,
    pub size_bytes: i64,
    pub sha256: String,
    pub created_at: i64,
}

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

fn key_entry() -> Result<keyring::Entry, String> {
    keyring::Entry::new("notable", CLOUD_TOKEN_USER).map_err(|e| e.to_string())
}

fn stored_token() -> Option<String> {
    key_entry()
        .ok()
        .and_then(|entry| entry.get_password().ok())
        .map(|token| token.trim().to_string())
        .filter(|token| !token.is_empty())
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

fn server_error_text(status: reqwest::StatusCode, body: &str) -> String {
    let message = serde_json::from_str::<serde_json::Value>(body)
        .ok()
        .and_then(|v| v.get("error").and_then(|e| e.as_str()).map(str::to_string))
        .unwrap_or_else(|| body.trim().chars().take(200).collect());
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

fn cloud_status_from_state(state: &AppState) -> Result<CloudStatus, String> {
    let conn = state.conn()?;
    Ok(CloudStatus {
        server_url: db::get_setting(&conn, "cloud_server_url").unwrap_or_default(),
        email: db::get_setting(&conn, "cloud_email").unwrap_or_default(),
        logged_in: stored_token().is_some(),
        last_backup_at: db::get_setting(&conn, "cloud_last_backup_at")
            .and_then(|v| v.parse::<i64>().ok())
            .unwrap_or(0),
    })
}

fn cloud_session(state: &AppState) -> Result<(String, String), String> {
    let server_url = {
        let conn = state.conn()?;
        db::get_setting(&conn, "cloud_server_url").unwrap_or_default()
    };
    if server_url.is_empty() {
        return Err("请先配置并登录云服务".into());
    }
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
    let resp = client()?
        .post(format!("{server_url}{endpoint}"))
        .json(&serde_json::json!({
            "email": email,
            "password": password,
            "device_name": "Notable Desktop"
        }))
        .send()
        .await
        .map_err(|e| format!("无法连接服务器：{e}"))?;
    let auth: AuthResponse = parse_json_response(resp).await?;
    store_token(&auth.device_token)?;
    {
        let conn = state.conn()?;
        db::set_setting(&conn, "cloud_server_url", &server_url).map_err(|e| e.to_string())?;
        db::set_setting(&conn, "cloud_email", &auth.user.email).map_err(|e| e.to_string())?;
    }
    cloud_status_from_state(state)
}

#[tauri::command]
pub async fn cloud_register(
    state: State<'_, AppState>,
    server_url: String,
    email: String,
    password: String,
) -> Result<CloudStatus, String> {
    auth_request(&state, &server_url, &email, &password, true).await
}

#[tauri::command]
pub async fn cloud_login(
    state: State<'_, AppState>,
    server_url: String,
    email: String,
    password: String,
) -> Result<CloudStatus, String> {
    auth_request(&state, &server_url, &email, &password, false).await
}

#[tauri::command]
pub fn cloud_logout(state: State<AppState>) -> Result<CloudStatus, String> {
    clear_token();
    cloud_status_from_state(&state)
}

#[tauri::command]
pub fn cloud_get_token(state: State<AppState>) -> Result<String, String> {
    drop(state.conn()?);
    stored_token().ok_or_else(|| "请先登录云服务".to_string())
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

fn derive_backup_key(key_hex: &str) -> Result<[u8; 32], String> {
    let raw = hex_decode(key_hex)?;
    if raw.len() != 32 {
        return Err("数据库密钥格式无效".into());
    }
    let mut hasher = Sha256::new();
    hasher.update(b"notable-cloud-backup-v1");
    hasher.update(&raw);
    let digest = hasher.finalize();
    let mut key = [0u8; 32];
    key.copy_from_slice(&digest);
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
        .map_err(|_| "恢复密钥不匹配或快照已损坏".to_string())
}

fn random_hex(bytes: usize) -> Result<String, String> {
    let mut buf = vec![0u8; bytes];
    getrandom::getrandom(&mut buf).map_err(|e| e.to_string())?;
    Ok(buf.iter().map(|b| format!("{b:02x}")).collect())
}

fn temp_dir(prefix: &str) -> Result<std::path::PathBuf, String> {
    let dir = std::env::temp_dir().join(format!("{prefix}-{}", random_hex(8)?));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir)
}

#[tauri::command]
pub async fn cloud_upload_snapshot(state: State<'_, AppState>) -> Result<CloudSnapshot, String> {
    let (server_url, token) = cloud_session(&state)?;
    let key_hex = state
        .db_key
        .lock()
        .map_err(|e| e.to_string())?
        .clone();
    if key_hex.is_empty() {
        return Err("数据库密钥不可用".into());
    }
    let backup_key = derive_backup_key(&key_hex)?;
    let bundle = {
        let conn = state.conn()?;
        package::collect_export_bundle(&conn, false)?
    };
    let export_dir = temp_dir("notable-cloud-export")?;
    let archive_bytes = (|| -> Result<Vec<u8>, String> {
        package::export_bundle(&bundle, &export_dir, &mut |_, _| {})?;
        let mut builder = tar::Builder::new(Vec::new());
        builder
            .append_dir_all(".", &export_dir)
            .map_err(|e| format!("打包快照失败：{e}"))?;
        builder
            .into_inner()
            .map_err(|e| format!("打包快照失败：{e}"))
    })();
    let _ = std::fs::remove_dir_all(&export_dir);
    let archive_bytes = archive_bytes?;
    let blob = encrypt_blob(&backup_key, &archive_bytes)?;
    let resp = client()?
        .post(format!("{server_url}/v1/snapshots"))
        .bearer_auth(&token)
        .header(reqwest::header::CONTENT_TYPE, "application/octet-stream")
        .body(blob)
        .send()
        .await
        .map_err(|e| format!("上传快照失败：{e}"))?;
    let snapshot: CloudSnapshot = parse_json_response(resp).await?;
    {
        let conn = state.conn()?;
        db::set_setting(
            &conn,
            "cloud_last_backup_at",
            &snapshot.created_at.to_string(),
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(snapshot)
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

#[tauri::command]
pub async fn cloud_prepare_restore(state: State<'_, AppState>, id: String) -> Result<String, String> {
    let (server_url, token) = cloud_session(&state)?;
    let key_hex = state
        .db_key
        .lock()
        .map_err(|e| e.to_string())?
        .clone();
    if key_hex.is_empty() {
        return Err("数据库密钥不可用".into());
    }
    let backup_key = derive_backup_key(&key_hex)?;
    let resp = client()?
        .get(format!("{server_url}/v1/snapshots/{id}"))
        .bearer_auth(&token)
        .send()
        .await
        .map_err(|e| format!("下载快照失败：{e}"))?;
    let status = resp.status();
    if !status.is_success() {
        let text = resp.text().await.unwrap_or_default();
        return Err(server_error_text(status, &text));
    }
    let blob = resp.bytes().await.map_err(|e| e.to_string())?;
    let archive_bytes = decrypt_blob(&backup_key, &blob)?;
    let restore_dir = temp_dir("notable-cloud-restore")?;
    let unpack_result = (|| -> Result<(), String> {
        let mut archive = tar::Archive::new(Cursor::new(archive_bytes));
        let entries = archive.entries().map_err(|e| format!("读取快照失败：{e}"))?;
        for entry in entries {
            let mut entry = entry.map_err(|e| format!("读取快照失败：{e}"))?;
            let unpacked = entry
                .unpack_in(&restore_dir)
                .map_err(|e| format!("解包快照失败：{e}"))?;
            if !unpacked {
                return Err("快照包含非法路径".into());
            }
        }
        Ok(())
    })();
    if let Err(err) = unpack_result {
        let _ = std::fs::remove_dir_all(&restore_dir);
        return Err(err);
    }
    Ok(restore_dir.to_string_lossy().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backup_blob_roundtrip_and_rejects_wrong_key() {
        let key = derive_backup_key(&"0123456789abcdef".repeat(4)).unwrap();
        let other = derive_backup_key(&"fedcba9876543210".repeat(4)).unwrap();
        let plain = b"notable encrypted export archive payload";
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
