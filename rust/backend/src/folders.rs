use super::*;
use crate::workspace::comparable;
use std::{
    fs,
    path::{Path as FsPath, PathBuf},
};
fn folder(db: &Store, p: &FsPath) -> Result<PathBuf> {
    if !p.is_absolute() || !p.is_dir() {
        return Err(Code::BAD_REQUEST);
    }
    let path = p.canonicalize().map_err(|_| Code::BAD_REQUEST)?;
    if comparable(&path).starts_with(comparable(&db.home)) {
        return Err(Code::FORBIDDEN);
    }
    Ok(path)
}
fn display(path: &FsPath) -> String {
    let s = path.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else {
        s.trim_start_matches(r"\\?\").into()
    }
}
pub(super) async fn browse(State(s): State<App>, Query(q): Query<HashMap<String, String>>) -> Data {
    tokio::task::spawn_blocking(move || {
        let mut dirs = vec![];
        let raw = q.get("path").filter(|p| !p.is_empty());
        #[cfg(windows)]
        if raw.is_none() {
            for drive in 'C'..='Z' {
                let path = format!("{drive}:\\");
                if FsPath::new(&path).is_dir() {
                    dirs.push(json!({"name":format!("{drive}:"),"path":path}))
                }
            }
            return Ok(Json(json!({"dirs":dirs,"path":"","parent":null})));
        }
        let root = raw.map(PathBuf::from).or_else(env::home_dir).ok_or(BAD)?;
        let root = folder(&s.db, &root)?;
        for child in fs::read_dir(&root).map_err(|_| Code::BAD_REQUEST)? {
            let p = child.map_err(|_| Code::BAD_REQUEST)?.path();
            let Some(name) = p.file_name().and_then(|x| x.to_str()) else {
                continue;
            };
            if name.starts_with('.')
                || matches!(name, "node_modules" | "__pycache__")
                || !extensions::regular(&p)
                || folder(&s.db, &p).is_err()
            {
                continue;
            }
            dirs.push(json!({"path":display(&p),"name":name}));
        }
        dirs.sort_by_cached_key(|v| string(&v["name"]).to_lowercase());
        Ok(Json(
            json!({"path":display(&root),"parent":root.parent().map(display),"dirs":dirs}),
        ))
    })
    .await
    .map_err(|_| BAD)?
}
pub(super) async fn pick_workspace(State(s): State<App>, Json(input): Json<V>) -> Data {
    if !input.is_object() || input.get("initial").is_some_and(|p| !p.is_string()) {
        return Err(INVALID);
    }
    let initial = string(&input["initial"]);
    let initial = if initial.is_empty() {
        None
    } else {
        Some(folder(&s.db, FsPath::new(initial))?)
    };
    #[cfg(windows)]
    {
        let chosen = tokio::task::spawn_blocking(move || {
            let dialog = rfd::FileDialog::new().set_title("选择工作区目录");
            let dialog = if let Some(p) = initial {
                dialog.set_directory(p)
            } else {
                dialog
            };
            dialog.pick_folder()
        })
        .await
        .map_err(|_| BAD)?;
        let path = chosen.map(|p| folder(&s.db, &p)).transpose()?;
        Ok(Json(
            json!({"cancelled":path.is_none(),"path":path.as_deref().map(display).unwrap_or_default()}),
        ))
    }
    #[cfg(not(windows))]
    {
        let _ = initial;
        Err(Code::NOT_IMPLEMENTED)
    }
}
