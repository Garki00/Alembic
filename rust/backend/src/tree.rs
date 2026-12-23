use super::*;

#[derive(PartialEq)]
struct Node {
    path: PathBuf,
    directory: bool,
}
pub(crate) struct Tree {
    entries: Vec<Node>,
    destination: Option<PathBuf>,
    moving: bool,
}
impl Tree {
    fn mapped(&self, root: &Path, node: &Node) -> PathBuf {
        let relative = node
            .path
            .strip_prefix(&self.entries[0].path)
            .expect("tree member");
        if relative.as_os_str().is_empty() {
            root.to_owned()
        } else {
            root.join(relative)
        }
    }
    pub(crate) fn subjects(&self) -> Vec<String> {
        let mut paths = Vec::new();
        for node in &self.entries {
            paths.push(node.path.to_string_lossy().replace('\\', "/"));
            if let Some(root) = &self.destination {
                paths.push(self.mapped(root, node).to_string_lossy().replace('\\', "/"));
            }
        }
        paths
    }
}
impl Workspace {
    fn enumerate_tree(&self, root: &Path) -> Result<Vec<Node>> {
        // 普通列表会跳过不可见条目，递归写入必须对每个子项校验，任何遗漏都拒绝。
        let mut entries = vec![Node {
            path: root.into(),
            directory: true,
        }];
        let mut index = 0;
        while index < entries.len() {
            let parent = &entries[index];
            index += 1;
            if !parent.directory {
                continue;
            }
            let path = parent.path.clone();
            self.target(path.to_str().ok_or_else(bad)?)?;
            for child in self.dir.read_dir(&path).map_err(access_error)? {
                self.checkpoint()?;
                let next = path.join(child.map_err(access_error)?.file_name());
                if entries.len() >= 512 || next.components().count() > 64 {
                    return Err(ToolError::new(
                        "tree_too_large",
                        "Split the directory operation into smaller parts.",
                    ));
                }
                let raw = next.to_str().ok_or_else(bad)?;
                let checked = self.target(raw)?;
                let directory = self.resolve(raw)?.metadata.is_dir();
                entries.push(Node {
                    path: checked,
                    directory,
                });
            }
        }
        entries.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(entries)
    }
    pub(crate) fn tree(&self, name: &str, args: &V) -> Result<Option<Tree>> {
        let raw = match name {
            "copy_file" | "move_file" => string(&args["source"]),
            "delete_file" => string(&args["path"]),
            _ => return Ok(None),
        };
        let root = self.target(raw)?;
        if !self.resolve(raw)?.metadata.is_dir() {
            return Ok(None);
        }
        let destination = if name == "delete_file" {
            None
        } else {
            let p = self.target(string(&args["destination"]))?;
            if comparable(&p).starts_with(comparable(&root)) {
                return Err(bad());
            }
            self.require_absent(&p)?;
            Some(p)
        };
        let entries = self.enumerate_tree(&root)?;
        if destination.is_none() && entries.len() > 1 && args["recursive"] != true {
            return Err(ToolError::new(
                "directory_not_empty",
                "Confirm the contents before requesting recursive deletion.",
            ));
        }
        Ok(Some(Tree {
            entries,
            destination,
            moving: name == "move_file",
        }))
    }
    fn require_absent(&self, path: &Path) -> Result<()> {
        match self.dir.symlink_metadata(path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Ok(_) => Err(ToolError::new("already_exists", "Destination exists.")),
            Err(e) => Err(access_error(e)),
        }
    }
}
impl Receipts {
    pub(crate) fn apply_tree(&mut self, ws: &Workspace, tree: &Tree) -> Result<String> {
        let nodes = &tree.entries;
        let root = &nodes[0].path;
        if ws.enumerate_tree(root)? != *nodes {
            return Err(stale());
        }
        for node in nodes.iter().filter(|n| !n.directory) {
            self.checked(ws, &node.path)?;
        }
        if let Some(dest) = &tree.destination {
            ws.require_absent(dest)?;
            if tree.moving {
                // Windows 目录重命名要求先关闭子文件句柄。全部凭据已复核，移动后原路径的凭据不再有效。
                let source = ws.root.join(root);
                self.0.retain(|k, _| !k.starts_with(&source));
                ws.dir.rename(root, &ws.dir, dest).map_err(access_error)?;
                return Ok("Directory moved.".into());
            }
            for (i, node) in nodes.iter().enumerate() {
                let p = tree.mapped(dest, node);
                let result = (|| {
                    ws.target(p.to_str().ok_or_else(bad)?)?;
                    if node.directory {
                        ws.dir.create_dir(&p).map_err(access_error)
                    } else {
                        let bytes = self.checked(ws, &node.path)?;
                        self.publish(ws, p, false, &bytes).map(|_| ())
                    }
                })();
                if let Err(err) = result {
                    // 仅撤销本次新建且内容未变的文件，不递归清理可能已被外部修改的目录。
                    let mut failed = false;
                    for prior in nodes[..i].iter().rev() {
                        let path = tree.mapped(dest, prior);
                        if prior.directory {
                            failed |= ws.dir.remove_dir(&path).is_err()
                        } else if ws
                            .snapshot(&path)
                            .is_ok_and(|s| s.0 == self.0[&ws.root.join(&prior.path)].0)
                        {
                            failed |= ws.dir.remove_file(&path).is_err()
                        } else {
                            failed = true
                        }
                    }
                    return Err(if failed { rollback_error() } else { err });
                }
            }
            return Ok("Directory copied.".into());
        }
        // 从叶节点逐个删除，审批后出现的文件不能被 remove_dir_all 一并删除。
        for (i, node) in nodes.iter().enumerate().rev() {
            let result = if node.directory {
                ws.dir.remove_dir(&node.path).map_err(access_error)
            } else {
                self.checked(ws, &node.path)
                    .and_then(|_| ws.dir.remove_file(&node.path).map_err(access_error))
            };
            if let Err(err) = result {
                let mut failed = false;
                for prior in &nodes[i + 1..] {
                    if prior.directory {
                        failed |= ws.dir.create_dir(&prior.path).is_err()
                    } else {
                        let bytes = self.0[&ws.root.join(&prior.path)].0.clone();
                        failed |= self.publish(ws, prior.path.clone(), false, &bytes).is_err();
                    }
                }
                return Err(if failed { rollback_error() } else { err });
            }
        }
        self.0.retain(|k, _| !k.starts_with(ws.root.join(root)));
        Ok("Directory removed.".into())
    }
}
fn rollback_error() -> ToolError {
    ToolError::new(
        "rollback_failed",
        "Inspect directory contents before retrying.",
    )
}
