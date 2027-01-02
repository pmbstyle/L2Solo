//! Shared BotConversationStore schema. Ordering belongs to a player/bot
//! pair, even when two turns have the same timestamp or a world rewinds.
use super::{BASE_SCHEMA_SQL, WorldStore};
use l2_bot_ai_core::dialogue_policy as js;
use rusqlite::{Connection, OptionalExtension, Result, TransactionBehavior, params};

mod history;
pub(crate) mod inference;

pub(super) fn install(c: &Connection) -> Result<()> {
    // Old imported saves can predate conversations entirely. Reuse the
    // project's table definitions so both servers can reopen the same save.
    let start = BASE_SCHEMA_SQL
        .find("CREATE TABLE IF NOT EXISTS bot_conversations (")
        .expect("conversation schema");
    let end = BASE_SCHEMA_SQL
        .find("CREATE TABLE IF NOT EXISTS bot_negotiations (")
        .expect("journal schema");
    let tx = c.unchecked_transaction()?;
    tx.execute_batch(&BASE_SCHEMA_SQL[start..end])?;
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS bot_clan_dialogue_messages (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            clanId INTEGER NOT NULL REFERENCES clans(id) ON DELETE CASCADE,
            turnId TEXT NOT NULL,
            role TEXT NOT NULL CHECK(role IN ('player', 'bot')),
            speakerId INTEGER REFERENCES characters(id) ON DELETE SET NULL,
            name TEXT NOT NULL,
            text TEXT NOT NULL,
            createdAt INTEGER NOT NULL,
            UNIQUE(clanId,turnId,role)
        );
        CREATE INDEX IF NOT EXISTS bot_clan_dialogue_recent
            ON bot_clan_dialogue_messages(clanId,id DESC);",
    )?;
    let mut migrated = false;
    for (table, columns) in [
        (
            "bot_conversations",
            &["summaryThroughOrdinal", "nextTurnOrdinal", "createdAt"][..],
        ),
        (
            "bot_conversation_messages",
            &[
                "turnOrdinal",
                "messageOrder",
                "compacted",
                "createdAt",
                "channel",
                "text",
                "delivered",
            ][..],
        ),
    ] {
        let mut q = tx.prepare(&format!("PRAGMA table_info({table})"))?;
        let old = q
            .query_map([], |r| r.get::<_, String>(1))?
            .collect::<Result<Vec<_>>>()?;
        drop(q);
        for &col in columns {
            if !old.iter().any(|n| n == col) {
                let definition = match col {
                    // Unlabelled JS history is never safe to replay as a whisper.
                    "channel" => "TEXT NOT NULL DEFAULT 'local'",
                    "text" => "TEXT NOT NULL DEFAULT ''",
                    "delivered" => "INTEGER NOT NULL DEFAULT 1",
                    _ => "INTEGER NOT NULL DEFAULT 0",
                };
                tx.execute_batch(&format!(
                    "ALTER TABLE {table} ADD COLUMN {col} {definition}"
                ))?;
                migrated = true;
            }
        }
    }
    if migrated || !tx.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='bot_conversation_messages_order')",[],|r|r.get::<_,bool>(0))? {
        tx.execute_batch("UPDATE bot_conversation_messages SET
            turnOrdinal=COALESCE((SELECT MIN(m.id) FROM bot_conversation_messages m
                WHERE m.conversationId=bot_conversation_messages.conversationId AND m.turnId=bot_conversation_messages.turnId),id)
            WHERE turnOrdinal=0;
            UPDATE bot_conversation_messages SET messageOrder=CASE role WHEN 'player' THEN 0 WHEN 'bot' THEN 1 ELSE 2 END;
            UPDATE bot_conversations SET nextTurnOrdinal=COALESCE(
              (SELECT MAX(turnOrdinal) FROM bot_conversation_messages WHERE conversationId=bot_conversations.id),0)
              WHERE nextTurnOrdinal=0;
            UPDATE bot_conversations SET summaryThroughOrdinal=COALESCE(
              (SELECT MAX(turnOrdinal) FROM bot_conversation_messages WHERE conversationId=bot_conversations.id
                  AND id<=bot_conversations.summaryThroughId),0)
              WHERE summaryThroughId>0 AND summaryThroughOrdinal=0;
            CREATE INDEX IF NOT EXISTS bot_conversation_messages_order ON bot_conversation_messages(conversationId,compacted,turnOrdinal,messageOrder,id);")?;
    }
    if migrated {
        // The earliest JS tables also lack the conflict targets used when
        // appending a new delivered pair. Avoid redundant indexes on new saves.
        for (table, index, columns) in [
            (
                "bot_conversations",
                "bot_conversation_pair",
                "playerId,botId",
            ),
            (
                "bot_conversation_messages",
                "bot_conversation_role",
                "conversationId,turnId,role",
            ),
        ] {
            let has_key: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM pragma_index_list(?1) AS l
                 WHERE l.[unique]=1 AND l.partial=0 AND
                 (SELECT group_concat(name,',') FROM pragma_index_info(l.name))=?2)",
                [table, columns],
                |r| r.get(0),
            )?;
            if !has_key {
                tx.execute_batch(&format!(
                    "CREATE UNIQUE INDEX IF NOT EXISTS {index} ON {table}({columns})"
                ))?;
            }
        }
    }
    tx.execute_batch("CREATE INDEX IF NOT EXISTS bot_conversation_private_history
        ON bot_conversation_messages(conversationId, channel, role, compacted, delivered, turnOrdinal DESC)")?;
    tx.commit()
}

#[derive(Debug, Clone)]
struct ClanTurn {
    clan: i64,
    player_name: String,
    bot_name: String,
    question: String,
    answer: String,
}

#[derive(Debug, Clone)]
pub(crate) struct Exchange {
    clan: Option<Box<ClanTurn>>,
    player: i64,
    bot: i64,
    turn: String,
    channel: String,
    question: String,
    answer: Option<String>,
    now: i64,
}
impl Exchange {
    pub(crate) fn new(
        player: i64,
        bot: i64,
        channel: &str,
        text: &str,
        answer: Option<&str>,
        now: i64,
    ) -> Option<Self> {
        let question = js::conv_normalize_text(Some(text), 360);
        if player <= 0 || bot <= 0 || player == bot || question.is_empty() {
            return None;
        }
        let channel = js::conv_normalize_channel(Some(channel));
        let turn =
            js::conv_next_turn_id(None, Some(&channel), player as f64, bot as f64, now as f64);
        let answer = answer
            .map(|s| js::conv_normalize_text(Some(s), 360))
            .filter(|s| !s.is_empty());
        Some(Self {
            clan: None,
            player,
            bot,
            turn,
            channel,
            question,
            answer,
            now,
        })
    }

    pub(crate) fn in_clan(
        mut self,
        clan: i64,
        player_name: &str,
        bot_name: &str,
        question: &str,
        answer: &str,
    ) -> Self {
        if self.channel == "clan_chat" && clan > 0 && self.answer.is_some() {
            self.clan = Some(Box::new(ClanTurn {
                clan,
                player_name: player_name.chars().take(48).collect(),
                bot_name: bot_name.chars().take(48).collect(),
                question: question.chars().take(500).collect(),
                answer: answer.chars().take(500).collect(),
            }));
        }
        self
    }

    pub(crate) fn answered(mut self, line: &str) -> Self {
        self.answer = Some(js::conv_normalize_text(Some(line), 360));
        self
    }

    /// The ordinary ordered world writer owns these transactions. Never
    /// open a per-character connection or wait for disk in the chat handler.
    pub(crate) fn save(&self, store: &mut WorldStore) -> Result<()> {
        self.write(&mut store.conn)
    }
    fn write(&self, c: &mut Connection) -> Result<()> {
        let tx = c.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.prepare_cached(
            "INSERT INTO bot_conversations(playerId,botId,createdAt,updatedAt)
            VALUES(?1,?2,?3,?3) ON CONFLICT(playerId,botId) DO NOTHING",
        )?
        .execute(params![self.player, self.bot, self.now])?;
        let (id, last): (i64, i64) = tx
            .prepare_cached(
                "SELECT id,nextTurnOrdinal FROM bot_conversations
            WHERE playerId=?1 AND botId=?2",
            )?
            .query_row([self.player, self.bot], |r| Ok((r.get(0)?, r.get(1)?)))?;
        let existing=tx.prepare_cached("SELECT turnOrdinal FROM bot_conversation_messages WHERE conversationId=? AND turnId=? LIMIT 1")?
            .query_row(params![id,self.turn],|r|r.get::<_,i64>(0)).optional()?;
        let ordinal = existing.unwrap_or_else(|| last.saturating_add(1));
        {
            let mut q=tx.prepare_cached("INSERT INTO bot_conversation_messages
                (conversationId,turnId,role,channel,text,delivered,createdAt,turnOrdinal,messageOrder)
                VALUES (?1,?2,?3,?4,?5,1,?6,?7,?8)
                ON CONFLICT(conversationId,turnId,role) DO NOTHING")?;
            q.execute(params![
                id,
                self.turn,
                "player",
                self.channel,
                self.question,
                self.now,
                ordinal,
                0
            ])?;
            if let Some(reply) = self.answer.as_deref() {
                q.execute(params![
                    id,
                    self.turn,
                    "bot",
                    self.channel,
                    reply,
                    self.now,
                    ordinal,
                    1
                ])?;
            }
        }
        tx.prepare_cached("UPDATE bot_conversations SET updatedAt=?2, nextTurnOrdinal=max(nextTurnOrdinal,?3) WHERE id=?1")?
            .execute(params![id,self.now,ordinal])?;
        // Keep the JS retention cap. Only touch this pair and at most one
        // bounded batch of older rows, independent of world population.
        if ordinal > 256 {
            tx.prepare_cached(
                "DELETE FROM bot_conversation_messages WHERE id IN (
                SELECT id FROM bot_conversation_messages
                WHERE conversationId=?1 AND compacted=0
                ORDER BY turnOrdinal DESC,messageOrder DESC,id DESC LIMIT 64 OFFSET 512)",
            )?
            .execute([id])?;
        }
        // Both views of one clan exchange carry the same turn id. A clan
        // can disband while a write is queued. Never recreate its history.
        if let Some(c) = self.clan.as_deref() {
            let mut add = tx.prepare_cached(
                "INSERT INTO bot_clan_dialogue_messages
                 (clanId,turnId,role,speakerId,name,text,createdAt)
                 SELECT ?1,?2,?3,?4,?5,?6,?7 WHERE EXISTS(SELECT 1 FROM clans WHERE id=?1)
                 ON CONFLICT(clanId,turnId,role) DO NOTHING",
            )?;
            for (role, id, name, text) in [
                ("player", self.player, &c.player_name, &c.question),
                ("bot", self.bot, &c.bot_name, &c.answer),
            ] {
                add.execute(params![c.clan, self.turn, role, id, name, text, self.now])?;
            }
            tx.prepare_cached(
                "DELETE FROM bot_clan_dialogue_messages WHERE clanId=?1 AND id <= (
                    SELECT id FROM bot_clan_dialogue_messages WHERE clanId=?1 ORDER BY id DESC LIMIT 1 OFFSET 128
                )"
            )?.execute([c.clan])?;
        }
        tx.commit()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn database() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "PRAGMA foreign_keys=ON; CREATE TABLE characters(id INTEGER PRIMARY KEY);
            INSERT INTO characters(id) VALUES (11),(23),(37);",
        )
        .unwrap();
        db
    }
    #[test]
    fn clan_pairs_are_public_only_in_their_clan_and_keep_the_last_128_lines() {
        let mut db = database();
        db.execute_batch(
            "CREATE TABLE clans(id INTEGER PRIMARY KEY); INSERT INTO clans VALUES (7),(9);",
        )
        .unwrap();
        install(&db).unwrap();
        for i in 0..70 {
            let c = Exchange::new(11, 23, "clan_chat", "where?", Some("Giran"), i)
                .unwrap()
                .in_clan(7, "Hero", "Scout", "where?", "Giran");
            c.write(&mut db).unwrap();
            c.write(&mut db).unwrap();
        }
        for (ch, clan) in [("clan_chat", 9), ("client_tell", 7), ("clan_chat", 99)] {
            Exchange::new(11, 23, ch, "Question", Some("Answer"), 123)
                .unwrap()
                .in_clan(clan, "Hero", "Scout", "Question", "Answer")
                .write(&mut db)
                .unwrap();
        }
        let query = "SELECT COUNT(*), min(createdAt), COUNT(DISTINCT turnId)
            FROM bot_clan_dialogue_messages WHERE clanId=7";
        assert_eq!(
            db.query_row(query, [], |r| Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?
            )))
            .unwrap(),
            (128, 6, 64)
        );
        db.execute_batch("DELETE FROM clans WHERE id=7").unwrap();
        assert_eq!(
            db.query_row("SELECT count(*) FROM bot_clan_dialogue_messages", [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            2
        );
        assert_eq!(
            db.query_row("SELECT count(*) FROM bot_conversation_messages", [], |r| {
                r.get::<_, i64>(0)
            })
            .unwrap(),
            146
        );
    }
    #[test]
    fn ordered_pairs_stay_isolated_and_partial_delivery_can_be_retried() {
        let mut c = database();
        install(&c).unwrap();
        let mut first =
            Exchange::new(11, 23, "Client Tell", " Where  are you?  ", None, 700).unwrap();
        first.write(&mut c).unwrap();
        Exchange::new(11, 37, "local", "Hello", Some("Hi"), 700)
            .unwrap()
            .write(&mut c)
            .unwrap();
        Exchange::new(11, 23, "local", "Again?", Some("Giran"), 100)
            .unwrap()
            .write(&mut c)
            .unwrap();
        first.answer = Some("Giran.".into());
        first.write(&mut c).unwrap();
        first.write(&mut c).unwrap();
        install(&c).unwrap();
        let (turns,history):(i64,String)=c.query_row("SELECT nextTurnOrdinal,group_concat(text,'|') FROM
            (SELECT c.nextTurnOrdinal,m.text FROM bot_conversations c JOIN bot_conversation_messages m ON c.id=m.conversationId
             WHERE c.botId=23 ORDER BY m.turnOrdinal,m.messageOrder)",[],|r|Ok((r.get(0)?,r.get(1)?))).unwrap();
        assert_eq!(
            (turns, history.as_str()),
            (2, "Where are you?|Giran.|Again?|Giran")
        );
        assert!(Exchange::new(11, 23, "local", "   ", None, 1).is_none());
        assert!(Exchange::new(11, 11, "local", "test", None, 1).is_none());
        assert!(
            Exchange::new(11, 95, "local", "test", None, 1)
                .unwrap()
                .write(&mut c)
                .is_err()
        );
    }

    #[test]
    fn migrate_out_of_order_js_replies_without_losing_the_summary_boundary() {
        let mut c = database();
        c.execute_batch("CREATE TABLE bot_conversations(id INTEGER PRIMARY KEY, playerId INTEGER,botId INTEGER,
                summary TEXT,summaryThroughId INTEGER,updatedAt INTEGER);
            CREATE TABLE bot_conversation_messages(id INTEGER PRIMARY KEY,conversationId INTEGER,turnId TEXT,role TEXT);
            INSERT INTO bot_conversations VALUES(5,11,23,'prior text',44,0);
            INSERT INTO bot_conversation_messages VALUES(44,5,'a','player'),(45,5,'b','player'),(46,5,'a','bot');").unwrap();
        install(&c).unwrap();
        install(&c).unwrap();
        let data:(String,i64,i64,i64,i64)=c.query_row("SELECT summary,summaryThroughOrdinal,nextTurnOrdinal,turnOrdinal,messageOrder
            FROM bot_conversations c JOIN bot_conversation_messages m ON c.id=m.conversationId WHERE m.id=46",[],
            |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?))).unwrap();
        assert_eq!(data, ("prior text".into(), 44, 45, 44, 1));
        Exchange::new(11, 23, "client_tell", "new?", Some("yes"), 200)
            .unwrap()
            .write(&mut c)
            .unwrap();
        let next: i64 = c
            .query_row(
                "SELECT nextTurnOrdinal FROM bot_conversations WHERE id=5",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(next, 46);
    }
}
