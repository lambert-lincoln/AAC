use std::{collections::HashMap, fs, path::Path};

use chrono::{DateTime, Duration, Local, Timelike};
use rusqlite::{Connection, params};

#[derive(Clone, Debug)]
pub struct Prediction {
    pub text: String,
    pub score: f64,
    #[cfg(test)]
    pub frequency: f64,
    #[cfg(test)]
    pub time_match: f64,
    #[cfg(test)]
    pub recency: f64,
}

pub fn open(path: &str) -> Result<Connection, Box<dyn std::error::Error>> {
    if let Some(parent) = Path::new(path).parent() {
        fs::create_dir_all(parent)?;
    }
    let db = Connection::open(path)?;
    db.execute(
        "CREATE TABLE IF NOT EXISTS history (time TEXT NOT NULL, text TEXT NOT NULL)",
        [],
    )?;
    Ok(db)
}

pub fn record(db: &Connection, text: &str, now: DateTime<Local>) -> rusqlite::Result<()> {
    if !text.trim().is_empty() {
        db.execute(
            "INSERT INTO history (time, text) VALUES (?1, ?2)",
            params![now.to_rfc3339(), text.trim()],
        )?;
    }
    Ok(())
}

pub fn predictions(
    db: &Connection,
    now: DateTime<Local>,
    input: &str,
) -> rusqlite::Result<Vec<Prediction>> {
    struct Stats {
        text: String,
        count: usize,
        time_sum: f64,
        last_used: i64,
    }

    let minute = (now.hour() * 60 + now.minute()) as i64;
    let mut stats = HashMap::<String, Stats>::new();
    let mut statement = db.prepare("SELECT time, text FROM history")?;
    let records = statement.query_map([], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    })?;
    for row in records {
        let (timestamp, text) = row?;
        let Ok(used_at) = DateTime::parse_from_rfc3339(&timestamp) else {
            continue;
        };
        let name = text.trim().to_lowercase();
        if name.is_empty() {
            continue;
        }
        let used_minute = (used_at.hour() * 60 + used_at.minute()) as i64;
        let delta = (minute - used_minute).abs();
        let distance = delta.min(1440 - delta) as f64;
        let similarity = (-0.5 * (distance / 120.0).powi(2)).exp();
        let entry = stats.entry(name).or_insert_with(|| Stats {
            text: text.trim().to_string(),
            count: 0,
            time_sum: 0.0,
            last_used: i64::MIN,
        });
        entry.count += 1;
        entry.time_sum += similarity;
        if used_at.timestamp() > entry.last_used {
            entry.last_used = used_at.timestamp();
            entry.text = text.trim().to_string();
        }
    }

    let max_count = stats.values().map(|entry| entry.count).max().unwrap_or(1) as f64;
    let keyword = input.trim().to_lowercase();
    let mut matches: Vec<_> = stats
        .into_iter()
        .filter_map(|(normalized, entry)| {
            if !normalized.contains(&keyword) {
                return None;
            }
            let frequency = entry.count as f64 / max_count;
            let time_match = entry.time_sum / entry.count as f64;
            let hours = ((now.timestamp() - entry.last_used).max(0) as f64) / 3600.0;
            let recency = 1.0 / (1.0 + hours / 24.0);
            let score = 0.4 * frequency + 0.4 * time_match + 0.2 * recency;
            let is_prefix = normalized.starts_with(&keyword);
            Some((
                is_prefix,
                Prediction {
                    text: entry.text,
                    score,
                    #[cfg(test)]
                    frequency,
                    #[cfg(test)]
                    time_match,
                    #[cfg(test)]
                    recency,
                },
            ))
        })
        .collect();

    matches.sort_by(|(prefix_a, a), (prefix_b, b)| {
        prefix_b
            .cmp(prefix_a)
            .then_with(|| b.score.total_cmp(&a.score))
            .then_with(|| a.text.cmp(&b.text))
    });
    Ok(matches
        .into_iter()
        .take(5)
        .map(|(_, prediction)| prediction)
        .collect())
}

// Stable pseudo-random fixture: mixed rows, with separate frequency/time/recency signals.
pub fn seed_mock(db: &mut Connection, now: DateTime<Local>) -> rusqlite::Result<()> {
    struct Rng(u64);
    impl Rng {
        fn range(&mut self, start: i64, end: i64) -> i64 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1);
            start + ((self.0 >> 32) % (end - start + 1) as u64) as i64
        }
    }

    let mut rng = Rng(20261117);
    let mut rows = Vec::new();
    let mut add =
        |rng: &mut Rng, text: &'static str, count: usize, days: (i64, i64), offset: (i64, i64)| {
            for _ in 0..count {
                let when = now - Duration::days(rng.range(days.0, days.1))
                    + Duration::minutes(rng.range(offset.0, offset.1));
                rows.push((when, text));
            }
        };

    add(&mut rng, "need water", 48, (5, 45), (-720, 720)); // High overall frequency
    add(&mut rng, "adjust pillow", 18, (1, 30), (-15, 15)); // Strong time-of-day match
    add(&mut rng, "bathroom please", 25, (2, 30), (-100, 100));
    add(&mut rng, "help me", 17, (1, 30), (-45, 45));
    add(&mut rng, "call nurse", 10, (3, 35), (-90, 90));
    add(&mut rng, "call nurse", 4, (3, 35), (-720, 720));

    for text in [
        "i feel cold",
        "i feel hot",
        "need some food",
        "turn me left",
        "turn me right",
        "open the window",
        "close the door",
        "sound too loud",
        "thank you",
        "need my blanket",
    ] {
        let count = rng.range(3, 9) as usize;
        add(&mut rng, text, count, (2, 40), (-720, 720));
    }
    rows.push((now - Duration::minutes(2), "call nurse"));
    rows.push((now - Duration::hours(3), "help me"));

    // Shuffle insertion order so the SQLite table does not arrive pre-sorted.
    for i in (1..rows.len()).rev() {
        let j = rng.range(0, i as i64) as usize;
        rows.swap(i, j);
    }

    let transaction = db.transaction()?;
    transaction.execute("DELETE FROM history", [])?;
    {
        let mut insert = transaction.prepare("INSERT INTO history (time, text) VALUES (?1, ?2)")?;
        for (when, text) in rows {
            insert.execute(params![when.to_rfc3339(), text])?;
        }
    }
    transaction.commit()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn memory_db() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        db.execute(
            "CREATE TABLE history (time TEXT NOT NULL, text TEXT NOT NULL)",
            [],
        )
        .unwrap();
        db
    }

    #[test]
    fn only_completed_nonempty_phrases_are_recorded() {
        let db = memory_db();
        let now = Local::now();
        record(&db, "  ", now).unwrap();
        record(&db, " Need water   ", now).unwrap();
        let (time, text): (String, String) = db
            .query_row("SELECT time, text FROM history", [], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .unwrap();
        assert_eq!(time, now.to_rfc3339());
        assert_eq!(text, "Need water");
        assert_eq!(predictions(&db, now, "").unwrap().len(), 1);
    }

    #[test]
    fn ranking_is_normalized_and_favors_relevant_time() {
        let db = memory_db();
        let now = Local::now();
        record(&db, "HELP ME", now - Duration::days(1)).unwrap();
        record(&db, "help me", now - Duration::days(2)).unwrap();
        record(
            &db,
            "need water",
            now - Duration::days(1) - Duration::hours(10),
        )
        .unwrap();
        let results = predictions(&db, now, "").unwrap();
        assert_eq!(results[0].text.to_lowercase(), "help me");
        assert!((results[0].frequency - 1.0).abs() < 1e-9);
        assert!(results.iter().all(|p| (0.0..=1.0).contains(&p.score)));
    }

    #[test]
    fn midnight_wrap_and_case_insensitive_fallback() {
        let db = memory_db();
        let now = Local
            .with_ymd_and_hms(2026, 11, 17, 0, 10, 0)
            .single()
            .unwrap();
        record(&db, "Need Water", now - Duration::minutes(20)).unwrap();
        record(&db, "Water Please", now).unwrap();
        let result = predictions(&db, now, "WATER").unwrap();
        assert_eq!(result.len(), 2);
        assert_eq!(result[0].text, "Water Please"); // Prefix first
        assert!(result[1].time_match > 0.98); // 23:50 is near 00:10
    }

    #[test]
    fn mock_has_five_distinct_short_winners() {
        let mut db = memory_db();
        let now = Local::now();
        seed_mock(&mut db, now).unwrap();
        let rows: i64 = db
            .query_row("SELECT COUNT(*) FROM history", [], |r| r.get(0))
            .unwrap();
        assert!(rows > 150);
        let too_long: i64 = db.query_row(
            "SELECT COUNT(*) FROM history WHERE LENGTH(TRIM(text)) - LENGTH(REPLACE(TRIM(text), ' ', '')) > 2",
            [], |r| r.get(0),
        ).unwrap();
        assert_eq!(too_long, 0);
        let three_words: i64 = db.query_row(
            "SELECT COUNT(*) FROM history WHERE LENGTH(TRIM(text)) - LENGTH(REPLACE(TRIM(text), ' ', '')) = 2",
            [], |r| r.get(0),
        ).unwrap();
        assert!(three_words > 0);
        let predicted = predictions(&db, now, "").unwrap();
        assert_eq!(predicted.len(), 5);
        assert_eq!(
            predicted
                .iter()
                .max_by(|a, b| a.frequency.total_cmp(&b.frequency))
                .unwrap()
                .text,
            "need water"
        );
        assert_eq!(
            predicted
                .iter()
                .max_by(|a, b| a.time_match.total_cmp(&b.time_match))
                .unwrap()
                .text,
            "adjust pillow"
        );
        assert_eq!(
            predicted
                .iter()
                .max_by(|a, b| a.recency.total_cmp(&b.recency))
                .unwrap()
                .text,
            "call nurse"
        );
    }
}

#[cfg(test)]
#[path = "history_tests.rs"]
mod regression;
