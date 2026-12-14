use super::{ReadTool, bounded, root, size, text};
use crate::{Result, ToolError, Workspace};
use chrono::{DateTime, Local};
use schemars::JsonSchema;
use serde::Deserialize;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct ListDir {
    /// Workspace directory to inspect.
    #[serde(default = "root")]
    path: String,
}

impl ReadTool for ListDir {
    const NAME: &'static str = "list_dir";
    const DESCRIPTION: &'static str = "List visible files and directories, with directories first.";
    fn run(self, ws: &Workspace) -> Result<String> {
        let entry = ws.resolve(&self.path)?;
        let children = ws.children(&entry)?;
        let mut lines = vec![format!(
            "Directory: {} ({} entries)",
            entry.display(),
            children.len()
        )];
        for child in children.iter().take(300) {
            lines.push(if child.metadata.is_dir() {
                format!("{}/", child.name())
            } else {
                format!("{}  ({})", child.name(), size(child.metadata.len()))
            });
        }
        if children.len() > 300 {
            lines.push(format!(
                "…{} more entries not listed; narrow the directory scope.",
                children.len() - 300
            ))
        }
        Ok(bounded(lines))
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct FileStat {
    /// Workspace file or directory.
    #[serde(default = "root")]
    path: String,
}

impl ReadTool for FileStat {
    const NAME: &'static str = "file_stat";
    const DESCRIPTION: &'static str =
        "Get type, size, modification time and a line count for small text files.";
    fn run(self, ws: &Workspace) -> Result<String> {
        let entry = ws.resolve(&self.path)?;
        let meta = &entry.metadata;
        let kind = if meta.is_dir() { "directory" } else { "file" };
        let time: DateTime<Local> = meta
            .modified()
            .map_err(|_| ToolError::new("stat_failed", "Cannot read modification time."))?
            .into_std()
            .into();
        let mut output = format!(
            "Path: {}\nType: {kind}\nSize: {} ({} bytes)\nModified: {}",
            entry.display(),
            size(meta.len()),
            meta.len(),
            time.format("%Y-%m-%d %H:%M:%S")
        );
        if meta.is_file() {
            let ext = entry
                .path
                .extension()
                .and_then(|s| s.to_str())
                .filter(|s| !s.is_empty())
                .map(|s| format!(".{}", s.to_lowercase()))
                .unwrap_or_else(|| "(none)".into());
            output.push_str(&format!("\nExtension: {ext}"));
            if meta.len() <= 2_000_000
                && let Ok(reader) = text::reader(ws.file(&entry)?)
            {
                let count = text::lines(reader, |_, _| Ok(true))?;
                output.push_str(&format!("\nLines: {count}"));
            }
        }
        Ok(output)
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct ReadFile {
    /// Workspace text file.
    path: String,
    /// First line to show, starting at one.
    #[serde(default = "one")]
    offset: usize,
    /// Maximum number of lines to return. Use a range for files larger than 256 KiB.
    limit: Option<usize>,
}
fn one() -> usize {
    1
}

impl ReadTool for ReadFile {
    const NAME: &'static str = "read_file";
    const DESCRIPTION: &'static str = "Read numbered text lines. Whole-file reads are limited to 256 KiB and 25,000 estimated tokens.";
    fn run(self, ws: &Workspace) -> Result<String> {
        let entry = ws.resolve(&self.path)?;
        let file = ws.file(&entry)?;
        let reader = text::reader(file)?;
        if self.limit.is_none() && entry.metadata.len() > text::WHOLE {
            return Err(ToolError::new(
                "file_too_large",
                "File exceeds 256 KiB. Use offset and limit.",
            ));
        }
        let start = self.offset.max(1);
        let last = start.saturating_add(self.limit.unwrap_or(usize::MAX).max(1) - 1);
        let whole = start == 1 && self.limit.is_none();
        let mut rows = Vec::new();
        let mut used = 0;
        let mut partial = false;
        let mut clipped = None;
        let too_large = || {
            ToolError::new(
                "read_too_many_tokens",
                "Range exceeds 25,000 estimated tokens. Request fewer lines.",
            )
        };
        let total = text::lines(reader, |index, line| {
            ws.checkpoint()?;
            if index < start || index > last || partial {
                return Ok(true);
            }
            let line = line.ok_or_else(too_large)?;
            // 按整段权重计算，避免逐行取整在短行较多时高估。
            used += line.chars().map(text::weight).sum::<usize>() + usize::from(index > start);
            if used.div_ceil(3) > text::TOKENS {
                if !whole {
                    return Err(too_large());
                }
                partial = true;
                if rows.is_empty() {
                    let first = text::prefix(line, text::TOKENS * 3).to_owned();
                    clipped = Some((first.chars().count(), line.chars().count()));
                    rows.push(first)
                }
            } else {
                rows.push(line.to_owned())
            }
            Ok(true)
        })?;
        if total == 0 {
            return Ok(format!("File: {} (empty file, 0 lines)", entry.display()));
        }
        if start > total {
            return Err(ToolError::new(
                "offset_out_of_range",
                format!("Start line {start} is beyond the file's {total} lines."),
            ));
        }
        let end = start + rows.len() - 1;
        let width = end.to_string().len();
        let mut output = format!(
            "File: {} ({total} lines, showing {start}-{end})",
            entry.display()
        );
        for (i, line) in rows.iter().enumerate() {
            output.push_str(&format!("\n{:>width$}| {line}", i + start))
        }
        if let Some((shown, length)) = clipped {
            output.push_str(&format!(
                "\n…[partial view: showing the first {shown} of {length} characters]"
            ))
        } else if partial {
            output.push_str(&format!(
                "\n…[partial view: showing {end} of {total} lines]"
            ))
        }
        if end < total {
            output.push_str(&format!(
                "\n…{} more lines; continue with offset={}.",
                total - end,
                end + 1
            ))
        }
        Ok(output)
    }
}
