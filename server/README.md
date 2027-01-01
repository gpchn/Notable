# notable-server（实验）

Notable 的云端实验服务：多用户账号/设备、端到端加密双向同步/快照备份和 OpenAI 兼容 AI 代理。

服务端只保存客户端加密后的不透明同步快照 blob 与同步版本号，不保存数据库/同步密钥，也不解析快照内容；AI 代理会转发请求内容，因此 AI 代理和云同步可以分别按需启用。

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

登录服务器，直接把二进制放到任意你有写权限的目录即可，例如用当前登录用户的 `~/notable-server`（**不需要新建系统用户**）：

```bash
mkdir -p ~/notable-server/data
install -m 0755 /tmp/notable-server ~/notable-server/notable-server
```

如果想统一放在 `/opt/notable-server`，也可以不新建用户、改用已有用户运行，只需让该用户拥有目录：

```bash
sudo mkdir -p /opt/notable-server/data
sudo install -m 0755 /tmp/notable-server /opt/notable-server/notable-server
sudo chown -R "$USER":"$USER" /opt/notable-server
```

此时可以先手动试运行一次确认能启动（`Ctrl+C` 退出）：

```bash
NOTABLE_BIND=127.0.0.1:8787 \
NOTABLE_DATA_DIR=~/notable-server/data \
~/notable-server/notable-server
```

不用 systemd 也可以直接后台运行：

```bash
nohup env NOTABLE_BIND=127.0.0.1:8787 NOTABLE_DATA_DIR=~/notable-server/data \
  ~/notable-server/notable-server >~/notable-server/server.log 2>&1 &
```

另开一个终端验证：

```bash
curl http://127.0.0.1:8787/health
# 返回 {"status":"ok"} 即正常
```

### 3. 用 systemd 开机自启（可选）

`server/notable-server.service` 默认按 `notable` 用户、`/opt/notable-server` 目录编写。如果不新建 `notable` 用户，请先修改 unit 里的 `User=`/`Group=`（改成你的现有用户名和组）以及 `WorkingDirectory`/`ExecStart`/`NOTABLE_DATA_DIR` 路径，或删除 `User=`/`Group=` 让服务以 root 运行（不推荐）。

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

服务默认只监听 `127.0.0.1:8787`，数据目录包含 `server.db` 和 `blobs/`（按上面的示例分别是 `~/notable-server/data` 或 `/opt/notable-server/data`）。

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
2. 服务器地址默认已填 `https://notable.252123.xyz`，部署自己的服务器时改成你的地址 `https://api.example.com`（本地测试可填 `http://127.0.0.1:8787`）。
3. 填写邮箱和密码（至少 8 位），点击 **注册**；已有账号点击 **登录**。
4. 登录后双向同步即开启：笔记/看板改动会防抖自动上传为加密增量变更批次，应用启动、每分钟、窗口聚焦或联网恢复时会按游标自动拉取云端变更并合并；累计变更较多或点击 **立即同步** 时会生成加密同步检查点快照并清理旧变更日志；两端同时修改同一笔记/看板时会保留本地并生成“冲突副本”，删除与修改冲突时优先保留修改内容。列表里显示快照时间、大小和哈希。
5. 点击 **复制访问令牌** 可得到云访问令牌，用于下面的 AI 代理；点击 **复制同步密钥** 可复制用于解密云端同步数据的密钥，在新设备上登录云账号后通过 **导入同步密钥** 导入同一密钥即可自动合并旧设备的云端数据。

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

1. 设置 → **AI 接口** 默认提供商就是置顶的 **Notable AI**，会自动使用云服务访问令牌，不需要单独复制/填写 API Key。
2. 官方服务默认接口地址为 `https://notable.252123.xyz/v1/ai`；如果部署自己的服务器，把接口地址改成 `https://你的域名/v1/ai`，模型填上游实际模型名，例如 `deepseek-chat`。
3. 使用前先在设置 → **云服务（实验）** 登录云账号。
4. 保存后即可正常使用 AI 助手、导学、流式输出和工具调用。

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

## 二、Docker 部署

### 方式 A：用 Docker 跑预构建二进制（不需要编译，推荐）

完全不需要 Rust 工具链和源码，只需要两个文件放到服务器同一目录：

```text
notable-server/
├── notable-server-linux-x86_64   # 来自本地 server/dist/notable-server-linux-x86_64
└── docker-compose.prebuilt.yml
```

`docker-compose.prebuilt.yml` 使用官方 `alpine:3.20` 镜像，把静态二进制只读挂载进容器运行；构建静态二进制时已经使用 musl，不依赖 Alpine 里的任何库。

服务器上执行：

```bash
cd notable-server
chmod +x notable-server-linux-x86_64
mkdir -p data
docker compose -f docker-compose.prebuilt.yml up -d
docker compose -f docker-compose.prebuilt.yml logs -f
curl http://127.0.0.1:8787/health
```

这个方式没有 `docker build`/`cargo build`，只需要 `docker compose up -d` 拉取 `alpine:3.20` 并启动容器。数据在 `./data`（容器内 `/data`）。

配置 AI 代理：编辑 `docker-compose.prebuilt.yml` 的 `environment` 取消 `NOTABLE_AI_BASE_URL` / `NOTABLE_AI_API_KEY` 注释后执行 `docker compose -f docker-compose.prebuilt.yml up -d`。反向代理的 Caddy/Nginx 配置与上一节相同。

> 如果想把预构建二进制做成独立镜像，也可以另写一个 `FROM scratch` 的 Dockerfile 只 `COPY notable-server-linux-x86_64 /notable-server`；上面的 Compose 方式连这步都省了。

### 方式 B：从源码构建 Docker 镜像

服务器已安装 Docker 和 Compose 插件，并且能访问 crates.io 时，上传 `server/` 目录中的 `Dockerfile`、`docker-compose.yml`、`Cargo.toml`、`Cargo.lock`、`src/main.rs`：

```bash
cd server
docker compose up -d --build
docker compose logs -f
```

- 首次会编译 Rust 依赖，耗时几分钟，需要服务器有足够内存/CPU；不需要编译时优先用方式 A。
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

## 四、管理后台（Web UI）

服务端内置管理页面，访问 `http://127.0.0.1:8787/admin`（通过反代/Cloudflare Tunnel 后为 `https://你的域名/admin`）。

### 登录令牌

管理接口使用独立的 Bearer 管理令牌：

- 推荐在部署环境变量中设置 `NOTABLE_ADMIN_TOKEN`
- 如果不设置，首次启动会自动生成并存入数据库，同时在启动日志打印一次 `admin token: ...`（`journalctl -u notable-server` 或 `docker compose logs` 查看）

页面上输入令牌即可进入，令牌保存在浏览器 localStorage；退出会清除。

### 管理功能

- 查看统计：用户数、设备数、快照数、今日 Token 总用量
- AI 上游配置：`AI 上游地址`（OpenAI 兼容根地址，留空即关闭 AI 代理）、`AI 模型`（必填；服务端始终使用这里配置的模型，忽略客户端请求中的模型名）和 `AI 上游 API Key`（支持覆盖或清除已保存的 Key）
- 邮箱验证：开启后新用户注册需要邮箱验证码（10 分钟有效、60 秒发送间隔）；支持配置 SMTP 服务器、端口、加密方式（SSL/TLS、STARTTLS、无加密）、用户名、密码/授权码和发件人地址
- 设置默认每用户每日 Token 额度（默认 `1,000,000` tokens/天，超出后 AI 代理返回 429 并提示额度用完；流式请求解析上游 `usage`，缺失时按请求/响应长度估算）
- 设置每用户快照保留数量（默认 10）、是否允许新用户注册
- 用户管理：
  - 新建用户（邮箱、密码、可选单独每日 Token 额度）
  - 编辑用户：修改邮箱、重置密码、单独设置每日 Token 额度（留空使用全局默认）
  - 查看并删除指定用户的加密快照
  - 删除用户（同时删除设备、快照文件和用量记录）

管理接口位于 `/admin/api/overview`、`/admin/api/settings`（PUT）、`/admin/api/users`（POST 新建）、`/admin/api/users/:id`（PUT 修改 / DELETE 删除）、`/admin/api/users/:id/snapshots`（GET）、`/admin/api/snapshots/:id`（DELETE），均要求 `Authorization: Bearer <管理令牌>`。

## 五、环境变量

| 变量 | 默认值 | 说明 |
| --- | --- | --- |
| `NOTABLE_BIND` | `127.0.0.1:8787` | 监听地址；容器内使用 `0.0.0.0:8787` |
| `NOTABLE_DATA_DIR` | `data` | SQLite 与 blob 数据目录 |
| `NOTABLE_MAX_SNAPSHOT_BYTES` | `104857600` | 单个快照上传上限（100MB） |
| `NOTABLE_SNAPSHOT_RETENTION` | `10` | 首次启动时写入数据库的默认快照保留数量（之后以管理后台设置为准） |
| `NOTABLE_ADMIN_TOKEN` | 自动生成 | 管理后台 `/admin` 的访问令牌；未设置时自动生成并存库，启动日志打印 |
| `NOTABLE_AI_BASE_URL` | 未设置 | 首次启动时写入数据库的 AI 上游 OpenAI 兼容根地址；之后以管理后台设置为准；留空时 AI 代理返回 503 |
| `NOTABLE_AI_API_KEY` | 未设置 | 首次启动时写入数据库的 AI 上游 API Key；之后以管理后台设置为准 |

## 六、接口

认证：

- `POST /v1/auth/register` `{ email, password, device_name? }` → `{ user, device_token }`（密码至少 8 位）
- `POST /v1/auth/login` `{ email, password, device_name? }` → `{ user, device_token }`
- `GET /v1/me`（Bearer token）

同步与快照（Bearer token）：

- `GET /v1/sync/state` → `{ version, snapshot_id, snapshot_seq, updated_at, change_count, change_bytes }`
- `POST /v1/sync/changes`（`application/octet-stream` 加密变更批次，必须带 `x-base-version`）→ `{ seq, version, size_bytes, sha256, created_at }`；版本不一致返回 409
- `GET /v1/sync/changes?since=<seq>` → `{ changes: [{ seq, size_bytes, sha256, created_at }] }`（最多 100 条，`seq` 升序）
- `GET /v1/sync/changes/:seq` → 加密变更 blob
- 同步协议版本（当前 `3`）变化时首次启动会清空旧 `sync_state` / `sync_changes` / `snapshots` 和 `blobs/`，不做旧同步数据兼容
- `GET /v1/snapshots` → `{ snapshots: [{ id, size_bytes, sha256, created_at, version }] }`
- `POST /v1/snapshots`（`application/octet-stream` 请求体为加密同步快照 blob，必须带 `x-base-version`）→ 新版本快照元数据并清理旧变更日志；版本不一致返回 409
- `GET /v1/snapshots/:id` → 加密 blob
- `DELETE /v1/snapshots/:id` → 204；当前同步快照（`sync_state.snapshot_id`）不可删除，返回 409

AI 代理（Bearer token）：

- `POST /v1/ai/chat/completions`：请求体与 OpenAI `/chat/completions` 相同，透传上游响应（含 SSE 流式）；未配置上游时返回 503；今日额度用完时返回 429
- `GET /v1/me/quota`：返回 `{ used, limit, remaining, period: "day", reset_at }`（Notable AI 客户端额度显示使用）

`GET /health` 返回 `{ "status": "ok" }`。

## 七、本地开发与说明

本地运行（默认监听 `127.0.0.1:8787`，数据保存在当前目录 `data/`）：

```bash
cd server
cargo run
```

- 密码使用 Argon2id 哈希；设备令牌只在客户端保存，服务端只保存 SHA-256 哈希。
- 当前为实验阶段：无找回密码、无速率限制、SQLite 单实例；公网部署前请务必放在 HTTPS 反向代理后，并限制访问来源；后续可替换为 Postgres + 对象存储并补 OAuth/限流。
- 同步快照格式由客户端决定（`cloud.rs` 中 `notable-sync.json` 直接经 AES-256-GCM 加密，密钥为客户端独立生成的 `cloud_backup_key`）；服务端不与客户端共享密钥。客户端丢失同步密钥后，云端同步数据也无法解密。同步协议版本变化时会清空旧同步状态和快照，不做兼容。
- 测试与检查：`cd server && cargo test && cargo clippy --all-targets -- -D warnings`。
