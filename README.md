# Notable

本地优先的个人笔记应用，面向**写作、备忘、看板**三个场景。桌面端使用 Tauri 2 + Vue 3，数据全部保存在本机 SQLite；无账号、无云同步。

## 功能

- **写作**：Vditor IR 单栏 Markdown 编辑器，边写边渲染；自带常用格式按钮（撤销/重做、粗体、斜体、删除线、列表、引用、行内代码），支持 `Ctrl+S` 手动保存。
- **笔记树**：单父无限嵌套；节点既是笔记也可当文件夹；拖拽调整层级；层级引导线；右键菜单（重命名 / 新建子笔记 / 删除）；`F2` 或 `Ctrl+F2` 重命名。
- **双链**：支持 `[[笔记ID:标题]]` 与标准 Markdown `[标题](note:ID)`；编辑器内点击/Ctrl+点击打开；自动维护反向链接。
- **看板**：多看板、多列、卡片；卡片指向任意笔记；拖拽跨列与同列排序；「新列」在顶栏。
- **搜索**：全局搜索活跃笔记（标题/正文子串）；回收站有独立搜索框，只过滤已删除列表。
- **回收站**：递归软删除整棵子树；可还原；清空回收站才物理删除。
- **AI 助手**：基于本地笔记关键词检索 + 云端 OpenAI 兼容接口问答；答案附参考笔记；密钥保存在 Windows 凭据管理器。
- **界面**：One Dark Pro 配色；方角无边框；无原生标题栏，窗口按钮悬浮右上角；左右区域可拖动分隔；顶栏空白区可拖动窗口。

## 技术栈

- Tauri 2（Rust）+ Vue 3 + Vite，包管理使用 **Bun**
- SQLite（rusqlite，bundled，WAL）
- Vditor 4（IR 模式）；运行时资源已本地化到 `public/vditor/dist`
- keyring（Windows 凭据管理器）+ reqwest（AI 请求）
- 全部样式与设计令牌在 `src/style.css`

## 环境要求

- Windows 10/11（当前仅面向 Windows，MSI 打包）
- [Bun](https://bun.sh/)
- Rust stable + MSVC Build Tools
- WebView2（Windows 10/11 通常已自带）

## 开发与构建

```bash
bun install
bun run tauri dev      # 开发模式
bun run tauri build    # 打包 MSI
```

单独验证：

```bash
bun run build          # 前端生产构建
cd src-tauri
cargo test             # Rust / 数据库测试
```

## 数据与备份

- 数据库：`%APPDATA%\com.notable.app\notable.db`（WAL 模式）
- 备份：退出应用后复制 `notable.db`（以及存在的 `-wal` / `-shm`）即可
- 所有数据仅在本机；没有账号或云同步
- 回收站是软删除；清空回收站才会物理删除
- 旧版本遗留的 `tags` 列会在启动时自动移除

## AI 配置

1. 活动栏底部齿轮 → AI 设置
2. 填写 base URL、模型、API Key；默认 `https://api.deepseek.com/v1` + `deepseek-chat`
3. 兼容任何 OpenAI 风格的 `/chat/completions` 接口
4. API Key 存入 Windows 凭据管理器（service `notable`，user `ai_api_key`），不写入数据库

检索范围仅活跃笔记（不含回收站），采用关键词召回；没有命中时会直接回答「你的笔记里没有写到这个」。

## 快捷键

| 快捷键 | 作用 |
| --- | --- |
| `Ctrl+B` | 收起 / 展开左栏 |
| `Ctrl+J` | 切到 AI 助手 |
| `Ctrl+S` | 保存当前笔记 |
| `F2` / `Ctrl+F2` | 重命名当前聚焦的树节点 |
| 右键树节点 | 重命名 / 新建子笔记 / 删除 |

## 目录结构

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
  tauri.conf.json     窗口、构建、bundle 配置
  capabilities/       Tauri 权限
public/vditor/dist    Vditor 运行时资源（离线使用，必须保留）
```

## 已知限制

- 搜索为 SQLite `LIKE` 子串匹配，不是 FTS / 语义检索
- 回收站搜索仅过滤已加载的标题列表，不搜索正文
- 没有自动保存；直接关闭窗口前未保存的最后修改可能丢失（切换笔记/视图会提交未保存内容）
- 看板列宽固定 272px；窗口最小 1000×640
- AI 检索召回有限；AI 请求需要联网
- 仅 Windows 目标（MSI）

## License

MIT，Copyright © 2026 gpchn。详见 `LICENSE`。
