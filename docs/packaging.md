# 桌面安装包与发布流程

ALEMBIC 桌面版由三部分组成：

1. **前端**：`frontend/dist`（Vue + Vite 生产构建）；
2. **后端 sidecar**：`dist/alembic-rust/`（Rust EXE 与依赖许可清单，内置命令运行时由 Electron 单独复制）；
3. **Electron 外壳**：`desktop/`（窗口、静态前端、`/api` 反向代理、sidecar 生命周期）。

安装器使用 **原生 NSIS**（electron-builder 的 assisted installer），界面是标准
Modern UI2 向导并追加一页安装选项。安装器和主程序都要求管理员权限。

## 1. 产物

```text
build/release/out/
  ALEMBIC-Setup-<version>-x64.exe           发行版安装包
  ALEMBIC-开发版-Setup-<version>-x64.exe    开发版安装包
  SHA256SUMS.txt
  release.json
```

`release.json`（schema 2）记录本次发布的身份与校验信息：

| 字段 | 内容 |
| --- | --- |
| `product` / `app_id` / `publisher` | 来自 `packaging/release.config.json` |
| `version` / `channel` / `arch` | 版本、发布通道（`stable` / `dev`）与目标架构 |
| `minimum_windows` | 支持的最低 Windows 版本 |
| `built_at` / `commit` | 构建时间与当前提交短哈希 |
| `executable` | 主程序文件名 |
| `installer` / `installer_sha256` / `installer_size` | 安装包文件名、SHA-256 与字节数 |
| `artifacts[]` | 产物列表（`role` / `name` / `sha256` / `size`） |

开发版只在**安装包、安装后的 exe 名称、安装目录、快捷方式和注册表名称**后加
`开发版`；应用页面不显示“发行版 / 开发版”标记。

安装后目录（默认 `C:\Program Files\ALEMBIC`）：

```text
ALEMBIC.exe                  主程序（requireAdministrator）
ALEMBIC-Uninstall.exe        卸载程序（安装时复制）
install.json                 安装记录
LICENSE
启动 ALEMBIC（兼容模式）.cmd
locales\ / *.dll / *.pak      Electron/Chromium 运行时
resources\app.asar           Electron 外壳
resources\frontend\          Vue 构建产物
resources\backend\           Rust EXE + rust-notices.txt + runtimes/win32-x64
resources\install\           nsis-postinstall.ps1 / uninstall-worker.ps1
```

## 2. 构建准备

要求：Windows 10 1809+ x64、Node.js 20+、Python 3.11+、[uv](https://docs.astral.sh/uv/)。

```powershell
uv sync
cd frontend; npm install; cd ..
cd desktop;  npm install; cd ..
```

`desktop` 首次构建会下载 Electron；受限网络可设置：

```powershell
$env:ELECTRON_MIRROR = "https://npmmirror.com/mirrors/electron/"
$env:ELECTRON_BUILDER_BINARIES_MIRROR = "https://npmmirror.com/mirrors/electron-builder-binaries/"
$env:npm_config_cache = "$PWD\.tmp\npm-cache"
```

准备 x64 MSVC Rust 工具链、Visual Studio C++ 构建工具与 Windows SDK。首次构建先执行以下命令。

```powershell
cargo fetch --manifest-path rust/backend/Cargo.toml --locked
.\.venv\Scripts\python.exe scripts/provision_runtimes.py
.\scripts\provision-gitbash.ps1
.\scripts\provision-gitbash.ps1 -Offline
.\scripts\provision-terminal-network.ps1
.\scripts\provision-terminal-network.ps1 -Offline
```

打包时 Cargo 使用 --locked --offline，构建端 Python 只校验运行时。Rust 目录选择使用原生窗口。脚本按 Cargo 依赖树汇总包名、版本、许可声明与可用文本。缺失的许可文本另行核对，清单生成不构成发布许可审核。

后端通过 `scripts/provision_runtimes.py` 下载锁定版本的 Node / Python / pnpm，缓存在
`.tmp/runtime-downloads`，版本与哈希见 `packaging/runtimes.lock.json` 和
[runtimes.md](runtimes.md)。

终端联网组件随 runtimes/win32-x64/network 一同复制。构建阶段离线校验 curl、pasta 和许可文件，复用已打包目录时再次比对，安装时检查完整性。无需在目标机下载网络组件。

Git Bash 为可选组件。准备好 runtimes/win32-x64/gitbash 后，发布脚本会校验文件哈希及打包前后一致性，安装时检查两个文件是否齐全。目标机还需已安装 Git for Windows。没有准备该目录时其他终端照常打包。

安装器位图由 `packaging/tools/make-nsis-assets.ps1` 用 `System.Drawing` 生成，不需要
C++ 工具链。自绘安装界面（`packaging/installer-ui/`）已归档，不参与构建；构建脚本不
编译原生 NSIS 插件。

## 3. 一条命令构建

```powershell
packaging\build-release.cmd
# 或
powershell -ExecutionPolicy Bypass -File packaging\build-release.ps1
```

流程：

```text
校验 release.config.json 与 desktop/package.json
  → 同步版本
  → frontend: npm run build
  → backend:  packaging\build.ps1
  → desktop:  electron-builder --dir
  → 生成 NSIS 位图
  → desktop:  electron-builder --win nsis --prepackaged
  → build\release\out\ALEMBIC-Setup-<version>-x64.exe + release.json
```

### 参数

| 参数 | 作用 |
| --- | --- |
| `-Version 0.2.0` | 覆盖 `release.config.json` 的版本，并同步 `frontend` / `desktop` 的 `package.json`、`package-lock.json` |
| `-Dev` | 开发版：exe/安装包/安装目录/快捷方式后加 `开发版` |
| `-SkipFrontend` | 复用已有 `frontend/dist` |
| `-SkipBackend` | 复用已有 `dist/alembic-rust` |
| `-SkipApp` | 复用已有 `desktop/dist/win-unpacked` |
| `-SkipInstaller` | 只生成应用目录，不生成 NSIS 安装包 |
| `-Clean` | 删除 `desktop/dist`、`build/release/out`、NSIS 位图和后端构建缓存 |
| `-Plan` | 只打印解析结果与步骤，不写文件 |

### 发布配置

`packaging/release.config.json` 是产品身份与安装选项的唯一来源：

| 字段 | 作用 |
| --- | --- |
| `product` / `appId` / `publisher` | 产物名称、应用 ID 与发布者；`appId` 必须与 `desktop/package.json` 的 `build.appId` 一致 |
| `version` / `channel` / `arch` | 版本、发布通道与目标架构；当前只支持 `x64` |
| `minimumWindows` | 写入 `release.json` 的最低系统版本 |
| `installer.perMachine` / `requireAdmin` | 必须与 `desktop/package.json` 的 `nsis.perMachine`、`win.requestedExecutionLevel` 一致 |
| `installer.allowCustomDir` | 必须与 `build.nsis.allowToChangeInstallationDirectory` 一致 |
| `installer.desktopShortcutByDefault` / `startMenuShortcutByDefault` | 目前固定为 `true`；改动需同步 `packaging/nsis/installer.nsh` 的选项页默认值 |

构建开始前的校验会直接报错，而不是生成名称或安装行为不一致的产物。`-Plan` 会打印
解析后的产品名、应用 ID、发布者、架构与最低系统版本。

`installDir` 是描述性字段，构建脚本不读取；安装目录由产品名推导。

开发版示例：

```powershell
powershell -ExecutionPolicy Bypass -File packaging\build-release.ps1 -Dev
```

## 4. NSIS 安装流程

安装器使用 electron-builder 的 NSIS assisted installer，`perMachine: true`，启动时请求管理员权限。

### 界面

安装向导使用标准 Modern UI2 页面，没有自绘窗口：

- 页面依次为欢迎、安装位置、安装选项、安装进度、完成；
- 安装位置页可修改目录（`allowToChangeInstallationDirectory: true`）；
- 安装位置之后是 `packaging/nsis/installer.nsh` 追加的「安装选项」页：说明安装内容，并提供
  `创建桌面快捷方式`、`创建开始菜单快捷方式` 两个默认勾选的选项；

运行时（Node / Python / pnpm）是必需组件，选项页只允许调整快捷方式。

位图（欢迎页 / 完成页侧栏、页眉、卸载侧栏）由
[packaging/tools/make-nsis-assets.ps1](../packaging/tools/make-nsis-assets.ps1)
生成到 `desktop/build/nsis/`，配色取自前端 token；自绘安装界面已归档在
`packaging/installer-ui/`，构建不编译该插件。

### 安装阶段

NSIS 负责解压应用文件；随后调用
[packaging/install/nsis-postinstall.ps1](../packaging/install/nsis-postinstall.ps1)：

1. 检查 Rust EXE 的 --desktop 入口、依赖清单、运行时收据和 Node / Python / pnpm 版本命令；
2. 按选项创建公共桌面 / 开始菜单快捷方式；
3. 复制出 `ALEMBIC-Uninstall.exe`；
4. 写 `HKLM` 卸载项和 `App Paths`；
5. 写 `install.json`。

失败时安装后脚本回滚本次创建的快捷方式与注册表项，保留目录供恢复。先从托盘退出应用，再选择空目录或包含安装收据、主程序、后端的原目录。安装前保留旧版本安装介质。安装器不再按映像名强制结束其他实例。

若安装时出现 `PositionalParameterNotFound` 且参数是 `else`，请关闭旧安装器，使用修复后的安装包重新选择原安装目录。旧脚本在写入 install.json 前退出。新版允许在同时包含主程序、后端 EXE、app.asar、nsis-postinstall.ps1 和 rust-notices.txt 的未完成安装目录重试。若文件不齐，请选择空目录，无需删除用户数据。

### 旧数据导入和回退

桌面默认写入 `%APPDATA%\Alembic-Rust`。旧版 Python 数据留在 `%APPDATA%\Alembic`。不会自动导入。需要旧历史时，在首次启动新版本前退出旧程序，备份并关闭所有写入者。以下命令在安装目录执行，目标必须为空。已使用新版本时请改用一个全新独立目录，启动时显式指定相同的 ALEMBIC_HOME。

```powershell
$env:ALEMBIC_HOME = Join-Path $env:APPDATA 'Alembic-Rust'
.\resources\backend\alembic-backend.exe --import "$env:APPDATA\Alembic"
```

确认导入成功后，再启动桌面程序。复核工作区绝对路径、模型配置、MCP 和暂停的任务。配置副本包含凭据，按私密数据保管。回退时退出 Rust 版，保留副本，移除当前终端的 ALEMBIC_HOME 覆盖，再从原版本使用原数据。Rust 期间新增的会话不会自动合并。卸载选项只清理当前用户默认 Rust 数据和本地缓存，保留旧版、重解析目录与外部自定义数据。

### 管理员权限

- 安装器：NSIS `perMachine`，`RequestExecutionLevel admin`；
- 主程序：electron-builder `win.requestedExecutionLevel: requireAdministrator`；
- 安装后的 `ALEMBIC-Uninstall.exe` 是主程序副本，因此也以管理员权限启动。

## 5. 卸载

入口：

1. 开始菜单 → `ALEMBIC` → `卸载 ALEMBIC`；
2. Windows 设置 → 应用 → ALEMBIC → 卸载；
3. 安装目录里的 `ALEMBIC-Uninstall.exe --uninstall`。

卸载界面仍是 Electron 页面（`desktop/uninstall.html`），读取 `install.json` 后通过 UAC
调用 `packaging/install/uninstall-worker.ps1`。可选项：

- 删除用户数据（默认不勾选；工作区目录不受影响）。

Windows 不允许删除正在运行的 exe。为了让安装目录在卸载页面还开着时就能被删空，卸载器
启动时会先把运行所需文件（约 119 MB：exe、dll、pak、`resources/app.asar`、
`resources/install`，不含后端/前端资源）复制到 `%TEMP%\alembic-uninstaller-*`，从副本
重新启动，原进程退出。卸载 worker 在 `cleanup` 步骤同步删除安装目录（失败重试最多 60 秒），
所以页面显示「卸载完成」时目录已经不在了；关闭页面后，副本和它自己的临时 profile 会被
后台进程清理。

## 6. 主程序窗口

- 主窗口使用 `frame: false`，自定义标题栏；
- 标题栏不显示 ALEMBIC，只显示「关于」和最小化 / 最大化 / 还原 / 关闭；
- 点击「关于」在页面中央显示软件名称和版本；点击窗口外关闭；
- 应用菜单被移除，不再显示“开发者工具”入口。

## 7. 启动优化

主程序启动顺序：

1. 创建窗口和标题栏；
2. 用 --desktop 启动 Rust sidecar，从标准输出首行取得 IPv4 回环端口；
3. 后端与启动页并行启动。前端静态服务器就绪且启动页导航结束后加载主界面，无需等待后端健康检查；
4. 前端 `/api/bootstrap` 对 502/503/504 做启动期重试，后端就绪后填充数据；
5. 退出时关闭父管道和反代，父进程异常退出也会关闭管道，让后端退出；
6. 启动时关闭 GPU 合成，减少受限环境里的 Chromium GPU 子进程失败。

这些改动不改变功能；后端失败时仍会显示错误页。

## 8. 开发版与发行版

`-Dev` 只改变命名，不改变页面：

| 项目 | 发行版 | 开发版 |
| --- | --- | --- |
| 安装包 | `ALEMBIC-Setup-...` | `ALEMBIC-开发版-Setup-...` |
| exe | `ALEMBIC.exe` | `ALEMBIC-开发版.exe` |
| 安装目录 | `Program Files\ALEMBIC` | `Program Files\ALEMBIC-开发版` |
| 快捷方式 / 注册表名称 | `ALEMBIC` | `ALEMBIC-开发版` |

关于窗口始终显示 `ALEMBIC` 和版本号，不显示发布通道。

## 9. 扩展点

### 修改安装选项

- 选项页控件、文案与默认值：`packaging/nsis/installer.nsh`
- 选项传入 postinstall 的参数：`customInstall` 中的 PowerShell 命令行
- postinstall 行为：`packaging/install/nsis-postinstall.ps1`
- 与产品身份的对应关系：`packaging/release.config.json`（构建前会校验）

### 修改安装内容

`desktop/package.json` 的 `extraResources` 决定随应用安装的内容。新增内容后同步更新：

- `build-release.ps1` 的必需文件校验；
- `nsis-postinstall.ps1` 的运行时/资源校验（如适用）；
- `release.config.json` 中受影响的身份或选项字段。

随安装包分发的 `.ps1`（`packaging/install/*.ps1`）必须保存为
UTF-8 with BOM：安装器用 Windows PowerShell 5.1 执行，无 BOM 的 UTF-8 会按 ANSI 代码页
解析，中文会让字符串截断并报语法错误（卸载 worker 会直接退出，界面显示「卸载未完成」）。
`build-release.ps1` 构建前和 `tests/packaging_test.py` 都会检查这一点。

### 修改品牌

- 安装器位图：`packaging/tools/make-nsis-assets.ps1`
- 安装器页面流程与选项：`packaging/nsis/installer.nsh`
- 应用图标：`packaging/assets/alembic.svg`
- 前端标题栏/关于窗口：`frontend/src/components/AppTitlebar.vue`、
  `frontend/src/components/AboutDialog.vue`

自绘安装界面（`packaging/installer-ui/`）已归档，不在构建链路中；需要重新启用时按该目录的
`ARCHIVED.md` 操作。

### 代码签名

当前未签名，SmartScreen 会显示未知发布者。准备好证书后：

```powershell
$env:CSC_LINK = "C:\keys\alembic.pfx"
$env:CSC_KEY_PASSWORD = "..."
powershell -ExecutionPolicy Bypass -File packaging\build-release.ps1
```

electron-builder 会签名应用 exe 和 NSIS 安装包。

## 10. 故障排查

| 现象 | 处理 |
| --- | --- |
| NSIS 位图缺失 | 使用 `build-release.ps1` 构建，不要直接调用 `electron-builder --win nsis` |
| 报 `release.config.json ... does not match desktop/package.json ...` | 按提示统一 `appId`、`product`、`executableName`、`perMachine`、`allowCustomDir` 或快捷方式默认值 |
| 报 `arch must be x64` | 当前只支持 win32-x64；改 `release.config.json` 的 `arch` 或使用 x64 构建机 |
| Electron 下载超时 | 设置 `ELECTRON_MIRROR`，或重试 |
| NSIS 编译警告被当作错误 | 检查 `packaging/nsis/installer.nsh`；构建启用了 `warningsAsErrors` |
| 安装时提示无法写入 Program Files | 确认 UAC 已允许；安装器默认请求管理员 |
| 安装后启动没有页面 | 查看 `%LOCALAPPDATA%\Alembic\runtime\desktop.log`；确认不是被 SmartScreen 拦截 |
| SmartScreen 未知发布者 | 配置代码签名；当前安装包未签名 |
| 卸载后目录仍在 / 日志停在「删除安装目录…」 | 查看 `%TEMP%\alembic-uninstall-run-*\uninstall.log`；卸载器从 `%TEMP%` 副本运行后目录在页面存在时就会被删除，失败通常是杀软/索引器短暂占用，worker 会重试 60 秒并写原因 |
| 卸载界面报「卸载未完成」 | 查看 `%TEMP%\alembic-uninstall-run-*\uninstall.log`；若出现中文乱码或语法错误，说明安装包里的 `.ps1` 缺少 UTF-8 BOM |
| 卸载提示「无法启动卸载程序」 | 卸载器需要先把约 119 MB 运行文件复制到 `%TEMP%`；检查磁盘空间与杀软拦截，失败会明确报错，不会退回到边运行边删的旧路径 |

日志：

- 安装：`%TEMP%\alembic-install.log`
- 卸载：`%TEMP%\alembic-uninstall-run-*\uninstall.log`
- 应用外壳：`%LOCALAPPDATA%\Alembic\runtime\desktop.log`、`boot.log`
- 后端：`%LOCALAPPDATA%\Alembic\runtime\backend.log`

## 11. 安全边界与限制

- 安装器和主程序都以管理员运行；每次启动都会弹 UAC，这是当前产品要求。
- 按机器安装到 `Program Files`，卸载需要管理员。
- 当前未签名；正式分发前应配置 EV/OV 代码签名。
- 没有自动更新；升级时运行新安装包，安装目录被替换，`%APPDATA%` 下的用户数据保留。
