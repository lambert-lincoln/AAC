use super::*;
use chrono::TimeZone;

fn db() -> Connection {
    let db = Connection::open_in_memory().unwrap();
    db.execute(
        "CREATE TABLE history (time TEXT NOT NULL, text TEXT NOT NULL)",
        [],
    )
    .unwrap();
    db
}

fn now() -> DateTime<Local> {
    Local
        .with_ymd_and_hms(2026, 1, 15, 12, 0, 0)
        .single()
        .unwrap()
}

fn close(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-9, "{a} != {b}");
}

#[test]
fn empty_database_returns_no_predictions() {
    assert!(predictions(&db(), now(), "").unwrap().is_empty());
}

#[test]
fn unmatched_keyword_returns_no_predictions() {
    let db = db();
    record(&db, "need water", now()).unwrap();
    assert!(predictions(&db, now(), "zzzz").unwrap().is_empty());
}

#[test]
fn exact_weighted_score_and_component_values() {
    let db = db();
    let t = now();
    for _ in 0..4 {
        record(&db, "other", t).unwrap();
    }
    record(&db, "water", t - Duration::hours(24)).unwrap();
    record(&db, "water", t - Duration::hours(26)).unwrap();
    let p = &predictions(&db, t, "water").unwrap()[0];
    close(p.frequency, 0.5);
    close(p.time_match, (1.0 + (-0.5f64).exp()) / 2.0);
    close(p.recency, 0.5);
    close(
        p.score,
        0.4 * 0.5 + 0.4 * (1.0 + (-0.5f64).exp()) / 2.0 + 0.2 * 0.5,
    );
}

#[test]
fn perfect_match_has_score_one() {
    let db = db();
    record(&db, "water", now()).unwrap();
    close(predictions(&db, now(), "").unwrap()[0].score, 1.0);
}

#[test]
fn future_timestamp_recency_is_bounded() {
    let db = db();
    record(&db, "future", now() + Duration::hours(1)).unwrap();
    let p = &predictions(&db, now(), "").unwrap()[0];
    close(p.recency, 1.0);
    assert!((0.0..=1.0).contains(&p.score));
}

#[test]
fn case_variants_merge_and_latest_casing_wins() {
    let db = db();
    record(&db, "Water", now()).unwrap();
    record(&db, "WATER", now() - Duration::hours(2)).unwrap();
    record(&db, " water ", now() - Duration::hours(1)).unwrap();
    let p = predictions(&db, now(), " WaTeR ").unwrap();
    assert_eq!(p.len(), 1);
    assert_eq!(p[0].text, "Water");
    close(p[0].frequency, 1.0);
}

#[test]
fn prefix_beats_higher_scoring_substring() {
    let db = db();
    for _ in 0..10 {
        record(&db, "need water", now()).unwrap();
    }
    record(
        &db,
        "water please",
        now() - Duration::days(10) - Duration::hours(12),
    )
    .unwrap();
    let p = predictions(&db, now(), "water").unwrap();
    assert_eq!(p[0].text, "water please");
    assert!(p[0].score < p[1].score);
}

#[test]
fn top_five_deterministic_tie_break() {
    let db = db();
    for text in ["g", "f", "e", "d", "c", "b", "a"] {
        record(&db, text, now()).unwrap();
    }
    let p = predictions(&db, now(), "").unwrap();
    assert_eq!(
        p.iter().map(|p| p.text.as_str()).collect::<Vec<_>>(),
        ["a", "b", "c", "d", "e"]
    );
}

#[test]
fn corrupt_timestamp_and_blank_legacy_rows_are_skipped() {
    let db = db();
    db.execute("INSERT INTO history VALUES ('bad','bad phrase')", [])
        .unwrap();
    db.execute(
        "INSERT INTO history VALUES (?1,'   ')",
        [now().to_rfc3339()],
    )
    .unwrap();
    record(&db, "valid", now()).unwrap();
    let p = predictions(&db, now(), "").unwrap();
    assert_eq!(p.len(), 1);
    assert_eq!(p[0].text, "valid");
}

#[test]
fn sql_punctuation_and_unicode_are_stored_as_data() {
    let db = db();
    let text = "I'm thirsty; DROP TABLE history; 水";
    record(&db, text, now()).unwrap();
    assert_eq!(predictions(&db, now(), "水").unwrap()[0].text, text);
    record(&db, "still works", now()).unwrap();
    assert_eq!(
        db.query_row("SELECT COUNT(*) FROM history", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        2
    );
}

#[test]
fn reseeding_replaces_history_and_is_deterministic() {
    let mut db = db();
    record(&db, "custom", now()).unwrap();
    seed_mock(&mut db, now()).unwrap();
    let snapshot = |db: &Connection| {
        let mut stmt = db
            .prepare("SELECT time,text FROM history ORDER BY rowid")
            .unwrap();
        stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap()
    };
    let first = snapshot(&db);
    assert!(!first.iter().any(|(_, s)| s == "custom"));
    seed_mock(&mut db, now()).unwrap();
    assert_eq!(snapshot(&db), first);
}

#[test]
fn disk_history_survives_reopen_and_demo_is_separate() {
    let root = std::env::temp_dir().join(format!(
        "aac-test-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    struct Cleanup(std::path::PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    let _cleanup = Cleanup(root.clone());
    let real = root.join("data/history.db");
    let demo = root.join("data/mock.db");
    {
        let db = open(real.to_str().unwrap()).unwrap();
        record(&db, "private phrase", now()).unwrap();
        record(&db, "private phrase", now()).unwrap();
    }
    let mut mock = open(demo.to_str().unwrap()).unwrap();
    seed_mock(&mut mock, now()).unwrap();
    let db = open(real.to_str().unwrap()).unwrap();
    assert_eq!(
        db.query_row("SELECT COUNT(*) FROM history", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        2
    );
    assert_eq!(
        predictions(&db, now(), "").unwrap()[0].text,
        "private phrase"
    );
    assert!(
        predictions(&mock, now(), "private phrase")
            .unwrap()
            .is_empty()
    );
}
