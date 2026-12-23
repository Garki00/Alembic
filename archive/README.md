# 旧版 Python 后端归档

M4 将旧服务、交互式 CLI、插件实现、测试、依赖锁、PyInstaller 配置和 Rust 兼容库按原相对路径保存在 [python/](python/)。旧开发脚本与说明也保留了快照。目录内文档仅描述旧版本。共享的内置 Skills 仍在主目录。

[manifest.json](python/manifest.json) 记录来源提交和 215 个文件的 SHA-256，统一按 UTF-8 和 LF 计算。在仓库根目录运行 `node rust/backend/tests/archive.mjs` 校验。当前开发、构建和运行均不加载归档代码。Agent 使用的 CPython 仍由运行库锁独立管理。

归档仅保留旧版专属文件及必要参考资料。需要完整历史工作树时，请在仓库根目录执行以下命令，目标目录须未被占用。

~~~powershell
git worktree add --detach ../alembic-python-history a52aa8cd88342793d77b9af20511a1ee9ebb986c
~~~

在独立工作树中查阅原版 README。运行旧程序前设置单独的 ALEMBIC_HOME，避免与 Rust 后端共用可写数据。安装版本回退请参阅[打包文档](../docs/packaging.md)。
