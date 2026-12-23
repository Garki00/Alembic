use super::*;
#[test]
fn exclusive_scheduler() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("automations.lock");
    let first = acquire(&path).unwrap();
    assert!(acquire(&path).is_err());
    drop(first);
    assert!(acquire(&path).is_ok());
}
#[test]
fn time_zone_change_recalculates_due_date() {
    let mut c = normalize(plan("daily")).unwrap();
    c["time_of_day"] = json!("12:00");
    let db = open(std::path::Path::new(":memory:")).unwrap();
    let at = 1706695200.;
    let old = save(&db, c.clone(), None, at).unwrap();
    c["timezone"] = json!("Asia/Shanghai");
    let new = save(&db, c, Some(string(&old["id"]).into()), at).unwrap();
    assert_eq!(new["next_at"], at + 18. * 3600.);
}
#[test]
fn reject_unsafe_schedule() {
    for (k, v) in [
        ("interval", json!(0)),
        ("month_day", json!(32)),
        ("weekdays", json!([0])),
        ("time_of_day", json!("24:00")),
        ("start_at", json!("2024-02-01T00:00:00")),
    ] {
        let mut c = plan("weekly");
        c[k] = v;
        assert_eq!(normalize(c).unwrap_err(), INVALID);
    }
}
fn plan(kind: &str) -> V {
    json!({"name":"x","prompt":"hi","provider_id":"p","model_id":"m","timezone":"UTC","schedule":kind,"start_at":"2024-01-31T10:00:00Z"})
}
#[test]
fn anchored_dates() {
    let t = 1706695200.;
    for (kind, days) in [
        ("daily", 1),
        ("weekly", 7),
        ("monthly", 29),
        ("weekdays", 1),
    ] {
        assert_eq!(
            Schedule::parse(&plan(kind)).unwrap().next(t),
            Some(t + days as f64 * 86400.)
        );
    }
    assert_eq!(
        Schedule::parse(&plan("minutes")).unwrap().next(t + 124.),
        Some(t + 180.)
    );
    assert_eq!(Schedule::parse(&plan("once")).unwrap().next(t), None);
}
#[test]
fn recover_without_replaying() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("automations.sqlite3");
    let mut db = open(&path).unwrap();
    let t = 1706695200.;
    let id = save(&db, plan("once"), None, t - 1.).unwrap()["id"].clone();
    assert!(claim(&mut db, t - 1.).unwrap().is_none());
    let job = claim(&mut db, t).unwrap().unwrap();
    assert!(claim(&mut db, t).unwrap().is_none());
    drop(db);
    let mut db = open(&path).unwrap();
    assert_eq!(
        detail(&db, string(&id)).unwrap()["runs"][0]["status"],
        "failed"
    );
    assert_eq!(detail(&db, string(&id)).unwrap()["status"], "ended");
    assert!(claim(&mut db, t + 1.).unwrap().is_none());
    assert!(!job.session.is_empty());
}
