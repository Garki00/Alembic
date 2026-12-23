use super::*;
fn bad() -> ToolError {
    ToolError::new("bad_arguments", "Expected valid Git arguments.")
}
pub(crate) fn subjects(ws: &Workspace, name: &str, args: &Value) -> Result<Vec<String>> {
    if !ws.resolve(".git")?.metadata.is_dir() {
        return Err(ToolError::new(
            "not_repository",
            "Expected a repository at the workspace root.",
        ));
    }
    let mut paths = vec![];
    match name {
        "git_status" => {}
        "git_diff" => {
            if let Some(path) = args.get("path") {
                let raw = path.as_str().ok_or_else(bad)?;
                if !raw.is_empty() {
                    paths.push(ws.target(raw)?.to_string_lossy().replace('\\', "/"))
                }
            }
        }
        "git_commit" => {
            if let Some(files) = args.get("files") {
                for file in files.as_array().ok_or_else(bad)? {
                    let raw = file.as_str().ok_or_else(bad)?;
                    let path = ws.target(raw)?;
                    // 禁止把目录当作单个文件加入暂存区，避免隐式暂存未审批的文件。
                    if ws.command_root()?.join(&path).is_dir() {
                        return Err(bad());
                    }
                    paths.push(path.to_string_lossy().replace('\\', "/"));
                }
            }
        }
        _ => return Err(bad()),
    }
    if paths.is_empty() {
        paths.push(".".into())
    }
    Ok(paths)
}
#[cfg(windows)]
pub(crate) async fn execute(
    s: &crate::http::Server,
    ws: &Workspace,
    name: &str,
    args: &Value,
) -> Result<String> {
    let paths = subjects(ws, name, args)?;
    let quote = |v: &str| {
        if v.contains(['"', '\0', '\n', '\r']) || v.ends_with('\\') {
            Err(bad())
        } else {
            Ok(format!("\"{v}\""))
        }
    };
    let files = paths
        .iter()
        .map(|p| quote(p))
        .collect::<Result<Vec<_>>>()?
        .join(" ");
    let mut commands = vec![];
    match name {
        "git_status" => commands.push("status --short --branch".into()),
        "git_diff" => {
            let n = args
                .get("context")
                .map_or(Some(3), Value::as_u64)
                .filter(|n| *n <= 100)
                .ok_or_else(bad)?;
            let staged = if args
                .get("staged")
                .map_or(Some(false), Value::as_bool)
                .ok_or_else(bad)?
            {
                "--cached"
            } else {
                ""
            };
            commands.push(format!(
                "diff --no-ext-diff --no-textconv --no-color {staged} -U{n} -- {files}"
            ));
        }
        "git_commit" => {
            let message = quote(
                args["message"]
                    .as_str()
                    .map(str::trim)
                    .filter(|v| !v.is_empty())
                    .ok_or_else(bad)?,
            )?;
            if paths != ["."] {
                commands.push(format!("add -- {files}"))
            }
            commands.push(format!("commit --no-gpg-sign -m {message}"));
        }
        _ => return Err(bad()),
    }
    let sandbox = Windows::new(s.db.home.join("sandbox-tmp"))?;
    let vars = std::env::vars_os()
        .filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?)))
        .collect::<Vec<_>>();
    // 先检查整组参数，避免提交消息被策略拦截时已改变暂存区。
    let mut requests = Vec::new();
    for cmd in commands {
        let line = format!(
            "--no-pager --literal-pathspecs --git-dir=.git --work-tree=. -c core.hooksPath=NUL -c core.fsmonitor=false {cmd}"
        );
        let mut req = Request::prepare(
            ws,
            ".",
            &line,
            vars.iter().map(|(k, v)| (k.as_str(), v.as_str())),
        )?;
        req.git = true;
        for (k, v) in [
            ("GIT_CONFIG_NOSYSTEM", "1"),
            ("GIT_CONFIG_GLOBAL", "NUL"),
            ("GIT_TERMINAL_PROMPT", "0"),
            ("GIT_OPTIONAL_LOCKS", "0"),
        ] {
            req.environment.insert(k.into(), v.into());
        }
        requests.push(req);
    }
    let mut output = String::new();
    for req in requests {
        ws.command_root()?;
        let report = sandbox
            .spawn(req)?
            .wait(Default::default(), Some(std::time::Duration::from_secs(60)))
            .await?;
        output.push_str(&String::from_utf8_lossy(&report.stdout));
        output.push_str(&String::from_utf8_lossy(&report.stderr));
        if report.code != 0 {
            return Err(ToolError::new("git_failed", output));
        }
        if report.truncated {
            output.push_str("\nOutput truncated.")
        }
    }
    Ok(output)
}
