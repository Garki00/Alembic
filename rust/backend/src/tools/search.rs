use super::{ReadTool, bounded, root, size, text};
use crate::{Result, ToolError, Workspace, workspace::Entry};
use glob::{MatchOptions, Pattern};
use regex::RegexBuilder;
use schemars::JsonSchema;
use serde::Deserialize;

const MAX_SCAN: usize = 3000;
const SKIP: &[&str] = &[
    ".git",
    ".venv",
    "venv",
    "node_modules",
    "__pycache__",
    ".mypy_cache",
    ".pytest_cache",
    ".ruff_cache",
    "dist",
    "build",
    ".tmp",
    ".alembic",
    "target",
];

fn glob(raw: &str) -> Result<Pattern> {
    Pattern::new(&raw.replace('\\', "/"))
        .map_err(|_| ToolError::new("bad_pattern", "Invalid filename pattern."))
}

fn matches(pattern: &Pattern, path: &str) -> bool {
    pattern.matches_with(
        path,
        MatchOptions {
            case_sensitive: !cfg!(windows),
            require_literal_separator: false,
            require_literal_leading_dot: false,
        },
    )
}

#[derive(Default)]
struct Scan {
    files: usize,
    limited: bool,
    skipped: usize,
}

/// Walk directories iteratively and never pass unvalidated paths to the visitor.
fn scan(
    ws: &Workspace,
    base: Entry,
    mut visit: impl FnMut(&Entry, &str) -> Result<bool>,
) -> Result<Scan> {
    let prefix = base.path.clone();
    let mut pending = vec![base];
    let mut stats = Scan::default();
    while let Some(item) = pending.pop() {
        ws.checkpoint()?;
        if item.metadata.is_dir() {
            let children = ws.children(&item)?;
            for child in children.into_iter().rev() {
                if child.metadata.is_dir() && SKIP.contains(&child.name().as_str()) {
                    continue;
                }
                pending.push(child);
            }
            continue;
        }
        if stats.files == MAX_SCAN {
            stats.limited = true;
            break;
        }
        stats.files += 1;
        let relative = item
            .path
            .strip_prefix(&prefix)
            .map_err(|_| ToolError::new("path_escape", "Invalid traversal."))?
            .to_string_lossy()
            .replace('\\', "/");
        match visit(&item, &relative) {
            Ok(true) => (),
            Ok(false) => {
                stats.limited = true;
                break;
            }
            Err(e) if e.code == "binary_file" || e.code == "read_failed" => stats.skipped += 1,
            Err(e) => return Err(e),
        }
    }
    Ok(stats)
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct FindFiles {
    /// Glob or case-insensitive filename substring.
    pattern: String,
    #[serde(default = "root")]
    path: String,
    /// Maximum results, capped at 300.
    #[serde(default = "find_limit")]
    max_results: usize,
}
fn find_limit() -> usize {
    100
}

impl ReadTool for FindFiles {
    const NAME: &'static str = "find_files";
    const DESCRIPTION: &'static str =
        "Find files by name or relative path, including recursive ** patterns.";
    fn run(self, ws: &Workspace) -> Result<String> {
        let raw = self.pattern.trim();
        if raw.is_empty() {
            return Err(ToolError::new(
                "empty_pattern",
                "Pattern must not be empty.",
            ));
        }
        let pattern = if raw.contains(['*', '?', '[', ']']) {
            Some(glob(raw)?)
        } else {
            None
        };
        let needle = raw.to_lowercase();
        let base = ws.resolve(&self.path)?;
        if !base.metadata.is_dir() {
            return Err(ToolError::new("not_a_directory", "Expected a directory."));
        }
        let limit = self.max_results.clamp(1, 300);
        let mut lines = Vec::new();
        let stats = scan(ws, base, |entry, relative| {
            let name = entry.name();
            let matched = match &pattern {
                Some(p) => matches(p, relative) || matches(p, &name),
                None => name.to_lowercase().contains(&needle),
            };
            if matched {
                lines.push(format!("{relative}  ({})", size(entry.metadata.len())))
            }
            Ok(lines.len() < limit)
        })?;
        let count = lines.len();
        lines.insert(
            0,
            format!(
                "Matches for {raw}: {count} files found ({} scanned)",
                stats.files
            ),
        );
        if count == 0 {
            lines.push("No matching files.".into())
        }
        if stats.limited {
            lines.push("…Result or scan limit reached. Narrow the search.".into())
        }
        Ok(bounded(lines))
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct SearchFiles {
    /// Rust regular expression, without look-around or backreferences.
    pattern: String,
    #[serde(default = "root")]
    path: String,
    /// Optional filename glob.
    #[serde(default)]
    glob: String,
    /// Maximum matches, capped at 200.
    #[serde(default = "search_limit")]
    max_results: usize,
}
fn search_limit() -> usize {
    50
}

impl ReadTool for SearchFiles {
    const NAME: &'static str = "search_files";
    const DESCRIPTION: &'static str = "Search workspace text files by regular expression. Return paths, line numbers and snippets.";
    fn run(self, ws: &Workspace) -> Result<String> {
        let regex = RegexBuilder::new(&self.pattern)
            .size_limit(4 * 1024 * 1024)
            .build()
            .map_err(|_| {
                ToolError::new("bad_pattern", "Invalid or unsupported regular expression.")
            })?;
        let filter = if self.glob.is_empty() {
            None
        } else {
            Some(glob(&self.glob)?)
        };
        let mut lines = Vec::new();
        let mut skipped_rows = 0usize;
        let limit = self.max_results.clamp(1, 200);
        let stats = scan(ws, ws.resolve(&self.path)?, |entry, _| {
            if filter.as_ref().is_some_and(|p| !matches(p, &entry.name())) {
                return Ok(true);
            }
            let reader = text::reader(ws.file(entry)?)?;
            text::lines(reader, |i, line| {
                ws.checkpoint()?;
                let Some(line) = line else {
                    skipped_rows += 1;
                    return Ok(true);
                };
                if regex.is_match(line) {
                    let mut chars = line.trim().chars();
                    let mut snippet: String = chars.by_ref().take(200).collect();
                    if chars.next().is_some() {
                        snippet.push('…')
                    }
                    lines.push(format!("{}:{i}: {snippet}", entry.display()));
                }
                Ok(lines.len() < limit)
            })?;
            Ok(lines.len() < limit)
        })?;
        if lines.is_empty() {
            lines.push(format!("No matches. Scanned {} files.", stats.files))
        }
        if stats.limited {
            lines.push("…Result or scan limit reached. Narrow the search.".into())
        }
        if stats.skipped > 0 || skipped_rows > 0 {
            lines.push(format!(
                "Skipped {} binary or unreadable files and {skipped_rows} oversized lines.",
                stats.skipped
            ))
        }
        Ok(bounded(lines))
    }
}
