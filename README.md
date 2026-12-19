---
author: "Chin_Jing1998"
creator: "Chin_Jing1998"
last_modified_by: "Chin_Jing1998"
revision_date: "2026-12-19"
revision_time: "2026-12-19T12:06:00+08:00"
---

# ChatArk

ChatArk 是基于纯 Rust（Tauri 2 + Leptos 0.8 CSR WASM）构建的跨端 AI 对话历史管理桌面应用，统一管理本机 `Claude Code`、`Codex` 与只读挂载的 `Antigravity (AGY)` 历史会话。应用完全离线运行，不联网、不上传任何数据。

## 核心特性

- 三端历史统一索引：读取本机集中归档库中的 `Claude Code` 与 `Codex` 会话，并通过只读通道实时索引 `~/.gemini/antigravity/` 中的 `AGY` 会话，支持按来源筛选、按分类筛选与全文检索。
- 非 HTML 原生结构化阅读：直接解析 `data.js`、`transcript.jsonl`、`对话.md` 与 `meta.json`，以原生 DOM 呈现结构化阅读、原生 `Markdown` 与原始 `JSONL` 事件流，并在原生弹窗中预览产物与源文件，全程不使用 `<iframe>` 或 HTML 注入。
- 六套原生界面方案与十二套明暗主题：内置 `01 · 编年刊印`（默认）、`02 · 轨迹检视台`、`03 · 瓷白资产台`、`04 · 单焦墨页`、`05 · 双联书桌` 与 `06 · 暗室胶片台`，每套均独立配备浅色与深色两套色板，在「偏好设置 → 外观与主题」中支持手动切换或跟随系统外观。
- 文件即数据与安全迁移：支持按目录管理分类、移入系统废纸篓、保存路径校验迁移、历史未导出会话补录以及 Claude Code 自动导出钩子安装与状态检测。

## 目录结构

```text
rust/
├─ Cargo.toml                     Rust Workspace 配置
├─ scripts/cargo-env.sh           本机工具链环境变量脚本
└─ crates/
   ├─ chatark-shared/             三端类型、六套方案与十二套主题令牌、常量与协议辅助
   ├─ chatark-core/               会话扫描、AGY 只读解析、原生详情加载、搜索、迁移、补录、钩子与内置导出器
   ├─ chatark-ui/                 Leptos 0.8 CSR WASM 前端（六套方案、偏好设置、命令面板、原生预览）
   ├─ chatark-desktop/            Tauri 2 桌面外壳、IPC 命令、系统主题联动与原生菜单
   ├─ chatark-cli/                无头导出、钩子调用与库维护 CLI
   └─ chatark-project-export/     项目级会话归档独立二进制
```

## 开发与构建

构建依赖 Rust 工具链（含 `wasm32-unknown-unknown` 目标）、`trunk` 与 `cargo-tauri`。执行前请先载入工作区环境脚本：

```bash
source rust/scripts/cargo-env.sh
cd rust

# 格式化、原生与 WASM 双目标静态检查及全量测试
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo clippy -p chatark-ui --target wasm32-unknown-unknown -- -D warnings
cargo test --workspace

# 构建无头 CLI 与项目归档二进制
cargo build --release -p chatark-cli -p chatark-project-export

# 构建桌面端开发版或正式 Release 安装包（.app / .dmg）
cd crates/chatark-desktop
cargo tauri dev
cargo tauri build
```

Release 产物输出于 `rust/target/release/bundle/macos/ChatArk.app` 与 `rust/target/release/bundle/dmg/ChatArk_0.5.0_aarch64.dmg`。

## 数据约定

- 集中历史库路径记录于 `<userData>/config.json`（macOS 默认为 `~/Library/Application Support/chatark`）；单个归档目录格式为 `日期_时间_标题_哈希8`，包含 `transcript.jsonl`、`data.js`、`对话.md`、`meta.json` 等文件，组织元数据单独保存在 `chatark.json` 或 `<userData>/live-org.json`（用于只读 AGY 会话）。
- 分享任意会话归档包前请自行核查 `transcript.jsonl` 等原始转录文件，避免外泄命令输出或源码片段中的凭据与私密信息。
