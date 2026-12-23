#![cfg(windows)]
use alembic_backend::{Workspace, sandbox::*};
use std::{fs, time::Duration};

#[test]
fn policy_rejects_before_spawn() {
    let tmp = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let ws = Workspace::open(tmp.path().into()).unwrap();
    for command in [
        "shutdown /s",
        "diskpart",
        "powershell -EncodedCommand invalid",
        "format x:",
        "git reset --hard",
    ] {
        assert!(
            Request::prepare(&ws, ".", command, []).is_err(),
            "{command}"
        )
    }
}
#[tokio::test]
#[ignore = "Native integration, uses only disposable directories"]
async fn real_command() {
    let tmp = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let root = tmp.path().join("workspace");
    fs::create_dir(&root).unwrap();
    let ws = Workspace::open(root.clone()).unwrap();
    let backend = Windows::new(tmp.path().join("data")).unwrap();
    let run = |text: &str| {
        backend
            .run(
                Request::prepare(&ws, ".", text, [("ALEMBIC_TOKEN", "never")]).unwrap(),
                "cmd",
            )
            .unwrap()
    };
    let report = run("echo ok>inside.txt && echo output")
        .wait(Default::default(), Some(Duration::from_secs(5)))
        .await
        .unwrap();
    assert_eq!(report.code, 0);
    assert!(String::from_utf8_lossy(&report.stdout).contains("output"));
    assert_eq!(
        fs::read_to_string(root.join("inside.txt")).unwrap().trim(),
        "ok"
    );
    let report = run("echo failed>..\\outside.txt")
        .wait(Default::default(), Some(Duration::from_secs(5)))
        .await
        .unwrap();
    assert_ne!(report.code, 0);
    assert!(!tmp.path().join("outside.txt").exists());
    assert_eq!(fs::read_dir(tmp.path().join("data")).unwrap().count(), 0);
}
