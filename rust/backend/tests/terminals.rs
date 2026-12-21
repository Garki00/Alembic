#![cfg(windows)]
use alembic_backend::{Workspace, sandbox::*};
use std::{fs, time::Duration};

#[tokio::test]
#[ignore = "Requires Windows, Git for Windows and WSL2"]
async fn native_terminals() {
    let tmp = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let root = tmp.path().join("workspace");
    fs::create_dir_all(&root).unwrap();
    let ws = Workspace::open(root.clone()).unwrap();
    let backend = Windows::new(tmp.path().join("scratch")).unwrap();
    let env = std::env::vars()
        .chain([("ALEMBIC_TOKEN".to_string(), "never".to_string())])
        .collect::<Vec<_>>();
    for (terminal, command) in [
        (
            "gitbash",
            r#"test -n "$BASH_VERSION" && test -z "$ALEMBIC_TOKEN" && test -d /tmp && echo tmp >/tmp/probe && git --version && echo ok | cat >gitbash.txt"#,
        ),
        ("cmd", "echo ok>cmd.txt"),
        ("powershell", "'ok' | Set-Content powershell.txt"),
        (
            "wsl",
            r#"test -z "$ALEMBIC_TOKEN" && printf "%s\n" "ok" | cat >wsl.txt"#,
        ),
    ] {
        println!("testing {terminal}");
        let run = |cmd: &str| {
            backend
                .run(
                    Request::prepare(
                        &ws,
                        ".",
                        cmd,
                        env.iter().map(|(k, v)| (k.as_str(), v.as_str())),
                    )
                    .unwrap(),
                    terminal,
                )
                .unwrap()
        };
        let report = run(command)
            .wait(Default::default(), Some(Duration::from_secs(25)))
            .await
            .unwrap();
        assert_eq!(
            report.code,
            0,
            "{terminal} {}",
            String::from_utf8_lossy(&report.stderr)
        );
        assert_eq!(
            fs::read_to_string(root.join(format!("{terminal}.txt")))
                .unwrap()
                .trim(),
            "ok"
        );
        let report = run("echo nope > ../outside.txt")
            .wait(Default::default(), Some(Duration::from_secs(10)))
            .await
            .unwrap();
        assert_ne!(report.code, 0, "{terminal}");
        assert!(!tmp.path().join("outside.txt").exists());
        if terminal == "powershell" {
            let report = run(r#"wsl --status; echo "---exit:$LASTEXITCODE---""#)
                .wait(Default::default(), Some(Duration::from_secs(15)))
                .await
                .unwrap();
            assert!(String::from_utf8_lossy(&report.stdout).contains("---exit:0---"));
        }
        if terminal == "gitbash" {
            let other = tmp.path().join("other");
            fs::create_dir(&other).unwrap();
            let second = Workspace::open(other.clone()).unwrap();
            let env = env.iter().map(|(k, v)| (k.as_str(), v.as_str()));
            let req = Request::prepare(&second, ".", "echo original > protected.txt", env).unwrap();
            assert_eq!(
                backend
                    .run(req, terminal)
                    .unwrap()
                    .wait(Default::default(), Some(Duration::from_secs(15)))
                    .await
                    .unwrap()
                    .code,
                0
            );
            for command in [
                "echo nope > ../other/protected.txt",
                "echo nope > /usr/bin/probe.txt",
                "echo nope > ../other/new.txt",
            ] {
                let report = run(command)
                    .wait(Default::default(), Some(Duration::from_secs(10)))
                    .await
                    .unwrap();
                assert_ne!(report.code, 0, "{command}");
            }
            assert_eq!(
                fs::read_to_string(other.join("protected.txt"))
                    .unwrap()
                    .trim(),
                "original"
            );
            assert!(!other.join("new.txt").exists());
        }
        if terminal == "wsl" {
            let report=run("test ! -e /mnt/c && test ! -e /init && test ! -e /proc/1/root && echo ready && exit 17").wait(Default::default(),Some(Duration::from_secs(10))).await.unwrap();
            assert_eq!(report.code, 17);
        }
        if matches!(terminal, "gitbash" | "wsl") {
            let cancel = tokio_util::sync::CancellationToken::new();
            let result = run("(sleep 2; echo late > late.txt) & echo ready; wait")
                .wait_with(
                    cancel.clone(),
                    Some(Duration::from_secs(10)),
                    |stream, bytes| {
                        if stream == "stdout" && String::from_utf8_lossy(bytes).contains("ready") {
                            cancel.cancel()
                        }
                    },
                )
                .await;
            assert!(result.is_err() && cancel.is_cancelled());
            tokio::time::sleep(Duration::from_secs(3)).await;
            assert!(!root.join("late.txt").exists());
        }
    }
}

#[test]
fn status_policy() {
    assert!(validate("wsl --status").is_ok());
    for text in [
        "wsl --status; echo injected",
        "wsl --exec bash",
        "wsl.exe --shutdown",
    ] {
        assert!(validate(text).is_err());
    }
}
