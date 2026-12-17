use super::{Result, unavailable};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

#[cfg(test)]
#[path = "runtime_tests.rs"]
mod tests;

pub(crate) struct Bundle(PathBuf);
const BINARIES: [(&str, &str, &str); 3] = [
    ("Python", "python", "python/python.exe"),
    ("Node.js", "node", "node/node.exe"),
    ("pnpm", "pnpm", "pnpm/pnpm.exe"),
];
#[cfg(windows)]
fn reparse(attributes: u32) -> bool {
    attributes & 0x400 != 0
}
fn regular(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        !reparse(meta.file_attributes())
    }
    #[cfg(not(windows))]
    {
        !meta.file_type().is_symlink()
    }
}
fn display(path: &Path) -> Result<&str> {
    let s = path.to_str().ok_or_else(unavailable)?;
    if s.contains([';', '\n', '\r', '"']) || s.starts_with(r"\\?\UNC\") {
        return Err(unavailable());
    }
    Ok(s.strip_prefix(r"\\?\").unwrap_or(s))
}
fn inspect(base: &Path) -> Result<Option<Bundle>> {
    let mut root = base.to_owned();
    for part in ["runtimes", "win32-x64"] {
        root.push(part);
        match fs::symlink_metadata(&root) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Ok(m) if regular(&m) && m.is_dir() => {}
            _ => return Err(unavailable()),
        }
    }
    display(&root)?;
    for rel in BINARIES.iter().map(|b| b.2).chain(["bin/pnpm.cmd"]) {
        let p = root.join(rel);
        let parent =
            fs::symlink_metadata(p.parent().ok_or_else(unavailable)?).map_err(|_| unavailable())?;
        if !regular(&parent) || !parent.is_dir() {
            return Err(unavailable());
        }
        let m = fs::symlink_metadata(&p).map_err(|_| unavailable())?;
        if !regular(&m) || !m.is_file() {
            return Err(unavailable());
        }
    }
    let scripts = root.join("python/Scripts");
    match fs::symlink_metadata(scripts) {
        Ok(m) if regular(&m) && m.is_dir() => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        _ => return Err(unavailable()),
    }
    Ok(Some(Bundle(root)))
}
#[cfg(windows)]
pub(crate) fn installed() -> Result<Option<Bundle>> {
    let exe = std::env::current_exe()
        .and_then(fs::canonicalize)
        .map_err(|_| unavailable())?;
    inspect(exe.parent().ok_or_else(unavailable)?)
}
impl Bundle {
    pub(crate) fn prompt(&self) -> Result<String> {
        let receipt = self.0.join("installed.json");
        let versions = fs::symlink_metadata(&receipt)
            .ok()
            .filter(|m| regular(m) && m.is_file() && m.len() <= 16 * 1024 * 1024)
            .and_then(|_| fs::read(receipt).ok())
            .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
            .unwrap_or_default();
        let mut text = String::from(
            "\n# Workspace dependencies\nUse these bundled command-line runtimes for project commands. Prefer project-local environments when configured.",
        );
        for (label, key, rel) in BINARIES {
            let version = versions["lock"]["artifacts"][key]["version"]
                .as_str()
                .filter(|v| {
                    v.len() <= 64
                        && v.bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b".-+".contains(&b))
                })
                .unwrap_or("");
            text.push_str(&format!(
                "\n- {label} {version}: {}",
                display(&self.0.join(rel))?
            ));
        }
        Ok(text)
    }
    fn prepend(&self, env: &mut BTreeMap<String, String>) -> Result<()> {
        let mut dirs = vec![];
        for rel in ["bin", "node", "python", "python/Scripts"] {
            let p = self.0.join(rel);
            if p.is_dir() {
                dirs.push(PathBuf::from(display(&p)?))
            }
        }
        if let Some(old) = env.get("PATH").filter(|s| !s.is_empty()) {
            dirs.extend(std::env::split_paths(old))
        }
        let path = std::env::join_paths(dirs).map_err(|_| unavailable())?;
        env.insert(
            "PATH".into(),
            path.into_string().map_err(|_| unavailable())?,
        );
        Ok(())
    }
    #[cfg(windows)]
    pub(super) fn prepare(
        &self,
        workspace: &Path,
        env: &mut BTreeMap<String, String>,
    ) -> Result<()> {
        use std::os::windows::fs::OpenOptionsExt;
        // 工作区可写时不能把其中的可执行文件当作应用自带运行时，也不能给其目录自动补权。
        let root = self.0.to_string_lossy().to_lowercase();
        let work = workspace.to_string_lossy().to_lowercase();
        if Path::new(&root).starts_with(&work) || Path::new(&work).starts_with(&root) {
            return Err(unavailable());
        }
        let handle = fs::OpenOptions::new()
            .access_mode(0x60080)
            .custom_flags(0x02000000 | 0x00200000)
            .open(&self.0)
            .map_err(|_| unavailable())?;
        if !regular(&handle.metadata().map_err(|_| unavailable())?)
            || fs::canonicalize(&self.0).map_err(|_| unavailable())? != self.0
        {
            return Err(unavailable());
        }
        alembic_windows_sandbox::grant_read(&handle).map_err(|_| unavailable())?;
        self.prepend(env)
    }
}
