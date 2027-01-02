//! The world thread captures identities, membership and responsibility now.
//! The checkpoint writer handles decay, credit limits and SQLite.
use super::*;

impl LivingWorld {
    pub(in crate::game_server::bots) fn field_report(
        &mut self,
        witness: i64,
        subject: i64,
        kind: &'static str,
        responsibility: &'static str,
        at: i64,
        episode: u64,
    ) {
        let observer = self.bots[self.by_id[&witness]].clan_id;
        let actor = self.bots[self.by_id[&subject]].clan_id;
        if observer == 0 && actor == 0 {
            return;
        }
        let authorised = responsibility != "cooperation" && self.mutual(observer, actor);
        self.queue_report(ClanReport {
            episode: format!("field:{episode}"),
            at,
            kind,
            witness,
            observer,
            subject,
            actor,
            responsibility,
            authorised,
        });
    }

    pub(in crate::game_server::bots) fn hunt_report(
        &mut self,
        witness: i64,
        subject: i64,
        player_clan: i64,
        at: i64,
    ) {
        let observer = self.bots[self.by_id[&witness]].clan_id;
        let actor = self
            .by_id
            .get(&subject)
            .map_or(player_clan, |&slot| self.bots[slot].clan_id);
        if actor == 0 && observer == 0 {
            return;
        }
        self.queue_report(ClanReport {
            episode: format!("hunt:{witness}:{subject}:{at}"),
            at,
            kind: "hunted_together",
            witness,
            observer,
            subject,
            actor,
            responsibility: "cooperation",
            authorised: false,
        });
    }

    pub(in crate::game_server::bots::living_world) fn queue_report(&mut self, r: ClanReport) {
        if r.witness == r.subject || (r.observer <= 0 && r.actor <= 0) {
            return;
        }
        for id in [r.witness, r.subject] {
            if self.by_id.contains_key(&id) {
                self.link_snapshot(id)
            }
        }
        self.clan_reports.push(r);
    }
}
