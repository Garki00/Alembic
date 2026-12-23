use super::*;
use serde_json::json;
fn invalid() -> ToolError {
    ToolError::new(
        "bad_patch",
        "Expected a matching unified diff for UTF-8 files.",
    )
}
struct Change {
    path: PathBuf,
    old: Option<String>,
    new: Option<String>,
}
struct Diff<'a> {
    create: bool,
    delete: bool,
    path: PathBuf,
    hunks: Vec<Hunk<'a>>,
}
struct Hunk<'a> {
    start: usize,
    lines: Vec<&'a str>,
}
fn parse<'a>(ws: &Workspace, patch: &'a str) -> Result<Vec<Diff<'a>>> {
    let mut files = vec![];
    let mut paths = std::collections::HashSet::new();
    let mut lines = patch.lines().peekable();
    let header = regex::Regex::new(r"^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@").unwrap();
    while let Some(line) = lines.next() {
        if line.starts_with("diff --git ") || line.starts_with("index ") {
            continue;
        }
        let old = line.strip_prefix("--- ").ok_or_else(invalid)?;
        let new = lines
            .next()
            .and_then(|l| l.strip_prefix("+++ "))
            .ok_or_else(invalid)?;
        let name = old.strip_prefix("a/").unwrap_or(old);
        let destination = new.strip_prefix("b/").unwrap_or(new);
        let create = old == "/dev/null";
        let delete = new == "/dev/null";
        if (create && delete) || (!create && !delete && name != destination) {
            return Err(invalid());
        }
        let path = ws.target(if create { destination } else { name })?;
        if !paths.insert(comparable(&path)) || files.len() >= 64 {
            return Err(invalid());
        }
        let mut hunks = vec![];
        while lines.peek().is_some_and(|s| s.starts_with("@@ ")) {
            let cap = header.captures(lines.next().unwrap()).ok_or_else(invalid)?;
            let number = |n| {
                cap.get(n).map_or(Ok(1), |m| {
                    m.as_str().parse::<usize>().map_err(|_| invalid())
                })
            };
            let (mut before, mut after) = (number(2)?, number(4)?);
            let start = if before == 0 {
                number(1)?
            } else {
                number(1)?.checked_sub(1).ok_or_else(invalid)?
            };
            let mut block = vec![];
            while before > 0 || after > 0 {
                let row = lines.next().ok_or_else(invalid)?;
                let marker = row.as_bytes().first().ok_or_else(invalid)?;
                if !matches!(marker, b' ' | b'-' | b'+') {
                    return Err(invalid());
                }
                if *marker != b'+' {
                    before = before.checked_sub(1).ok_or_else(invalid)?
                }
                if *marker != b'-' {
                    after = after.checked_sub(1).ok_or_else(invalid)?
                }
                block.push(row)
            }
            hunks.push(Hunk {
                start,
                lines: block,
            });
        }
        if hunks.is_empty() {
            return Err(invalid());
        }
        files.push(Diff {
            path,
            hunks,
            create,
            delete,
        });
    }
    if files.is_empty() {
        return Err(invalid());
    }
    Ok(files)
}
impl Workspace {
    pub(crate) fn batch_paths(&self, edits: &V) -> Result<Vec<PathBuf>> {
        edits
            .as_array()
            .filter(|rows| (1..=200).contains(&rows.len()))
            .ok_or_else(bad)?
            .iter()
            .map(|r| self.target(string(&r["path"])))
            .collect()
    }
    pub(crate) fn patch_paths(&self, text: &str) -> Result<Vec<String>> {
        Ok(parse(self, text)?
            .into_iter()
            .map(|d| d.path.to_string_lossy().replace('\\', "/"))
            .collect())
    }
}
impl Receipts {
    pub(super) fn apply(&mut self, ws: &Workspace, text: &str) -> Result<String> {
        self.apply_with(ws, text, |_| {})
    }
    fn apply_with(
        &mut self,
        ws: &Workspace,
        text: &str,
        before: impl FnMut(usize),
    ) -> Result<String> {
        let mut plans = vec![];
        for diff in parse(ws, text)? {
            let old = if diff.create {
                match ws.dir.symlink_metadata(&diff.path) {
                    Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                    _ => return Err(invalid()),
                }
                String::new()
            } else {
                String::from_utf8(self.checked(ws, &diff.path)?).map_err(|_| invalid())?
            };
            let lines = old.lines().collect::<Vec<_>>();
            let mut out = vec![];
            let mut cursor = 0;
            for hunk in diff.hunks {
                out.extend_from_slice(lines.get(cursor..hunk.start).ok_or_else(invalid)?);
                cursor = hunk.start;
                for row in hunk.lines {
                    if !row.starts_with('+') {
                        if lines.get(cursor) != Some(&&row[1..]) {
                            return Err(invalid());
                        }
                        cursor += 1;
                    }
                    if !row.starts_with('-') {
                        out.push(&row[1..])
                    }
                }
            }
            out.extend_from_slice(&lines[cursor..]);
            let eol = if old.contains("\r\n") { "\r\n" } else { "\n" };
            let mut new = out.join(eol);
            if diff.delete && !out.is_empty() {
                return Err(invalid());
            }
            if (diff.create || old.ends_with('\n')) && !out.is_empty() {
                new.push_str(eol)
            }
            if new.len() > 262144 {
                return Err(invalid());
            }
            plans.push(Change {
                path: diff.path,
                old: (!diff.create).then_some(old),
                new: (!diff.delete).then_some(new),
            })
        }
        self.commit(ws, plans, before)
    }
    pub(super) fn batch_edit(&mut self, ws: &Workspace, edits: &V) -> Result<String> {
        let paths = ws.batch_paths(edits)?;
        let mut plans: Vec<(PathBuf, String, String)> = vec![];
        for (p, edit) in paths.into_iter().zip(crate::store::list(edits)) {
            let i = if let Some(i) = plans
                .iter()
                .position(|plan| comparable(&plan.0) == comparable(&p))
            {
                i
            } else {
                if plans.len() >= 50 {
                    return Err(bad());
                }
                let old = String::from_utf8(self.checked(ws, &p)?).map_err(|_| bad())?;
                plans.push((p, old.clone(), old));
                plans.len() - 1
            };
            let change = replace(&plans[i].2, edit)?;
            if change.len() > 262144 {
                return Err(bad());
            }
            plans[i].2 = change;
        }
        self.commit(
            ws,
            plans
                .into_iter()
                .map(|(path, old, new)| Change {
                    path,
                    old: Some(old),
                    new: Some(new),
                })
                .collect(),
            |_| {},
        )
    }
    fn commit(
        &mut self,
        ws: &Workspace,
        plans: Vec<Change>,
        mut before: impl FnMut(usize),
    ) -> Result<String> {
        // 整批先验证。发生提交错误时只回滚仍为本次写入内容的文件，保留外部编辑。
        let apply = |state: &mut Self, p: &Path, was: &Option<String>, want: &Option<String>| {
            if was.is_none()
                && !matches!(ws.dir.symlink_metadata(p),Err(e) if e.kind()==io::ErrorKind::NotFound)
            {
                return Err(stale());
            }
            state.execute(
                ws,
                if want.is_some() {
                    "write_file"
                } else {
                    "delete_file"
                },
                &json!({"path":p,"content":want}),
            )
        };
        for (i, change) in plans.iter().enumerate() {
            before(i);
            if let Err(err) = apply(self, &change.path, &change.old, &change.new) {
                let mut failed = false;
                for prior in plans[..i].iter().rev() {
                    if let Some(expected) = &prior.new {
                        let Ok(snap) = ws.snapshot(&prior.path) else {
                            failed = true;
                            continue;
                        };
                        if snap.0 != expected.as_bytes() {
                            failed = true;
                            continue;
                        }
                        self.0.insert(ws.root.join(&prior.path), snap);
                    }
                    failed |= apply(self, &prior.path, &prior.new, &prior.old).is_err();
                }
                if failed {
                    return Err(ToolError::new(
                        "rollback_failed",
                        "Inspect modified files before retrying.",
                    ));
                }
                return Err(err);
            }
        }
        Ok(format!("Patched {} files.", plans.len()))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_batch() {
        let dir = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
        let ws = Workspace::open(dir.path().into()).unwrap();
        let mut state = Receipts::default();
        fs::write(dir.path().join("a"), "ab").unwrap();
        state
            .execute(&ws, "read_file", &json!({"path":"a"}))
            .unwrap();
        let mut edits = json!({"edits":[{"path":"a","old_string":"a","new_string":"c"},{"path":"a","old_string":"x","new_string":"d"}]});
        assert!(state.execute(&ws, "batch_edit", &edits).is_err());
        assert_eq!(fs::read_to_string(dir.path().join("a")).unwrap(), "ab");
        edits["edits"][1]["old_string"] = json!("b");
        state.execute(&ws, "batch_edit", &edits).unwrap();
        assert_eq!(fs::read_to_string(dir.path().join("a")).unwrap(), "cd");
    }
    #[test]
    fn batch() {
        let dir = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
        let ws = Workspace::open(dir.path().into()).unwrap();
        fs::write(dir.path().join("a"), "one\n").unwrap();
        fs::write(dir.path().join("b"), "two\n").unwrap();
        let mut state = Receipts::default();
        let patch =
            "--- a/a\n+++ b/a\n@@ -1 +1 @@\n-one\n+A\n--- a/b\n+++ b/b\n@@ -1 +1 @@\n-two\n+B\n";
        for p in ["a", "b"] {
            state.execute(&ws, "read_file", &json!({"path":p})).unwrap();
        }
        assert!(state.apply(&ws, &patch.replace("-two", "-bad")).is_err());
        assert_eq!(fs::read_to_string(dir.path().join("a")).unwrap(), "one\n");
        let fail = state.apply_with(&ws, patch, |i| {
            if i == 1 {
                fs::write(dir.path().join("b"), "external\n").unwrap()
            }
        });
        assert!(fail.is_err());
        assert_eq!(fs::read_to_string(dir.path().join("a")).unwrap(), "one\n");
        assert_eq!(
            fs::read_to_string(dir.path().join("b")).unwrap(),
            "external\n"
        );
        fs::write(dir.path().join("b"), "two\n").unwrap();
        for p in ["a", "b"] {
            state.execute(&ws, "read_file", &json!({"path":p})).unwrap();
        }
        state.apply(&ws, patch).unwrap();
        assert_eq!(fs::read_to_string(dir.path().join("b")).unwrap(), "B\n");
        assert_eq!(fs::read_to_string(dir.path().join("a")).unwrap(), "A\n");
    }
}
#[test]
fn create_delete_rollback() {
    let dir = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let ws = Workspace::open(dir.path().into()).unwrap();
    let mut state = Receipts::default();
    let patch = "--- /dev/null\n+++ b/new\n@@ -0,0 +1 @@\n+created\n--- a/old\n+++ /dev/null\n@@ -1 +0,0 @@\n-old\n";
    fs::write(dir.path().join("old"), "old\n").unwrap();
    assert_eq!(state.apply(&ws, patch).unwrap_err().code, "read_required");
    state
        .execute(&ws, "read_file", &json!({"path":"old"}))
        .unwrap();
    assert!(
        state
            .apply_with(&ws, patch, |i| if i == 1 {
                fs::write(dir.path().join("old"), "outside\n").unwrap()
            })
            .is_err()
    );
    assert!(!dir.path().join("new").exists());
    assert_eq!(
        fs::read_to_string(dir.path().join("old")).unwrap(),
        "outside\n"
    );
    state
        .execute(&ws, "read_file", &json!({"path":"old"}))
        .unwrap();
    state
        .apply(&ws, &patch.replace("-old", "-outside"))
        .unwrap();
    assert_eq!(
        fs::read_to_string(dir.path().join("new")).unwrap(),
        "created\n"
    );
    assert!(!dir.path().join("old").exists());
    assert!(state.apply(&ws, patch).is_err());
}
