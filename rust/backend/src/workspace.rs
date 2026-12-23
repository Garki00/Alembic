use crate::{Result, ToolError};
use cap_std::{
    ambient_authority,
    fs::{Dir, File, Metadata},
};
use std::{
    env, fs, io,
    path::{Component, Path, PathBuf},
};

/// A single read-only workspace. All file handles are opened relative to its directory.
pub struct Workspace {
    dir: Dir,
    root: PathBuf,
    original: PathBuf,
    home: PathBuf,
    private_automation: bool,
    cancel: tokio_util::sync::CancellationToken,
    deadline: Option<std::time::Instant>,
}

pub(crate) struct Entry {
    pub path: PathBuf,
    pub metadata: Metadata,
}

impl Entry {
    pub fn name(&self) -> String {
        self.path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    }
    pub fn display(&self) -> String {
        if self.path.as_os_str().is_empty() {
            ".".into()
        } else {
            self.path.to_string_lossy().replace('\\', "/")
        }
    }
}

fn config_error() -> ToolError {
    ToolError::new(
        "invalid_workspace",
        "Cannot establish the workspace boundary.",
    )
}
fn protected() -> ToolError {
    ToolError::new("protected_path", "Access to a protected path is denied.")
}
fn escape() -> ToolError {
    ToolError::new(
        "path_escape",
        "The path is outside the workspace or traverses a link.",
    )
}
fn access_error(error: io::Error) -> ToolError {
    match error.kind() {
        io::ErrorKind::NotFound => ToolError::new("not_found", "Path not found."),
        io::ErrorKind::NotADirectory => ToolError::new("not_a_directory", "Expected a directory."),
        _ => ToolError::new("read_failed", "Cannot access workspace entry."),
    }
}

fn variable(name: &str) -> Option<PathBuf> {
    env::var_os(name)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
}

pub(crate) fn app_home() -> Result<PathBuf> {
    let Some(path) = variable("ALEMBIC_HOME").or_else(|| variable("SMART_AGENT_HOME")) else {
        return default_home();
    };
    if let Ok(rest) = path.strip_prefix("~") {
        resolve(env::home_dir().ok_or_else(config_error)?.join(rest))
    } else {
        resolve(path)
    }
}
pub(crate) fn default_home() -> Result<PathBuf> {
    let user = || env::home_dir().ok_or_else(config_error);
    let raw = if cfg!(windows) {
        match variable("APPDATA") {
            Some(p) => p,
            None => user()?.join("AppData/Roaming"),
        }
        .join("Alembic")
    } else if cfg!(target_os = "macos") {
        user()?.join("Library/Application Support/Alembic")
    } else {
        match variable("XDG_DATA_HOME") {
            Some(p) => p,
            None => user()?.join(".local/share"),
        }
        .join("Alembic")
    };
    // 用户数据目录可能尚未创建。只解析已有祖先，不为查询创建目录。
    resolve(raw)
}
pub(crate) fn resolve(raw: PathBuf) -> Result<PathBuf> {
    let full = std::path::absolute(raw).map_err(|_| config_error())?;
    for base in full.ancestors() {
        match fs::canonicalize(base) {
            Ok(existing) => {
                let suffix = full.strip_prefix(base).map_err(|_| config_error())?;
                if suffix
                    .components()
                    .any(|p| !matches!(p, Component::Normal(_)))
                {
                    return Err(config_error());
                }
                // 当目标是已有文件时，拼接空路径会附加目录分隔符，导致文件读取失败。
                if suffix.as_os_str().is_empty() {
                    return Ok(existing);
                }
                return Ok(existing.join(suffix));
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(_) => return Err(config_error()),
        }
    }
    Err(config_error())
}

pub(crate) fn comparable(path: &Path) -> PathBuf {
    if cfg!(windows) {
        PathBuf::from(path.to_string_lossy().to_lowercase())
    } else {
        path.to_owned()
    }
}

fn sensitive(name: &str) -> bool {
    let name = name.to_lowercase();
    matches!(
        name.as_str(),
        ".ssh"
            | ".aws"
            | ".kube"
            | ".gnupg"
            | ".docker"
            | ".netrc"
            | ".npmrc"
            | ".pypirc"
            | "credentials"
            | "id_rsa"
            | "id_dsa"
            | "id_ecdsa"
            | "id_ed25519"
            | ".env"
    ) || name.starts_with("id_rsa.")
        || name.starts_with("id_ed25519.")
        || (name.starts_with(".env.")
            && ![".example", ".sample", ".template", ".dist"]
                .iter()
                .any(|s| name.ends_with(s)))
        || [".pem", ".key", ".p12", ".pfx", ".jks", ".keystore"]
            .iter()
            .any(|s| name.ends_with(s))
}

fn check_name(name: &str) -> Result<()> {
    if name.contains(['\0', ':', '\\']) || name.ends_with(['.', ' ']) {
        return Err(escape());
    }
    if sensitive(name) {
        return Err(protected());
    }
    #[cfg(windows)]
    {
        let stem = name
            .split('.')
            .next()
            .unwrap_or_default()
            .to_ascii_uppercase();
        if matches!(
            stem.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
        ) || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.as_bytes()[3].is_ascii_digit())
        {
            return Err(protected());
        }
    }
    Ok(())
}

fn linked(meta: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use cap_std::fs::MetadataExt;
        meta.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        meta.file_type().is_symlink()
    }
}

impl Workspace {
    pub(crate) fn command_root(&self) -> Result<PathBuf> {
        if !self.still_bound()
            || self.root.parent().is_none()
            || self.home.starts_with(comparable(&self.root))
        {
            return Err(protected());
        }
        for key in [
            "SystemRoot",
            "ProgramFiles",
            "ProgramFiles(x86)",
            "USERPROFILE",
        ] {
            if let Some(path) = variable(key).and_then(|p| fs::canonicalize(p).ok()) {
                let p = comparable(&path);
                let root = comparable(&self.root);
                if p.starts_with(&root) || (key != "USERPROFILE" && root.starts_with(&p)) {
                    return Err(protected());
                }
            }
        }
        Ok(self.root.clone())
    }
    pub(crate) fn still_bound(&self) -> bool {
        let held = self
            .dir
            .try_clone()
            .and_then(|d| same_file::Handle::from_file(d.into_std_file()));
        let current = same_file::Handle::from_path(&self.original);
        matches!((held,current),(Ok(a),Ok(b)) if a==b)
    }
    pub(crate) fn execution(
        &mut self,
        cancel: tokio_util::sync::CancellationToken,
        budget: Option<std::time::Duration>,
    ) {
        self.cancel = cancel;
        self.deadline = budget.and_then(|d| std::time::Instant::now().checked_add(d))
    }
    pub(crate) fn checkpoint(&self) -> Result<()> {
        if self.cancel.is_cancelled() {
            return Err(ToolError::new("cancelled", "Operation cancelled."));
        }
        if self
            .deadline
            .is_some_and(|d| std::time::Instant::now() >= d)
        {
            return Err(ToolError::new("tool_timeout", "Tool execution timed out."));
        }
        Ok(())
    }
    pub fn open(root: PathBuf) -> Result<Self> {
        Self::open_scoped(root, false)
    }
    pub(crate) fn automation(db: &crate::store::Store) -> Result<Self> {
        // 只允许后端指定的专用子目录，普通工作区不能借此打开应用数据。
        let expected = db
            .automation_path("automation-workspace")
            .map_err(|_| protected())?;
        let ws = Self::open_scoped(expected.clone(), true)?;
        if ws.root != expected || !comparable(&ws.root).starts_with(&ws.home) {
            return Err(protected());
        }
        Ok(ws)
    }
    fn open_scoped(root: PathBuf, private_automation: bool) -> Result<Self> {
        if root.as_os_str().is_empty() {
            return Err(config_error());
        }
        let original = std::path::absolute(root).map_err(|_| config_error())?;
        let root = fs::canonicalize(&original).map_err(|_| config_error())?;
        let home = comparable(&app_home()?);
        if !private_automation && comparable(&root).starts_with(&home) {
            return Err(protected());
        }
        let dir = Dir::open_ambient_dir(&root, ambient_authority()).map_err(|_| config_error())?;
        Ok(Self {
            dir,
            root,
            original,
            private_automation,
            home,
            cancel: Default::default(),
            deadline: None,
        })
    }

    pub(crate) fn resolve(&self, raw: &str) -> Result<Entry> {
        self.checkpoint()?;
        let input = Path::new(raw);
        let relative = if input.is_absolute() {
            input
                .strip_prefix(&self.original)
                .or_else(|_| input.strip_prefix(&self.root))
                .map_err(|_| escape())?
        } else {
            input
        };
        let mut path = PathBuf::new();
        let mut metadata = self.dir.dir_metadata().map_err(access_error)?;
        for component in relative.components() {
            let part = match component {
                Component::CurDir => continue,
                Component::Normal(name) => name,
                _ => return Err(escape()),
            };
            let name = part.to_str().ok_or_else(escape)?;
            check_name(name)?;
            path.push(part);
            if !self.private_automation
                && comparable(&self.root.join(&path)).starts_with(&self.home)
            {
                return Err(protected());
            }
            metadata = self.dir.symlink_metadata(&path).map_err(access_error)?;
            if linked(&metadata) {
                return Err(escape());
            }
            #[cfg(windows)]
            if name.contains('~') {
                // 8.3 短文件名不能成为绕过凭据文件名检查的别名。
                let canonical = fs::canonicalize(self.root.join(&path)).map_err(access_error)?;
                if comparable(&canonical) != comparable(&self.root.join(&path)) {
                    return Err(protected());
                }
            }
        }
        if !metadata.is_file() && !metadata.is_dir() {
            return Err(protected());
        }
        Ok(Entry { path, metadata })
    }

    pub(crate) fn file(&self, entry: &Entry) -> Result<File> {
        if !entry.metadata.is_file() {
            return Err(ToolError::new("is_directory", "Expected a regular file."));
        }
        self.dir.open(&entry.path).map_err(access_error)
    }

    pub(crate) fn children(&self, entry: &Entry) -> Result<Vec<Entry>> {
        if !entry.metadata.is_dir() {
            return Err(ToolError::new("not_a_directory", "Expected a directory."));
        }
        let entries = if entry.path.as_os_str().is_empty() {
            self.dir.entries()
        } else {
            self.dir.read_dir(&entry.path)
        }
        .map_err(access_error)?;
        let mut children = Vec::new();
        for item in entries {
            self.checkpoint()?;
            let path = entry.path.join(item.map_err(access_error)?.file_name());
            if let Some(raw) = path.to_str()
                && let Ok(child) = self.resolve(raw)
            {
                children.push(child)
            }
        }
        children.sort_by_cached_key(|e| (!e.metadata.is_dir(), e.name().to_lowercase(), e.name()));
        Ok(children)
    }
}
#[path = "workspace_mut.rs"]
mod mutations;
pub(crate) use mutations::Receipts;
#[path = "attachments.rs"]
mod attachments;
#[cfg(windows)]
impl Workspace {
    pub(crate) fn dependency(&self, raw: &str) -> Result<(PathBuf, std::fs::File)> {
        use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
        let reject = || {
            ToolError::new(
                "path_not_allowed",
                "Choose a specific external dependency directory.",
            )
        };
        let path = self.command_root()?.join(raw);
        if raw.trim().is_empty() || !path.is_dir() {
            return Err(reject());
        }
        let target = fs::canonicalize(path).map_err(|_| reject())?;
        if !matches!(target.components().next(),Some(Component::Prefix(p)) if matches!(p.kind(),std::path::Prefix::VerbatimDisk(_)|std::path::Prefix::Disk(_)))
        {
            return Err(reject());
        }
        let win =
            fs::canonicalize(variable("SystemRoot").ok_or_else(reject)?).map_err(|_| reject())?;
        let normalized = comparable(&target);
        if target.parent().is_none()
            || normalized.starts_with(comparable(&win))
            || normalized.starts_with(&self.home)
            || self.home.starts_with(&normalized)
            || normalized.starts_with(comparable(&self.root))
            || comparable(&self.root).starts_with(&normalized)
            || target
                .components()
                .any(|c| matches!(c,Component::Normal(x) if sensitive(&x.to_string_lossy())))
        {
            return Err(reject());
        }
        // 保持目录句柄直到审批完成，防止等待期间目录被替换后授权给别的对象。
        let file = fs::OpenOptions::new()
            .access_mode(0x60080)
            .custom_flags(0x02000000 | 0x00200000)
            .open(&target)
            .map_err(|_| reject())?;
        let meta = file.metadata().map_err(|_| reject())?;
        if !meta.is_dir() || meta.file_attributes() & 0x400 != 0 {
            return Err(reject());
        }
        Ok((target, file))
    }
}
#[cfg(test)]
mod cancellation_tests {
    use super::*;
    #[test]
    fn cancelled_scan_does_not_start() {
        let tmp = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
        let mut ws = Workspace::open(tmp.path().into()).unwrap();
        let cancel = tokio_util::sync::CancellationToken::new();
        ws.execution(cancel.clone(), None);
        cancel.cancel();
        assert_eq!(ws.checkpoint().unwrap_err().code, "cancelled");
        ws.execution(
            tokio_util::sync::CancellationToken::new(),
            Some(std::time::Duration::ZERO),
        );
        assert_eq!(ws.checkpoint().unwrap_err().code, "tool_timeout");
    }
}
