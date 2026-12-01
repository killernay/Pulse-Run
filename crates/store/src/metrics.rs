use rusqlite::{Connection, Row, params};

use crate::{MetricDaily, Result, Store};

const UPSERT: &str = "INSERT INTO metric_daily (source, metric, day, value, unit)
     VALUES (?1, ?2, ?3, ?4, ?5)
     ON CONFLICT (source, metric, day) DO UPDATE SET
         value = excluded.value, unit = excluded.unit";

fn upsert(conn: &Connection, m: &MetricDaily) -> Result<()> {
    conn.prepare_cached(UPSERT)?
        .execute(params![m.source, m.metric, m.day, m.value, m.unit])?;
    Ok(())
}

fn from_row(r: &Row<'_>) -> rusqlite::Result<MetricDaily> {
    Ok(MetricDaily {
        source: r.get(0)?,
        metric: r.get(1)?,
        day: r.get(2)?,
        value: r.get(3)?,
        unit: r.get(4)?,
    })
}

impl Store {
    /// Inserts or overwrites the value for `(source, metric, day)`.
    pub fn upsert_metric(&self, m: &MetricDaily) -> Result<()> {
        upsert(&self.conn, m)
    }

    /// Upserts many metrics in one transaction.
    pub fn upsert_metrics(&self, metrics: &[MetricDaily]) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        for m in metrics {
            upsert(&tx, m)?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Values of `metric` with `from <= day <= to`, optionally limited to one
    /// source, ordered by day then source.
    pub fn metrics_range(
        &self,
        metric: &str,
        source: Option<&str>,
        from: &str,
        to: &str,
    ) -> Result<Vec<MetricDaily>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT source, metric, day, value, unit FROM metric_daily
             WHERE metric = ?1 AND day >= ?2 AND day <= ?3
               AND (?4 IS NULL OR source = ?4)
             ORDER BY day, source",
        )?;
        let rows = stmt.query_map(params![metric, from, to, source], from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}
