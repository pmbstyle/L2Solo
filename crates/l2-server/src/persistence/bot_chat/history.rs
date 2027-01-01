//! The read-only WAL connection can recover earlier private exchanges
//! without competing with the population writer. Public and party speech
//! never use this path, even for the same player/bot pair.
use super::*;
use crate::persistence::InventoryReader;
impl InventoryReader {
    pub(crate) fn private_turns(
        &self,
        player: i64,
        bot: i64,
        before: i64,
        limit: usize,
    ) -> Result<Vec<(String, String)>> {
        read(&self.conn, player, bot, before, limit)
    }
}
fn read(
    c: &Connection,
    player: i64,
    bot: i64,
    before: i64,
    limit: usize,
) -> Result<Vec<(String, String)>> {
    let mut stmt=c.prepare_cached(
        "SELECT substr(q.text,1,240),substr(a.text,1,240)
         FROM bot_conversations c
         JOIN bot_conversation_messages q ON q.conversationId=c.id
         JOIN bot_conversation_messages a ON a.conversationId=q.conversationId AND a.turnId=q.turnId AND a.role='bot'
         WHERE c.playerId=?1 AND c.botId=?2 AND q.channel='client_tell' AND a.channel='client_tell'
           AND q.role='player' AND q.compacted=0 AND a.compacted=0 AND q.delivered=1 AND a.delivered=1
           AND q.createdAt<?3 AND a.createdAt<?3 AND q.turnOrdinal=a.turnOrdinal
         ORDER BY q.turnOrdinal DESC LIMIT ?4"
    )?;
    let mut pairs: Vec<_> = stmt
        .query_map(params![player, bot, before, limit.min(4)], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?
        .collect::<Result<_>>()?;
    pairs.reverse();
    Ok(pairs)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_previous_complete_uncompacted_whispers_for_this_pair_are_visible() {
        let mut db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "PRAGMA foreign_keys=ON;CREATE TABLE characters(id INTEGER PRIMARY KEY);
            INSERT INTO characters VALUES(1),(2),(3);",
        )
        .unwrap();
        install(&db).unwrap();
        for (speaker, channel, q, answer, at) in [
            (1, "client_tell", "first", Some("a"), 1),
            (3, "client_tell", "other", Some("b"), 1),
            (1, "party", "secret party", Some("c"), 2),
            (1, "client_tell", "partial", None, 3),
            (1, "client_tell", "removed", Some("d"), 4),
            (1, "client_tell", "not sent", Some("e"), 5),
            (1, "client_tell", "second", Some("f"), 6),
            (1, "client_tell", "current", Some("g"), 7),
        ] {
            Exchange::new(speaker, 2, channel, q, answer, at)
                .unwrap()
                .write(&mut db)
                .unwrap();
        }
        db.execute_batch(
            "UPDATE bot_conversation_messages SET compacted=1 WHERE text='d';
            UPDATE bot_conversation_messages SET delivered=0 WHERE text='e';",
        )
        .unwrap();
        assert_eq!(
            read(&db, 1, 2, 7, 4).unwrap(),
            vec![("first".into(), "a".into()), ("second".into(), "f".into())]
        );
        assert_eq!(
            read(&db, 1, 2, 8, 1).unwrap(),
            vec![("current".into(), "g".into())]
        );
        assert!(read(&db, 2, 1, 8, 4).unwrap().is_empty());
    }
    #[test]
    fn ordinary_retention_removes_old_rows_but_preserves_absolute_turn_numbers() {
        let mut db = Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE characters(id INTEGER PRIMARY KEY); INSERT INTO characters VALUES(1),(2);").unwrap();
        install(&db).unwrap();
        for i in 1..=310 {
            let q = format!("question {i}");
            Exchange::new(1, 2, "client_tell", &q, Some("answer"), i)
                .unwrap()
                .write(&mut db)
                .unwrap();
        }
        assert_eq!(
            db.query_row("SELECT count(*) FROM bot_conversation_messages", [], |r| {
                r.get::<_, i64>(0)
            })
            .unwrap(),
            512
        );
        assert_eq!(
            db.query_row("SELECT nextTurnOrdinal FROM bot_conversations", [], |r| r
                .get::<_, i64>(
                0
            ))
            .unwrap(),
            310
        );
        assert_eq!(
            read(&db, 1, 2, 400, 4).unwrap().last().unwrap().0,
            "question 310"
        );
    }
}
