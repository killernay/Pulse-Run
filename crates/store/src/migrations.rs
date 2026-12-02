use rusqlite::{Connection, OptionalExtension, params};

use crate::{Error, Result};

/// Ordered embedded migrations. Append only; never edit an applied one.
const MIGRATIONS: &[(i64, &str)] = &[
    (1, include_str!("../migrations/0001_init.sql")),
    (2, include_str!("../migrations/0002_screening.sql")),
    (3, include_str!("../migrations/0003_ride.sql")),
    (4, include_str!("../migrations/0004_ai_history.sql")),
];

pub(crate) fn run(conn: &mut Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS schema_migrations (
             version    INTEGER PRIMARY KEY,
             applied_at TEXT NOT NULL
         )",
    )?;
    let current = current_version(conn)?;
    let latest = MIGRATIONS.last().map_or(0, |(v, _)| *v);
    if current > latest {
        return Err(Error::SchemaTooNew {
            found: current,
            supported: latest,
        });
    }
    for (version, sql) in MIGRATIONS.iter().filter(|(v, _)| *v > current) {
        let tx = conn.transaction()?;
        tx.execute_batch(sql)?;
        tx.execute(
            "INSERT INTO schema_migrations (version, applied_at)
             VALUES (?1, strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))",
            params![version],
        )?;
        tx.commit()?;
    }
    Ok(())
}

pub(crate) fn current_version(conn: &Connection) -> Result<i64> {
    let v: Option<i64> = conn
        .query_row("SELECT MAX(version) FROM schema_migrations", [], |r| {
            r.get(0)
        })
        .optional()?
        .flatten();
    Ok(v.unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A database left at `version` by an older build.
    fn at_version(version: i64) -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE schema_migrations (version INTEGER PRIMARY KEY, applied_at TEXT NOT NULL)",
        )
        .unwrap();
        for (v, sql) in MIGRATIONS.iter().filter(|(v, _)| *v <= version) {
            conn.execute_batch(sql).unwrap();
            conn.execute(
                "INSERT INTO schema_migrations VALUES (?1, '2026-01-01T00:00:00Z')",
                params![v],
            )
            .unwrap();
        }
        conn
    }

    #[test]
    fn v4_moves_the_cached_weekly_review_into_ai_review() {
        let mut conn = at_version(3);
        let cached = r#"{"date":"2026-11-30","provider":"custom","model":"gpt-4.1-mini",
            "share_conditions":true,"lang":"en","review":{"text_markdown":"Week one","highlights":["a"],
            "model":"gpt-4.1-mini","cost_usd":null,"tokens":{"prompt":10,"completion":2},
            "generated_at":"2026-11-30T07:00:00Z","cached":false}}"#;
        conn.execute(
            "INSERT INTO settings (key, value_json) VALUES ('ai_weekly_review', ?1), ('theme', '\"dark\"')",
            params![cached],
        )
        .unwrap();
        run(&mut conn).unwrap();

        let row: (String, String, String, bool, String, String, String) = conn
            .query_row(
                "SELECT day, provider, model, share_conditions, lang, review_json, created_at
                 FROM ai_review",
                [],
                |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                        r.get(6)?,
                    ))
                },
            )
            .unwrap();
        assert_eq!(
            (&*row.0, &*row.1, &*row.2, row.3, &*row.4, &*row.6),
            (
                "2026-11-30",
                "custom",
                "gpt-4.1-mini",
                true,
                "en",
                "2026-11-30T07:00:00Z"
            )
        );
        let review: serde_json::Value = serde_json::from_str(&row.5).unwrap();
        assert_eq!(review["highlights"][0], "a");
        assert_eq!(review["tokens"]["prompt"], 10);
        let keys: Vec<String> = conn
            .prepare("SELECT key FROM settings ORDER BY key")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(keys, ["theme"]);
    }

    #[test]
    fn v4_without_a_cached_review_starts_empty() {
        let mut conn = at_version(3);
        // An unreadable value is dropped, not migrated.
        conn.execute(
            "INSERT INTO settings VALUES ('ai_weekly_review', 'not json')",
            [],
        )
        .unwrap();
        run(&mut conn).unwrap();
        let n: i64 = conn
            .query_row("SELECT COUNT(*) FROM ai_review", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 0);
        let left: i64 = conn
            .query_row("SELECT COUNT(*) FROM settings", [], |r| r.get(0))
            .unwrap();
        assert_eq!(left, 0);
    }
}
