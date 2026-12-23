#[cfg(windows)]
use alembic_backend::{Workspace, sandbox::*};
#[cfg(windows)]
use std::{fs, time::Duration};

#[cfg(not(windows))]
fn main() {
    panic!("需要 Windows 和 WSL2");
}

// 仅显式执行的实机联网验收。使用公开静态资源，禁止读取 curl 配置、代理或跳过 TLS。
#[cfg(windows)]
#[tokio::main(flavor = "current_thread")]
async fn main() {
    // Windows 用户临时目录可能在后端的保护路径中，沿用集成测试的独立工作区。
    let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/tmp");
    fs::create_dir_all(&base).unwrap();
    let tmp = tempfile::tempdir_in(base).unwrap();
    let root = tmp.path().join("workspace");
    fs::create_dir(&root).unwrap();
    let ws = Workspace::open(root).unwrap();
    let backend = Windows::new(tmp.path().join("scratch")).unwrap();
    let env: Vec<_> = std::env::vars().collect();
    let mut failed = vec![];
    for terminal in ["powershell", "cmd", "gitbash", "wsl"] {
        let curl = if terminal == "wsl" {
            "/usr/bin/curl"
        } else {
            "curl.exe"
        };
        let cmd = format!(
            r#"{curl} -q --noproxy "*" --fail --silent --show-error --connect-timeout 10 --max-time 20 https://github.com/robots.txt"#
        );

        let req = Request::prepare(
            &ws,
            ".",
            &cmd,
            env.iter().map(|(k, v)| (k.as_str(), v.as_str())),
        )
        .unwrap();
        let Ok(job) = backend.run(req, terminal) else {
            failed.push(terminal);
            continue;
        };
        match job
            .wait(Default::default(), Some(Duration::from_secs(25)))
            .await
        {
            Ok(report)
                if report.code == 0
                    && String::from_utf8_lossy(&report.stdout).contains("User-agent:") =>
            {
                println!("{terminal}: HTTPS 验证通过（{} 字节）", report.stdout.len());
            }
            Ok(report) => {
                eprintln!(
                    "{terminal}: 退出码 {} {}",
                    report.code,
                    String::from_utf8_lossy(&report.stderr)
                );
                failed.push(terminal);
            }
            Err(e) => {
                eprintln!("{terminal}: {e:?}");
                failed.push(terminal);
            }
        }
    }
    assert!(failed.is_empty(), "联网失败 {failed:?}");
}
