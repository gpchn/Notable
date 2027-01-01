# notable-server（实验）

Notable 的云端实验服务：多用户账号/设备、端到端加密快照备份和 OpenAI 兼容 AI 代理。

服务端只保存客户端加密后的不透明快照 blob，不保存数据库密钥，也不解析快照内容；AI 代理会转发请求内容，因此 AI 代理和云备份可以分别按需启用。

## 一、Linux 服务器部署（推荐：单文件静态二进制）

这是最省事、最便携的方式：只需要把一个约 6MB 的静态可执行文件放到服务器，不需要安装 Rust、Docker、OpenSSL 或额外运行库。

### 1. 准备二进制

仓库构建好的文件在：

```text
server/dist/notable-server-linux-x86_64
```

它是 x86_64 Linux、musl 静态链接、已 strip 的 ELF 文件，可以在 Ubuntu/Debian/CentOS/Alpine 等任意 x86_64 Linux 上直接运行。

> `server/dist/` 已被 `.gitignore` 忽略，只存在于本机。如果换了机器或文件不存在，可按文末“自行编译静态二进制”重新生成。

本地开发机执行上传：

```bash
scp server/dist/notable-server-linux-x86_64 user@你的服务器IP:/tmp/notable-server
scp server/notable-server.service user@你的服务器IP:/tmp/notable-server.service
```

### 2. 在服务器上安装

登录服务器（以下命令以 `/opt/notable-server` 为安装目录）：

```bash
sudo useradd --system --home-dir /opt/notable-server --shell /usr/sbin/nologin notable
sudo mkdir -p /opt/notable-server/data
sudo install -m 0755 /tmp/notable-server /opt/notable-server/notable-server
sudo chown -R notable:notable /opt/notable-server
```

此时可以先手动试运行一次确认能启动（`Ctrl+C` 退出）：

```bash
sudo -u notable env \
  NOTABLE_BIND=127.0.0.1:8787 \
  NOTABLE_DATA_DIR=/opt/notable-server/data \
  /opt/notable-server/notable-server
```

另开一个终端验证：

```bash
curl http://127.0.0.1:8787/health
# 返回 {"status":"ok"} 即正常
```

### 3. 用 systemd 开机自启

```bash
sudo cp /tmp/notable-server.service /etc/systemd/system/notable-server.service
sudo systemctl daemon-reload
sudo systemctl enable --now notable-server
sudo systemctl status notable-server
```

查看日志：

```bash
journalctl -u notable-server -f
```

服务默认只监听 `127.0.0.1:8787`，数据目录是 `/opt/notable-server/data`（包含 `server.db` 和 `blobs/`）。

### 4. 配置 HTTPS 反向代理

**公网使用时不要把 8787 直接暴露到公网**；让 Caddy 或 Nginx 监听 80/443 并反代到本机 8787，同时自动提供 HTTPS。

#### Caddy（最简单，自动申请证书）

把域名 A 记录解析到服务器 IP，安装 Caddy 后编辑 `/etc/caddy/Caddyfile`：

```caddyfile
api.example.com {
    reverse_proxy 127.0.0.1:8787
}
```

```bash
sudo systemctl reload caddy
```

Caddy 会自动申请 Let's Encrypt 证书，并原生支持 SSE 流式转发。

#### Nginx

```nginx
server {
    listen 443 ssl http2;
    server_name api.example.com;

    ssl_certificate     /etc/letsencrypt/live/api.example.com/fullchain.pem;
    ssl_certificate_key /etc/letsencrypt/live/api.example.com/privkey.pem;

    client_max_body_size 100m;   # 快照上传上限，需与服务端限制匹配

    location / {
        proxy_pass http://127.0.0.1:8787;
        proxy_http_version 1.1;
        proxy_set_header Host $host;
        proxy_set_header X-Real-IP $remote_addr;
        proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
        proxy_set_header X-Forwarded-Proto $scheme;
        proxy_buffering off;      # AI 代理 SSE 流式输出必须关闭缓冲
        proxy_read_timeout 300s;
    }
}

server {
    listen 80;
    server_name api.example.com;
    return 301 https://$host$request_uri;
}
```

修改后执行 `sudo nginx -t && sudo systemctl reload nginx`。

防火墙只需放行 80/443（不要放行 8787）：

```bash
sudo ufw allow 80/tcp
sudo ufw allow 443/tcp
```

完成后验证：`curl https://api.example.com/health` 应返回 `{"status":"ok"}`。

### 5. 在 Notable 客户端中配置

1. 打开 Notable → 设置 → **云服务（实验）**。
2. 服务器地址填 `https://api.example.com`（本地测试可填 `http://127.0.0.1:8787`）。
3. 填写邮箱和密码（至少 8 位），点击 **注册**；已有账号点击 **登录**。
4. 登录后点击 **立即备份** 上传第一份加密快照；列表里会显示快照时间、大小和哈希。
5. 需要恢复时点击某条快照的 **恢复**：客户端会下载并解密快照，然后自动填入“导入导出”分组的导入预览，确认冲突处理后再点“确认导入”。
6. 点击 **复制访问令牌** 可得到云访问令牌，用于下面的 AI 代理。

### 6. 可选：启用 AI 代理

AI 代理让客户端不用各自配置厂商 API Key，而是统一走服务端配置的上游（当前支持 OpenAI 兼容的上游，例如 DeepSeek、OpenAI、OpenRouter、Groq 等）。

在服务器上为 systemd 添加覆盖配置（或直接编辑 `/etc/systemd/system/notable-server.service`）：

```bash
sudo systemctl edit notable-server
```

写入：

```ini
[Service]
Environment=NOTABLE_AI_BASE_URL=https://api.deepseek.com/v1
Environment=NOTABLE_AI_API_KEY=sk-你的上游Key
```

保存后重启：

```bash
sudo systemctl restart notable-server
```

客户端配置：

1. 设置 → **AI 接口** → 接口提供商选择 **自定义（OpenAI 兼容）**。
2. 接口地址填 `https://api.example.com/v1/ai`。
3. 模型填上游实际模型名，例如 `deepseek-chat`。
4. API Key 填上一步在“云服务（实验）”里 **复制访问令牌** 得到的令牌。
5. 保存后即可正常使用 AI 助手、导学、流式输出和工具调用。

未配置 `NOTABLE_AI_BASE_URL` 时，`/v1/ai/chat/completions` 返回 503，不影响备份功能。

### 7. 数据备份、升级与排障

数据全部在 `/opt/notable-server/data/`：

- `server.db`：账号、设备、快照元数据（SQLite）
- `blobs/`：客户端加密后的快照文件

备份（建议停服务后复制，`server.db-wal` / `server.db-shm` 也要一起）：

```bash
sudo systemctl stop notable-server
sudo tar czf notable-server-backup-$(date +%F).tgz -C /opt/notable-server data
sudo systemctl start notable-server
```

恢复时解压到 `/opt/notable-server/data` 并确保属主为 `notable:notable`。

升级服务端：停止服务 → 替换 `/opt/notable-server/notable-server` → 启动服务；数据库表会在启动时自动创建，升级前建议先备份 `data/`。

常见问题：

- `curl http://127.0.0.1:8787/health` 不通：看 `journalctl -u notable-server -n 100`，检查端口占用和 `data` 目录权限。
- 上传快照返回 413：调大 Nginx 的 `client_max_body_size`，或服务端设置 `NOTABLE_MAX_SNAPSHOT_BYTES`（默认 100MB）。
- AI 回复不流式、一次性返回：Nginx 需要 `proxy_buffering off`；Caddy 默认正常。
- 客户端提示无法连接：确认服务器地址带 `https://`、证书域名匹配、防火墙放行 443。
- 登录 401：检查邮箱/密码；注册要求密码至少 8 位。

## 二、Docker Compose 部署

服务器已安装 Docker 和 Compose 插件时，进入仓库的 `server/` 目录：

```bash
cd server
docker compose up -d --build
docker compose logs -f
```

- 默认只把端口绑定到宿主机 `127.0.0.1:8787`，公网访问同样建议在前面放 Caddy/Nginx。
- 数据挂载在 `server/data/`（容器内 `/data`），备份/迁移复制该目录即可。
- 修改 `docker-compose.yml` 里的 `environment` 可设置 `NOTABLE_AI_BASE_URL`、`NOTABLE_AI_API_KEY` 等变量，改完执行 `docker compose up -d` 重建容器。
- 若使用宿主机 Caddy/Nginx 反代，配置与上一节相同。

## 三、自行编译静态二进制

在 Windows/macOS 开发机上构建 x86_64 Linux 静态二进制，需要 Rust、`zig` 和 `cargo-zigbuild`：

```bash
rustup target add x86_64-unknown-linux-musl
cargo install cargo-zigbuild
cd server
cargo zigbuild --target x86_64-unknown-linux-musl --release
```

产物路径：

```text
server/target/x86_64-unknown-linux-musl/release/notable-server
```

可以复制为 `server/dist/notable-server-linux-x86_64` 后按第一节上传。服务端使用 rustls + 内置 webpki 根证书，不依赖系统 OpenSSL 或 CA 文件，因此静态二进制在极小系统（包括 Alpine）中也能直接运行。

## 四、环境变量

| 变量 | 默认值 | 说明 |
| --- | --- | --- |
| `NOTABLE_BIND` | `127.0.0.1:8787` | 监听地址；容器内使用 `0.0.0.0:8787` |
| `NOTABLE_DATA_DIR` | `data` | SQLite 与 blob 数据目录 |
| `NOTABLE_MAX_SNAPSHOT_BYTES` | `104857600` | 单个快照上传上限（100MB） |
| `NOTABLE_SNAPSHOT_RETENTION` | `10` | 每个用户保留的最近快照数量 |
| `NOTABLE_AI_BASE_URL` | 未设置 | AI 代理上游的 OpenAI 兼容根地址，如 `https://api.deepseek.com/v1`；未设置时 AI 代理返回 503 |
| `NOTABLE_AI_API_KEY` | 未设置 | AI 代理上游 API Key |

## 五、接口

认证：

- `POST /v1/auth/register` `{ email, password, device_name? }` → `{ user, device_token }`（密码至少 8 位）
- `POST /v1/auth/login` `{ email, password, device_name? }` → `{ user, device_token }`
- `GET /v1/me`（Bearer token）

备份（Bearer token）：

- `GET /v1/snapshots` → `{ snapshots: [{ id, size_bytes, sha256, created_at }] }`
- `POST /v1/snapshots`（`application/octet-stream` 请求体为加密 blob）→ 快照元数据
- `GET /v1/snapshots/:id` → 加密 blob
- `DELETE /v1/snapshots/:id` → 204

AI 代理（Bearer token）：

- `POST /v1/ai/chat/completions`：请求体与 OpenAI `/chat/completions` 相同，透传上游响应（含 SSE 流式）；未配置上游时返回 503。

`GET /health` 返回 `{ "status": "ok" }`。

## 六、本地开发与说明

本地运行（默认监听 `127.0.0.1:8787`，数据保存在当前目录 `data/`）：

```bash
cd server
cargo run
```

- 密码使用 Argon2id 哈希；设备令牌只在客户端保存，服务端只保存 SHA-256 哈希。
- 当前为实验阶段：无邮箱验证/找回密码、无速率限制、SQLite 单实例；公网部署前请务必放在 HTTPS 反向代理后，并限制访问来源；后续可替换为 Postgres + 对象存储并补 OAuth/邮件与限流。
- 快照格式由客户端决定（`cloud.rs` 中 AES-256-GCM 加密的 tar 包，密钥由客户端数据库恢复密钥派生）；服务端不与客户端共享密钥。客户端丢失恢复密钥后，云端快照也无法解密。
- 测试与检查：`cd server && cargo test && cargo clippy --all-targets -- -D warnings`。
