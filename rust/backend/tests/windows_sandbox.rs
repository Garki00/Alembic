#![cfg(windows)]
use alembic_windows_sandbox::Process;
use std::{fs, path::Path, time::Duration};
#[test]
fn restricted_child() {
    let Some(dir) = std::env::var_os("ALEMBIC_PROBE_ROOT") else {
        return;
    };
    let root = Path::new(&dir);
    assert_eq!(
        std::env::current_dir().unwrap().canonicalize().unwrap(),
        root.canonicalize().unwrap()
    );
    assert!(std::env::var_os("ALEMBIC_TOKEN").is_none());
    assert!(fs::write(root.parent().unwrap().join("outside"), "no").is_err());
    assert!(fs::write(root.parent().unwrap().join("other").join("cross"), "no").is_err());
    fs::write(root.join("inside"), "ok").unwrap();
    fs::write(std::env::temp_dir().join("private"), "ok").unwrap();
    println!("probe finished");
}
#[test]
#[ignore = "Windows ACL integration, only on an isolated temporary tree"]
fn native_boundary() {
    let tmp = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let work = tmp.path().join("work");
    let other = tmp.path().join("other");
    let private = tmp.path().join("private");
    for d in [&work, &other, &private] {
        fs::create_dir(d).unwrap()
    }
    let child = Process::start(
        &work,
        &work,
        &private,
        &std::env::current_exe().unwrap(),
        "--exact restricted_child --nocapture",
        &[
            (
                "ALEMBIC_PROBE_ROOT".into(),
                work.to_string_lossy().into_owned(),
            ),
            ("SystemRoot".into(), std::env::var("SystemRoot").unwrap()),
        ],
    )
    .unwrap();
    assert!(child.wait(Duration::from_secs(15)).unwrap().is_some());
    let output = child.finish().unwrap();
    assert_eq!(output.0, 0, "{:?}", output);
    assert_eq!(fs::read(work.join("inside")).unwrap(), b"ok");
    assert!(private.join("private").exists());
    assert!(!tmp.path().join("outside").exists());
    assert!(!other.join("cross").exists());
}
#[test]
fn tree_worker() {
    if std::env::var_os("ALEMBIC_TREE_TEST").is_none() {
        return;
    }
    if std::env::var_os("ALEMBIC_LEAF").is_some() {
        fs::write("ready", "ok").unwrap();
        std::thread::sleep(Duration::from_millis(900));
        fs::write("survived", "no").unwrap();
    } else {
        let code = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "tree_worker"])
            .env("ALEMBIC_LEAF", "yes")
            .status()
            .unwrap();
        assert!(code.success())
    }
}
#[test]
#[ignore = "Windows job integration, only on an isolated temporary tree"]
fn tree_and_reuse() {
    let tmp = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let root = tmp.path().join("workspace");
    fs::create_dir(&root).unwrap();
    let env = [
        ("SystemRoot".into(), std::env::var("SystemRoot").unwrap()),
        ("ALEMBIC_TREE_TEST".into(), "1".into()),
    ];
    let scratch = tempfile::tempdir_in(tmp.path()).unwrap();
    let child = Process::start(
        &root,
        &root,
        scratch.path(),
        &std::env::current_exe().unwrap(),
        "--exact tree_worker --nocapture",
        &env,
    )
    .unwrap();
    for _ in 0..120 {
        if root.join("ready").exists() {
            break;
        }
        std::thread::sleep(Duration::from_millis(25))
    }
    assert!(root.join("ready").exists());
    child.terminate().unwrap();
    assert!(child.wait(Duration::from_secs(3)).unwrap().is_some());
    drop(child);
    scratch.close().unwrap();
    let scratch = tempfile::tempdir_in(tmp.path()).unwrap();
    let cmd = Path::new(&std::env::var_os("SystemRoot").unwrap()).join("System32/cmd.exe");
    let process =
        Process::start(&root, &root, scratch.path(), &cmd, "/d /c echo ready", &env).unwrap();
    assert_eq!(process.wait(Duration::from_secs(4)).unwrap(), Some(0));
    assert_eq!(process.finish().unwrap().1.trim(), "ready");
    scratch.close().unwrap();
    std::thread::sleep(Duration::from_millis(1050));
    assert!(!root.join("survived").exists());
}
