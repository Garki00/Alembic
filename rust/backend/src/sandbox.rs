pub(crate) mod git;
#[cfg(windows)]
mod gitbash;
#[cfg(any(test, windows))]
pub(crate) mod runtimes;
use crate::{Result, ToolError, Workspace};
use serde_json::{Value, json};
use std::{collections::BTreeMap, path::PathBuf};
pub trait Child: Send {
    fn pid(&self) -> u32 {
        0
    }
    fn terminate_tree(&mut self) -> Result<()>;
}
pub trait Sandbox: Send + Sync {
    fn spawn(&self, request: Request) -> Result<Running>;
    fn status(&self) -> Value {
        json!({"ready":false,"backend":"unavailable","platform":std::env::consts::OS,"enforcement":"none","detail":"尚未启用受限进程，命令工具不可用。","reasons":["sandbox_unavailable"]})
    }
}
pub enum Output {
    Stdout(Vec<u8>),
    Stderr(Vec<u8>),
    Exit(i32),
}
const LOG_LIMIT: usize = 1024 * 1024;
#[derive(Default, Debug)]
pub struct Report {
    pub code: i32,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub truncated: bool,
}
pub struct Running {
    child: Option<Box<dyn Child>>,
    pub(crate) rx: tokio::sync::mpsc::Receiver<Output>,
}
impl Running {
    pub fn pid(&self) -> u32 {
        self.child.as_ref().map_or(0, |c| c.pid())
    }
    pub fn new(child: Box<dyn Child>, rx: tokio::sync::mpsc::Receiver<Output>) -> Self {
        Self {
            child: Some(child),
            rx,
        }
    }
    pub async fn wait(
        self,
        cancel: tokio_util::sync::CancellationToken,
        timeout: Option<std::time::Duration>,
    ) -> Result<Report> {
        self.wait_with(cancel, timeout, |_, _| {}).await
    }
    pub async fn wait_with(
        self,
        cancel: tokio_util::sync::CancellationToken,
        timeout: Option<std::time::Duration>,
        emit: impl FnMut(&str, &[u8]),
    ) -> Result<Report> {
        self.collect(cancel, timeout, true, emit).await
    }
    pub(crate) async fn collect(
        mut self,
        cancel: tokio_util::sync::CancellationToken,
        timeout: Option<std::time::Duration>,
        capture: bool,
        mut emit: impl FnMut(&str, &[u8]),
    ) -> Result<Report> {
        let mut report = Report::default();
        let timer = async move {
            match timeout {
                Some(d) => tokio::time::sleep(d).await,
                None => std::future::pending::<()>().await,
            }
        };
        tokio::pin!(timer);
        loop {
            let event = tokio::select! {
            biased;
            _=cancel.cancelled()=>return Err(ToolError::new("cancelled","Process cancelled.")),
            _=&mut timer=>return Err(ToolError::new("tool_timeout","Process timed out.")),
            next=self.rx.recv()=>next.ok_or_else(||ToolError::new("process_lost","Process channel closed before exit."))?
            };
            let (stream, data, buf) = match event {
                Output::Stdout(data) => ("stdout", data, &mut report.stdout),
                Output::Stderr(data) => ("stderr", data, &mut report.stderr),
                Output::Exit(code) => {
                    self.child.take();
                    report.code = code;
                    return Ok(report);
                }
            };
            // 后台日志维护滚动尾部，不能被前台报告的前缀上限截断。
            if !capture {
                emit(stream, &data);
                continue;
            }
            let n = (LOG_LIMIT - buf.len()).min(data.len());
            report.truncated |= n < data.len();
            if n > 0 {
                emit(stream, &data[..n]);
                buf.extend_from_slice(&data[..n]);
            }
        }
    }
}
impl Drop for Running {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take()
            && child.terminate_tree().is_err()
        {
            eprintln!("沙盒进程树终止失败。")
        }
    }
}
pub struct Unavailable;
pub fn unavailable() -> ToolError {
    ToolError::new("sandbox_unavailable", "A verified sandbox is required.")
}
impl Sandbox for Unavailable {
    fn spawn(&self, _request: Request) -> Result<Running> {
        Err(unavailable())
    }
}
pub struct Request {
    #[cfg(windows)]
    service: Option<(PathBuf, std::io::PipeReader, tempfile::TempDir)>,
    pub root: PathBuf,
    git: bool,
    pub terminal: String,
    pub cwd: PathBuf,
    pub command: String,
    pub environment: BTreeMap<String, String>,
}
impl Request {
    pub fn prepare<'a>(
        ws: &Workspace,
        cwd: &str,
        command: &str,
        env: impl IntoIterator<Item = (&'a str, &'a str)>,
    ) -> Result<Self> {
        validate(command)?;
        let entry = ws.resolve(cwd)?;
        if !entry.metadata.is_dir() || command.trim().is_empty() || command.contains('\0') {
            return Err(ToolError::new(
                "bad_arguments",
                "Expected a command and workspace directory.",
            ));
        }
        // 临时目录由沙盒逐任务分配，禁止从父进程继承。这里只保留基础系统和终端变量。
        let environment = env
            .into_iter()
            .filter_map(|(name, value)| {
                let key = name.to_ascii_uppercase();
                matches!(
                    key.as_str(),
                    "PATH"
                        | "PATHEXT"
                        | "COMSPEC"
                        | "SYSTEMROOT"
                        | "SYSTEMDRIVE"
                        | "WINDIR"
                        | "OS"
                        | "NUMBER_OF_PROCESSORS"
                        | "PROCESSOR_ARCHITECTURE"
                        | "USERPROFILE"
                        | "HOMEDRIVE"
                        | "HOMEPATH"
                        | "HOME"
                        | "APPDATA"
                        | "LOCALAPPDATA"
                        | "PROGRAMDATA"
                        | "PROGRAMFILES"
                        | "PROGRAMFILES(X86)"
                        | "PROGRAMW6432"
                        | "TERM"
                        | "LANG"
                        | "LC_ALL"
                        | "USERNAME"
                        | "PYTHONUTF8"
                        | "PYTHONIOENCODING"
                )
                .then(|| (key, value.to_owned()))
            })
            .collect();
        Ok(Self {
            #[cfg(windows)]
            service: None,
            git: false,
            root: ws.command_root()?,
            terminal: "powershell".into(),
            cwd: entry.path,
            command: command.to_owned(),
            environment,
        })
    }
}
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::Windows;
#[cfg(windows)]
pub(crate) use windows::run_command;
pub(crate) fn elevated(command: &str) -> Option<(&'static str, &'static str)> {
    use std::sync::LazyLock;
    static RULES: LazyLock<Vec<(regex::Regex, &str, &str)>> = LazyLock::new(|| {
        [
        (r"\b(set-acl|chmod|chown)\b","permission_change","命令可能修改文件权限。"),
        (r"\b(taskkill|stop-process|pkill|killall|kill)\b","process_kill","结束进程可能丢失未保存的数据。"),
        (r"\b(iex|invoke-expression)\b|\b(curl|wget|irm|iwr|invoke-webrequest|invoke-restmethod)\b[^|]*\|","remote_execute","命令下载或动态执行代码。"),
        (r"\b(schtasks|new-service|new-itemproperty|sc(?:\.exe)?\s+create)\b","persistence","命令可能创建持久化任务或服务。"),
        (r"\b(set-executionpolicy|enable-psremoting|set-netfirewallprofile)\b","security_setting","命令修改系统安全设置。"),
        (r"\b(npm\s+publish|twine\s+upload|gh\s+release\s+create|pip\s+.*upload|docker\s+push)\b","publish_artifact","命令向外部仓库发布内容。"),
        (r"\.(ssh|aws|kube|gnupg|docker|env|netrc|npmrc|pypirc|pem|key|p12|pfx)\b|\bid_(rsa|ed25519|ecdsa)\b","credential_path","命令涉及凭据或私钥。"),
        (r"\bdism\b.*\/apply-image","disk_image","磁盘映像操作可能覆盖数据。"),
    ].into_iter().map(|(pat,id,reason)|(regex::Regex::new(&format!("(?i){pat}")).unwrap(),id,reason)).collect()
    });
    RULES
        .iter()
        .find(|(re, _, _)| re.is_match(command))
        .map(|(_, id, reason)| (*id, *reason))
}
pub(crate) const TERMINALS: [&str; 4] = ["powershell", "cmd", "gitbash", "wsl"];
pub(crate) fn terminals() -> Value {
    #[cfg(windows)]
    let has_gitbash = gitbash::available();
    #[cfg(not(windows))]
    let has_gitbash = false;
    #[cfg(windows)]
    let has_network = runtimes::network_dir().is_ok_and(|dir| dir.join("pasta").is_file());
    #[cfg(not(windows))]
    let has_network = false;
    let system = std::env::var_os("SystemRoot").map(|root| PathBuf::from(root).join("System32"));
    let installed =
        |path: &str| cfg!(windows) && system.as_ref().is_some_and(|s| s.join(path).is_file());
    json!([
        {"value":"powershell","label":"PowerShell","available":installed("WindowsPowerShell/v1.0/powershell.exe"),"detail":"Windows 受限令牌"},
        {"value":"cmd","label":"CMD","available":installed("cmd.exe"),"detail":"Windows 受限令牌"},
        {"value":"gitbash","label":"Git Bash","available":has_gitbash,"detail":"Git for Windows 和独立 AppContainer，允许公网出站访问"},
        {"value":"wsl","label":"WSL","available":installed("wsl.exe") && has_network,"detail":"需要 WSL2 和网络组件，使用隔离网络访问公网"}
    ])
}
pub(crate) fn status_query(command: &str) -> Option<bool> {
    match command {
        "wsl --status" => Some(false),
        r#"wsl --status; echo "---exit:$LASTEXITCODE---""# => Some(true),
        _ => None,
    }
}
pub fn validate(command: &str) -> Result<()> {
    use std::sync::LazyLock;
    static DENIED: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"(?ix)
 \b(format|diskpart|mkfs|bcdedit|bootrec|shutdown|restart-computer|stop-computer|takeown|icacls|mountvol|cipher|regedit|netsh|remove-item|rmdir|del|erase|rm|rd)\b
 |\b(clear-disk|initialize-disk|format-volume|vssadmin\s+delete\s+shadows)\b
 |\b(reg|net|wsl|dd)(\.exe)?\s
 |-(enc|encodedcommand)\b|git\s+(reset|clean|push|rebase)\b|:\(\)\s*\{").unwrap()
    });
    if command.trim().is_empty()
        || command.len() > 16384
        || command.contains(['\0', '\r', '\n'])
        || (DENIED.is_match(command) && status_query(command).is_none())
    {
        return Err(ToolError::new(
            "command_blocked",
            "Command denied by policy.",
        ));
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::Workspace;
    struct Fake;
    impl Sandbox for Fake {
        fn spawn(&self, request: Request) -> Result<Running> {
            assert!(request.environment.contains_key("PATH"));
            assert!(!request.environment.contains_key("ALEMBIC_TOKEN"));
            assert!(!request.environment.contains_key("OPENAI_API_KEY"));
            assert!(!request.environment.contains_key("TEMP"));
            assert_eq!(request.cwd, PathBuf::from("sub"));
            assert_eq!(request.command, "git status");
            Ok(Running::new(
                Box::new(FakeChild),
                tokio::sync::mpsc::channel(1).1,
            ))
        }
    }
    struct FakeChild;
    impl Child for FakeChild {
        fn terminate_tree(&mut self) -> Result<()> {
            Ok(())
        }
    }
    #[test]
    fn isolated_process_contract() {
        let dir = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
        std::fs::create_dir(dir.path().join("sub")).unwrap();
        let ws = Workspace::open(dir.path().into()).unwrap();
        let prepare = |cwd: &str| {
            Request::prepare(
                &ws,
                cwd,
                "git status",
                [
                    ("PATH", "test"),
                    ("TEMP", "host"),
                    ("ALEMBIC_TOKEN", "private"),
                    ("OPENAI_API_KEY", "key"),
                ],
            )
        };
        assert!(prepare("../").is_err());
        let request = prepare("sub").unwrap();
        assert!(matches!(
            Unavailable.spawn(request),
            Err(ToolError {
                code: "sandbox_unavailable",
                ..
            })
        ));
        drop(Fake.spawn(prepare("sub").unwrap()).unwrap());
    }
}
#[cfg(test)]
mod lifecycle {
    use super::*;
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    struct Count(Arc<AtomicUsize>);
    impl Child for Count {
        fn terminate_tree(&mut self) -> Result<()> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
    }
    #[tokio::test]
    async fn termination_and_exit() {
        let stops = Arc::new(AtomicUsize::default());
        let create = || {
            let (tx, rx) = tokio::sync::mpsc::channel(4);
            (tx, Running::new(Box::new(Count(stops.clone())), rx))
        };
        let (_tx, job) = create();
        let cancel = tokio_util::sync::CancellationToken::new();
        cancel.cancel();
        assert_eq!(job.wait(cancel, None).await.unwrap_err().code, "cancelled");
        let (_tx, job) = create();
        assert_eq!(
            job.wait(Default::default(), Some(std::time::Duration::ZERO))
                .await
                .unwrap_err()
                .code,
            "tool_timeout"
        );
        let (tx, job) = create();
        drop(tx);
        assert_eq!(
            job.wait(Default::default(), None).await.unwrap_err().code,
            "process_lost"
        );
        let (tx, job) = create();
        tx.send(Output::Stdout(vec![65; LOG_LIMIT + 1]))
            .await
            .unwrap();
        tx.send(Output::Exit(0)).await.unwrap();
        let result = job.wait(Default::default(), None).await.unwrap();
        assert!(result.truncated);
        assert_eq!(result.stdout.len(), LOG_LIMIT);
        assert_eq!(stops.load(Ordering::SeqCst), 3);
    }
}
