# AGENTS.md

面向 AI 编码代理的项目说明。开始前先读 `README.md`。

## 命令

- `bun install`
- `bun run tauri dev`
- `bun run build`
- `bun run test`
- `cd src-tauri && cargo test`
- `bun run tauri build`

使用 **Bun**，不要用 npm / yarn。改前端至少跑 `bun run build`；改 Rust 跑 `cargo test`。UI 行为优先由用户手测——项目所有者要求避免自动化 UI 交互/截图调试，除非明确要求。

## 架构

- Tauri 2 + Vue 3 `<script setup>` + Vite；没有 Vue Router / Pinia。
- 全局状态：`src/store.js`（`reactive`）；所有后端调用经 `src/lib/api.js`。
- Rust：`src-tauri/src/db.rs`（schema/查询/迁移）、`src-tauri/src/lib.rs`（commands/窗口/AI）。
- 数据库：应用数据目录的 `notable.db`，WAL 模式。
- 编辑器：Vditor 4 IR；工具栏隐藏，格式按钮通过 `vditor.vditor.toolbar.elements[...]` 触发。
- Vditor 运行时资源在 `public/vditor/dist`，配置 `cdn: '/vditor'`；不要改成 CDN，也不要删除该目录（否则离线编辑器无法启动）。
- 窗口：`decorations: false` 无原生标题栏；窗口按钮悬浮右上角；`dragDropEnabled: false` 用于启用 HTML5 拖拽；拖动区依赖 `data-tauri-drag-region`（标签栏、侧栏标题栏、看板顶栏的空白处）；F11 通过 `setFullscreen` 切换全屏，capabilities 需保留 `allow-set-fullscreen` / `allow-is-fullscreen`。
- 单实例：`tauri-plugin-single-instance` 在 `run()` 里注册，再次启动聚焦已有窗口。
- 窗口记忆：`App.vue` 用 localStorage 保存窗口大小/位置和打开的标签（`store.js` 的 `notable.session`），启动时恢复。
- 外链：`open_external` command 校验 http/https 后走 `tauri-plugin-opener`，不要再用 `window.open`。`open_data_dir` 复用同一个插件打开数据目录。
- AI 检索：`db::retrieve` 一次扫描，按“命中的不同词数 × IDF”排序，前端 `src/lib/terms.js` 生成 2/3 字滑窗；不要恢复“每个词一次 search”或按出现次数累加。
- AI 回答：`AiPanel.vue` 发送最近 4 轮历史，片段编号【1】…，用 `Vditor.md2html`（`cdn: '/vditor'`、`sanitize: true`）渲染 Markdown。
- 看板侧栏：`store.js` 的 `boardDetails` 保存所有看板的列/卡片，`boardNoteIds` 用于在普通笔记树里标记看板笔记；卡片标题在保存/改名时同步。看板批量管理分两处：侧栏用 `sidebarBoardBatchMode` / `selectedSidebarBoardIds` / `selectedSidebarColumnIds` / `selectedSidebarCardIds`（可跨看板选看板、列、卡片；删看板/列会先软删除其中笔记，卡片只移除），看板顶栏用 `boardBatchMode` / `selectedCardIds`（仅当前看板卡片），两者互斥；列内「+」调 `create_board_note` 创建看板专属笔记。删除列/看板前先用 `deleteNotesOfCards` 按顶层 note id 调 `delete_note`（软删除），再删列/板；不要只删卡片。

## 数据模型

- `notes(id, parent_id, title, content, created_at, updated_at, deleted_at, trash_root, board_only)`
  - 单父无限嵌套树；`parent_id` 为空即根。
  - `board_only=1` 表示看板专属笔记：`list_tree` 仍返回（前端 `flat` 需要），但 `buildTree` 不放进普通树；`create_board_note` 在同一事务里创建笔记和卡片。
  - 删除最后一张卡片、列或看板后，`promote_orphan_board_notes` 会把没有卡片的看板专属笔记变回普通笔记，避免“看不见也删不掉”。
  - 删除 = 递归软删除整棵子树进回收站，`trash_root` 标记同一次删除的根。
  - 硬删除只有逐条永久删除和清空回收站；`restore_note` 会把父级仍在回收站的根挂到根级。`delete_forever` 会先把子树里其他 `trash_root` 的条目挂到根级，避免连带删除另一条回收站记录。
- `links(from_id, to_id)`：保存时解析 `[标题](note:ID)`。
- `boards` / `columns` / `cards`：卡片指向笔记；`position` 控制列内排序。笔记进回收站时卡片保留，`board_data` 只返回活跃笔记的卡片。允许 0 个看板：`ensure_defaults` 只在全新空库（`seeded` 标记缺失且 notes/boards 都为空）时创建默认看板。
- `settings`：AI `base_url` / `model`。API Key 只在 Windows 凭据管理器（keyring：service `notable`，user `ai_api_key`）。
- 迁移：不保留旧库兼容；`prepare()` 只创建缺失表、修正看板专属笔记归属并写默认看板。

## 约定

- **设计**：One Dark Pro；方角、无边框；图标按钮 32px，顶部栏相关 40px；尽量用内部 padding 代替外部 margin；图标统一走 `src/components/Icon.vue`。
- **弹窗**：不要用 `window.prompt/confirm/alert`；用 `src/dialog.js` 的 `confirmDialog/promptDialog/alertDialog` + `AppDialog.vue`。
- **保存**：手动保存（`Ctrl+S` / 保存按钮）。输入只标记未保存；切换笔记、切到看板（编辑器卸载）前先 flush，失败就停在原笔记；关闭笔记标签或窗口有 pending 时弹窗选择“保存并关闭 / 不保存 / 取消”，“不保存”走 `discardPending()`；切到搜索/AI/回收站不会。不要恢复 500ms 自动保存。
- **删除**：笔记删除必须走回收站；硬删除只能走现有“逐条永久删除 / 清空回收站”，不要新增其他路径。批量删除用 `removeNotes`（先 flush，再用 `topLevelIds` 去掉被选中祖先的子项），避免回收站拆成多个根。看板批量管理只移除卡片（`selectedCardIds` + `delete_card`），不删笔记。
- **依赖**：谨慎新增；优先复用 Vditor、rusqlite、reqwest、keyring。
- **命令参数**：JS 用 camelCase，Rust 用 snake_case，见 `src/lib/api.js`。
- **样式**：使用 `src/style.css` 顶部的 CSS 变量与现有类；不要写死颜色，除非是该组件的局部状态。
- **Vue**：`<script setup>`；状态集中在 `store.js`；组件通过 emit 通知 App。

## 注意 / 坑

- `public/vditor/dist` 约 22MB，必须提交；`/dist/`（根目录构建产物）才在 `.gitignore` 中忽略。
- `vite.config.js` 的 `server.watch.ignored: ['**/src-tauri/**']` 不能删，否则链接 exe 时 Vite watcher 会 EBUSY 崩溃。
- Tauri capabilities 需要窗口权限：minimize / toggle-maximize / close / destroy / is-maximized / start-dragging / set-size / set-position。
- `tauri.conf.json` 的 CSP 放行远程图片（`img-src ... https: http:`）和 Vditor 需要的 inline/eval；如果编辑器或 IPC 在实机上报 CSP 错误，先看缺失的 directive，不要直接改回 `null`。
- 修改 schema 时，现有用户数据库会保留；用 `prepare()` 里的迁移处理，不要假设全新建库。
- 不要删除 `src-tauri/icons` 或 `public/vditor`。
