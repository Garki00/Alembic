# ALEMBIC

[简体中文](README.md) · [User guide (Chinese)](docs/README_DETAILS.md) · [Desktop packaging (Chinese)](docs/packaging.md)

ALEMBIC is a local-first agent workspace for working with files and code on your own machine. Bring your own model, manage workspaces, conversations, tools, and approvals in one interface, and review the agent's output and file changes as it works.

![ALEMBIC workspace with a syntax-highlighted code block in a conversation](docs/screenshots/workspace.png)

## Features

- **Models and providers** — Use OpenAI Chat Completions, OpenAI Responses, or Anthropic Messages. Configure context, output limits, and reasoning per model. Image generation supports reference images and region annotations for edits.
- **Workspaces and tools** — Work with files, Git, web content, images, and attachments. Review live command output, background tasks, to-dos, and file diffs.
- **Conversations and subagents** — Keep persistent conversations, compact context, branch from a reply, and delegate independent tasks. Subagents can run in the foreground or notify you when background work finishes.
- **Approvals and permissions** — Match rules by tool and by command, path, or domain. Choose Plan, Build, Edit, or YOLO mode and review actions that require approval.
- **Extensions and customization** — Manage tool plugins, MCP servers, Agent Skills, custom prompts, and separate role conversations.
- **Ways to run** — Use the browser workspace or Windows desktop installer.

## Screenshots

| Provider settings | Extension settings in dark mode |
| --- | --- |
| ![Model provider list in Settings](docs/screenshots/providers.png) | ![Tools, MCP, and Skills settings in dark mode](docs/screenshots/extensions-dark.png) |

| Role conversations | Scheduled tasks |
| --- | --- |
| ![A writing partner helps draft a travel story](docs/screenshots/role-chat.png) | ![Scheduling a weekly summary of Git commits](docs/screenshots/automation-dark.png) |

| Tool permissions | Custom prompts |
| --- | --- |
| ![Deny, ask and allow rules for file and command tools](docs/screenshots/permissions.png) | ![Prompt presets for code review, technical writing and test design](docs/screenshots/prompts-dark.png) |

## Quick start

Use Windows x64, Rust with the MSVC toolchain and Windows SDK, Node.js 22.12+ and npm.

### Browser workspace

From the repository root:

```powershell
cargo fetch --manifest-path rust/backend/Cargo.toml --locked
.\scripts\dev.ps1
```

The script starts the local backend and frontend and installs missing frontend dependencies. The default browser address is [127.0.0.1:5173](http://127.0.0.1:5173).

Add a model in the setup wizard or Settings → Providers, choose a workspace directory, and start a conversation. See the [user guide](docs/README_DETAILS.md) for starting the services separately, backing up your data, and configuring preferences.

You can optionally download and verify bundled Python, Node.js, and pnpm with `node scripts/provision-runtimes.mjs`. Command tools prefer the bundled runtimes when available. [Portable runtimes](docs/runtimes.md)

### Windows desktop

To build the NSIS installer from source, run these commands from the repository root:

```powershell
npm --prefix frontend install
npm --prefix desktop install
cargo fetch --manifest-path rust/backend/Cargo.toml --locked
node scripts/provision-runtimes.mjs
.\scripts\provision-gitbash.ps1
.\scripts\provision-terminal-network.ps1
powershell -ExecutionPolicy Bypass -File packaging\build-release.ps1
```

The installer is written to `build/release/out/`. Pass `-Dev` for a development build. The installer and app request administrator elevation by default. [Packaging, installation, and release guide](docs/packaging.md)

The [archived Python CLI](archive/README.md) is available for historical reference. Use the browser or desktop app for chat.

## Data and security

Git status, diff, and commit tools use the same workspace sandbox as terminal commands. They refuse to run when the sandbox is unavailable.

- Development uses `%LOCALAPPDATA%\Alembic-Rust-Dev`. Desktop data lives in `%APPDATA%\Alembic-Rust`. Keep legacy application data separate.
- The API listens on loopback by default. Before exposing it to a network, configure an access token, restrict the bind address and CORS origins, and use protected transport.
- On Windows, the command sandbox limits writes to the workspace and task temp directory. Reads and network access follow host permissions. Command execution is denied if the sandbox is unavailable.
- Native plugins and MCP servers are trusted extensions. Review their sources and protect API keys, extension credentials, and conversation data.

## Development and documentation

The desktop shell now starts the [Rust backend](docs/rust-core-migration.md) in a separate `%APPDATA%\Alembic-Rust` data directory. See [upgrade and rollback](docs/packaging.md) before migrating.

```powershell
cargo test --manifest-path rust/backend/Cargo.toml --locked --offline
node rust/backend/tests/archive.mjs
npm --prefix frontend run build
```

| Guide | Covers |
| --- | --- |
| [User guide](docs/README_DETAILS.md) | Workspaces, conversations, Markdown highlighting, permissions, configuration, and APIs |
| [Models and image generation](docs/models.md) | Provider protocols, model types, image generation, and provider SVGs |
| [Extensions](docs/extensions.md) · [Subagents](docs/subagents.md) | Setup, runtime behavior, and APIs |
| [Packaging](docs/packaging.md) · [Portable runtimes](docs/runtimes.md) | Windows releases and runtime verification |
| [Architecture](docs/HANDOVER.md) · [Repository conventions](AGENTS.md) · [Design system](DESIGN.md) | Development and maintenance |

## License

The project is licensed under the [MIT License](LICENSE). Bundled [provider icons](frontend/public/provider-icons-license.txt) and [JetBrains Mono](frontend/public/jetbrains-mono-license.txt) carry their own license notices.
