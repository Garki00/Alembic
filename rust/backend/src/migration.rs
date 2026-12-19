use crate::{
    store::{list, pick, string},
    workspace::{app_home, comparable, default_home},
};
use serde_json::{Value as V, json};
use std::{
    fs,
    io::{self, Error, Result},
    path::Path,
};

fn invalid() -> Error {
    Error::other("源数据无效或目标目录不可用")
}
fn read(path: &Path) -> Result<V> {
    let bytes = fs::read(path)?;
    Ok(serde_json::from_slice(
        bytes.strip_prefix(&[239, 187, 191]).unwrap_or(&bytes),
    )?)
}
fn transform(old: &V) -> Result<V> {
    let mut providers: Vec<V> = vec![];
    let mut active = None;
    for entry in old["models"].as_array().ok_or_else(invalid)? {
        let model = string(&entry["model"]).trim();
        if model.is_empty() {
            return Err(invalid());
        }
        let name = entry["provider"]
            .as_str()
            .filter(|v| !v.trim().is_empty())
            .unwrap_or("custom")
            .trim();
        let url = string(&entry["base_url"]).trim();
        let key = string(&entry["api_key"]);
        let idx = providers
            .iter()
            .position(|p| p["provider"] == name && p["base_url"] == url && p["api_key"] == key)
            .unwrap_or(providers.len());
        if idx == providers.len() {
            let slug = name
                .chars()
                .map(|c| {
                    if c.is_ascii_alphanumeric() {
                        c.to_ascii_lowercase()
                    } else {
                        '-'
                    }
                })
                .collect::<String>();
            providers.push(json!({"id":format!("prov-{}-{slug}",idx+1),"provider":name,"base_url":url,"api_key":key,"name":"","models":[]}));
        }
        let p = &mut providers[idx];
        if list(&p["models"]).iter().any(|m| m["model"] == model) {
            continue;
        }
        let mut row = pick(
            entry,
            "id name model temperature kind supports_reasoning thinking_levels max_output_tokens context_length supports_images",
        );
        if string(&row["id"]).is_empty() {
            row["id"] = json!(uuid::Uuid::new_v4().to_string())
        }
        if list(&p["models"]).iter().any(|m| m["id"] == row["id"]) {
            return Err(invalid());
        }
        row["thinking"] = json!("none");
        if row["kind"] != "image" && (active.is_none() || row["id"] == old["active_id"]) {
            active = Some((p["id"].clone(), row["id"].clone()))
        }
        p["models"].as_array_mut().unwrap().push(row);
    }
    let (provider, model) = active.unwrap_or((json!(""), json!("")));
    Ok(
        json!({"version":2,"providers":providers,"active_provider_id":provider,"active_model_id":model}),
    )
}
fn convert(data: &Path) -> Result<()> {
    let models = data.join("models.json");
    if models.try_exists()? {
        let v = read(&models)?;
        if v.get("providers").is_none() && v.get("models").is_some() {
            fs::write(models, serde_json::to_vec(&transform(&v)?)?)?;
        }
    }
    let prefs = data.join("preferences.json");
    let prompts = data.join("prompts.json");
    if prefs.try_exists()? && !prompts.try_exists()? {
        let mut v = read(&prefs)?;
        let content = string(&v["custom_system_prompt"]).replace('\0', "");
        if !content.trim().is_empty() {
            let id = uuid::Uuid::new_v4().to_string();
            let prompt = json!({"selected":id,"prompts":[{"id":id,"name":"旧版系统提示词","content":content}]});
            fs::write(prompts, serde_json::to_vec(&prompt)?)?;
            v.as_object_mut()
                .ok_or_else(invalid)?
                .remove("custom_system_prompt");
            fs::write(prefs, serde_json::to_vec(&v)?)?;
        }
    }
    // 迁移副本不得自动执行外部服务或历史定时任务。
    let extensions = data.join("extensions.json");
    if extensions.try_exists()? {
        let mut config = read(&extensions)?;
        if let Some(mcp) = config.get_mut("mcp") {
            for row in mcp.as_object_mut().ok_or_else(invalid)?.values_mut() {
                row.as_object_mut()
                    .ok_or_else(invalid)?
                    .insert("enabled".into(), json!(false));
            }
        }
        fs::write(extensions, serde_json::to_vec(&config)?)?;
    }
    let sqlite = data.join("automations.sqlite3");
    if sqlite.try_exists()? {
        let db = rusqlite::Connection::open(sqlite).map_err(|_| invalid())?;
        db.execute_batch("BEGIN IMMEDIATE; UPDATE tasks SET manual=0,next_at=NULL,status=CASE WHEN status='ended' THEN status ELSE 'paused' END; COMMIT;").map_err(|_|invalid())?;
    }
    Ok(())
}
fn copy(source: &Path, dest: &Path, depth: u32) -> Result<()> {
    if depth > 64 || !crate::http::extensions::regular(source) {
        return Err(invalid());
    }
    if source.is_dir() {
        fs::create_dir(dest)?;
        for item in fs::read_dir(source)? {
            let entry = item?;
            let name = entry.file_name();
            match name.to_str().ok_or_else(invalid)? {
                "automations.lock" => continue,
                "automations.sqlite3-wal"
                | "automations.sqlite3-shm"
                | "automations.sqlite3-journal" => return Err(invalid()),
                _ => copy(&entry.path(), &dest.join(name), depth + 1)?,
            }
        }
    } else {
        // 不复制源目录 ACL，目标文件继承独立数据目录的权限。
        let mut file = fs::File::create_new(dest)?;
        io::copy(&mut fs::File::open(source)?, &mut file)?;
        if depth == 1 && dest.extension().is_some_and(|s| s == "json") && !read(dest)?.is_object() {
            return Err(invalid());
        }
    }
    Ok(())
}
pub fn check_desktop_home() -> Result<()> {
    if std::env::var_os("ALEMBIC_HOME").is_none_or(|s| s.is_empty()) {
        return Err(invalid());
    }
    // JS 的字符串比较无法识别指向旧数据目录的联接点，启动前按实际路径再次检查。
    let target = comparable(&app_home().map_err(|_| invalid())?);
    let legacy = comparable(&default_home().map_err(|_| invalid())?);
    if target.starts_with(&legacy) || legacy.starts_with(&target) {
        return Err(invalid());
    }
    Ok(())
}

pub fn import(source: &Path) -> Result<()> {
    check_desktop_home()?;
    let source = source.canonicalize()?;
    let home = app_home().map_err(|_| invalid())?;
    let target = comparable(&home);
    let root = comparable(&source);
    if target.starts_with(&root) || root.starts_with(&target) {
        return Err(invalid());
    }
    fs::create_dir_all(&home)?;
    if home.canonicalize()? != home || fs::read_dir(&home)?.next().is_some() {
        return Err(invalid());
    }
    let stage = tempfile::tempdir_in(&home)?;
    let mut names = vec![];
    for name in ["data", "memory"] {
        let dir = source.join(name);
        if !dir.try_exists()? {
            continue;
        }
        if !dir.is_dir() {
            return Err(invalid());
        }
        copy(&dir, &stage.path().join(name), 0)?;
        names.push(name)
    }
    if names.is_empty() {
        return Err(invalid());
    }
    convert(&stage.path().join("data"))?;
    for (idx, name) in names.iter().enumerate() {
        if let Err(e) = fs::rename(stage.path().join(name), home.join(name)) {
            for prior in names[..idx].iter().rev() {
                fs::rename(home.join(prior), stage.path().join(prior))?
            }
            return Err(e);
        }
    }
    Ok(())
}
