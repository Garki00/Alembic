use super::*;
use alembic_windows_sandbox::Process;
use std::{io::Read, sync::Arc, time::Duration};
use tokio::sync::mpsc;
pub struct Windows {
    scratch: PathBuf,
}
struct Tree(Arc<Process>);
impl Child for Tree {
    fn pid(&self) -> u32 {
        self.0.pid()
    }
    fn terminate_tree(&mut self) -> Result<()> {
        self.0.terminate().map_err(|_| unavailable())
    }
}
impl Windows {
    pub(crate) fn service(
        &self,
        exe: PathBuf,
        args: Vec<String>,
        vars: BTreeMap<String, String>,
    ) -> Result<(Running, std::io::PipeWriter)> {
        // 服务参数按 Windows argv 规则逐项编码，不交给命令解释器；工作目录和临时目录均按次隔离。
        let root = tempfile::tempdir_in(&self.scratch).map_err(|_| unavailable())?;
        let (reader, writer) = std::io::pipe().map_err(|_| unavailable())?;
        let quote = |s: String| {
            let mut out = String::from("\"");
            let mut slash = 0;
            for c in s.chars() {
                if c == '\\' {
                    slash += 1;
                    continue;
                }
                out.push_str(&"\\".repeat(if c == '"' { 2 * slash + 1 } else { slash }));
                slash = 0;
                out.push(c)
            }
            out.push_str(&"\\".repeat(2 * slash));
            out.push('"');
            out
        };
        let mut environment = BTreeMap::new();
        for key in [
            "SYSTEMROOT",
            "WINDIR",
            "SYSTEMDRIVE",
            "PATH",
            "PATHEXT",
            "USERPROFILE",
            "APPDATA",
            "LOCALAPPDATA",
            "PROGRAMFILES",
            "NUMBER_OF_PROCESSORS",
        ] {
            if let Ok(value) = std::env::var(key) {
                environment.insert(key.to_owned(), value);
            }
        }
        for (key, value) in vars {
            let key = key.to_ascii_uppercase();
            if environment.contains_key(&key)
                || key.starts_with("ALEMBIC_")
                || matches!(key.as_str(), "TEMP" | "TMP" | "TMPDIR" | "COMSPEC")
            {
                return Err(unavailable());
            }
            environment.insert(key, value);
        }
        let request = Request {
            root: root.path().to_owned(),
            service: Some((exe, reader, root)),
            git: false,
            terminal: String::new(),
            cwd: PathBuf::new(),
            command: args.into_iter().map(quote).collect::<Vec<_>>().join(" "),
            environment,
        };
        Ok((self.spawn(request)?, writer))
    }
    pub fn new(path: PathBuf) -> Result<Self> {
        let resolved = crate::workspace::resolve(path.clone())?;
        if resolved != path && path.starts_with(r"\\?\") {
            return Err(unavailable());
        }
        std::fs::create_dir_all(&path).map_err(|_| unavailable())?;
        if path.canonicalize().map_err(|_| unavailable())? != resolved {
            return Err(unavailable());
        }
        Ok(Self { scratch: resolved })
    }
    pub fn run(&self, mut request: Request, terminal: &str) -> Result<Running> {
        request.terminal = terminal.to_string();
        self.spawn(request)
    }
}
#[path = "wsl.rs"]
mod wsl;
fn pump(
    mut stream: impl Read + Send + 'static,
    tx: mpsc::Sender<Output>,
    output: fn(Vec<u8>) -> Output,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let mut buf = [0; 8192];
        while let Ok(n) = stream.read(&mut buf) {
            if n == 0 || tx.blocking_send(output(buf[..n].to_vec())).is_err() {
                break;
            }
        }
    })
}
impl Sandbox for Windows {
    fn spawn(&self, request: Request) -> Result<Running> {
        if request.service.is_none() {
            validate(&request.command)?;
        }
        let system =
            PathBuf::from(std::env::var_os("SystemRoot").ok_or_else(unavailable)?).join("System32");
        if request.service.is_none() && !request.git {
            if let Some(echo) = status_query(&request.command) {
                if request.terminal != "powershell" {
                    return Err(ToolError::new(
                        "command_blocked",
                        "Use PowerShell for the WSL status query.",
                    ));
                }
                return wsl::status(system, echo);
            }
            if request.terminal == "wsl" {
                return wsl::spawn(request, system);
            }
        }
        let mut input = None;
        let use_curl = request.service.is_none()
            && !request.git
            && matches!(request.terminal.as_str(), "cmd" | "powershell");
        let mut service_root = None;
        let temp = tempfile::tempdir_in(&self.scratch).map_err(|_| unavailable())?;
        let mut environment = request.environment;
        let mut msys = None;
        let (exe, args) = if let Some((exe, reader, root)) = request.service {
            input = Some(reader);
            service_root = Some(root);
            (exe, request.command)
        } else if request.git {
            (
                PathBuf::from(std::env::var_os("ProgramFiles").ok_or_else(unavailable)?)
                    .join("Git/cmd/git.exe"),
                request.command,
            )
        } else {
            match request.terminal.as_str() {
                "gitbash" => {
                    let (instance, exe) =
                        gitbash::prepare(&self.scratch, temp.path(), &mut environment).map_err(
                            |e| {
                                eprintln!("Git Bash 隔离初始化失败：{e}");
                                unavailable()
                            },
                        )?;
                    msys = Some(instance);
                    let (reader, mut writer) = std::io::pipe().map_err(|_| unavailable())?;
                    input = Some(reader);
                    std::thread::spawn(move || {
                        use std::io::Write;
                        let _ = writeln!(writer, "{}", request.command);
                    });
                    (exe, "--noprofile --norc -s".into())
                }
                "cmd" => (
                    system.join("cmd.exe"),
                    format!("/d /s /c \"{}\"", request.command),
                ),
                "powershell" => {
                    use base64::{Engine, engine::general_purpose::STANDARD};
                    let source = format!(
                        "[Console]::OutputEncoding=[Text.Encoding]::UTF8; {}",
                        request.command
                    );
                    let bytes: Vec<u8> = source.encode_utf16().flat_map(u16::to_le_bytes).collect();
                    (
                        system.join("WindowsPowerShell/v1.0/powershell.exe"),
                        format!(
                            "-NoLogo -NonInteractive -NoProfile -EncodedCommand {}",
                            STANDARD.encode(bytes)
                        ),
                    )
                }
                _ => {
                    return Err(ToolError::new(
                        "terminal_unavailable",
                        "Unsupported terminal.",
                    ));
                }
            }
        };
        if let Some(bundle) = super::runtimes::installed()? {
            bundle.prepare(&request.root, &mut environment)?;
        }
        let curl = if use_curl {
            super::runtimes::prepend_curl(&self.scratch, &mut environment)?
        } else {
            None
        };
        let env: Vec<_> = environment.into_iter().collect();
        let mut process = Process::start_with_input(
            &request.root,
            &request.root.join(request.cwd),
            temp.path(),
            &exe,
            &args,
            &env,
            input,
            msys.as_ref().map(|stage| stage.path()),
        )
        .map_err(|e| {
            eprintln!("启动受限进程失败：{e}");
            unavailable()
        })?;
        let (stdout, stderr) = process.take_streams().ok_or_else(unavailable)?;
        let process = Arc::new(process);
        let child = Tree(process.clone());
        let (tx, rx) = mpsc::channel(32);
        let out = pump(stdout, tx.clone(), Output::Stdout);
        let err = pump(stderr, tx.clone(), Output::Stderr);
        std::thread::spawn(move || {
            let code = loop {
                match process.wait(Duration::from_millis(100)) {
                    Ok(Some(c)) => break Some(c),
                    Ok(None) if !tx.is_closed() => continue,
                    _ => break None,
                }
            };
            // 主进程退出时同时收掉仍持有管道的后代，避免阻塞日志线程。
            let _ = process.terminate();
            let _ = out.join();
            let _ = err.join();
            drop(service_root);
            drop(msys);
            drop(curl);
            if temp.close().is_err() {
                eprintln!("沙盒临时目录清理失败。")
            }
            if let Some(c) = code {
                let _ = tx.blocking_send(Output::Exit(c as i32));
            }
        });
        Ok(Running::new(Box::new(child), rx))
    }
}
pub(crate) async fn run_command(
    s: &crate::http::Server,
    tx: &crate::chat::Events,
    ws: &Workspace,
    args: &Value,
    background: Option<&str>,
) -> Result<String> {
    use crate::{chat::event, store::string};
    let vars = std::env::vars_os()
        .filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?)))
        .collect::<Vec<_>>();
    let request = Request::prepare(
        ws,
        string(&args["cwd"]),
        string(&args["command"]),
        vars.iter().map(|(k, v)| (k.as_str(), v.as_str())),
    )?;
    let terminal = string(&args["terminal"]);
    if terminal == "gitbash" && !gitbash::available() {
        return Err(ToolError::new(
            "terminal_unavailable",
            "Git Bash requires Git for Windows and the verified AppContainer runtime.",
        ));
    }
    let timeout = match args
        .get("timeout")
        .map(|v| v.as_u64().unwrap_or(u64::MAX))
        .unwrap_or(0)
    {
        0 => 120,
        seconds @ 1..=600 => seconds,
        _ => {
            return Err(ToolError::new(
                "bad_arguments",
                "Timeout must be 0 to 600 seconds.",
            ));
        }
    };
    let sandbox = Windows::new(s.db.home.join("sandbox-tmp"))?;
    let job = sandbox.run(request, terminal)?;
    if let Some(sid) = background {
        return Ok(s
            .processes
            .start(job, sid, &ws.command_root()?, terminal, args));
    }
    let report=job.wait_with(Default::default(),Some(Duration::from_secs(timeout)),|stream,data|{
 let _=tx.try_send(Ok(event("tool_output",json!({"name":"run_command","stream":stream,"text":String::from_utf8_lossy(data)}))));
 }).await?;
    let output = format!(
        "Exit code: {}\nstdout:\n{}\nstderr:\n{}{}",
        report.code,
        String::from_utf8_lossy(&report.stdout),
        String::from_utf8_lossy(&report.stderr),
        if report.truncated {
            "\nOutput truncated."
        } else {
            ""
        }
    );
    if report.code != 0 {
        return Err(ToolError::new("command_failed", output));
    }
    Ok(output)
}
