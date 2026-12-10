# AGENTS.md

面向 AI 编码代理的项目说明。开始前先读 `README.md`。

## 命令

- `bun install`
- `bun run tauri dev`
- `bun run build`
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
- 窗口：`decorations: false` 无原生标题栏；窗口按钮悬浮右上角；`dragDropEnabled: false` 用于启用 HTML5 拖拽；拖动区依赖 `data-tauri-drag-region`（标签栏、侧栏标题栏、看板顶栏的空白处）。

## 数据模型

- `notes(id, parent_id, title, content, created_at, updated_at, deleted_at, trash_root)`
  - 单父无限嵌套树；`parent_id` 为空即根。
  - 删除 = 递归软删除整棵子树进回收站，`trash_root` 标记同一次删除的根。
  - 清空回收站才物理删除，外键级联。
- `links(from_id, to_id)`：保存时解析 `[[id:标题]]` 与 `[标题](note:ID)`。
- `boards` / `columns` / `cards`：卡片指向笔记；`position` 控制列内排序。
- `settings`：AI `base_url` / `model`。API Key 只在 Windows 凭据管理器（keyring：service `notable`，user `ai_api_key`）。
- 迁移：`prepare()` 中调用 `drop_legacy_tags()` 删除旧 `tags` 列；修改 schema 时注意旧库兼容。

## 约定

- **设计**：One Dark Pro；方角、无边框；图标按钮 32px，顶部栏相关 40px；尽量用内部 padding 代替外部 margin；图标统一走 `src/components/Icon.vue`。
- **弹窗**：不要用 `window.prompt/confirm/alert`；用 `src/dialog.js` 的 `confirmDialog/promptDialog/alertDialog` + `AppDialog.vue`。
- **保存**：手动保存（`Ctrl+S` / 保存按钮）。输入只标记未保存；切换笔记或卸载时提交 pending。不要恢复 500ms 自动保存。
- **删除**：笔记删除必须走回收站；不要新增硬删除路径（清空回收站除外）。
- **依赖**：谨慎新增；优先复用 Vditor、rusqlite、reqwest、keyring。
- **命令参数**：JS 用 camelCase，Rust 用 snake_case，见 `src/lib/api.js`。
- **样式**：使用 `src/style.css` 顶部的 CSS 变量与现有类；不要写死颜色，除非是该组件的局部状态。
- **Vue**：`<script setup>`；状态集中在 `store.js`；组件通过 emit 通知 App。

## 注意 / 坑

- `public/vditor/dist` 约 22MB，必须提交；`/dist/`（根目录构建产物）才在 `.gitignore` 中忽略。
- `vite.config.js` 的 `server.watch.ignored: ['**/src-tauri/**']` 不能删，否则链接 exe 时 Vite watcher 会 EBUSY 崩溃。
- Tauri capabilities 需要窗口权限：minimize / toggle-maximize / close / is-maximized / start-dragging。
- 修改 schema 时，现有用户数据库会保留；用 `prepare()` 里的迁移处理，不要假设全新建库。
- 不要删除 `src-tauri/icons` 或 `public/vditor`。
