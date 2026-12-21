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
