use super::*;

#[test]
fn runtime_paths_and_prompt_agree() {
    let tmp = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let base = tmp.path().canonicalize().unwrap();
    let root = base.join("runtimes/win32-x64");
    assert!(inspect(&base).unwrap().is_none());
    for name in [
        "bin/pnpm.cmd",
        "python/python.exe",
        "node/node.exe",
        "pnpm/pnpm.exe",
    ] {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, b"fixture").unwrap();
    }
    fs::write(
        root.join("installed.json"),
        r#"{"lock":{"artifacts":{"node":{"version":"22.1.0"}}}}"#,
    )
    .unwrap();
    let bundle = inspect(&base).unwrap().unwrap();
    let mut env = BTreeMap::from([("PATH".into(), "host".into())]);
    bundle.prepend(&mut env).unwrap();
    let paths = std::env::split_paths(&env["PATH"]).collect::<Vec<_>>();
    assert_eq!(paths[0], PathBuf::from(display(&root.join("bin")).unwrap()));
    assert_eq!(paths.last().unwrap(), Path::new("host"));
    let text = bundle.prompt().unwrap();
    assert!(text.contains("Node.js 22.1.0"));
    assert!(text.contains(display(&root.join("python/python.exe")).unwrap()));
    fs::remove_file(root.join("node/node.exe")).unwrap();
    assert!(inspect(&base).is_err());
}
#[cfg(unix)]
#[test]
fn reject_linked_bundle() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    std::os::unix::fs::symlink(&base, base.join("runtimes")).unwrap();
    assert!(inspect(&base).is_err());
}
#[cfg(windows)]
#[test]
fn reject_redirected_runtime() {
    let tmp = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    let base = tmp.path().canonicalize().unwrap();
    let external = base.join("external");
    fs::create_dir(&external).unwrap();
    let redirect = base.join("runtimes");
    if let Err(e) = std::os::windows::fs::symlink_dir(&external, &redirect) {
        // 非开发者模式下普通用户没有创建符号链接的权限，仍需验证重解析点属性被拒绝。
        assert_eq!(e.raw_os_error(), Some(1314));
        assert!(reparse(0x410));
        return;
    }
    assert!(inspect(&base).is_err());
    fs::remove_dir(redirect).unwrap();
}
