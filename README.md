# ALEMBIC

[English](README.en.md) · [使用手册](docs/README_DETAILS.md) · [桌面打包](docs/packaging.md)

ALEMBIC 是一个本地优先的智能体工作区。你可以用自己配置的模型与本机文件和代码协作，在同一界面中管理工作区、对话、工具与审批，并检查每一步的输出和文件变更。

![ALEMBIC 工作区与带语法高亮的对话代码块](docs/screenshots/workspace.png)

## 功能

- **模型与供应商** — 支持 OpenAI Chat Completions、OpenAI Responses 与 Anthropic Messages。可按模型设置上下文长度、输出上限和推理等级。生图支持参考图和局部编辑标记。
- **工作区与工具** — 处理文件、Git、网页、图片与附件。查看实时命令输出、后台任务、待办和文件 Diff。
- **对话与子代理** — 持久化对话、压缩上下文，从指定回复建立分支，或把独立任务交给子代理。子代理可以前台等待，也可以后台完成后通知。
- **审批与权限** — 按工具和命令、路径或域名配置规则。选择计划、构建、编辑或免审批模式，在对话中审阅需要确认的操作。
- **扩展与自定义** — 管理工具插件、MCP 服务器、Agent Skills、自定义提示词和独立的角色对话。
- **多种入口** — 提供浏览器工作区和 Windows 桌面安装包。

## 界面预览

| 供应商设置 | 扩展设置（深色） |
| --- | --- |
| ![设置界面中的模型供应商列表](docs/screenshots/providers.png) | ![深色主题下的工具、MCP 与 Skill 管理页面](docs/screenshots/extensions-dark.png) |

| 角色对话 | 自动化任务 |
| --- | --- |
| ![与写作搭档讨论海边游记的开篇](docs/screenshots/role-chat.png) | ![设置每周汇总 Git 提交的自动化任务](docs/screenshots/automation-dark.png) |

| 工具权限 | 自定义提示词 |
| --- | --- |
| ![为读取文件和执行命令设置拒绝、询问与允许规则](docs/screenshots/permissions.png) | ![代码审查、技术写作和测试设计的提示词预设](docs/screenshots/prompts-dark.png) |

## 快速开始

准备 Windows x64、Rust MSVC 工具链、Windows SDK、Node.js 22.12+ 和 npm。

### 浏览器工作区

在仓库根目录运行：

```powershell
cargo fetch --manifest-path rust/backend/Cargo.toml --locked
.\scripts\dev.ps1
```

脚本启动本地后端和前端，缺少前端依赖时会先安装。默认浏览器地址为 [127.0.0.1:5173](http://127.0.0.1:5173)。

首次使用时，在向导或「设置 → 供应商」添加模型，选择工作区目录，再发起对话。需要查阅独立启动、数据备份或偏好配置时，见 [使用手册](docs/README_DETAILS.md)。

可选的内置 Python、Node.js 和 pnpm 可通过 `node scripts/provision-runtimes.mjs` 下载校验。命令工具会优先使用内置运行时。 [可移植运行时](docs/runtimes.md)

### Windows 桌面版

如需从源码构建 NSIS 安装包，在仓库根目录执行：

```powershell
npm --prefix frontend install
npm --prefix desktop install
cargo fetch --manifest-path rust/backend/Cargo.toml --locked
node scripts/provision-runtimes.mjs
.\scripts\provision-gitbash.ps1
.\scripts\provision-terminal-network.ps1
powershell -ExecutionPolicy Bypass -File packaging\build-release.ps1
```

安装包位于 `build/release/out/`。添加 `-Dev` 可构建开发版。安装器和主程序默认请求管理员权限。 [打包、安装与发布说明](docs/packaging.md)

旧版交互式 CLI 已随 [Python 后端归档](archive/README.md)。对话请使用浏览器或桌面版。

## 数据与安全

Git 状态、差异和提交工具与终端命令共用工作区沙盒。没有可用沙盒时，Git 工具也会拒绝执行。

- 开发脚本使用 `%LOCALAPPDATA%\Alembic-Rust-Dev`，桌面版默认使用 `%APPDATA%\Alembic-Rust`。旧版数据单独保留。
- API 默认监听本机回环地址。对外提供服务前，应配置访问令牌、限制监听地址和 CORS 来源，并使用受保护的传输层。
- Windows 命令沙盒将写入限制在工作区和任务临时目录。读取与网络仍受宿主系统权限约束。没有可用沙盒时，命令执行会被拒绝。
- 原生插件和 MCP 服务器属于受信扩展。请审查来源，并保护 API Key、扩展凭据和会话数据。

## 开发与文档

桌面版使用[独立 Rust 后端](docs/rust-core-migration.md)，默认数据目录为 `%APPDATA%\Alembic-Rust`。首次升级前请阅读[数据迁移和回退步骤](docs/packaging.md)。

```powershell
cargo test --manifest-path rust/backend/Cargo.toml --locked --offline
node rust/backend/tests/archive.mjs
npm --prefix frontend run build
```

| 文档 | 内容 |
| --- | --- |
| [使用手册](docs/README_DETAILS.md) | 工作区、对话、Markdown 高亮、权限、配置与接口 |
| [模型与生图](docs/models.md) | API 协议、模型类型、生图、供应商品牌 SVG |
| [自动化任务](docs/automations.md) | 时间计划、独立会话与执行记录 |
| [扩展](docs/extensions.md) · [子代理](docs/subagents.md) | 安装、运行语义和接口 |
| [打包](docs/packaging.md) · [可移植运行时](docs/runtimes.md) | Windows 发布与运行时校验 |
| [架构交接](docs/HANDOVER.md) · [仓库约定](AGENTS.md) · [设计系统](DESIGN.md) | 开发和维护 |

## 许可证

项目使用 [MIT License](LICENSE)。随应用分发的 [供应商图标](frontend/public/provider-icons-license.txt) 和 [JetBrains Mono](frontend/public/jetbrains-mono-license.txt) 附有各自的许可证。
