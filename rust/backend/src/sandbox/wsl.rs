use super::*;
use std::{
    io::Write,
    os::windows::process::CommandExt,
    process::{ChildStdin, Command, Stdio},
};

struct Session(u32, Option<ChildStdin>);
// 只允许固定的状态查询。绝不将用户的 PowerShell 文本交给宿主机解释。
pub(super) fn status(system: PathBuf, echo: bool) -> Result<Running> {
    let mut child = Command::new(system.join("wsl.exe"))
        .arg("--status")
        .creation_flags(0x08000000)
        .current_dir(&system)
        .env_clear()
        .env("SystemRoot", system.parent().ok_or_else(unavailable)?)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|_| unavailable())?;
    let pid = child.id();
    let (tx, rx) = mpsc::channel(4);
    std::thread::spawn(move || {
        let start = std::time::Instant::now();
        while matches!(child.try_wait(), Ok(None)) {
            if tx.is_closed() || start.elapsed() > Duration::from_secs(10) {
                let _ = child.kill();
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        if let Ok(output) = child.wait_with_output() {
            let code = output.status.code().unwrap_or(-1);
            let decode = |data: Vec<u8>| {
                if data.contains(&0) {
                    String::from_utf16_lossy(
                        &data
                            .chunks_exact(2)
                            .map(|v| u16::from_le_bytes([v[0], v[1]]))
                            .collect::<Vec<_>>(),
                    )
                    .into_bytes()
                } else {
                    data
                }
            };
            let mut stdout = decode(output.stdout);
            if echo {
                stdout.extend(format!("\n---exit:{code}---\n").bytes());
            }
            let _ = tx.blocking_send(Output::Stdout(stdout));
            let _ = tx.blocking_send(Output::Stderr(decode(output.stderr)));
            let _ = tx.blocking_send(Output::Exit(code));
        }
    });
    Ok(Running::new(Box::new(Session(pid, None)), rx))
}
impl Child for Session {
    fn pid(&self) -> u32 {
        self.0
    }
    fn terminate_tree(&mut self) -> Result<()> {
        // 关闭控制管道，命名空间 PID 1 退出时内核回收全部后代。
        self.1.take();
        Ok(())
    }
}

pub(super) fn spawn(request: Request, system: PathBuf) -> Result<Running> {
    fn linux_path(path: &std::path::Path) -> Result<String> {
        let root = path
            .to_str()
            .ok_or_else(unavailable)?
            .trim_start_matches(r"\\?\");
        if !root.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
            || !root[1..].starts_with(":\\")
            || root.len() <= 3
        {
            return Err(unavailable());
        }
        Ok(format!(
            "/mnt/{}/{}",
            root[..1].to_ascii_lowercase(),
            root[3..].replace('\\', "/")
        ))
    }
    let mount = linux_path(&request.root)?;
    let helper = super::runtimes::network_dir()?
        .join("pasta")
        .canonicalize()
        .map_err(|_| unavailable())?;
    let pasta = linux_path(&helper)?;
    let cwd = request
        .cwd
        .to_str()
        .ok_or_else(unavailable)?
        .replace('\\', "/");
    // Windows 的低完整性令牌无法约束 Linux 进程。只启动固定引导程序，
    // 在隔离、只读挂载及降权全部成功之前不发送命令。
    let mut child = Command::new(system.join("wsl.exe"))
        .creation_flags(0x08000000)
        .current_dir(&system)
        .env_clear()
        .env("SystemRoot", system.parent().ok_or_else(unavailable)?)
        .args([
            "--cd",
            "/",
            "--exec",
            "/usr/bin/env",
            "-i",
            "PATH=/usr/bin:/bin",
            "/bin/sh",
            "-ceu",
        ])
        .arg(include_str!("wsl-network.sh").replace("\r\n", "\n"))
        .args(["bootstrap", &pasta])
        .arg(include_str!("wsl.sh").replace("\r\n", "\n"))
        .args(["sandbox", &mount, &cwd])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|_| unavailable())?;
    let mut stdout = child.stdout.take().unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let (ready, check) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut buf = [0; 14];
        if stdout.read_exact(&mut buf).is_ok() && &buf == b"ALEMBIC_READY\n" {
            let _ = ready.send(stdout);
        } else {
            eprintln!("WSL 初始化失败 {:?}", String::from_utf8_lossy(&buf));
        }
    });
    let Ok(stdout) = check.recv_timeout(Duration::from_secs(15)) else {
        let _ = child.kill();
        if let Ok(output) = child.wait_with_output() {
            eprintln!(
                "WSL 隔离启动失败 {:?}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
        return Err(unavailable());
    };
    let (tx, rx) = mpsc::channel(32);
    let out = pump(stdout, tx.clone(), Output::Stdout);
    let err = pump(child.stderr.take().unwrap(), tx.clone(), Output::Stderr);
    let pid = child.id();
    std::thread::spawn(move || {
        let code = child.wait();
        let _ = out.join();
        let _ = err.join();
        if let Ok(status) = code {
            let _ = tx.blocking_send(Output::Exit(status.code().unwrap_or(-1)));
        }
    });
    writeln!(stdin, "{}", request.command).map_err(|_| unavailable())?;
    Ok(Running::new(Box::new(Session(pid, Some(stdin))), rx))
}
