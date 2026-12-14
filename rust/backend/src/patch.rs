use super::*;
use serde_json::json;
fn invalid() -> ToolError {
    ToolError::new(
        "bad_patch",
        "Expected a matching unified diff for existing UTF-8 files.",
    )
}
struct Diff<'a> {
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
        if name != new.strip_prefix("b/").unwrap_or(new) {
            return Err(invalid());
        }
        let path = ws.target(name)?;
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
        files.push(Diff { path, hunks });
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
            let old = String::from_utf8(self.checked(ws, &diff.path)?).map_err(|_| invalid())?;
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
            if old.ends_with('\n') && !out.is_empty() {
                new.push_str(eol)
            }
            if new.len() > 262144 {
                return Err(invalid());
            }
            plans.push((diff.path, old, new))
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
        self.commit(ws, plans, |_| {})
    }
    fn commit(
        &mut self,
        ws: &Workspace,
        plans: Vec<(PathBuf, String, String)>,
        mut before: impl FnMut(usize),
    ) -> Result<String> {
        // 整批先验证。发生提交错误时只回滚仍为本次写入内容的文件，保留外部编辑。
        for (i, (p, _, new)) in plans.iter().enumerate() {
            before(i);
            if let Err(err) = self.execute(ws, "write_file", &json!({"path":p,"content":new})) {
                let mut failed = false;
                for (prior, old, expected) in plans[..i].iter().rev() {
                    if let Ok(snap) = ws.snapshot(prior)
                        && snap.0 == expected.as_bytes()
                    {
                        self.0.insert(ws.root.join(prior), snap);
                        failed |= self
                            .execute(ws, "write_file", &json!({"path":prior,"content":old}))
                            .is_err();
                    } else {
                        failed = true
                    }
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
