# notable-server（实验）

Notable 的云端实验服务：多用户账号/设备、端到端加密增量同步与快照检查点、OpenAI 兼容流式 AI 代理，以及内置 `/admin` 管理后台。

服务端只保存客户端加密后的不透明增量变更 blob、同步快照 blob 与同步版本/游标元数据，不保存数据库密钥或云同步密钥，也不解析同步内容；账号、设备令牌哈希、设置、AI 用量、邮箱验证记录和同步元数据保存在 `server.db`。AI 代理会转发请求内容，因此 AI 代理、云同步和本地账号功能可以分别按需启用。

## 一、Linux 服务器部署（推荐：单文件静态二进制）

这是最省事、最便携的方式：只需要把一个约 9MB 的静态可执行文件放到服务器，不需要安装 Rust、Docker、OpenSSL 或额外运行库。

### 1. 准备二进制

仓库本地构建产物路径（`server/dist/` 已被 `.gitignore` 忽略，不随 git 提交）：

```text
server/dist/notable-server-linux-x86_64
```

它是 x86_64 Linux、musl 静态链接的 ELF 文件，可以在 Ubuntu/Debian/CentOS/Alpine 等任意 x86_64 Linux 上直接运行。如果本机没有该文件，可按文末“自行编译静态二进制”重新生成。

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

    client_max_body_size 100m;   # 与 NOTABLE_MAX_SNAPSHOT_BYTES 保持一致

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
3. 填写邮箱和密码（8–256 个字符），点击 **注册**；服务端开启邮箱验证后会先发送 6 位验证码，在弹窗中输入验证码完成注册。已有账号点击 **登录**。
4. 登录后同步即开启：笔记/看板改动会防抖生成加密增量变更，通过 `POST /v1/sync/changes` 按乐观并发版本（`x-base-version`）上传；应用启动、每分钟、窗口聚焦、可见性变化或联网恢复时会按游标拉取云端变更并三方合并。累计变更较多、没有可发送实体或点击 **立即同步** 时会生成加密同步检查点快照并清理旧变更日志；两端同时修改同一笔记/看板时保留本地并生成“冲突副本”，删除与修改冲突时优先保留修改内容。快照列表显示快照时间、大小和哈希。
5. 点击 **复制访问令牌** 可得到云访问令牌，用于下面的 AI 代理；点击 **复制同步密钥** 可复制用于解密云端同步数据的密钥，在新设备上登录云账号后通过 **导入同步密钥** 导入同一密钥即可合并旧设备的云端数据。
6. 服务端内置 `/admin` 管理后台，可配置 AI 上游、邮箱验证 SMTP、每日 Token 额度、快照保留数和用户。

### 6. 可选：启用 AI 代理

AI 代理让客户端不用各自配置厂商 API Key，而是统一走服务端配置的上游（支持 OpenAI 兼容上游，例如 DeepSeek、OpenAI、OpenRouter、SiliconFlow 等）。

推荐在管理后台 `/admin` 配置：填写 `AI 上游地址`、`AI 模型`（配置上游时必填）和 `AI 上游 API Key`，保存后立即生效。服务端始终使用后台配置的模型，忽略客户端请求中的模型名。

也可以仅用环境变量在首次启动时初始化（数据库已有 AI 配置后以管理后台设置为准）：

```bash
sudo systemctl edit notable-server
```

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

1. 设置 → **AI 接口** 默认提供商就是置顶的 **Notable AI**，会自动使用云服务访问令牌，不需要单独复制/填写 API Key，也不用选择模型。
2. 官方服务默认接口地址为 `https://notable.252123.xyz/v1/ai`；如果部署自己的服务器，把接口地址改成 `https://你的域名/v1/ai`。
3. 使用前先在设置 → **云服务（实验）** 登录云账号。
4. 保存后即可正常使用 AI 助手、导学、流式输出和工具调用。

未配置 AI 上游地址或 AI 模型时，`/v1/ai/chat/completions` 返回 503，不影响同步与账号功能。

### 7. 数据备份、升级与排障

数据全部在 `/opt/notable-server/data/`：

- `server.db`：账号、设备令牌哈希、设置、AI 用量统计、邮箱验证记录、同步状态/版本，以及增量变更与快照元数据（SQLite）
- `blobs/`：客户端加密后的增量变更与同步快照文件

备份（建议停服务后复制，`server.db-wal` / `server.db-shm` 也要一起）：

```bash
sudo systemctl stop notable-server
sudo tar czf notable-server-backup-$(date +%F).tgz -C /opt/notable-server data
sudo systemctl start notable-server
```

恢复时解压到 `/opt/notable-server/data` 并确保属主为 `notable:notable`。

升级服务端（单文件二进制）：停止服务 → 备份 `data/` → 替换 `/opt/notable-server/notable-server` → 启动服务；数据库表会在启动时自动补齐。若同步协议版本变化（当前为 `3`），首次启动会清空旧同步状态、变更日志、快照和 `blobs/`，但保留用户账号与设置，客户端需要重新同步。

常见问题：

- `curl http://127.0.0.1:8787/health` 不通：看 `journalctl -u notable-server -n 100`，检查端口占用和 `data` 目录权限。
- 上传返回 413：调大 Nginx 的 `client_max_body_size`，或服务端设置 `NOTABLE_MAX_SNAPSHOT_BYTES`（默认 100MB）；单个用户增量变更日志上限为 200 条 / 500MB，达到上限前客户端会生成压缩快照。
- 同步上传返回 409：云端同步版本已变化，客户端会自动重新拉取并重试；频繁出现时检查是否有多设备同时写入或旧版本客户端。
- AI 回复返回 429：区分每日额度用完、并发请求占用和单次请求预计超过剩余额度；可在管理后台查看并调整每日 Token 额度或用户单独额度。
- AI 回复不流式、一次性返回：Nginx 需要 `proxy_buffering off`；Caddy 默认正常。
- 客户端提示无法连接：确认服务器地址带 `https://`、证书域名匹配、防火墙放行 443。
- 登录 401：检查邮箱/密码；密码要求 8–256 个字符。
- 注册一直提示需要验证码：确认已在 `/admin` 配置 SMTP 并开启邮箱验证；验证码 10 分钟内有效，60 秒内不能重复发送，连续输错 5 次会作废。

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

这个方式没有 `docker build`/`cargo build`，只需要 `docker compose up -d` 拉取 `alpine:3.20` 并启动容器。数据在 `./data`（容器内 `/data`）。替换升级时把新二进制覆盖为 `notable-server-linux-x86_64` 后执行 `docker compose -f docker-compose.prebuilt.yml up -d --force-recreate`。

AI 代理可在 `/admin` 配置，也可取消 `docker-compose.prebuilt.yml` 中 `NOTABLE_AI_BASE_URL` / `NOTABLE_AI_API_KEY` 注释作为首次启动初始化值，然后执行 `docker compose -f docker-compose.prebuilt.yml up -d`。反向代理的 Caddy/Nginx 配置与上一节相同。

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
- 修改 `docker-compose.yml` 里的 `environment` 可设置 `NOTABLE_AI_BASE_URL`、`NOTABLE_AI_API_KEY` 等变量（仅首次启动初始化），改完执行 `docker compose up -d` 重建容器；日常配置优先用 `/admin`。
- 若使用宿主机 Caddy/Nginx 反代，配置与上一节相同。

## 三、自行编译静态二进制

在 Linux 或 WSL 中构建 x86_64 Linux musl 静态二进制，需要 Rust 和目标工具链：

```bash
rustup target add x86_64-unknown-linux-musl
# Fedora: sudo dnf install musl-gcc
# Debian/Ubuntu: sudo apt install musl-tools
cd server
CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER=musl-gcc \
CC_x86_64_unknown_linux_musl=musl-gcc \
cargo build --release --target x86_64-unknown-linux-musl
```

产物路径：

```text
server/target/x86_64-unknown-linux-musl/release/notable-server
```

可以复制为 `server/dist/notable-server-linux-x86_64` 后按第一节上传。Windows 上可以在 WSL（例如 Fedora）中执行上述命令，再通过 `docker-compose.prebuilt.yml` 替换容器。服务端使用 rustls + 内置 webpki 根证书，不依赖系统 OpenSSL 或 CA 文件，因此静态二进制在极小系统（包括 Alpine）中也能直接运行。

## 四、管理后台（Web UI）

服务端内置管理页面，访问 `http://127.0.0.1:8787/admin`（通过反代/Cloudflare Tunnel 后为 `https://你的域名/admin`）。

### 登录令牌

管理接口使用独立的 Bearer 管理令牌：

- 推荐在部署环境变量中设置 `NOTABLE_ADMIN_TOKEN`
- 如果不设置，首次启动会自动生成并存入数据库，启动日志会打印 `admin token: ...`（`journalctl -u notable-server` 或 `docker compose logs` 查看）

页面上输入令牌即可进入，令牌保存在浏览器 localStorage；退出会清除。

### 管理功能

- 查看统计：用户数、设备数、快照数、今日 Token 总用量；用户列表显示每个用户的设备数、快照数、今日 Token/请求数与单独额度
- AI 上游配置：`AI 上游地址`（OpenAI 兼容根地址，留空即关闭 AI 代理）、`AI 模型`（配置上游时必填；服务端始终使用这里配置的模型，忽略客户端请求中的模型名）和 `AI 上游 API Key`（支持覆盖或清除已保存的 Key）；保存后立即生效
- 邮箱验证：开启后新用户注册需要邮箱验证码（6 位数字、10 分钟有效、60 秒发送间隔、连续输错 5 次作废）；支持配置 SMTP 服务器、端口、加密方式（SSL/TLS、STARTTLS、无加密）、用户名、密码/授权码和发件人地址；密码不会回传客户端
- 设置默认每用户每日 Token 额度（默认 `1,000,000` tokens/天，超出后 AI 代理返回 429 并提示额度用完；流式请求解析上游 `usage`，缺失时按请求/响应长度估算）
- 设置每用户快照保留数量（默认 10，按版本从新到旧保留）、是否允许新用户注册
- 用户管理：
  - 新建用户（邮箱、密码、可选单独每日 Token 额度）
  - 编辑用户：修改邮箱、重置密码（会同时删除该用户所有设备，强制重新登录）、单独设置每日 Token 额度（留空使用全局默认；API 中传 `0` 清除单独额度）
  - 查看并删除指定用户的加密快照
  - 删除用户（同时删除设备、快照文件和用量记录）

管理接口位于 `/admin/api/overview`、`/admin/api/settings`（PUT）、`/admin/api/users`（POST 新建）、`/admin/api/users/:id`（PUT 修改 / DELETE 删除）、`/admin/api/users/:id/snapshots`（GET）、`/admin/api/snapshots/:id`（DELETE），均要求 `Authorization: Bearer <管理令牌>`。

## 五、环境变量

| 变量 | 默认值 | 说明 |
| --- | --- | --- |
| `NOTABLE_BIND` | `127.0.0.1:8787` | 监听地址；容器内使用 `0.0.0.0:8787` |
| `NOTABLE_DATA_DIR` | `data` | SQLite 与 blob 数据目录 |
| `NOTABLE_MAX_SNAPSHOT_BYTES` | `104857600` | 单个上传请求上限（快照/增量变更，默认 100MB） |
| `NOTABLE_SNAPSHOT_RETENTION` | `10` | 首次启动时写入数据库的默认快照保留数量（之后以管理后台设置为准） |
| `NOTABLE_ADMIN_TOKEN` | 自动生成 | 管理后台 `/admin` 的访问令牌；未设置时自动生成并存库，启动日志打印 |
| `NOTABLE_AI_BASE_URL` | 未设置 | 首次启动时写入数据库的 AI 上游 OpenAI 兼容根地址（仅当数据库尚未配置时）；之后以管理后台设置为准；留空时 AI 代理返回 503 |
| `NOTABLE_AI_API_KEY` | 未设置 | 首次启动时写入数据库的 AI 上游 API Key（仅当数据库尚未配置 AI 上游时）；之后以管理后台设置为准 |

## 六、接口

完整错误响应格式为 `{ "error": "..." }`；需要鉴权的接口带 `Authorization: Bearer <device_token>`。

认证：

- `POST /v1/auth/register` `{ email, password, device_name?, code? }`：密码 8–256 个字符。开启邮箱验证且未带 `code` 时发送 6 位验证码并返回 `{ verification_required: true }`；带 `code` 再次请求时校验验证码并创建用户，返回 `{ user, device_token }`。关闭注册开关时返回 403。
- `POST /v1/auth/login` `{ email, password, device_name? }` → `{ user, device_token }`
- `GET /v1/me`（Bearer token）

同步与快照（Bearer token）：

- `GET /v1/sync/state` → `{ version, snapshot_id, snapshot_seq, updated_at, change_count, change_bytes }`
- `POST /v1/sync/changes`（`application/octet-stream` 加密变更批次，必须带 `x-base-version`）→ `{ seq, version, size_bytes, sha256, created_at }`；版本不一致返回 409；单用户变更日志上限 200 条 / 500MB，超过返回 413
- `GET /v1/sync/changes?since=<seq>` → `{ changes: [{ seq, size_bytes, sha256, created_at }] }`（最多 100 条，`seq` 升序）
- `GET /v1/sync/changes/:seq` → 加密变更 blob（`application/octet-stream`）
- 同步协议版本（当前 `3`）变化时首次启动会清空旧 `sync_state` / `sync_changes` / `snapshots` 和 `blobs/`，不做旧同步数据兼容
- `GET /v1/snapshots` → `{ snapshots: [{ id, size_bytes, sha256, created_at, version }] }`
- `POST /v1/snapshots`（`application/octet-stream` 请求体为加密同步快照 blob，必须带 `x-base-version`）→ 新版本快照元数据并清理旧变更日志；版本不一致返回 409；超出快照保留数量时按版本从旧到新清理旧快照文件
- `GET /v1/snapshots/:id` → 加密 blob
- `DELETE /v1/snapshots/:id` → 204；当前同步快照（`sync_state.snapshot_id`）不可删除，返回 409

AI 代理（Bearer token）：

- `POST /v1/ai/chat/completions`：请求体与 OpenAI `/chat/completions` 相同，服务端覆盖 `model`、限制 `max_tokens` 不超过 16384 且不超过剩余额度，并预留并发请求 token；透传上游响应（含 SSE 流式）；未配置上游地址或模型时返回 503；今日额度用完、并发占用或单次请求预计超过剩余额度时返回 429 并说明原因
- `GET /v1/me/quota`：返回 `{ used, limit, remaining, period: "day", reset_at }`（Notable AI 客户端额度显示使用）

`GET /health` 返回 `{ "status": "ok" }`。

## 七、本地开发与说明

本地运行（默认监听 `127.0.0.1:8787`，数据保存在当前目录 `data/`）：

```bash
cd server
cargo run
```

- 密码使用 Argon2id 哈希；设备令牌只在客户端保存，服务端只保存 SHA-256 哈希。
- 当前为实验阶段：无自助找回密码（可由管理后台重置密码并撤销该用户所有设备）；无登录/注册速率限制；设备令牌无过期时间；SQLite 单实例。公网部署前请务必放在 HTTPS 反向代理后，并限制访问来源。
- AI 上游 API Key、SMTP 密码等设置以明文保存在 `server.db`（接口不回传密码），请限制数据目录权限并妥善备份。
- 同步变更和快照格式由客户端决定：增量变更为加密实体/墓碑批次；压缩快照仅包含 `notable-sync.json` 并直接经 AES-256-GCM 加密，密钥为客户端独立生成的 `cloud_backup_key`；服务端不与客户端共享密钥。客户端丢失同步密钥后，云端同步数据也无法解密。同步协议版本变化时会清空旧同步状态和快照，不做兼容。
- 测试与检查：`cd server && cargo test && cargo clippy --all-targets -- -D warnings`。
