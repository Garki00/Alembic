#[path = "patch.rs"]
mod patch;
#[path = "tree.rs"]
mod tree;
use super::*;
use crate::{store::string, tools};
use serde_json::Value as V;
use std::{
    collections::HashMap,
    io::{Read, Write},
};
fn bad() -> ToolError {
    ToolError::new("bad_arguments", "Invalid file operation.")
}
fn stale() -> ToolError {
    ToolError::new("stale_read", "File changed. Read it again.")
}
type Snapshot = (Vec<u8>, Option<std::time::SystemTime>, same_file::Handle);
#[derive(Default)]
pub(crate) struct Receipts(HashMap<PathBuf, Snapshot>);
impl Workspace {
    pub(crate) fn target(&self, raw: &str) -> Result<PathBuf> {
        let p = Path::new(raw);
        let name = p.file_name().and_then(|x| x.to_str()).ok_or_else(bad)?;
        check_name(name)?;
        let parent = self.resolve(p.parent().and_then(|p| p.to_str()).ok_or_else(bad)?)?;
        let path = parent.path.join(name);
        if path.components().any(|x| {
            matches!(
                x.as_os_str().to_string_lossy().to_lowercase().as_str(),
                ".git" | ".alembic"
            )
        }) || (!self.private_automation
            && comparable(&self.root.join(&path)).starts_with(&self.home))
        {
            return Err(protected());
        }
        match self.resolve(raw) {
            Ok(e) if e.path == path => {}
            Err(e) if e.code == "not_found" => {}
            _ => return Err(escape()),
        }
        Ok(path)
    }
    fn snapshot(&self, p: &Path) -> Result<Snapshot> {
        let entry = self.resolve(p.to_str().ok_or_else(bad)?)?;
        let mut data = vec![];
        let file = self.file(&entry)?.into_std();
        let handle = same_file::Handle::from_file(file.try_clone().map_err(access_error)?)
            .map_err(access_error)?;
        file.take(262145)
            .read_to_end(&mut data)
            .map_err(access_error)?;
        if data.len() > 262144 {
            return Err(ToolError::new("file_too_large", "Maximum size is 256 KiB."));
        }
        Ok((
            data,
            entry.metadata.modified().ok().map(|t| t.into_std()),
            handle,
        ))
    }
}
impl Receipts {
    pub fn forget(&mut self, ws: &Workspace, path: &str) -> Result<()> {
        self.0.remove(&ws.root.join(ws.resolve(path)?.path));
        Ok(())
    }
    fn checked(&self, ws: &Workspace, p: &Path) -> Result<Vec<u8>> {
        let saved = self.0.get(&ws.root.join(p)).ok_or_else(|| {
            ToolError::new("read_required", "Read the entire file before modifying it.")
        })?;
        if &ws.snapshot(p).map_err(|_| stale())? != saved {
            return Err(stale());
        }
        Ok(saved.0.clone())
    }
    pub fn execute(&mut self, ws: &Workspace, name: &str, args: &V) -> Result<String> {
        let raw = string(&args["path"]);
        if name == "batch_edit" {
            return self.batch_edit(ws, &args["edits"]);
        }
        if name == "apply_patch" {
            return self.apply(ws, string(&args["patch"]));
        }
        if name == "read_file" {
            let entry = ws.resolve(raw)?;
            let key = ws.root.join(&entry.path);
            self.0.remove(&key);
            let snap = ws.snapshot(&entry.path).ok();
            let result = tools::call(ws, name, args.clone())?;
            // 分段或截断读取无法证明模型已经看到完整文件。
            if !args.get("limit").is_some_and(|v| !v.is_null())
                && args["offset"].as_u64().unwrap_or(1) <= 1
                && !result.contains("[partial view:")
                && let Some(old) = snap
                && ws.snapshot(&entry.path)? == old
            {
                if self.0.len() >= 128 {
                    self.0.clear()
                }
                self.0.insert(key, old);
            }
            return Ok(result);
        }
        if !tools::is_write(name) {
            return tools::call(ws, name, args.clone());
        }
        let transfer = matches!(name, "copy_file" | "move_file");
        let p = ws.target(if transfer {
            string(&args["destination"])
        } else {
            raw
        })?;
        let key = ws.root.join(&p);
        if name == "make_dir" {
            ws.dir.create_dir(&p).map_err(access_error)?;
            return Ok("Directory created.".into());
        }
        if name == "delete_file" {
            if args["recursive"] == true {
                return Err(bad());
            }
            self.checked(ws, &p)?;
            ws.dir.remove_file(&p).map_err(access_error)?;
            self.0.remove(&key);
            return Ok("File removed.".into());
        }
        let exists = match ws.dir.symlink_metadata(&p) {
            Ok(_) => true,
            Err(e) if e.kind() == io::ErrorKind::NotFound => false,
            Err(e) => return Err(access_error(e)),
        };
        if exists && transfer && args["overwrite"] != true {
            return Err(ToolError::new("already_exists", "Destination exists."));
        }
        let old = if exists {
            Some(self.checked(ws, &p)?)
        } else {
            if self.0.contains_key(&key) {
                return Err(stale());
            }
            None
        };
        let bytes = match name {
            "write_file" => args["content"]
                .as_str()
                .ok_or_else(bad)?
                .as_bytes()
                .to_vec(),
            "edit_file" => {
                let old = String::from_utf8(old.ok_or_else(bad)?).map_err(|_| bad())?;
                replace(&old, args)?.into_bytes()
            }
            "move_file" | "copy_file" => {
                let source = ws.target(string(&args["source"]))?;
                if comparable(&source) == comparable(&p) {
                    return Err(bad());
                }
                if name == "move_file" {
                    self.checked(ws, &source)?;
                    if exists {
                        return Err(ToolError::new(
                            "already_exists",
                            "Move requires a new destination.",
                        ));
                    }
                    ws.dir
                        .hard_link(&source, &ws.dir, &p)
                        .map_err(access_error)?;
                    if let Err(e) = ws.dir.remove_file(&source) {
                        let _ = ws.dir.remove_file(&p);
                        return Err(access_error(e));
                    }
                    self.0.remove(&ws.root.join(source));
                    return Ok("File moved.".into());
                }
                self.checked(ws, &source)?
            }
            _ => return Err(bad()),
        };
        if bytes.len() > 262144 {
            return Err(bad());
        }
        self.publish(ws, p, exists, &bytes)
    }
    pub fn download(
        &mut self,
        ws: &Workspace,
        raw: &str,
        overwrite: bool,
        bytes: &[u8],
    ) -> Result<String> {
        let p = ws.target(raw)?;
        let exists = match ws.dir.symlink_metadata(&p) {
            Ok(_) => true,
            Err(e) if e.kind() == io::ErrorKind::NotFound => false,
            Err(e) => return Err(access_error(e)),
        };
        if exists && !overwrite {
            return Err(ToolError::new("already_exists", "Destination exists."));
        }
        if exists {
            self.checked(ws, &p)?;
        } else if self.0.contains_key(&ws.root.join(&p)) {
            return Err(stale());
        }
        self.publish(ws, p, exists, bytes)
    }
    fn publish(
        &mut self,
        ws: &Workspace,
        p: PathBuf,
        exists: bool,
        bytes: &[u8],
    ) -> Result<String> {
        let key = ws.root.join(&p);
        let temp = p.with_file_name(format!(".alembic-{}.tmp", uuid::Uuid::new_v4()));
        let mut f = ws
            .dir
            .open_with(
                &temp,
                cap_std::fs::OpenOptions::new().write(true).create_new(true),
            )
            .map_err(access_error)?;
        let result = (|| {
            f.write_all(bytes)
                .and_then(|_| f.sync_all())
                .map_err(access_error)?;
            drop(f);
            if exists {
                self.checked(ws, &p)?;
                ws.dir.rename(&temp, &ws.dir, &p).map_err(access_error)?;
            } else {
                // 以排他创建方式发布，避免覆盖检查后刚出现的外部文件。
                ws.dir.hard_link(&temp, &ws.dir, &p).map_err(access_error)?;
            }
            Ok("File saved.".to_string())
        })();
        let _ = ws.dir.remove_file(temp);
        self.0.remove(&key);
        result
    }
}
fn replace(content: &str, args: &V) -> Result<String> {
    let from = args["old_string"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(bad)?;
    let to = args["new_string"].as_str().ok_or_else(bad)?;

    let count = content.matches(from).count();
    if count == 0 || count > 1 && args["replace_all"] != true {
        return Err(ToolError::new(
            "match_failed",
            "Expected a unique match or replace_all.",
        ));
    }
    if count.saturating_mul(to.len()) > 262144 {
        return Err(bad());
    }
    Ok(content.replace(from, to))
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn tree_operations() {
        let temp = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
        let dir = temp.path();
        fs::create_dir_all(dir.join("a/sub")).unwrap();
        fs::write(dir.join("a/sub/x"), "one").unwrap();
        let ws = Workspace::open(dir.into()).unwrap();
        let mut r = Receipts::default();
        let args = json!({"source":"a","destination":"b"});
        let tree = ws.tree("copy_file", &args).unwrap().unwrap();
        assert!(tree.subjects().contains(&"b/sub/x".to_string()));
        assert_eq!(r.apply_tree(&ws, &tree).unwrap_err().code, "read_required");
        r.execute(&ws, "read_file", &json!({"path":"a/sub/x"}))
            .unwrap();
        fs::write(dir.join("a/extra"), "later").unwrap();
        assert!(r.apply_tree(&ws, &tree).is_err());
        assert!(!dir.join("b").exists());
        fs::remove_file(dir.join("a/extra")).unwrap();
        assert!(
            ws.tree("copy_file", &json!({"source":"a","destination":"a/sub/b"}))
                .is_err()
        );
        r.apply_tree(&ws, &tree).unwrap();
        assert_eq!(fs::read(dir.join("b/sub/x")).unwrap(), b"one");
        assert!(ws.tree("delete_file", &json!({"path":"a"})).is_err());
        let mv = ws
            .tree("move_file", &json!({"source":"a","destination":"c"}))
            .unwrap()
            .unwrap();
        r.apply_tree(&ws, &mv).unwrap();
        assert!(!dir.join("a").exists());
        r.execute(&ws, "read_file", &json!({"path":"c/sub/x"}))
            .unwrap();
        let del = ws
            .tree("delete_file", &json!({"path":"c","recursive":true}))
            .unwrap()
            .unwrap();
        fs::write(dir.join("c/sub/x"), "two").unwrap();
        assert_eq!(r.apply_tree(&ws, &del).unwrap_err().code, "stale_read");
        r.execute(&ws, "read_file", &json!({"path":"c/sub/x"}))
            .unwrap();
        r.apply_tree(&ws, &del).unwrap();
        assert!(!dir.join("c").exists());
        fs::write(dir.join("b/.env"), "protected").unwrap();
        assert!(
            ws.tree("delete_file", &json!({"path":"b","recursive":true}))
                .is_err()
        );
        assert!(dir.join("b/.env").exists());
    }
    #[test]
    fn receipts() {
        let temp = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
        let ws = Workspace::open(temp.path().to_owned()).unwrap();
        let mut state = Receipts::default();
        let path = temp.path().join("a");
        fs::write(&path, "abc").unwrap();
        let write = json!({"path":"a","content":"new"});
        assert_eq!(
            state.execute(&ws, "write_file", &write).unwrap_err().code,
            "read_required"
        );
        state
            .execute(&ws, "read_file", &json!({"path":"a","limit":1}))
            .unwrap();
        assert!(state.execute(&ws, "write_file", &write).is_err());
        state
            .execute(&ws, "read_file", &json!({"path":"a"}))
            .unwrap();
        fs::rename(&path, temp.path().join("orig")).unwrap();
        fs::write(&path, "abc").unwrap();
        assert_eq!(
            state.execute(&ws, "write_file", &write).unwrap_err().code,
            "stale_read"
        );
        state
            .execute(&ws, "read_file", &json!({"path":"a"}))
            .unwrap();
        fs::write(&path, "xyz").unwrap();
        assert_eq!(
            state.execute(&ws, "write_file", &write).unwrap_err().code,
            "stale_read"
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), "xyz");
        state
            .execute(&ws, "read_file", &json!({"path":"a"}))
            .unwrap();
        state.execute(&ws, "write_file", &write).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "new");
        for p in [
            "../escape",
            ".env",
            ".git/config",
            ".alembic/permissions.json",
        ] {
            assert!(
                state
                    .execute(&ws, "write_file", &json!({"path":p,"content":"x"}))
                    .is_err()
            )
        }
    }
}
#[test]
fn download_guard() {
    let temp = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let ws = Workspace::open(temp.path().to_owned()).unwrap();
    let mut state = Receipts::default();
    assert!(state.download(&ws, "../escape", false, b"x").is_err());
    state.download(&ws, "file.txt", false, b"initial").unwrap();
    assert_eq!(
        state
            .download(&ws, "file.txt", true, b"changed")
            .unwrap_err()
            .code,
        "read_required"
    );
    state
        .execute(&ws, "read_file", &serde_json::json!({"path":"file.txt"}))
        .unwrap();
    assert!(state.download(&ws, "file.txt", false, b"bad").is_err());
    state.download(&ws, "file.txt", true, b"changed").unwrap();
    assert_eq!(fs::read(temp.path().join("file.txt")).unwrap(), b"changed");
}
