use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Stdio},
};
use tempfile::TempDir;

fn run(root: &Path, home: &Path, input: &str) -> Vec<Value> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_alembic-backend"))
        .current_dir(root)
        .arg("--workspace")
        .arg(root)
        .env("ALEMBIC_HOME", home)
        .env("PATH", "")
        .env_remove("PYTHONPATH")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let bytes = input.as_bytes().to_vec();
    let writer = std::thread::spawn(move || stdin.write_all(&bytes));
    let result = child.wait_with_output().unwrap();
    writer.join().unwrap().unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    String::from_utf8(result.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn call(root: &Path, name: &str, args: Value) -> Value {
    let req = json!({"id":7,"method":"tools/call","params":{"name":name,"arguments":args}});
    let mut replies = run(root, &root.join("user-data"), &format!("{req}\n"));
    assert_eq!(replies.len(), 1);
    let v = replies.remove(0);
    assert_eq!(v["id"], 7);
    v
}

fn text(v: Value) -> String {
    v["result"]
        .as_str()
        .unwrap_or_else(|| panic!("{v}"))
        .to_owned()
}

fn temp() -> TempDir {
    tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap()
}

#[test]
fn catalog_and_recovery() {
    let root = temp();
    let lines = run(
        root.path(),
        &root.path().join("home"),
        "bad\n{\"id\":9,\"method\":\"tools/list\"}\n",
    );
    assert_eq!(lines[0]["error"]["code"], "bad_request");
    assert_eq!(lines[1]["id"], 9);
    let tools = lines[1]["result"].as_array().unwrap();
    for name in [
        "list_dir",
        "file_stat",
        "read_file",
        "find_files",
        "search_files",
    ] {
        let tool = tools.iter().find(|t| t["name"] == name).unwrap();
        assert_eq!(tool["input_schema"]["type"], "object");
        assert_eq!(tool["read_only"], true);
    }
    assert_eq!(
        call(root.path(), "write_file", json!({"path":"x"}))["error"]["code"],
        "unknown_tool"
    );
    assert!(!root.path().join("x").exists());
    assert_eq!(
        call(root.path(), "list_dir", json!({"unknown":true}))["error"]["code"],
        "bad_arguments"
    );
}

#[test]
fn reads_numbered_utf8_and_metadata() {
    let dir = temp();
    let root = dir.path();
    fs::create_dir(root.join("src")).unwrap();
    fs::write(root.join("src/中文.txt"), "a\r\n第二行🙂\r\nlast").unwrap();
    let list = text(call(root, "list_dir", json!({})));
    assert!(list.contains("src/"), "{list}");
    let page = text(call(
        root,
        "read_file",
        json!({"path":"src/中文.txt","offset":2,"limit":1}),
    ));
    assert!(
        page.contains("2| 第二行🙂") && page.contains("offset=3") && !page.contains("last"),
        "{page}"
    );
    let stat = text(call(root, "file_stat", json!({"path":"src/中文.txt"})));
    assert!(stat.contains("Lines: 3") && stat.contains("Modified:"));
    assert_eq!(
        call(root, "read_file", json!({"path":"missing"}))["error"]["code"],
        "not_found"
    );
    fs::write(root.join("raw"), b"x\0y").unwrap();
    assert_eq!(
        call(root, "read_file", json!({"path":"raw"}))["error"]["code"],
        "binary_file"
    );
}

#[test]
fn all_tools_enforce_the_same_workspace_boundary() {
    let dir = temp();
    let root = dir.path();
    for path in [".ssh", "user-data"] {
        fs::create_dir(root.join(path)).unwrap();
    }
    for path in [
        ".ssh/id_rsa",
        "user-data/models.json",
        ".env",
        "private.pem",
        ".env.sample",
    ] {
        fs::write(root.join(path), "marker").unwrap();
    }
    for tool in [
        "read_document",
        "read_file",
        "list_dir",
        "file_stat",
        "search_files",
        "find_files",
    ] {
        for (path, code) in [
            ("../outside", "path_escape"),
            (".env", "protected_path"),
            (".ssh/id_rsa", "protected_path"),
            ("user-data/models.json", "protected_path"),
        ] {
            let mut args = json!({"path":path});
            if tool.ends_with("_files") {
                args["pattern"] = json!("marker");
            }
            let result = call(root, tool, args);
            assert_eq!(result["error"]["code"], code, "{tool}: {result}");
        }
    }
    for (tool, args) in [
        ("list_dir", json!({})),
        ("find_files", json!({"pattern":"*"})),
        ("search_files", json!({"pattern":"marker"})),
    ] {
        let result = text(call(root, tool, args));
        assert!(result.contains(".env.sample"), "{result}");
        for hidden in [".ssh", "private.pem", "user-data", "models.json"] {
            assert!(!result.contains(hidden), "{result}");
        }
    }
}

#[test]
fn search_and_find() {
    let dir = temp();
    let root = dir.path();
    for path in ["src", "node_modules"] {
        fs::create_dir(root.join(path)).unwrap();
    }
    for path in ["main.py", "src/a.py", "src/b.md", "node_modules/b.py"] {
        fs::write(root.join(path), "one\nfn example").unwrap();
    }
    let paths = text(call(root, "find_files", json!({"pattern":"**/*.py"})));
    assert!(
        paths.contains("src/a.py") && paths.contains("main.py") && !paths.contains("node_modules"),
        "{paths}"
    );
    let results = text(call(
        root,
        "search_files",
        json!({"pattern":"^fn\\s+", "glob":"*.py"}),
    ));
    assert!(
        results.contains("src/a.py:2") && !results.contains("b.md"),
        "{results}"
    );
    assert_eq!(
        call(root, "search_files", json!({"pattern":"["}))["error"]["code"],
        "bad_pattern"
    );
}

#[test]
fn oversized_lines_are_bounded_and_ranges_remain_usable() {
    let dir = temp();
    let root = dir.path();
    fs::write(
        root.join("large"),
        format!("first\n{}\nlast", "a".repeat(500_000)),
    )
    .unwrap();
    assert_eq!(
        call(root, "read_file", json!({"path":"large"}))["error"]["code"],
        "file_too_large"
    );
    assert_eq!(
        call(
            root,
            "read_file",
            json!({"path":"large","offset":2,"limit":1})
        )["error"]["code"],
        "read_too_many_tokens"
    );
    assert!(
        text(call(
            root,
            "read_file",
            json!({"path":"large","offset":3,"limit":1})
        ))
        .contains("3| last")
    );
    fs::write(root.join("wide"), "字".repeat(50000)).unwrap();
    let view = text(call(root, "read_file", json!({"path":"wide"})));
    assert!(view.contains("partial view") && view.chars().count() < 40000);
}

#[test]
fn large_invalid_frame_does_not_consume_the_next_request() {
    let dir = temp();
    let request = format!(
        "{}\n{{\"id\":\"next\",\"method\":\"tools/list\"}}\n",
        "x".repeat(1_048_577)
    );
    let replies = run(dir.path(), &dir.path().join("home"), &request);
    assert_eq!(replies.len(), 2);
    assert_eq!(replies[0]["error"]["code"], "request_too_large");
    assert_eq!(replies[1]["id"], "next");
}

#[test]
fn no_implicit_workspace_or_user_data_root() {
    let dir = temp();
    for args in [vec![], vec!["--workspace", dir.path().to_str().unwrap()]] {
        let result = Command::new(env!("CARGO_BIN_EXE_alembic-backend"))
            .args(args)
            .env("ALEMBIC_HOME", dir.path())
            .output()
            .unwrap();
        assert!(!result.status.success());
        assert!(result.stdout.is_empty());
    }
}

#[test]
fn absolute_paths_and_oversized_offsets() {
    let dir = temp();
    let other = temp();
    let root = dir.path();
    fs::write(root.join("note"), "abc").unwrap();
    let args = json!({"path":root.join("note"),"offset":1,"limit":u64::MAX});
    assert!(text(call(root, "read_file", args)).contains("1| abc"));
    for path in [other.path().join("missing"), root.join("note:secret")] {
        assert_eq!(
            call(root, "read_file", json!({"path":path}))["error"]["code"],
            "path_escape"
        );
    }
    assert_eq!(
        call(
            root,
            "read_file",
            json!({"path":"note","offset":u64::MAX,"limit":10})
        )["error"]["code"],
        "offset_out_of_range"
    );
}

#[cfg(unix)]
#[test]
fn symlinks_never_authorize_an_external_file() {
    let dir = temp();
    let other = temp();
    fs::write(other.path().join("file"), "outside").unwrap();
    std::os::unix::fs::symlink(other.path(), dir.path().join("link")).unwrap();
    assert_eq!(
        call(dir.path(), "read_file", json!({"path":"link/file"}))["error"]["code"],
        "path_escape"
    );
}

#[test]
fn explicit_ranges_cannot_exceed_the_token_budget() {
    let dir = temp();
    fs::write(dir.path().join("limit"), "字".repeat(37_500)).unwrap();
    let args = json!({"path":"limit","limit":1});
    assert!(text(call(dir.path(), "read_file", args.clone())).contains("1| 字"));
    fs::write(dir.path().join("limit"), "字".repeat(37_501)).unwrap();
    assert_eq!(
        call(dir.path(), "read_file", args)["error"]["code"],
        "read_too_many_tokens"
    );
}
#[test]
fn documents() {
    let d = temp();
    let root = d.path();
    let read = |path: &str| call(root, "read_document", json!({"path":path}));
    fs::write(root.join("a.txt"), "甲乙丙丁").unwrap();
    assert!(
        text(call(
            root,
            "read_document",
            json!({"path":"a.txt","offset":1,"limit":2})
        ))
        .contains("乙丙")
    );
    for file in ["bad.xlsx", "bad.pdf", "bad.docx"] {
        fs::write(root.join(file), "broken").unwrap();
        assert_eq!(read(file)["error"]["code"], "parse_failed");
    }
    for (path, names) in [
        ("a.docx", vec!["word/document.xml"]),
        (
            "a.pptx",
            vec!["ppt/slides/slide10.xml", "ppt/slides/slide2.xml"],
        ),
    ] {
        let mut z = zip::ZipWriter::new(fs::File::create(root.join(path)).unwrap());
        for n in names {
            z.start_file(n, zip::write::SimpleFileOptions::default())
                .unwrap();
            write!(z, "<p><t>{n} 中文 &amp; test</t></p>").unwrap();
        }
        z.finish().unwrap();
        let result = text(read(path));
        assert!(result.contains("中文 & test"));
        if path.ends_with("pptx") {
            assert!(result.find("slide2") < result.find("slide10"))
        }
    }
}
