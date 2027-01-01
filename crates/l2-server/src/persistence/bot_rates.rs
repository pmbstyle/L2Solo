//! Revalue held decisions once per progression profile. JS keeps the
//! decision in mindJson. Native life rows keep the same keys in statsJson.
use super::*;

fn apply(conn: &mut Connection, profile: &str, first: u8, wake: u8) -> io::Result<usize> {
    let tx = conn
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(sql_err)?;
    let current: Option<String> = tx
        .query_row(
            "SELECT value FROM world_meta WHERE key='progressionRate'",
            [],
            |r| r.get(0),
        )
        .optional()
        .map_err(sql_err)?;
    if current.as_deref() == Some(profile) {
        return Ok(0);
    }
    // The marker must never advance past an interrupted update. Keep
    // unsupported legacy payloads untouched, just as life restoration does.
    let count = tx
        .execute(
            "UPDATE bot_life_state SET statsJson=json_set(
            COALESCE(NULLIF(statsJson,''),'{}'),
            '$.woken',COALESCE(json_extract(NULLIF(statsJson,''),'$.woken'),?1) | ?2,
            '$.situationSeq',COALESCE(json_extract(NULLIF(statsJson,''),'$.situationSeq'),0)+1)
         WHERE CASE WHEN statsJson IS NULL OR statsJson='' THEN 1
                    WHEN json_valid(statsJson) THEN json_type(statsJson)='object'
                    ELSE 0 END",
            params![first, wake],
        )
        .map_err(sql_err)?;
    tx.execute(
        "INSERT INTO world_meta(key,value) VALUES('progressionRate',?1)
        ON CONFLICT(key) DO UPDATE SET value=excluded.value",
        [profile],
    )
    .map_err(sql_err)?;
    tx.commit().map_err(sql_err)?;
    Ok(count)
}

impl WorldStore {
    pub(crate) fn wake_changed_rates(
        &mut self,
        profile: &str,
        first: u8,
        wake: u8,
    ) -> io::Result<usize> {
        apply(&mut self.conn, profile, first, wake)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            r#"CREATE TABLE world_meta (key TEXT PRIMARY KEY, value TEXT);
            CREATE TABLE bot_life_state(id INTEGER PRIMARY KEY,statsJson TEXT);
            INSERT INTO bot_life_state(statsJson) VALUES
            ('{"woken":64,"waiting":256,"situationSeq":7,"other":[1,4]}'),
            (''), ('broken'),('[]'),(NULL);"#,
        )
        .unwrap();
        db
    }
    fn get(db: &Connection, id: i64) -> String {
        db.query_row(
            "SELECT statsJson FROM bot_life_state WHERE id=?1",
            [id],
            |r| r.get(0),
        )
        .unwrap()
    }
    #[test]
    fn a_new_or_changed_rate_wakes_each_held_plan_exactly_once() {
        let mut db = sample();
        assert_eq!(apply(&mut db, "x1", 63, 3).unwrap(), 3);
        assert_eq!(apply(&mut db, "x1", 63, 3).unwrap(), 0);
        assert_eq!(
            get(&db, 1),
            r#"{"woken":67,"waiting":256,"situationSeq":8,"other":[1,4]}"#
        );
        assert_eq!(get(&db, 2), r#"{"woken":63,"situationSeq":1}"#);
        assert_eq!(get(&db, 5), get(&db, 2));
        assert_eq!(get(&db, 3), "broken");
        assert_eq!(get(&db, 4), "[]");
        assert_eq!(apply(&mut db, "x10", 63, 3).unwrap(), 3);
        assert_eq!(
            get(&db, 1),
            r#"{"woken":67,"waiting":256,"situationSeq":9,"other":[1,4]}"#
        );
        assert_eq!(apply(&mut db, "x10", 63, 3).unwrap(), 0);
    }
    #[test]
    fn a_failed_meta_write_rolls_back_the_wake_and_retries_at_boot() {
        let mut db = sample();
        let before = get(&db, 1);
        db.execute_batch("CREATE TRIGGER reject BEFORE INSERT ON world_meta BEGIN SELECT RAISE(ABORT,'busy'); END;").unwrap();
        assert!(apply(&mut db, "x10", 63, 3).is_err());
        assert_eq!(get(&db, 1), before);
        db.execute_batch("DROP TRIGGER reject").unwrap();
        assert_eq!(apply(&mut db, "x10", 63, 3).unwrap(), 3);
    }
}
