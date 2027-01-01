//! One terminal JS-compatible record per logical bot turn, independent of
//! how many read rounds it needed. No chat content, prompts or credentials.
use super::*;

#[derive(Default)]
pub(crate) struct Charge {
    pub prompt: u64,
    pub completion: u64,
    pub cost: Option<f64>,
    pub failure: Option<&'static str>,
}

pub(crate) struct Audit {
    id: String,
    bot: i64,
    player: Option<i64>,
    event: &'static str,
    channel: &'static str,
    started: i64,
    model: String,
    total: Charge,
    rounds: u32,
    finished: i64,
    outcome: &'static str,
}
impl Audit {
    pub(crate) fn new(
        bot: i64,
        player: Option<i64>,
        event: &'static str,
        channel: &'static str,
        started: i64,
        model: &str,
    ) -> Self {
        let id = js::conv_next_turn_id(
            None,
            Some(channel),
            player.unwrap_or_default() as f64,
            bot as f64,
            started as f64,
        );
        Self {
            id,
            bot,
            player,
            event,
            channel,
            started,
            model: js::conv_normalize_text(Some(model), 160),
            total: Charge::default(),
            rounds: 0,
            finished: started,
            outcome: "success",
        }
    }
    pub(crate) fn charge(&mut self, charge: Charge) {
        self.total.prompt += charge.prompt;
        self.total.completion += charge.completion;
        if let Some(cost) = charge.cost.filter(|&v| v.is_finite() && v >= 0.) {
            *self.total.cost.get_or_insert(0.) += cost;
        }
        if charge.failure.is_some() {
            self.total.failure = charge.failure
        }
        self.rounds += 1;
    }
    pub(crate) fn reject(&mut self, code: &'static str) {
        self.total.failure.get_or_insert(code);
    }
    pub(crate) fn finish(mut self, now: i64, outcome: &'static str) -> Self {
        self.finished = now.max(self.started);
        self.outcome = outcome;
        self
    }
    pub(crate) fn save(&self, store: &mut WorldStore) -> Result<()> {
        self.write(&mut store.conn)
    }
    fn write(&self, c: &mut Connection) -> Result<()> {
        let state = if self.total.failure.is_some()
            || matches!(
                self.outcome,
                "actor_changed"
                    | "budget"
                    | "invalid_target"
                    | "request_failed"
                    | "commit_failed"
                    | "discarded"
            ) {
            "failed"
        } else {
            "completed"
        };
        let tx = c.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let inserted=tx.prepare_cached(
            "INSERT INTO bot_llm_turns(turnId,playerId,botId,eventType,channel,state,requestId,startedAt,finishedAt,
            outcome,model,promptTokens,completionTokens,totalTokens,cost,error,metaJson)
            SELECT ?1, (SELECT id FROM characters WHERE id=?2), ?3, ?4, ?5, ?6, ?1, ?7, ?8, ?9, ?10, ?11, ?12, ?11+?12, ?13, ?14, ?15
            WHERE EXISTS(SELECT 1 FROM characters WHERE id=?3) ON CONFLICT(turnId) DO NOTHING"
        )?.execute(params![self.id,self.player,self.bot,self.event,self.channel,state,self.started,self.finished,
            self.outcome,self.model,self.total.prompt,self.total.completion,self.total.cost,self.total.failure.unwrap_or(""),
            serde_json::json!({"rounds":self.rounds}).to_string()])?;
        if inserted == 1 && tx.last_insert_rowid() % 64 == 0 {
            // Match PersistentStateRetention. Use the age index for stale
            // rows. Cap work on the writer to one deletion batch per sweep.
            tx.prepare_cached("DELETE FROM bot_llm_turns WHERE id IN (
                SELECT id FROM bot_llm_turns WHERE state IN ('completed','failed') AND
                COALESCE(finishedAt,startedAt,0)<?1 ORDER BY COALESCE(finishedAt,startedAt,0),id LIMIT 64)"
            )?.execute([self.finished.saturating_sub(30*86_400_000)])?;
            if tx.last_insert_rowid() > 50000 {
                tx.prepare_cached(
                    "DELETE FROM bot_llm_turns WHERE id IN (
                    SELECT id FROM bot_llm_turns WHERE state IN ('completed','failed')
                    ORDER BY id DESC LIMIT 64 OFFSET 50000)",
                )?
                .execute([])?;
            }
        }
        tx.commit()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn one_summary_per_turn_even_on_a_failed_second_call_and_repeated_checkpoint() {
        let mut db = Connection::open_in_memory().unwrap();
        db.execute_batch("PRAGMA foreign_keys=ON; CREATE TABLE characters(id INTEGER PRIMARY KEY); INSERT INTO characters VALUES(1),(2);").unwrap();
        install(&db).unwrap();
        let mut t = Audit::new(2, Some(1), "bot_remote_chat", "client_tell", 200, "test");
        t.charge(Charge {
            prompt: 62,
            completion: 9,
            cost: Some(0.012),
            failure: None,
        });
        t.charge(Charge {
            prompt: 102,
            completion: 11,
            cost: None,
            failure: Some("schema_error"),
        });
        let done = t.finish(500, "fallback");
        done.write(&mut db).unwrap();
        done.write(&mut db).unwrap();
        let rows=db.query_row("SELECT count(*) FROM bot_llm_turns WHERE playerId=1 AND botId=2
            AND state='failed' AND error='schema_error' AND totalTokens=184 AND promptTokens=164 AND completionTokens=20
            AND cost=0.012 AND startedAt=200 AND finishedAt=500 AND json_extract(metaJson,'$.rounds')=2",[],|r|r.get::<_,usize>(0)).unwrap();
        assert_eq!(rows, 1);
        assert_eq!(
            db.query_row("SELECT count(*) FROM bot_conversation_messages", [], |r| {
                r.get::<_, usize>(0)
            })
            .unwrap(),
            0
        );
    }
}
