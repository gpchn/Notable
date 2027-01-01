# AGENTS.md

面向 AI 编码代理的项目说明。开始前先读 `README.md`。

## 命令

- `bun install`
- `bun run tauri dev`
- `bun run build`
- `bun run test`（`node --test "src/**/*.test.mjs"`，纯函数/状态测试；显式传 glob 避免扫描 `src-tauri/target`；覆盖率可用 `node --test --experimental-test-coverage "src/**/*.test.mjs"`）
- `node --test src/lib/terms.test.mjs`（单个前端测试文件）
- `cd src-tauri && cargo test`（可加测试名过滤：`cargo test <name>`）
- `cd src-tauri && cargo clippy --all-targets -- -D warnings`
- `bun run tauri build`

使用 **Bun**，不要用 npm / yarn。没有 lint / typecheck 脚本：改前端跑 `bun run build` + `bun run test`，改 Rust 跑 `cargo test` + `cargo clippy --all-targets -- -D warnings`。UI 行为优先由用户手测——项目所有者要求避免自动化 UI 交互/截图调试，除非明确要求。

## 架构

- Tauri 2 + Vue 3 `<script setup>` + Vite；没有 Vue Router / Pinia。
- 全局状态：`src/store.js`（`reactive`）；所有后端调用经 `src/lib/api.js`。
- Rust：`src-tauri/src/db.rs`（schema/查询/迁移）、`src-tauri/src/lib.rs`（commands/窗口/AI）、`src-tauri/src/package.rs`（数据包导出/导入）、`src-tauri/src/mcp.rs`（MCP 服务/stdio 桥）。普通 DB command 用 `lib.rs` 的 `cmd!` 宏加锁/转错；新增 command 要同时加入 `generate_handler!` 和 `src/lib/api.js`。
- 前端辅助模块：`src/lib/api.js`（invoke 封装）、`saveBridge.js`（`NoteEditor.vue` 注册 flush/pending/discard，`App.vue`/`store.js` 检查与触发）、`dialog.js`（`confirmDialog/alertDialog/promptDialog/choiceDialog/cancelDialog`）、`terms.js`、`snippet.js`、`selection.js`、`ai.js`。Rust 测试在 `src-tauri/src/db_tests.rs`（由 `db.rs` 引入）以及 `lib.rs` / `package.rs` / `mcp.rs` 的内联 `#[cfg(test)]` 模块。
- 数据库：`notable.db`，SQLCipher 整库加密（`rusqlite` 的 `bundled-sqlcipher-vendored-openssl`，AES-256），WAL 模式；随机 256 位密钥以 raw key 形式保存在 Windows 凭据管理器（service `notable`，user `db_encryption_key`），启动自动解锁；首次遇到明文库会通过 `sqlcipher_export` 自动迁移并清理明文/WAL/SHM 残留；密钥缺失/无效时 `AppState` 进入锁定态（`conn()` 拒绝访问），前端提示输入恢复密钥并调用 `unlock_database`；`get_database_recovery_key` 供设置页复制恢复密钥。默认位于应用数据目录（`%APPDATA%\com.notable.app`），设置里可切换到安装目录（可执行文件所在目录），偏好记录在应用数据目录的 `storage_location` 文件，切换时整体迁移数据库文件（含 `-wal`/`-shm` 清理）；`get_data_location` / `set_data_location` / `open_data_dir` 对应 `api.js` 封装。构建依赖 vendored OpenSSL：Windows 需要 NASM 和原生 Perl（Strawberry Perl 或 PATH 中的 `perl`），`.cargo/config.toml` 通过 `scripts/openssl-perl.cmd` 定位 Perl。
- 编辑器：Vditor 4 IR，深色主题（`preview.theme.current = 'dark'`、`preview.hljs.style = 'atom-one-dark'`）；工具栏隐藏，格式按钮通过 `vditor.vditor.toolbar.elements[...]` 触发。笔记允许内嵌 HTML（Vditor `preview.markdown.sanitize: false`），包括 `<iframe>` 等嵌入（CSP `frame-src` / `object-src` 放行 http/https/data/blob）；不要清洗、改写用户笔记内容。笔记“修改/撤回”和 AI 消息操作按钮统一使用 `icon-btn msg-action`（32px 透明图标按钮）。`NoteEditor.vue` 右上角可见性菜单调用 `setNoteAiVisibility` 设置 `inherit/private/allow/deny`（跟随父级、设为私密区、单笔记可见例外、单笔记隐藏例外）；`TreeItem.vue` 对不可见节点显示 lock/eye-off 标记，对 `allow` 例外显示 eye 标记。
- Vditor 运行时资源在 `public/vditor/dist`，配置 `cdn: '/vditor'`；不要改成 CDN，也不要删除该目录（否则离线编辑器无法启动）。
- 窗口：`decorations: false` 无原生标题栏；窗口按钮悬浮右上角；`dragDropEnabled: false` 用于启用 HTML5 拖拽；拖动区依赖 `data-tauri-drag-region`（标签栏、侧栏标题栏、看板顶栏的空白处）；F11 通过 `setFullscreen` 切换全屏，capabilities 需保留 `allow-set-fullscreen` / `allow-is-fullscreen`。
- 单实例：`tauri-plugin-single-instance` 在 `run()` 里注册，再次启动聚焦已有窗口。
- 窗口记忆：`App.vue` 用 localStorage 保存窗口大小/位置和打开的标签（`store.js` 的 `notable.session`），启动时恢复。
- 外链：`open_external` command 校验 http/https 后走 `tauri-plugin-opener`，不要再用 `window.open`。`open_data_dir` 复用同一个插件打开数据目录。
- AI 检索：`db::retrieve` 一次扫描，按“命中的不同词数 × IDF”排序，前端 `src/lib/terms.js` 生成 2/3 字滑窗；不要恢复“每个词一次 search”或按出现次数累加。
- 设置页分组与控件：AI 接口（接口提供商预设/接口地址/模型/API Key 合并）、联网搜索（搜索提供商选择 + 条件 API Key / SearXNG 地址，不显示 Bing/Exa 状态标签）、编辑、导入导出（带“导出时排除私密区”勾选）、本地数据、外部连接（MCP）；导入预览用非零统计标签、冲突按钮组、中文变化类型与结果卡片；导出结果卡片区分完成文案与目录路径。
- 设置：右侧独立页面 `SettingsView.vue`（活动栏底部齿轮切换，再次点击返回之前视图；`App.vue` 用 `settingsReturn` 记录返回目标；修改后自动生效，没有“保存设置”按钮，文本输入防抖后自动保存，下拉/开关/单选立即生效，离开页面时刷新未落盘的防抖变更），分组包含：AI 接口（提供商预设 + 可编辑接口地址/模型 + API Key；Key 按厂商存 Windows 凭据管理器 `ai_api_key_<provider>`，不写数据库或导出包）、联网搜索（默认 Bing RSS，可选 Exa/Tavily/Brave/Serper/SearXNG，Key 存凭据管理器：Exa `exa_api_key`，其余 `search_api_key_<provider>`，SearXNG 地址存 `search_base_url`，失败或为空回退 Bing）、编辑（自动保存默认关闭 `state.autoSave`/`notable.autoSave`；等待间隔 `state.autoSaveDelay`/`notable.autoSaveDelay` 可选 1/2/3/5/10 秒默认 1 秒）、导入导出、本地数据位置、外部连接（MCP）。路径选择通过 `tauri-plugin-dialog` 的 `plugin:dialog|open`（权限 `dialog:allow-open`）。后端 `export_markdown` / `preview_import_package` / `apply_import_package` / `import_markdown`（`src-tauri/src/package.rs`）：`export_markdown(app, destination, exclude_private?)` 是 async command，锁内用 `collect_export_bundle(&conn, exclude_private)` 取数据库快照后释放锁，再由 `spawn_blocking` 执行 `export_bundle` 写盘，按约 60ms/百分比节流发 `export-progress`；`exclude_private=true` 时按 AI 可见性过滤不可见笔记、省略对应看板卡片并脱敏指向被排除笔记的内部链接；导出先清理上次数据包清单文件和 `笔记树/`、`看板/` 中带 `notable_id` 的残留 `.md` 并修剪空目录，再写 `笔记树/`（按父子层级写普通笔记 `.md`，父笔记文件夹与同名 `.md` 并存）和 `看板/<看板>/<列>/`（看板专属笔记 `.md`）以及顶层 `notable-export.json`（格式版本 2、`excluded_private`、UUID、路径、父子、链接清单、看板/列/卡片顺序、`ai_visibility` 策略、源内容与导出文件 SHA-256），最后原子写侧车；每篇 `.md` 带 `notable_*` frontmatter（隐私标记 `notable_ai_visibility`），内部 `[标题](note:ID)` 经 pulldown-cmark AST 转成路径限定 wikilink `[[路径|标题]]`，代码/HTML/frontmatter/用户手写 `[[...]]` 不改写；导入先 dry-run 预览（按 UUID 匹配，双哈希检测 DB/文件漂移；重复 `notable_id` 优先采用 manifest 路径文件；`excluded_private` 包对比看板时按包内笔记集合过滤卡片），单边变化确认后应用，双边冲突逐条选“保留数据库/采用文件/两者都留”，缺失不删除，未解析 wikilink 原样保留并报告，看板冲突可选保留数据库或采用导出包结构；看板结构对比统一按实际顺序归一化位置，忽略删除卡片/列造成的 position 空洞；`import_markdown` 保留多选外部 `.md`/`.markdown` 导入为根级笔记；数据位置切换对应 `get_data_location`/`set_data_location`、`open_data_dir`。
- 外部 Markdown 临时编辑：CLI 位置参数 `Notable.exe <file.md|file.markdown>`（`parse_external_md_arg` 忽略选项与非 Markdown，相对路径用 cwd 解析）；首次启动在 `AppState.pending_cli_open` 保存，前端 `init` 后调用 `take_cli_open_file` 并用 `store.openExternalFile` 打开；应用已运行时 `single-instance` 回调保存路径并发 `open-external-file` 事件，前端取路径打开。后端 `open_external_md` 只接受存在的 `.md`/`.markdown`，规范化路径后读入内容，写入 `notes.external_path` 临时行（同一路径复用）；`update_note` 自定义 command 在外部笔记保存时用 `write_file_atomic` 原子写回原文件；`refreshTree` 的 `flat` 包含临时笔记以便标签/编辑器工作，但 `buildTree` 跳过 `external_path` 节点，搜索/检索/图谱/看板/AI/MCP/导出均排除 `external_path`；`prepare()` 启动时清理 `external_path IS NOT NULL` 的临时笔记及孤立卡片/链接。
- AI 接口与多厂商适配：`src-tauri/src/ai.rs` 统一构造请求并解析响应；`ai_provider` 预设见 `src/lib/aiProviders.js`。除 `anthropic`（Messages 原生协议）和 `gemini`（generateContent 原生协议）外均走 OpenAI 兼容 `/chat/completions`；三种协议都把消息/工具定义/工具调用/工具结果归一化为 `AiToolResponse { content, tool_calls }`，Gemini 的 `thoughtSignature` 存在 `thought_signature` 并随工具调用回传。`ollama`/`lmstudio`/`custom` 允许无 Key，其余厂商必须有凭据；`save_api_key(provider, key)` 按 `ai_api_key_<provider>` 写入凭据管理器，`get_ai_config` 返回 `provider/base_url/model/has_key/key_required`。`ai_chat`/`ai_chat_tools` 接受可选 `streamId`，走各协议 SSE（`StreamState` 累积文本与工具调用）并通过 `ai-stream` 事件发送增量；前端 `api.js` 用 `listen('ai-stream')` 按 id 过滤，`store.js` 用 `streaming` 占位消息实时追加内容，缺少事件能力时自动退回非流式调用。
- AI 流式渲染与参考折叠：`AiPanel`/`StudyView` 的流式占位消息替代“思考中…”气泡，`ChatBubble` 对 `streaming` 内容节流 60ms 调用 `Vditor.md2html`，最终消息原地替换为持久化 id；`message.sources` 默认折叠为 `<details>` 的“参考 N 条”，展开后才列出具体来源。推理过程从 OpenAI `reasoning_content`/`reasoning`/`thinking`、Anthropic `thinking_delta`、Gemini `thought` 提取，经 `ai-stream` 的 `reasoning` 字段推送，`ThinkingTicker.vue` 固定 22px 高度、只显示末行并以 60ms 位移动画快速滑到最新内容，消息结束后清除。
- 新建学习不等待 AI 命名：`createStudySession` 先用主题作为笔记标题创建学习记录并立即返回/关闭弹窗，`generateStudyNoteTitle` 在后台完成且仅当标题仍为初始回退值时才 `renameNote`；避免网络慢导致创建学习卡顿。
- AI 普通问答/写作：左栏为会话历史（`chat_sessions` / `chat_messages`），右侧主区域 `AiPanel.vue` 对话；`store.js` 的 `sendChatMessage` 持久化消息，先做笔记检索再走 `ai_chat_tools` 多轮 tool-calling（`src/lib/aiTools.js` 定义工具，执行/确认逻辑在 `store.js`）；模型不支持 tools 时降级 `ai_chat` 并提示。工具范围限应用内（笔记/看板/联网搜索/图片搜索 Bing images），**不读写本地文件**；只读工具自动执行，`create_note/append_note/overwrite_note/move_card` 以及看板变更工具（`create_board/rename_board/delete_board/create_column/rename_column/delete_column/create_card/delete_card`）必须在对话内显示 `ToolConfirmCard` 内联确认卡片（含预览，非模态，`resolveToolConfirm` 结算）并由用户确认后才执行；删除看板/列会先按 `topLevelIds` 软删除其中卡片笔记再删结构，删除卡片只移除卡片并刷新笔记树（看板专属笔记回到普通树）；`ChatBubble.vue` 用 `Vditor.md2html`（`cdn: '/vditor'`、`sanitize: true`）渲染 Markdown；流式结束后由 `src/lib/mermaidRender.js` 用本地 `/vditor/dist/js/mermaid/mermaid.min.js` 以 Mermaid 11 深色主题（`securityLevel: 'strict'`）渲染 `.language-mermaid` 代码块，失败时保留原代码块；渲染结果带 `.mermaid-viewport` 交互区（滚轮以指针为中心缩放 0.25x–12x、拖拽平移、双击/重置复位、展开占用当前聊天消息区域（不遮挡标题栏/侧栏/输入框，Esc/退出关闭），工具栏提供缩小/放大/重置/放大查看按钮，悬停时滚轮会阻止聊天区滚动）。`ai_chat_tools` 的 `ChatMessage` 支持 `tool_calls/tool_call_id`。对话标题在首条用户消息后由 `generateChatTitle`/`nameChatSession` 调 AI 生成（失败回退截断首句）；`isWritingRequest` 检测到写作意图但模型只输出未调用写入工具时，会追加一次提示强制其调用 `create_note/append_note/overwrite_note`。用户消息支持内联“修改并重发”（截断该消息及之后消息后重新请求）和“撤回”（仅最后一条用户消息，截断并还原到输入框）；AI 助手与导学分别用 `truncate_chat_messages`/`truncate_study_messages` 持久化截断，`editChatMessage`/`editStudyMessage` 负责重发，`recallChatMessage`/`recallStudyMessage` 负责撤回。
- AI 导学：独立活动栏入口（`study`），左栏学习记录，右侧 `StudyView.vue` 可拖拽分栏：左对话、右嵌入 `NoteEditor`（`embedded` 模式）。`study_sessions` / `study_messages` 持久化；会话关联 `root_note_id`（切换会话/修复时通过 `openStudyNote` 打开，不跳出学习模式）。`db::study_notes_context_info` 只读汇总根笔记及所有活跃子笔记（过滤有效隐藏笔记与隐藏链接，并报告 `hidden_excluded`；根笔记隐藏时返回 `root_hidden`，前端阻止继续请求 AI）；AI 绝不自动改笔记，仅用户点击消息上的“记入笔记”由 `NoteEditor.appendContent` 追加并标未保存。讲解/出题/费曼由 `STUDY_SYSTEM_PROMPT` 让模型自然主导，不向用户暴露模式按钮；提示词固定“单点聚焦、提问可选且每次最多 1 个、问完即停不自问自答、同一知识点最多追问 1 次、答不出就讲解并推进、每 3–4 轮阶段小结、用户说直接讲就停问、达成学习目标时主动宣布结束并收尾总结（用户说学会/先到这里/想结束也立即收尾）”的教学节拍。
- 知识图谱：活动栏 `graph` 入口；`db::graph_data` 返回活跃笔记节点（含 `created_at`）及活跃笔记之间的 `links`；`src/lib/graph.js` 统一构图/度数/孤立过滤（父子边与显式链接去重）。左栏搜索 + 按创建年份分组的可折叠笔记列表（选中行展开可见关联笔记，再次点击选中行打开笔记），设置按钮切换精简设置面板（显示父子层级/显示孤立笔记/动画，持久化到 localStorage `notable.graphSettings`）。右侧 `GraphView.vue` Canvas 2D 3D 球面布局（斐波那契初始化 + 弹簧/排斥预热，固定球面半径；相机拖拽 yaw/pitch、滚轮缩放、自动旋转；悬停或选中高亮关联，搜索淡化非命中，节点/连线发光、动态脉冲）；位置是组件局部状态，不持久化。
- 联网搜索：`web_search` 默认用 Bing RSS 搜索并抓取前两条网页正文；设置中可选搜索提供商（`get_search_config`/`save_search_config`/`save_search_api_key`，`src/lib/searchProviders.js` 定义预设）：Exa（`api.exa.ai`）、Tavily（`api.tavily.com`）、Brave Search（`api.search.brave.com`）、Serper（`google.serper.dev`）、SearXNG（自建实例 + JSON 输出）；结果统一截断为 `WebSource`，所选提供商失败或为空自动回退 Bing；导学始终强制联网搜索（不受旧 `study_sessions.web_search` 值影响），失败静默降级为模型知识。`NewStudyModal.vue` 负责新建学习（主题/目标/关联笔记）；`createStudySession` 先用 `cleanNoteTitle` 回退标题创建根笔记并传 `root_note_id` 给 `create_study_session`，AI 文件名后台生成后再 `renameNote`，避免创建被网络拖住。
- 看板侧栏：`store.js` 的 `boardDetails` 保存所有看板的列/卡片，`boardNoteIds` 用于在普通笔记树里标记看板笔记；卡片标题在保存/改名时同步。看板批量管理分两处：侧栏用 `sidebarBoardBatchMode` / `selectedSidebarBoardIds` / `selectedSidebarColumnIds` / `selectedSidebarCardIds`（可跨看板选看板、列、卡片；删看板/列会先软删除其中笔记，卡片只移除），看板顶栏用 `boardBatchMode` / `selectedCardIds`（仅当前看板卡片），两者互斥；列内「+」调 `create_board_note` 创建看板专属笔记。删除列/看板前先用 `deleteNotesOfCards` 按顶层 note id 调 `delete_note`（软删除），再删列/板；不要只删卡片。
- MCP：`src-tauri/src/mcp.rs` 在应用内提供仅 `127.0.0.1` 的 Streamable HTTP JSON-RPC 服务（`POST /mcp`，随机端口 + Bearer token，校验 Host/Origin，`Mcp-Session-Id` 记录客户端名；当前 GET/DELETE 返回 405，不支持 GET SSE 流）；同一 exe 带 `--mcp` 运行 stdio 薄桥（`main.rs` 在 `run()` 前分派），桥从应用数据目录 `mcp.json` 读取端口/token 并转发，不直接打开 SQLite；默认关闭，设置页“外部连接（MCP）”分组可启用、复制 stdio 配置/HTTP token、重新生成 token；配置存 `settings`（`mcp_enabled`/`mcp_token`），启用时写 `mcp.json`（禁用时删除）。工具：读 `list_notes/search_notes/read_note/backlinks/list_boards/get_board/graph`（复用 `*_for_ai` 过滤并返回 UUID）；写复用 `create_note/append_note/overwrite_note/create_board/rename_board/delete_board/create_column/rename_column/delete_column/create_card/delete_card/move_card`，MCP 层先把 UUID 映射成内部整数 id 再发 `mcp-write-request` 事件，`App.vue` 监听并调 `store.js` 的 `handleMcpWriteRequest` 用现有 `prepareMutation` + `confirmDialog` 逐次确认（写请求串行排队，点击确认后先调 `claim_mcp_write` 防止超时后迟到执行，再执行并 `resolve_mcp_write` 回传结果，结果内部 id 映射回 UUID）；120 秒超时、用户取消或客户端发送 `notifications/cancelled` 时丢弃待确认项并触发 `mcp-write-cancel` 关闭弹窗；不暴露永久删除、清空回收站、导入导出、设置/凭据；`handleMcpWriteRequest` 的写路径复用 AI 助手同一套隐藏笔记校验。

## 数据模型

- `notes(id, uid, parent_id, title, content, created_at, updated_at, deleted_at, trash_root, board_only, ai_visibility, external_path)`；`boards` / `columns` / `cards` 也各有稳定 `uid`（导出/导入与 MCP 用，整数 `id` 仅库内主键）；`ai_visibility` 取 `inherit`/`private`/`allow`/`deny`，`external_path` 非空表示临时外部文件笔记。
  - 单父无限嵌套树；`parent_id` 为空即根。
  - `board_only=1` 表示看板专属笔记：`list_tree` 仍返回（前端 `flat` 需要），但 `buildTree` 不放进普通树；`create_board_note` 在同一事务里创建笔记和卡片。
  - AI 可见性：`private` 是私密区根（自身和后代默认不可见），`inherit` 跟随祖先/父级默认，`allow`/`deny` 是只影响单篇笔记的例外；`hidden_note_ids` 实时遍历活跃树计算有效隐藏集合（移动节点/修改策略自动重算，无物理第二棵树）；`*_for_ai` 查询过滤隐藏/外部笔记，`list_tree_for_ai`/`get_note_for_ai`/`backlinks_for_ai`/`graph_data_for_ai` 把指向隐藏父级的引用置空，`redact_hidden_links_with_set` 在发给模型前把指向隐藏笔记的内部链接替换为 `[已隐藏笔记]`；`set_note_ai_visibility` 更新策略。该标记不是加密，用户侧树/搜索/图谱/普通导出仍可见，导出保留策略标记。
  - 删除最后一张卡片、列或看板后，`promote_orphan_board_notes` 会把没有卡片的看板专属笔记变回普通笔记，避免“看不见也删不掉”。
  - 删除 = 递归软删除整棵子树进回收站，`trash_root` 标记同一次删除的根。
  - 硬删除只有逐条永久删除和清空回收站；`restore_note` 会把父级仍在回收站的根挂到根级。`delete_forever` 会先把子树里其他 `trash_root` 的条目挂到根级，避免连带删除另一条回收站记录。
- `links(from_id, to_id)`：保存时解析 `[标题](note:ID)`。
- `boards` / `columns` / `cards`：卡片指向笔记；`position` 控制列内排序。笔记进回收站时卡片保留，`board_data` 只返回活跃笔记的卡片。允许 0 个看板：`ensure_defaults` 只在全新空库（`seeded` 标记缺失且 notes/boards 都为空）时创建默认看板。
- `settings`：AI `ai_provider` / `ai_base_url` / `ai_model`、搜索 `search_provider` / `search_base_url`（兼容读取旧的 `exa_search_enabled`）、`mcp_enabled` / `mcp_token`、`seeded`。AI Key 只在 Windows 凭据管理器（keyring：service `notable`，user `ai_api_key_<provider>`），搜索 Key 同理（Exa 为 `exa_api_key`，其余为 `search_api_key_<provider>`）；凭据不进入数据库和导出包。
- `chat_sessions` / `chat_messages`、`study_sessions` / `study_messages`：AI 助手与 AI 导学历史，`sources` 存 JSON 数组（普通 AI 是笔记来源，导学是网页来源）；`study_sessions.root_note_id` 指向学习笔记根，删学习记录不删笔记。
- 迁移：`prepare()` 创建缺失表、补齐 `uid`/`ai_visibility`/`external_path` 列并回填 UUID、清理上次会话的 `external_path` 临时笔记及孤立卡片/链接、修正看板专属笔记归属并写默认看板；不为旧版本数据或旧导出包格式保留兼容分支。

## 约定

- **设计**：One Dark Pro；方角、无边框；图标按钮 32px，顶部栏相关 40px；尽量用内部 padding 代替外部 margin；图标统一走 `src/components/Icon.vue`。
- **弹窗**：不要用 `window.prompt/confirm/alert`；用 `src/dialog.js` 的 `confirmDialog/promptDialog/alertDialog` + `AppDialog.vue`。
- **保存**：自动保存在设置中默认关闭（`state.autoSave`，持久化 `localStorage` `notable.autoSave`）；等待间隔可选 1/2/3/5/10 秒（`state.autoSaveDelay`，持久化 `notable.autoSaveDelay`，默认 1 秒）；开启后停止输入达到间隔自动保存（中文输入法组合期间推迟），也可 `Ctrl+S` / 保存按钮立即保存。切换笔记、切到看板/AI 助手/AI 导学（编辑器卸载或替换）前先 flush，失败就停在原笔记；关闭笔记标签或窗口有 pending 时弹窗选择“保存并关闭 / 不保存 / 取消”，“不保存”走 `discardPending()`；切到搜索/回收站不会卸载编辑器，切到 AI 助手/AI 导学会。saveBridge 是编辑器与 App/store 之间唯一的保存状态通道。
- **删除**：笔记删除必须走回收站；硬删除只能走现有“逐条永久删除 / 清空回收站”，不要新增其他路径。批量删除用 `removeNotes`（先 flush，再用 `topLevelIds` 去掉被选中祖先的子项），避免回收站拆成多个根。看板批量管理只移除卡片（`selectedCardIds` + `delete_card`），不删笔记。
- **依赖**：谨慎新增；优先复用 Vditor、rusqlite、reqwest、keyring、pulldown-cmark（Markdown AST 链接转换）、sha2（导出包哈希）。
- **命令参数**：JS 用 camelCase，Rust 用 snake_case，见 `src/lib/api.js`。
- **样式**：使用 `src/style.css` 顶部的 CSS 变量与现有类；不要写死颜色，除非是该组件的局部状态。
- **更新日志**：`CHANGELOG.md` 按版本记录变更；未发布改动写在 `[Unreleased]`，递增版本号时把对应条目移入新版本并写日期，版本号与 `package.json`、`src-tauri/Cargo.toml`、`src-tauri/tauri.conf.json` 保持一致。
- **Vue**：`<script setup>`；状态集中在 `store.js`；组件通过 emit 通知 App。

## 注意 / 坑

- `public/vditor/dist` 约 22MB，必须提交；`/dist/`（根目录构建产物）才在 `.gitignore` 中忽略。
- `vite.config.js` 的 `server.watch.ignored: ['**/src-tauri/**']` 不能删，否则链接 exe 时 Vite watcher 会 EBUSY 崩溃。
- Tauri capabilities 需要窗口权限：minimize / toggle-maximize / close / destroy / is-maximized / start-dragging / set-size / set-position。
- `tauri.conf.json` 的 CSP 放行远程图片（`img-src ... https: http:`）和 Vditor 需要的 inline/eval；如果编辑器或 IPC 在实机上报 CSP 错误，先看缺失的 directive，不要直接改回 `null`。
- 修改 schema 时，现有用户数据库会保留；用 `prepare()` 里的迁移处理，不要假设全新建库。
- 不要删除 `src-tauri/icons` 或 `public/vditor`。
