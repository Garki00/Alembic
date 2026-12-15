use super::*;
use calamine::Reader;
use quick_xml::events::Event;
use std::io::{Cursor, Read};
const MAX: u64 = 50_000_000;
fn malformed() -> ToolError {
    ToolError::new("parse_failed", "Could not extract document text.")
}
fn large() -> ToolError {
    ToolError::new("file_too_large", "Document exceeds extraction limits.")
}
#[derive(serde::Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Document {
    path: String,
    #[serde(default)]
    offset: usize,
    #[serde(default)]
    limit: usize,
}
impl ReadTool for Document {
    const NAME: &'static str = "read_document";
    const DESCRIPTION: &'static str = "Extract text from PDF, DOCX, XLSX, PPTX or text files. Offset and limit count characters, starting at zero.";
    fn run(self, ws: &Workspace) -> Result<String> {
        let entry = ws.resolve(&self.path)?;
        if entry.metadata.len() > MAX {
            return Err(large());
        }
        let mut bytes = vec![];
        ws.file(&entry)?
            .take(MAX + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| malformed())?;
        if bytes.len() as u64 > MAX {
            return Err(large());
        }
        let ext = entry
            .path
            .extension()
            .unwrap_or_default()
            .to_string_lossy()
            .to_ascii_lowercase();
        let text = match ext.as_str() {
            "pdf" => pdf_extract::extract_text_from_mem(&bytes).map_err(|_| malformed())?,
            "docx" | "pptx" | "xlsx" => office(ws, &ext, &bytes)?,
            "doc" | "ppt" | "xls" => {
                return Err(ToolError::new(
                    "legacy_format",
                    "Convert to a modern Office format first.",
                ));
            }
            "txt" | "md" | "markdown" | "csv" | "tsv" | "json" | "jsonl" | "log" | "xml"
            | "yaml" | "yml" | "ini" | "toml" | "cfg" | "conf" | "rst" | "py" | "js" | "ts"
            | "vue" | "css" | "html" | "htm" | "sql" | "sh" => {
                if bytes.contains(&0) {
                    return Err(ToolError::new("binary_file", "Expected text."));
                }
                String::from_utf8(bytes).map_err(|_| malformed())?
            }
            _ => {
                return Err(ToolError::new(
                    "unsupported_type",
                    "Unsupported document type.",
                ));
            }
        };
        ws.checkpoint()?;
        let total = text.chars().count();
        let limit = if self.limit == 0 {
            12000
        } else {
            self.limit.min(32000)
        };
        let body: String = text.chars().skip(self.offset).take(limit).collect();
        let next = self.offset.saturating_add(limit);
        let hint = if next < total {
            format!("\nNext offset: {next}")
        } else {
            String::new()
        };
        Ok(format!(
            "{} | {total} characters\n{body}{hint}",
            ext.to_uppercase()
        ))
    }
}
fn office(ws: &Workspace, ext: &str, bytes: &[u8]) -> Result<String> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|_| malformed())?;
    if archive.len() > 4096 {
        return Err(large());
    }
    let mut parts = vec![];
    let mut remaining = MAX;
    for i in 0..archive.len() {
        let item = archive.by_index_raw(i).map_err(|_| malformed())?;
        remaining = remaining.checked_sub(item.size()).ok_or_else(large)?;
        if ext == "docx" && item.name().map_err(|_| malformed())? == "word/document.xml" {
            parts.push((0, i))
        }
        if ext == "pptx"
            && let Some(n) = item
                .name()
                .map_err(|_| malformed())?
                .strip_prefix("ppt/slides/slide")
                .and_then(|s| s.strip_suffix(".xml"))
                .and_then(|s| s.parse::<usize>().ok())
        {
            parts.push((n, i))
        }
    }
    let mut out = String::new();
    if ext == "xlsx" {
        let mut book = calamine::Xlsx::new(Cursor::new(bytes)).map_err(|_| malformed())?;
        for name in book.sheet_names() {
            ws.checkpoint()?;
            out.push_str(&format!("[{name}]\n"));
            let range = book.worksheet_range(&name).map_err(|_| malformed())?;
            for row in range.rows().take(300) {
                for cell in row {
                    out.push_str(&cell.to_string());
                    out.push('\t');
                    if out.len() > MAX as usize {
                        return Err(large());
                    }
                }
                out.push('\n');
            }
        }
        return Ok(out);
    }
    if parts.is_empty() {
        return Err(malformed());
    }
    parts.sort_unstable();
    for (num, i) in parts.into_iter().take(300) {
        ws.checkpoint()?;
        if num > 0 {
            out.push_str(&format!("[Slide {num}]\n"))
        }
        let mut xml = String::new();
        archive
            .by_index(i)
            .map_err(|_| malformed())?
            .take(MAX + 1)
            .read_to_string(&mut xml)
            .map_err(|_| malformed())?;
        if xml.len() > MAX as usize {
            return Err(large());
        }
        let mut reader = quick_xml::Reader::from_str(&xml);
        loop {
            match reader.read_event().map_err(|_| malformed())? {
                Event::Start(t) if t.local_name().as_ref() == "t" => {
                    let raw = reader.read_text(t.name()).map_err(|_| malformed())?;
                    out.push_str(&quick_xml::escape::unescape(&raw).map_err(|_| malformed())?);
                }
                Event::End(t) if t.local_name().as_ref() == "p" => out.push('\n'),
                Event::Empty(t) if t.local_name().as_ref() == "tab" => out.push('\t'),
                Event::Eof => break,
                _ => {}
            }
        }
    }
    Ok(out)
}
