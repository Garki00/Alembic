use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value as V, json};
use std::io::{Read, Write};
fn kind(name: &str) -> &'static str {
    match name
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_lowercase()
        .as_str()
    {
        "jpg" | "jpeg" | "png" | "webp" | "gif" | "bmp" | "tif" | "tiff" => "image",
        "pdf" | "docx" | "xlsx" | "pptx" => "document",
        _ => "file",
    }
}
impl Workspace {
    pub(crate) fn upload(&self, sid: &str, name: &str, data: &[u8]) -> Result<V> {
        if data.is_empty()
            || data.len() > 20 * 1024 * 1024
            || name.is_empty()
            || name.contains(['/', '\\'])
            || name.chars().any(char::is_control)
            || sid.is_empty()
            || sid.starts_with('.')
            || !sid
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"_.-".contains(&c))
        {
            return Err(escape());
        }
        check_name(name)?;
        self.save_asset(&[".alembic", "attachments", sid], name, data)
    }
    pub(crate) fn generated(&self, data: &[u8]) -> Result<V> {
        let mime = image_type(data)?;
        self.save_asset(&[".alembic", "generated"], &format!("image.{mime}"), data)
    }
    fn save_asset(&self, parts: &[&str], name: &str, data: &[u8]) -> Result<V> {
        if !self.still_bound() {
            return Err(escape());
        }
        let mut dir = PathBuf::new();
        for piece in parts {
            dir.push(piece);
            let raw = dir.to_str().ok_or_else(escape)?;
            match self.resolve(raw) {
                Ok(e) if e.metadata.is_dir() => {}
                Err(e) if e.code == "not_found" => {
                    self.dir.create_dir(&dir).map_err(access_error)?;
                    self.resolve(raw)?;
                }
                _ => return Err(escape()),
            }
        }
        let path = dir.join(format!("{}-{name}", uuid::Uuid::new_v4()));
        let mut file = self
            .dir
            .open_with(
                &path,
                cap_std::fs::OpenOptions::new().write(true).create_new(true),
            )
            .map_err(access_error)?;
        if let Err(e) = file.write_all(data).and_then(|_| file.sync_all()) {
            drop(file);
            let _ = self.dir.remove_file(&path);
            return Err(access_error(e));
        }
        Ok(
            json!({"path":path.to_string_lossy().replace('\\',"/"),"size":data.len(),"name":name,"kind":kind(name)}),
        )
    }
    pub(crate) fn image_data(&self, e: &Entry) -> Result<(&'static str, Vec<u8>)> {
        let mut data = vec![];
        self.file(e)?
            .take(8_000_001)
            .read_to_end(&mut data)
            .map_err(access_error)?;
        if data.len() > 8_000_000 {
            return Err(ToolError::new("image_too_large", "Image exceeds 8 MB."));
        }
        Ok((image_type(&data)?, data))
    }
    pub(crate) fn image_url(&self, e: &Entry) -> Result<String> {
        let (mime, data) = self.image_data(e)?;
        Ok(format!(
            "data:image/{mime};base64,{}",
            STANDARD.encode(data)
        ))
    }
    pub(crate) fn attachments(
        &self,
        paths: &[V],
        message: &str,
        images: bool,
    ) -> Result<(String, Vec<String>)> {
        let mut lines = vec!["[Attached files]".to_owned()];
        let mut urls = vec![];
        for raw in paths {
            let e = self.resolve(raw.as_str().ok_or_else(escape)?)?;
            if !e.metadata.is_file() {
                return Err(escape());
            }
            let t = kind(&e.name());
            lines.push(format!(
                "- {} ({t}, {} bytes)",
                e.display(),
                e.metadata.len()
            ));
            if images && t == "image" {
                urls.push(self.image_url(&e)?)
            }
        }
        lines.push("[/Attached files]\n".into());
        lines.push(
            if message.trim().is_empty() {
                "Please review the attached files."
            } else {
                message
            }
            .into(),
        );
        Ok((lines.join("\n"), urls))
    }
}
fn image_type(data: &[u8]) -> Result<&'static str> {
    let mime = if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        "png"
    } else if data.starts_with(b"\xff\xd8\xff") {
        "jpeg"
    } else if data.starts_with(b"GIF8") {
        "gif"
    } else if data.starts_with(b"RIFF") && data.get(8..12) == Some(b"WEBP") {
        "webp"
    } else {
        return Err(ToolError::new("bad_image", "Unsupported image."));
    };
    Ok(mime)
}
