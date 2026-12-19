use serde_json::{Value, json};
use std::{fs, process::Command};

#[test]
fn desktop_rejects_legacy_data_before_listening() {
    use std::process::Stdio;
    let root = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    for home in [None, Some(root.path().join("Alembic/data"))] {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_alembic-backend"));
        cmd.env_clear()
            .env("APPDATA", root.path())
            .env("XDG_DATA_HOME", root.path())
            .env("HOME", root.path())
            .env("WEB_PORT", "0")
            .env("ALEMBIC_TOKEN", "test")
            .stdin(Stdio::null())
            .arg("--desktop");
        if let Some(path) = home {
            if cfg!(target_os = "macos") {
                continue;
            }
            cmd.env("ALEMBIC_HOME", path);
        }
        let result = cmd.output().unwrap();
        assert!(!result.status.success());
        assert!(result.stdout.is_empty());
    }
}
#[test]
fn import_legacy_copy() {
    let temp = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let source = temp.path().join("source");
    let home = temp.path().join("fresh");
    let data = source.join("data");
    fs::create_dir_all(&data).unwrap();
    fs::create_dir_all(source.join("memory/roles/demo")).unwrap();
    let old=json!({"active_id":"b","models":[{"provider":"p","model":"one","id":"a","api_key":"secret-one"},{"provider":"p","model":"two","id":"b","api_key":"secret-two"}]}).to_string();
    fs::write(data.join("models.json"), &old).unwrap();
    fs::write(
        data.join("preferences.json"),
        r#"{"custom_system_prompt":"Original"}"#,
    )
    .unwrap();
    fs::write(source.join("memory/roles/demo/a.json"), "{}").unwrap();
    let import = || {
        Command::new(env!("CARGO_BIN_EXE_alembic-backend"))
            .env("PATH", "")
            .env("ALEMBIC_HOME", &home)
            .arg("--import")
            .arg(&source)
            .output()
            .unwrap()
    };
    fs::write(data.join("permissions.json"), "{").unwrap();
    assert!(!import().status.success());
    assert!(!home.join("data").exists());
    fs::write(data.join("permissions.json"), "{}").unwrap();
    fs::write(
        data.join("extensions.json"),
        r#"{"mcp":{"local":{"enabled":true}}}"#,
    )
    .unwrap();
    let db = data.join("automations.sqlite3");
    rusqlite::Connection::open(&db)
        .unwrap()
        .execute_batch(
            "CREATE TABLE tasks(manual INTEGER,next_at INTEGER,status TEXT);
         INSERT INTO tasks VALUES(1,123,'active');",
        )
        .unwrap();
    let result = import();
    assert!(result.status.success(), "{:?}", result.stderr);
    assert!(!String::from_utf8_lossy(&result.stdout).contains("secret"));
    let read = |p: &str| serde_json::from_slice::<Value>(&fs::read(home.join(p)).unwrap()).unwrap();
    assert_eq!(
        read("data/extensions.json")["mcp"]["local"]["enabled"],
        false
    );
    let task = |p| {
        rusqlite::Connection::open(p)
            .unwrap()
            .query_row("SELECT manual,next_at,status FROM tasks", [], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, Option<i64>>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })
            .unwrap()
    };
    assert_eq!(
        task(home.join("data/automations.sqlite3")),
        (0, None, "paused".into())
    );
    assert_eq!(task(db), (1, Some(123), "active".into()));
    let m = read("data/models.json");
    assert_eq!(m["providers"].as_array().unwrap().len(), 2);
    assert_eq!(m["active_model_id"], "b");
    assert_eq!(m["active_provider_id"], m["providers"][1]["id"]);
    assert_eq!(
        read("data/prompts.json")["prompts"][0]["content"],
        "Original"
    );
    assert!(home.join("memory/roles/demo/a.json").exists());
    assert_eq!(fs::read_to_string(data.join("models.json")).unwrap(), old);
    assert!(!import().status.success());
}
