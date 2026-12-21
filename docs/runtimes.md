# Portable command runtimes

On 2026-12-17, `node rust/backend/tests/runtimes.mjs` verified a disposable copy of the standalone Rust EXE with the locked Windows bundle beside it. With an empty host PATH, a restricted command reported Python 3.13.18, Node.js 26.13.1 and pnpm 12.21.0. Installer validation is tracked separately in M3.

ALEMBIC bundles native Windows x64 Node.js, pnpm and a full CPython distribution. Commands receive these directories first on their sanitized PATH. No runtime is downloaded when the agent executes a command. Command approval and the Windows write-restricted sandbox remain mandatory; missing sandbox support still fails closed.

## Build and provision

The standalone Rust backend on Windows looks for `runtimes/win32-x64` beside its executable. Its command launcher and workspace dependency prompt share the same resolver. The bundle needs `bin/pnpm.cmd`, `node/node.exe`, `python/python.exe` and `pnpm/pnpm.exe`. Versions come from `installed.json` when available. With no bundle, development commands keep their sanitized PATH. An incomplete or redirected bundle blocks command launch. The launcher rejects overlap with the command workspace and grants read and execute access before starting the restricted process. Packaging and verification remain separate steps.

From the repository root, using the build Python:

```powershell
.\.venv\Scripts\python.exe scripts/provision_runtimes.py
.\.venv\Scripts\python.exe scripts/provision_runtimes.py --offline --verify
```

The first command downloads only the artifacts pinned in `packaging/runtimes.lock.json`, checks SHA-256 (and npm SHA-512 integrity for pnpm), rejects archive traversal and links, and atomically installs `runtimes/win32-x64`. Downloads are cached under `.tmp/runtime-downloads`. `--offline` forbids downloads; `--verify` requires an existing complete installation and checks its receipt and immutable file hashes (regenerable Python bytecode caches are excluded). A failed or altered existing installation is reported instead of silently overwritten. A release update requires deliberately updating the lock and provisioning a fresh bundle.

The locked versions were checked against official metadata on 2026-11-20:

| Component | Version | Source |
| --- | --- | --- |
| Node.js | 26.13.1, Lithium LTS | https://nodejs.org/dist/v26.13.1/SHASUMS256.txt |
| pnpm native executable | 12.21.0 | https://registry.npmjs.org/@pnpm/exe.win32-x64/12.21.0 |
| CPython | 3.13.18, standalone build 20261110 | https://github.com/astral-sh/python-build-standalone/releases/tag/20261110 |

CPython includes pip, venv, SSL and the normal standard library. pnpm's launcher explicitly prepends the bundled Node directory so package scripts use the same Node version. Package installation still depends on the session's network policy and writable workspace; bundling a package manager does not grant network access.

`packaging/build.ps1` provisions before PyInstaller runs. `packaging/backend.spec` refuses a missing or mismatched bundle and copies the complete directory, including upstream licenses, alongside `alembic-backend.exe`. The binaries are reproducible build artifacts and are excluded from Git. The build machine still needs the project's build environment; the resulting runtime bundle does not depend on host Node, pnpm or Python installations.

## Execution and verification

`tools/env.py` filters inherited and override environment variables before adding bundled paths. Model API credentials are not inherited. The Windows sandbox leaves reads unrestricted, so the fixed application bundle stays readable. No model-provided runtime directory is accepted.

When a command tool (`run_command` or `start_process`) is available, the system prompt contains a `# Workspace dependencies` section with the absolute paths and versions of the bundled Python, Node.js and pnpm binaries. This section is implicit: it is not a model-callable tool, has no settings card, and resolves the same frozen path as command execution, so it remains correct in an installed distribution. The Windows sandbox also adds a read/execute ACE for the runtime root and the current user when it prepares a command; without that grant, Python cannot load its DLLs under the write-restricted token. `sandbox_access` can grant the same read-only access to another existing directory after user approval.

```powershell
.\.venv\Scripts\python.exe -m unittest discover -s tests -p runtimes_test.py
.\.venv\Scripts\python.exe -m unittest discover -s tests -p env_test.py
```

The native smoke test empties the host PATH, runs all three executables, creates a virtual environment with pip, imports standard-library extension modules, and runs a pnpm package script that verifies its Node executable location. On other platforms or without a provisioned bundle, the native execution test is skipped explicitly. Native Windows executables are not Linux interpreters inside WSL; this bundle targets the native Windows terminals.

Validation on 2026-11-20 also exercised the bundled runtimes through `tools.shell` with an empty host PATH: Node and Python versions, creation of a workspace venv and its pip, and pnpm all completed with exit code 0. The copied PyInstaller distribution bundle passed the same empty-PATH executable/venv/pnpm script smoke test.

## Git Bash 可选组件

先准备常规运行时，再在仓库根目录执行 .\scripts\provision-gitbash.ps1。脚本按 Git 对象 ID 获取 [Git for Windows SDK](https://github.com/git-for-windows/git-sdk-64/tree/main/usr/bin) 的 bash.exe、msys-2.0.dll，并验证 SHA-256。加 -Offline 可只做校验。文件存放在 runtimes/win32-x64/gitbash，不写入系统 Git 安装目录。分发时应同时准备对应的开源许可和源码。Electron 已复制整个 win32-x64 目录。独立 Release 版在后端可执行文件旁查找同名 runtimes 目录，Debug 版还支持仓库根目录。

目标机需要在 Program Files 下安装 Git for Windows，且系统允许创建 AppContainer。缺少组件或启动校验失败会拒绝执行。选用 gitbash 时直接传 Bash 命令，无需通过 PowerShell 调用 bash.exe。命令在临时程序副本中执行，仍以工作区为当前目录。每个任务都需额外磁盘空间，大小约为本机 Git 的 usr/bin 目录。

## 四终端公网访问

准备常规运行时后执行 .\scripts\provision-terminal-network.ps1，使用 -Offline 仅校验。脚本从 [curl 官方 Windows 发行页](https://curl.se/windows/) 和 Ubuntu 24.04 的 passt 软件包获取锁定版本。归档、可执行文件和许可文件均校验 SHA-256。安装目录为 runtimes/win32-x64/network。网络组件不在 Agent 执行时下载。分发时同时提供对应许可、依赖声明和所需源码。

- PowerShell 和 CMD 保留原有低完整性受限令牌。独立 curl.exe 使用 LibreSSL，解决本机系统 curl 的 Schannel 凭据错误。优先通过 curl.exe 发起请求，Windows PowerShell 的 curl 别名和显式指定的系统程序仍可能使用 Schannel。
- Git Bash 的 AppContainer 在挂起时校验工作区和 internetClient 两项能力。未授予专用网络、入站服务或回环豁免。
- WSL2 使用独立用户和网络命名空间，pasta 以普通用户运行。禁用端口转发和宿主回环映射，阻止私网与链路本地路由，DNS 通过虚拟地址转发，仅复制发行版的公共 CA 证书包。当前提供 IPv4 出站访问，需要 x86-64、glibc 2.38 或更新、/dev/net/tun、iproute2、ca-certificates 及既有隔离工具。启动失败时不执行用户命令。

联网验收与离线测试分开。显式运行以下命令会在各终端的独立沙盒内请求 GitHub 的公开 robots.txt，验证 DNS、HTTPS 和响应正文。Cargo 的 --offline 仅禁止下载构建依赖。实测不包含登录、代理、私有仓库或内网访问。

~~~powershell
cargo run --manifest-path rust/backend/Cargo.toml --locked --offline --example terminal_network
~~~
