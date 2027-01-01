# Notable

[![Version](https://img.shields.io/badge/version-0.4.0-blue)](https://github.com/gpchn/Notable)
[![Platform](https://img.shields.io/badge/platform-Windows-lightgrey)](#install)
[![Tauri](https://img.shields.io/badge/Tauri-2-24C8DB)](https://tauri.app)
[![Vue](https://img.shields.io/badge/Vue-3-42b883)](https://vuejs.org)
[![License](https://img.shields.io/badge/license-MIT-green)](LICENSE)

Notable 是一个面向 Windows 的本地优先个人知识工作台，把 Markdown 笔记树、双向链接、看板、知识图谱、内置 AI 助手与 AI 导学、外部 MCP 连接、可往返的 Markdown 数据包和可选的端到端加密云服务放在同一个应用里；数据默认保存在本机加密 SQLite，不强制登录、没有遥测，云端同步与 Notable AI 需要时再启用。

## Table of Contents

- [Security](#security)
- [Background](#background)
- [Install](#install)
- [Usage](#usage)
  - [笔记与编辑器](#笔记与编辑器)
  - [笔记树与双链](#笔记树与双链)
  - [看板](#看板)
  - [知识图谱](#知识图谱)
  - [搜索与回收站](#搜索与回收站)
  - [AI 助手](#ai-助手)
  - [AI 导学](#ai-导学)
  - [AI 可见性边界](#ai-可见性边界)
  - [设置、自动保存与快捷键](#设置自动保存与快捷键)
  - [数据位置与导入导出](#数据位置与导入导出)
  - [外部 Markdown 临时编辑](#外部-markdown-临时编辑)
  - [AI 配置](#ai-配置)
  - [已知限制](#已知限制)
- [云服务部署（Linux）](#云服务部署linux)
- [API](#api)
- [更新日志](CHANGELOG.md)
- [Maintainers](#maintainers)
- [Contributing](#contributing)
- [License](#license)

## Security

- **数据默认只在本机**：`notable.db` 使用 SQLCipher 整库加密（AES-256，WAL 日志同样加密），默认位于 `%APPDATA%\com.notable.app`；可在设置中切换到安装目录，切换时自动迁移数据库。本地使用不需要账号，没有遥测；只有主动登录云服务才会启用云端同步和 Notable AI。随机数据库密钥保存在 Windows 凭据管理器（user `db_encryption_key`），启动自动解锁；设置页可复制恢复密钥，换机或重装系统前请自行备份，丢失密钥无法恢复数据。首次升级会自动将现有明文库迁移为加密库并清理明文残留。
- **API Key 不进数据库**：AI 接口 Key 按厂商分别保存在 Windows 凭据管理器（service `notable`，user `ai_api_key_<provider>`）；搜索提供商 Key 同样保存在凭据管理器（Exa 沿用 `exa_api_key`，其他为 `search_api_key_<provider>`）；设置页和导出包都拿不到 Key 明文。
- **AI 请求会离开本机**：内置 AI 助手和 AI 导学会把所需上下文发送到你在设置中配置的接口（OpenAI 兼容、Anthropic Messages 或 Gemini 原生协议）；联网搜索默认使用 Bing RSS 并抓取结果页面，也可选 Exa、Tavily、Brave Search、Serper 或自建 SearXNG，所选提供商的请求会发送到其服务地址。
- **AI 可见性边界**：笔记树的私密子树（`private`）和单笔记 `allow` / `deny` 例外只控制应用内 AI、导学和 MCP 的检索/工具/上下文；磁盘上的数据库整体由 SQLCipher 加密，但同一 Windows 账户下能访问凭据管理器的程序仍可能取得密钥。
- **MCP 默认关闭**：启用后只监听 `127.0.0.1` 随机端口，要求 Bearer Token 并校验 Host/Origin；写操作必须在 Notable 窗口内逐次确认，不暴露永久删除、清空回收站、导入导出、设置与凭据。
- **实验性云服务（可选）**：`server/` 提供多用户注册登录、端到端加密双向多设备增量同步和 OpenAI 兼容流式 AI 代理；服务端不保存同步密钥、不解析同步数据，数据使用客户端独立随机的云同步密钥（凭据管理器 `cloud_backup_key`）加密，换机时需导入同一同步密钥。AI 请求会经服务端转发，云功能默认关闭，详见 `server/README.md`。
- **外部链接与嵌入内容**：Markdown 中的外部 `http/https` 链接通过系统浏览器打开；笔记支持原样保存和渲染用户编写的 HTML、iframe 等嵌入内容（不做清洗）。
- **导出数据包不包含凭据**：数据包只导出活跃知识数据，不包含 API Key、机器设置、AI 对话、导学历史或回收站内容；勾选“导出时排除私密区”时会省略对 AI 不可见的笔记并脱敏指向它们的链接。

## Background

Notable 的定位是给非开发者的“本地优先、开箱即用”一体化知识工作台：不追求插件生态，不绑定某一个云端 AI，也不做代码 Agent 或复杂编辑器。它把数据可迁移性（Markdown 数据包 + 稳定 UUID + 双向链接还原）、受控 AI 访问（隐藏隔离 + 写操作确认）和外部 Agent 连接（MCP）作为长期的数据层能力来维护。

当前版本：`0.4.0`。更新内容见 [CHANGELOG.md](CHANGELOG.md)。

## Install

### 环境要求

- Windows 10/11
- [Bun](https://bun.sh/)
- Rust stable + MSVC Build Tools
- WebView2（Windows 10/11 通常已自带）

### 安装依赖与构建

```bash
bun install
bun run tauri dev      # 开发模式
bun run tauri build    # 打包 MSI
```

常用验证命令：

```powershell
.\scripts\verify.ps1   # 按改动范围快速验证（默认只跑相关测试，不跑 build/clippy）
.\scripts\verify.ps1 -Full  # 额外运行前端构建和 cargo clippy

bun run test           # 前端 / store 纯函数测试（node --test）
bun run build          # 前端生产构建
cd src-tauri
cargo test             # Rust / 数据库 / 数据包 / MCP / 同步测试
cargo clippy --all-targets -- -D warnings
cd ../server
cargo test             # 云服务端测试
cargo clippy --all-targets -- -D warnings
```

开发模式与打包产物均面向 Windows；`public/vditor/dist` 是离线编辑器运行时资源，不能删除或改成 CDN。云服务端的 Linux 构建与部署见 [server/README.md](server/README.md)。

## Usage

### 笔记与编辑器

- Vditor IR 单栏 Markdown 编辑器，边写边渲染，支持常用格式按钮（撤销/重做、粗体、斜体、删除线、列表、引用、行内代码）。
- 支持 `Ctrl+S` 立即保存；自动保存默认关闭，可在设置中开启并选择等待间隔。
- 允许内嵌 HTML、iframe、style 等用户内容，按原文保存和渲染，不做清洗或改写。
- 顶部工具栏可切换“对 AI 隐藏”状态（眼睛图标）；隐藏状态及继承状态会显示在笔记树中。

### 笔记树与双链

- 单父无限嵌套笔记树：笔记节点同时充当文件夹，支持拖拽调整父子关系、层级引导线、右键菜单、`F2` 重命名和批量管理。
- 内部链接使用标准 Markdown `[标题](note:ID)`，编辑器内点击/Ctrl+点击打开，保存时自动维护反向链接。
- 正文下方显示直接子笔记和反向链接。

### 看板

- 支持多个看板、多列、多卡片；卡片指向任意活跃笔记，支持拖拽跨列与同列排序。
- 列内「+」直接创建看板专属笔记（`board_only=1`，不进入普通笔记树）；看板专属笔记在最后一张卡片/列/看板被删除后自动回到普通笔记树。
- 侧栏可展开看板、列和卡片，支持跨看板批量管理列与卡片；删除看板/列会先把其中笔记移入回收站，移除卡片不删除笔记。
- 允许删除到 0 个看板；窗口缩小时列宽固定并横向滚动。

### 知识图谱

- 活动栏「知识图谱」入口，Canvas 2D 3D 球面关系图，支持拖拽旋转、滚轮缩放、自动旋转、悬停/选中高亮和搜索淡化。
- 左栏按创建年份分组展示活跃笔记；选中行展开关联笔记，再次点击打开笔记。
- 设置面板可切换显示父子层级、孤立笔记和动画；构图时父子边与显式链接自动去重。

### 搜索与回收站

- 全局搜索匹配活跃笔记的标题和正文子串（SQLite `LIKE`，不是 FTS/语义检索）。
- 回收站使用递归软删除整棵子树；还原时父级仍在回收站会挂到根级；只有逐条永久删除或清空回收站才物理删除。
- 回收站侧栏有独立搜索框，只过滤已加载的回收站标题列表。

### AI 助手

- 左栏管理会话历史（新建/重命名/删除），右侧对话区支持追问、Markdown 渲染、引用来源、修改并重发和撤回。
- 请求前自动检索最多 6 篇相关笔记片段（按命中词数与 IDF 排序，过滤长问题中只命中单个短词的噪声）；只有“然后呢/没懂/再详细一点”等纯追问或“它/这个”等代词回指才复用上一问检索词，普通新短问题不继承旧话题；注入模型的笔记上下文限制为 6000 字符。
- 支持 OpenAI 兼容的 tools/function calling 多轮调用：列/搜索/读取笔记、联网搜索、图片搜索（Bing images）、看板/列/卡片管理、新建/追加/覆盖笔记、移动卡片。
- 只读工具自动执行；写入、覆盖、移动与看板变更在对话内显示确认卡片，由用户确认后才执行；删除看板/列会先软删除其中笔记再删结构。
- 写作/配图请求默认要求模型把成稿写入应用内笔记；图片必须使用 `image_search` 返回的真实 URL，禁止空白占位链接。
- 模型不支持 tools 时自动降级为普通问答并提示；所有工具只限应用内数据，不读写本地文件系统。

### AI 导学

- 独立活动栏入口，左侧学习记录，右侧可拖拽分栏：左边对话，右边嵌入笔记编辑器（根笔记及子笔记）。
- 讲解、提问、费曼复述由模型自然主导，不向用户暴露模式按钮；默认单点聚焦、提问可选且每次最多一个、问完即停，用户说不会时直接讲解并推进，避免一直处于答题状态；达到学习目标时 AI 会主动宣布结束并给出收尾总结，用户说“学会了/先到这里/想结束”也会立即收尾。AI 只读学习笔记，不自动写入。
- 回答旁的「记入笔记」按钮由用户手动追加内容到当前笔记。
- 新建学习支持主题、目标和关联笔记；先用主题立即创建学习笔记并开始讲解，AI 自动生成文件名在后台进行（失败回退主题），不阻塞创建；导学始终联网搜索（Bing RSS + 正文抓取），失败时静默降级为模型知识。

### AI 可见性边界

- 在现有单父笔记树中，可用编辑器右上角的可见性菜单为节点设置：
  - **跟随父级**（`inherit`）：默认策略，跟随父级/祖先。
  - **设为私密区**（`private`）：该节点及整棵子树默认对 AI 不可见。
  - **单笔记可见**（`allow`）：私密区内某篇笔记的例外，只影响这一篇。
  - **单笔记隐藏**（`deny`）：普通区域中某篇笔记的例外，只影响这一篇。
- 有效可见性实时按树路径计算：私密区根的后代默认隐藏，`allow` 只覆盖当前笔记；节点移入/移出私密区或修改策略后自动重新计算，无需重建物理笔记树。
- 内置 AI 与 MCP 共用同一套可见性谓词：搜索、笔记列表、标题路径与父级引用、反向链接、看板卡片、图谱、导学上下文、旧对话来源检查和写入校验都会过滤或脱敏隐藏对象；隐藏笔记的父级引用会变为空，指向隐藏笔记的内部链接在模型上下文中替换为 `[已隐藏笔记]`。
- 引用过隐藏笔记的旧 AI 对话会冻结发送旧历史并提示新建对话；以隐藏笔记为根的导学会阻止继续请求 AI；隐藏子笔记会从导学上下文中排除并提示数量。
- 该能力是 AI 可见性边界，不是静态加密；用户侧笔记树、搜索、图谱和普通导出仍可见，导出包会保留 `notable_ai_visibility` 标记。

### 设置、自动保存与快捷键

设置页是右侧独立页面，修改后直接生效，无需点击保存；再次点击活动栏齿轮返回进入设置前的视图。包含：

- **AI 接口**：接口提供商预设、接口地址、模型、API Key（合并为一个分组）。内置 DeepSeek、OpenAI、Anthropic Claude、Google Gemini、通义千问、Kimi、智谱 GLM、豆包、硅基流动、OpenRouter、Groq、xAI、MiniMax、阶跃星辰、百度千帆、腾讯混元、讯飞星火、Ollama、LM Studio 和自定义 OpenAI 兼容接口；Claude 与 Gemini 走各自原生协议并支持工具调用与流式输出。AI 回答会逐字流式显示；支持推理输出的模型会以固定高度的单行滚动条显示最新思考过程；可用 Mermaid 代码块绘制深色主题流程图/结构图/时序图，并支持滚轮缩放、拖拽平移、重置和聊天区放大查看；参考来源默认折叠为“参考 N 条”，点击后可展开查看。
- **联网搜索**：默认 Bing RSS，可选 Exa、Tavily、Brave Search、Serper (Google) 或自建 SearXNG（需填写实例地址并开启 JSON 输出）；所选提供商失败或结果为空时自动回退 Bing。
- **编辑**：自动保存开关与等待间隔（1 / 2 / 3 / 5 / 10 秒，默认 1 秒，持久化到 localStorage）；中文输入法组合期间会推迟自动保存。
- **导入导出**：导出数据包、导入数据包预览、导入外部 `.md`。
- **本地数据**：应用数据目录 / 安装目录切换、打开数据目录。
- **数据库加密**：数据库已使用 SQLCipher 加密，可复制恢复密钥用于换机或重装系统后解锁。
- **云服务（实验）**：服务器地址（默认 `https://notable.252123.xyz`）、注册/登录/退出（服务端开启邮箱验证时注册会要求输入 6 位邮箱验证码）、双向同步（笔记/看板改动防抖上传增量变更，启动/每分钟/聚焦/联网时自动拉取合并，冲突生成冲突副本，删除同步并保留修改优先，显示同步状态并保留“立即同步”）、查看/删除同步快照检查点、复制云访问令牌、复制/导入云同步密钥；AI 代理地址为 `<服务器地址>/v1/ai`，可通过默认的 Notable AI 提供商或“自定义 OpenAI 兼容”使用。服务端提供 `/admin` 管理后台（AI 上游/模型配置、邮箱验证 SMTP 设置、每日 Token 额度、快照保留数、注册开关、新建/编辑/删除用户、单独设置用户额度、管理用户快照）。
- **外部连接（MCP）**：启用本地 MCP 服务、复制 stdio 配置、复制 HTTP Token、重新生成 Token。

自动保存关闭时仍可手动保存；切换笔记、切到看板/AI 助手/AI 导学会先 flush 待保存内容，保存失败会停在原笔记；关闭标签或窗口时有未保存修改会弹窗选择“保存并关闭 / 不保存 / 取消”。

| 快捷键 | 作用 |
| --- | --- |
| `Ctrl+B` | 收起 / 展开左栏（编辑器内为粗体） |
| `Ctrl+S` | 保存当前笔记 |
| `Ctrl+W` | 关闭当前笔记标签 |
| `Ctrl+T` | 新建笔记（看板视图下新建看板） |
| `F2` | 重命名当前聚焦的树节点或看板列 |
| `F11` | 切换全屏 |
| 右键树节点 | 重命名 / 新建子笔记 / 删除 |
| 右键看板列 | 重命名 / 删除列 |

界面采用 One Dark Pro 配色、方角无边框、无原生标题栏；窗口按钮悬浮右上角，单实例运行并记住窗口大小/位置与打开的标签。

### 数据位置与导入导出

**数据位置**

- 默认数据库：`%APPDATA%\com.notable.app\notable.db`（WAL 模式）。
- 设置 → 本地数据可在应用数据目录和安装目录之间切换，切换时自动迁移数据库并清理 `-wal` / `-shm`。
- 备份可直接复制 `notable.db` 及存在的 `-wal` / `-shm`，或使用数据包导出。

**导出数据包**

- 在所选目录写入：
  - `笔记树/`：普通笔记按父子层级保存，父笔记文件夹与同名 `.md` 并存。
  - `看板/<看板>/<列>/`：看板专属笔记的 `.md`。
  - `notable-export.json`：格式版本、稳定 UUID、路径、父子、链接清单、看板/列/卡片顺序、AI 可见性、原始内容与导出文件 SHA-256。
- 每篇 `.md` 带 `notable_*` frontmatter（含 `notable_ai_visibility` 隐私标记）；内部 `[标题](note:ID)` 通过 Markdown AST 转成路径限定 `[[路径|标题]]`，代码块、行内代码、HTML、用户 frontmatter 和手写 `[[...]]` 保持原样。
- 可勾选 **“导出时排除私密区”**：导出时省略对 AI 不可见的笔记（含私密子树与 `deny` 例外），看板卡片同步过滤，指向被排除笔记的内部链接在导出内容中替换为 `[已隐藏笔记]`；清单记录 `excluded_private`，重新导入不会因被排除卡片误报看板冲突。
- 支持 `export-progress` 进度条：导出在后台线程执行，先取数据库快照再释放数据库锁，进度事件节流发送。
- 向同一目录再次导出会清理上一次数据包文件及残留的 `notable_*` 导出文件，避免产生 `(2)` 重复目录和重复 `notable_id`。

**导入数据包**

- 先进行 dry-run 预览，按 UUID 匹配目标库并检测数据库/文件漂移；单边变化在确认后应用。
- 双边都修改时逐条选择“保留数据库 / 采用文件 / 两者都留”；看板结构冲突可选择“保留数据库 / 采用导出包结构”。
- 包中缺失的笔记/看板/卡片不会删除；解析不到的 wikilink 原样保留并报告数量。
- 导入预览显示非零统计标签、冲突项和可折叠的变化详情；旧对话/历史不包含在数据包中。

**导入外部 Markdown**

可选择多个 `.md` / `.markdown` 文件，按文件名作为标题插入为根级笔记。

### 外部 Markdown 临时编辑

可在命令行用 Notable 直接打开外部 `.md` / `.markdown` 文件临时编辑并保存回原文件：

```bash
Notable.exe "C:\path\to\note.md"
```

- 首次启动时作为启动参数打开；Notable 已运行时再次执行命令会把文件转发给现有窗口（单实例）。
- 文件在编辑器中作为临时标签打开，不进入普通笔记树、搜索、导出包、AI 检索或 MCP；保存时原子写回原路径。
- 临时笔记不会持久化为知识库笔记，应用重启时会自动清理临时记录。
- 仅接受存在的 `.md` / `.markdown` 文件；打开失败会弹窗提示。

### AI 配置

1. 打开设置 → AI 接口，默认使用置顶的 **Notable AI**，接口地址为 `https://notable.252123.xyz/v1/ai`，使用云服务访问令牌自动鉴权（需先在“云服务（实验）”登录，无需单独填 API Key，也不用选模型；模型由服务端管理后台统一配置，客户端不会传递模型名）。
2. 在「接口提供商」中切换其他厂商预设会自动填入对应的接口地址与推荐模型。
3. 模型可直接输入任意模型名，切换预设会自动填入推荐模型；「自定义（OpenAI 兼容）」可接入任何 OpenAI 风格 `/chat/completions` 服务或代理。
4. 接口地址填到 `/v1`（Gemini 为 `/v1beta`）即可；粘贴完整的 `/chat/completions` 或 `/messages` 会自动去掉；Ollama、LM Studio 和自定义服务可留空 API Key。
5. API Key 按厂商分别保存在 Windows 凭据管理器，不写入 SQLite 或导出包；设置页只显示“已配置/未配置/无需 Key”，可随时清除当前厂商的 Key。
6. AI 接口分组下方显示 API 额度：Notable AI 显示每日 Token 已用/上限/剩余（超出服务端额度会拒绝请求）；DeepSeek、Kimi / Moonshot、OpenRouter 显示账户余额（Moonshot 按接口地址自动区分国内 CNY / 国际 USD）。额度结果会缓存并立即回显，进入设置页无需等待重新查询；5 分钟内使用本地缓存，点击“刷新额度”可强制查询接口，更换 Key、AI 配置或登录/退出云账号会自动清空缓存。
7. 联网搜索默认使用 Bing RSS；在设置中选择 Exa、Tavily、Brave Search、Serper 或 SearXNG 并保存对应 Key/地址后优先使用该提供商，失败或为空自动回退 Bing。搜索 Key 按提供商保存在 Windows 凭据管理器，不写入数据库或导出包。

### 已知限制

- 仅面向 Windows 10/11，当前打包目标为 MSI。
- 搜索为 SQLite `LIKE` 子串匹配，不是 FTS / 语义检索；回收站侧栏搜索只过滤标题列表。
- 看板列宽固定 320px；窗口最小尺寸 1000×640。
- AI 检索基于本机关键词匹配，召回能力有限；Bing RSS 不可用时联网搜索退化为模型自身知识；所选搜索提供商失败或为空时会回退 Bing。
- 云同步采用本地优先增量变更 + 周期加密快照检查点：冲突时生成整篇/整板“冲突副本”，不做行内自动合并；删除墓碑暂不自动清理；当前协议版本 3 不与旧同步数据兼容，换机需要导入同一云同步密钥；手动云端快照恢复已移除。
- 看板专属笔记不进入普通笔记树，但可被搜索 / AI 检索；删除最后一张卡片后自动回到普通笔记树。
- 导出数据包不包含 AI 对话/导学历史、回收站、设置与凭据，也不包含尚未实现的本地附件。
- AI 可见性边界不是加密；已有的旧对话会冻结历史但不会自动删除历史内容；私有子树和例外策略只作用于应用内 AI 与 MCP 过滤。
- 外部 `.md` 临时编辑不会写入笔记链接索引；应用异常退出后，上次的临时记录会在下次启动时清理。
- MCP HTTP 端点当前对 GET SSE 返回 405；只支持 stdio/HTTP POST JSON-RPC 的客户端可直接使用，强依赖 GET SSE 流的客户端可能需要额外适配。

## 云服务部署（Linux）

实验性云服务代码在 `server/`，完整的分步说明、Caddy/Nginx 配置、systemd、Docker Compose、AI 代理和排障见 **[server/README.md](server/README.md)**。

最短路径（单文件 Linux 静态二进制，无需运行时依赖）：

1. 在 Linux 或 WSL 中构建 `x86_64-unknown-linux-musl` 静态二进制（也可直接用 `server/Dockerfile` / `docker compose` 源码构建）；本地 Windows 可使用仓库根目录的 `update-server.ps1`，默认通过 WSL Fedora 构建并部署。
2. 服务器上创建 `notable` 系统用户和 `/opt/notable-server/data`，把二进制安装到 `/opt/notable-server/notable-server` 并 `chown -R notable:notable /opt/notable-server`。
3. 安装 `notable-server.service` 到 `/etc/systemd/system/`，执行 `sudo systemctl enable --now notable-server`，用 `curl http://127.0.0.1:8787/health` 验证。
4. 用 Caddy 或 Nginx 把 `https://你的域名` 反向代理到 `127.0.0.1:8787`（Nginx 注意 `client_max_body_size 100m` 和 `proxy_buffering off`），防火墙只开放 80/443。
5. Notable 设置 → 云服务（实验）填写 `https://你的域名`，注册/登录后即可启用增量同步与检查点快照；AI 代理、SMTP 邮箱验证、每日 Token 额度、快照保留数和用户管理在服务端 `/admin` 管理后台配置。客户端 AI 接口默认内置 **Notable AI**，无需手动填写模型或 API Key。

数据目录（默认 `/opt/notable-server/data`）包含 `server.db` 和 `blobs/`，备份/迁移需整体复制。当前同步协议版本为 3，升级协议或重置同步状态会清空旧同步基线、变更日志和快照检查点，但不会删除服务端用户账号和设置。

## API

### MCP

设置 → 外部连接（MCP）启用后，应用在 `127.0.0.1` 随机端口提供 MCP Streamable HTTP JSON-RPC（`POST /mcp`），并提供同 exe 的 stdio 薄桥：

```bash
Notable.exe --mcp
```

- **配置发现**：应用数据目录 `mcp.json` 保存端口和随机 Bearer Token；stdio 桥自动读取，不直接打开 SQLite。
- **鉴权**：`Authorization: Bearer <token>`；校验 Host/Origin；`Mcp-Session-Id` 记录客户端名称。
- **读工具**：`list_notes`、`search_notes`、`read_note`、`backlinks`、`list_boards`、`get_board`、`graph`；全部返回稳定 UUID 并遵守 AI 隐藏隔离。
- **写工具**：`create_note`、`append_note`、`overwrite_note`、`create_board`、`rename_board`、`delete_board`、`create_column`、`rename_column`、`delete_column`、`create_card`、`delete_card`、`move_card`；调用会触发 Notable 内逐次确认弹窗，超时或客户端取消即丢弃待确认项。
- **不暴露**：永久删除、清空回收站、导入导出、数据位置切换、设置与凭据。

### 本地命令

前端所有 Tauri command 封装在 `src/lib/api.js`；普通数据库 command 在 `src-tauri/src/lib.rs` 通过 `cmd!` 宏加锁与转换错误。新增 command 时需要同时更新 Rust `generate_handler!` 和 `src/lib/api.js`。

## Maintainers

- [@gpchn](https://github.com/gpchn)

## Contributing

欢迎提交 issue 和 pull request。开始前请阅读 `AGENTS.md`（面向 AI 编码代理和维护者的项目约定）。

- 使用 **Bun**，不要使用 npm / yarn。
- 验证优先使用 `.\scripts\verify.ps1`：默认只运行改动相关的快速测试；发布前再加 `-Full` 运行 `bun run build` 和 `cargo clippy --all-targets -- -D warnings`。
- UI 行为优先由维护者手测；不要提交自动化 UI 交互/截图调试代码，除非明确需要。
- 不要删除 `src-tauri/icons` 或 `public/vditor`；不要清洗或改写用户笔记内容。
- 数据库 schema 变更必须通过 `src-tauri/src/db.rs` 的 `prepare()` 迁移处理，保留现有用户数据。

目录结构：

```text
src/
  App.vue             应用外壳：活动栏、侧栏、顶栏、窗口按钮
  store.js            全局响应式状态与数据操作
  lib/api.js          Tauri command 封装
  components/         树、编辑器、看板、AI、弹窗、图标等
  style.css           设计令牌与全部样式
src-tauri/
  src/db.rs           SQLite schema / 查询 / 迁移
  src/lib.rs          Tauri commands / 窗口 / AI
  src/package.rs      Markdown 数据包导出 / 导入
  src/sync_merge.rs   云同步三方合并 / 链接 UID 规范化
  src/mcp.rs          MCP 服务 / stdio 桥
  tauri.conf.json     窗口、构建、bundle 配置
  capabilities/       Tauri 权限
server/               云端同步服务（Rust axum + SQLite）
scripts/              辅助脚本（verify.ps1 等）
public/vditor/dist    Vditor 运行时资源（离线使用，必须保留）
```

## License

[MIT](LICENSE) © 2026 gpchn
