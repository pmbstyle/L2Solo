//! Directed personal interactions follow Social/InteractionMemoryPolicy.
//! Use the server epoch variant of the policy. Cooldowns belong to the
//! rememberer and subject, so neither visibility nor a restart resets them.
//! Only actors with interactions allocate a journal.
use super::*;
use l2_bot_travel_core::spot_contest::FeelingRaw;
use serde::{Deserialize, Serialize};

const WEEK: i64 = 7 * 86_400_000;
const MAX_RECENT: usize = 128;
const MAX_PROTECTED: usize = 16;
const MAX_ORDINARY: usize = 32;

macro_rules! events {
    ($($name:ident => $delta:expr),+ $(,)?) => {
        #[derive(Clone,Copy,Debug,PartialEq,Eq,Serialize,Deserialize)]
        #[serde(rename_all="snake_case")]
        pub(in crate::game_server) enum Interaction { $($name),+ }
        impl Interaction{
            fn delta(self)->[i8;5]{match self {$(Self::$name=>$delta),+}}
        }
    };
}

// Affinity, trust, hostility, fear, familiarity in JS field order.
events! {
    HuntedTogether=>[2,1,0,0,1],
    HelpedInCombat=>[3,4,-1,0,1],
    Healed=>[2,2,0,0,1],
    Resurrected=>[4,5,-2,0,2],
    ResourcesReceived=>[2,3,0,0,1],
    MobContested=>[-2,-1,3,0,1],
    Attacked=>[-4,-4,6,2,1],
    Killed=>[-8,-8,12,6,2],
    AidedOpponent=>[-3,-3,4,0,1],
    InviteAttempt=>[0,0,0,0,1],
    PartyFormed=>[2,2,0,0,2],
    PartyRefused=>[0,0,0,0,1],
    PartyDismissed=>[-1,-1,0,0,0],
    PartyKicked=>[-3,-3,3,0,0],
    PartyWiped=>[-2,-2,0,0,1],
    Chat=>[0,0,0,0,1],
    SupportedParty=>[1,1,0,0,1],
    TradeCompleted=>[1,1,0,0,1],
    GaveUsefulLoot=>[3,3,0,0,0],
    IgnoredLootRequest=>[-1,-1,1,0,0],
    Insulted=>[-3,-3,3,0,0],
    CraftedFor=>[3,4,0,0,1],
    BuffService=>[2,3,0,0,1],
    Gift=>[2,3,0,0,1],
    LootTaken=>[-2,-2,0,0,1],
}

impl Interaction {
    fn cooldown(self) -> i64 {
        match self {
            Self::HuntedTogether
            | Self::Healed
            | Self::HelpedInCombat
            | Self::Resurrected
            | Self::AidedOpponent => 1_800_000,
            Self::Attacked => 60_000,
            _ => 0,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Cause(Interaction, i64, u32);

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Relation {
    target: i64,
    at: i64,
    order: u64,
    values: [f64; 5],
    player: bool,
    // Most recent reason first. All clocks survive reason eviction.
    causes: Vec<Cause>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    hunt: Option<Hunt>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    player_hit: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Hunt {
    last: i64,
    earned: u32,
    pending: u32,
}

fn factor(elapsed: i64) -> f64 {
    (-(elapsed.max(0) as f64) / WEEK as f64).exp2()
}

impl Relation {
    fn current(&self, now: i64) -> [f64; 5] {
        let weight = factor(now.saturating_sub(self.at));
        self.values.map(|v| v * weight)
    }
    fn strength(&self, at: i64) -> f64 {
        let [affinity, trust, hostility, fear, _] = self.current(at);
        affinity.abs().max(trust.abs()).max(hostility).max(fear)
    }
    fn protected(&self, now: i64) -> bool {
        let [_, trust, hostility, _, _] = self.current(now);
        trust >= 10. || hostility >= 10.
    }
    fn accepts(&self, kind: Interaction, at: i64) -> bool {
        self.causes
            .iter()
            .find(|r| r.0 == kind)
            .is_none_or(|r| kind.cooldown() == 0 || at.saturating_sub(r.1) >= kind.cooldown())
    }
    fn record(&mut self, kind: Interaction, player: bool, at: i64, order: u64) {
        self.order = order;
        self.player |= player;
        let effective = at.max(self.at);
        self.values = self.current(effective);
        let f = factor(effective.saturating_sub(at));
        for (i, d) in kind.delta().into_iter().enumerate() {
            self.values[i] =
                (self.values[i] + d as f64 * f).clamp(if i < 2 { -100. } else { 0. }, 100.);
        }
        self.at = effective;
        let old = self
            .causes
            .iter()
            .position(|r| r.0 == kind)
            .map(|i| self.causes.remove(i));
        let time = old.as_ref().map_or(at, |r| r.1.max(at));
        let count = old.map_or(1, |r| r.2.saturating_add(1));
        let n = self.causes.partition_point(|r| r.1 > time);
        self.causes.insert(n, Cause(kind, time, count));
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(in crate::game_server::bots) struct Journal {
    pub(super) revision: u64,
    floor: i64,
    rows: Vec<Relation>,
    // Source is implicit. Producers issue at most one episode of each kind
    // per target and instant. A replay cannot resurrect a forgotten row.
    recent: VecDeque<(i64, i64, Interaction)>,
    #[serde(skip)]
    pub(super) people: VecDeque<(i64, i64)>,
}

impl Default for Journal {
    fn default() -> Self {
        Self {
            revision: 0,
            floor: -1,
            rows: vec![],
            recent: VecDeque::new(),
            people: VecDeque::new(),
        }
    }
}

impl Journal {
    pub(super) fn clan_affinity(&self, members: &[i64], now: i64) -> f64 {
        let mut value = 0.;
        let mut matches = 0;
        for rel in self.rows.iter().filter(|r| members.contains(&r.target)) {
            let [affinity, trust, _, _, familiarity] = rel.current(now);
            value += affinity / 100. + trust / 100. + familiarity / 16.;
            matches += 1;
        }
        (value / (3. * f64::from(matches.max(1)))).clamp(0., 1.)
    }

    pub(super) fn known_hunters(&self) -> impl Iterator<Item=i64> + '_ {
        self.rows.iter().filter(|r|!r.player).map(|r|r.target)
    }

    pub(super) fn party_edges(&self, now: i64) -> impl Iterator<Item = (i64, f64)> + '_ {
        self.rows.iter().filter_map(move |r| {
            let [a, t, h, f, _] = r.current(now);
            let weight = (a + 2. * t - 2. * h - f).clamp(-100., 100.);
            (weight != 0.).then_some((r.target, weight))
        })
    }

    pub(super) fn restore(data: Option<Value>, rewind: i64) -> Option<Box<Self>> {
        let mut j = serde_json::from_value::<Box<Self>>(data?).ok()?;
        if rewind > 0 {
            let shift = |t: &mut i64| *t = t.saturating_sub(rewind);
            shift(&mut j.floor);
            for r in &mut j.rows {
                shift(&mut r.at);
                if let Some(hit) = &mut r.player_hit {
                    shift(hit);
                }
                if let Some(progress) = &mut r.hunt {
                    shift(&mut progress.last);
                }
                for c in &mut r.causes {
                    shift(&mut c.1)
                }
            }
            for r in &mut j.recent {
                shift(&mut r.0)
            }
        }
        Some(j)
    }

    fn bound(&mut self, now: i64) {
        if self.rows.len() <= MAX_ORDINARY {
            return;
        }
        let mut ranks: Vec<_> = self
            .rows
            .iter()
            .filter(|r| !r.player)
            .map(|r| (r.target, r.protected(now), r.strength(now), r.at, r.order))
            .collect();
        if ranks.len() <= MAX_ORDINARY {
            return;
        }
        ranks.sort_unstable_by(|a, b| {
            b.2.total_cmp(&a.2)
                .then_with(|| b.3.cmp(&a.3))
                .then_with(|| b.4.cmp(&a.4))
                .then_with(|| a.0.cmp(&b.0))
        });
        let mut keep: HashSet<_> = ranks
            .iter()
            .filter(|r| r.1)
            .take(MAX_PROTECTED)
            .map(|r| r.0)
            .collect();
        if ranks.len() <= keep.len() + MAX_ORDINARY {
            return;
        }
        ranks.retain(|r| !keep.contains(&r.0));
        keep.extend(ranks.drain(..MAX_ORDINARY / 2).map(|r| r.0));
        ranks.sort_unstable_by(|a, b| {
            b.3.cmp(&a.3)
                .then_with(|| b.4.cmp(&a.4))
                .then_with(|| a.0.cmp(&b.0))
        });
        keep.extend(ranks.iter().take(MAX_ORDINARY / 2).map(|r| r.0));
        self.rows.retain(|r| r.player || keep.contains(&r.target));
    }

    fn apply(&mut self, target: i64, kind: Interaction, player: bool, at: i64, now: i64) -> bool {
        if at > now || at <= self.floor || at < now.saturating_sub(WEEK) || target <= 0 {
            return false;
        }
        let idx = self.rows.iter().position(|r| r.target == target);
        if idx.is_some_and(|i| !self.rows[i].accepts(kind, at)) {
            return false;
        }
        let key = (at, target, kind);
        if self
            .recent
            .iter()
            .rev()
            .take_while(|r| r.0 >= at)
            .any(|e| *e == key)
        {
            return false;
        }
        self.revision = self.revision.saturating_add(1);
        let i = idx.unwrap_or_else(|| {
            self.rows.push(Relation {
                target,
                player,
                at,
                order: 0,
                values: [0.; 5],
                causes: vec![],
                hunt: None,
                player_hit: None,
            });
            self.rows.len() - 1
        });
        self.rows[i].record(kind, player, at, self.revision);
        self.bound(now);
        if self.recent.back().is_none_or(|r| r.0 <= at) {
            self.recent.push_back(key)
        } else {
            let idx = self.recent.partition_point(|r| r.0 <= at);
            self.recent.insert(idx, key)
        }
        self.floor = self.floor.max(now.saturating_sub(WEEK + 1));
        if self.recent.len() > MAX_RECENT {
            self.floor = self.floor.max(self.recent[0].0)
        }
        while self.recent.front().is_some_and(|r| r.0 <= self.floor) {
            self.recent.pop_front();
        }
        true
    }
}

impl BotState {
    // Keep active time until the next admissible receipt. Gaps, walking and
    // replays never add progress. A new session cannot inherit an expired run.
    pub(in crate::game_server::bots) fn record_hunt(
        &mut self,
        target: i64,
        player: bool,
        at: i64,
        active: u32,
    ) -> bool {
        use crate::game_server::bots::shared_hunt::{HOUR, HUNT_GAP};
        if target == self.id || target <= 0 || at < 0 {
            return false;
        }
        let accepted = self.remember(target, Interaction::HuntedTogether, player, at);
        if player {
            return accepted;
        }
        let Some(row) = self
            .relations
            .as_mut()
            .and_then(|j| j.rows.iter_mut().find(|r| r.target == target))
        else {
            return accepted;
        };
        let Some(last_event) = row
            .causes
            .iter()
            .find(|r| r.0 == Interaction::HuntedTogether)
        else {
            return accepted;
        };
        if last_event.1 > at || (!accepted && last_event.1 == at) {
            return accepted;
        }
        let h = row.hunt.get_or_insert(Hunt {
            last: -1,
            earned: 0,
            pending: 0,
        });
        if at <= h.last {
            return accepted;
        }
        let gap = if h.last < 0 {
            i64::MAX
        } else {
            at.saturating_sub(h.last)
        };
        if gap > HUNT_GAP {
            h.pending = 0;
            h.earned = 0;
        }
        h.pending = (h
            .pending
            .saturating_add(active.min(gap.min(i64::from(HOUR)) as u32)))
        .min(HOUR);
        h.last = at;
        if accepted {
            h.earned = (h.earned.saturating_add(h.pending)).min(HOUR);
            h.pending = 0;
        }
        accepted
    }

    pub(in crate::game_server) fn remember(
        &mut self,
        target: i64,
        kind: Interaction,
        player: bool,
        now: i64,
    ) -> bool {
        if self.id == target || target <= 0 || now < 0 {
            return false;
        }
        self.relations
            .get_or_insert_with(Default::default)
            .apply(target, kind, player, now, now)
    }
    /// Trust and familiarity sort the friends window. An insult persists
    /// even when small positive interactions have since repaired trust.
    pub(in crate::game_server) fn friendship(&self,target:i64,at:i64)->(f64,f64,bool){
        let Some(row)=self.relations.as_ref().and_then(|j|j.rows.iter().find(|r|r.target==target))
        else{return (0.,0.,false)};
        let [_,trust,_,_,familiarity]=row.current(at);
        let blocked=row.causes.iter().any(|cause|cause.0==Interaction::Insulted && cause.2>0);
        (trust,familiarity,trust>=6. && !blocked)
    }
    /// Preserve the native reason order, but never expose another player's
    /// private history via the bot dialogue API.
    pub(in crate::game_server::bots) fn chat_reasons(&self, target: i64) -> Vec<String> {
        let Some(row) = self.relations.as_ref().and_then(|j| j.rows.iter().find(|r| r.target == target && !r.player))
        else { return Vec::new() };
        row.causes.iter().filter(|c| c.2 > 0).filter_map(|c| {
            serde_json::to_value(c.0).ok()?.as_str().map(str::to_owned)
        }).collect()
    }
    pub(in crate::game_server) fn feelings_for(&self, target: i64, at: i64) -> Option<FeelingRaw> {
        let row = self
            .relations
            .as_ref()?
            .rows
            .iter()
            .find(|r| r.target == target)?;
        let [affinity, trust, hostility, fear, _] = row.current(at);
        Some(FeelingRaw {
            affinity,
            trust,
            hostility,
            fear,
        })
    }
    // Attack memory has a one-minute cooldown. Threats refresh on every hit.
    pub(in crate::game_server) fn recent_attack(&self, target: i64, now: i64) -> bool {
        self.relations
            .as_ref()
            .and_then(|j| j.rows.iter().find(|r| r.target == target))
            .and_then(|r| r.player_hit)
            .is_some_and(|at| (0..=15_000).contains(&now.saturating_sub(at)))
    }
    pub(in crate::game_server) fn last_interaction(
        &self,
        target: i64,
    ) -> Option<(Interaction, i64)> {
        let r = self
            .relations
            .as_ref()?
            .rows
            .iter()
            .find(|r| r.target == target)?
            .causes
            .first()?;
        Some((r.0, r.1))
    }
}

impl LivingWorld {
    /// Losing a pull influences social decisions without flagging an attack
    /// on a character, creating a PvP defense target or inventing a kill.
    pub(in crate::game_server::bots) fn mob_incident(
        &mut self, slot: usize, other: i64, human: bool, clan: i64,
        wars: &HashSet<(i64, i64)>, at: i64,
    ) {
        let b = &mut self.bots[slot];
        if !b.remember(other, Interaction::MobContested, human, at) { return; }
        let id = b.id;
        let observer = b.clan_id;
        self.work.hot_disputes += 1;
        self.link_snapshot(id);
        if observer > 0 || clan > 0 {
            let (outgoing,incoming) = crate::game_server::bots::bot_visibility::bot_clan_war_directions(
                &self.clans,wars,clan,observer,
            );
            self.queue_report(ClanReport {
                episode: format!("mob:{id}:{other}:{at}"), at,
                kind:"mob_contested",witness:id,observer,subject:other,actor:clan,
                responsibility:"aggression",authorised:outgoing && incoming,
            });
        }
    }

    pub(in crate::game_server) fn player_incident(
        &mut self,
        id: i64,
        player: i64,
        player_clan: i64,
        wars: &HashSet<(i64, i64)>,
        killed: bool,
        at: i64,
    ) {
        let Some(&i) = self.by_id.get(&id) else {
            return;
        };
        let b = &mut self.bots[i];
        let hit = b.remember(player, Interaction::Attacked, true, at);
        let loss = killed && b.remember(player, Interaction::Killed, true, at);
        if let Some(row) = b
            .relations
            .as_mut()
            .and_then(|j| j.rows.iter_mut().find(|r| r.target == player))
        {
            row.player_hit = Some(row.player_hit.unwrap_or(at).max(at));
        }
        if hit || loss {
            let observer = b.clan_id;
            let incident = b
                .relations
                .as_ref()
                .and_then(|j| j.rows.iter().find(|r| r.target == player))
                .and_then(|r| {
                    r.causes
                        .iter()
                        .find(|c| c.0 == Interaction::Attacked)
                })
                .map_or(at, |c| c.1);
            self.link_snapshot(id);
            if observer > 0 || player_clan > 0 {
                let (outgoing, incoming) =
                    crate::game_server::bots::bot_visibility::bot_clan_war_directions(
                        &self.clans,
                        wars,
                        player_clan,
                        observer,
                    );
                self.queue_report(ClanReport {
                    episode: format!("hot:{id}:{player}:{incident}"),
                    at,
                    kind: if loss { "killed" } else { "attacked" },
                    witness: id,
                    observer,
                    subject: player,
                    actor: player_clan,
                    responsibility: "aggression",
                    authorised: outgoing && incoming,
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn js_policy_all_personal_events_cooldowns_decay_and_eviction() {
        let file = include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/bot-relationships.json"
        ));
        let oracle: Value = serde_json::from_str(file).unwrap();
        let mut history = Journal::default();
        let mut seen = 0;
        for test in oracle["probes"].as_array().unwrap() {
            while seen < test[0].as_u64().unwrap() as usize {
                let event = &oracle["stream"][seen];
                let kind = serde_json::from_value(event[1].clone()).unwrap();
                let accepted = history.apply(
                    event[0].as_i64().unwrap(),
                    kind,
                    event[3].as_bool().unwrap(),
                    event[2].as_i64().unwrap(),
                    event[4].as_i64().unwrap(),
                );
                assert_eq!(accepted, event[5].as_bool().unwrap(), "{event}");
                seen += 1;
            }
            assert_eq!(history.revision, test[1]);
            assert_eq!(history.floor, test[2]);
            let rows = test[3].as_array().unwrap();
            assert_eq!(history.rows.len(), rows.len(), "snapshot {seen}");
            for row in rows {
                let r = history
                    .rows
                    .iter()
                    .find(|r| r.target == row[0])
                    .unwrap_or_else(|| panic!("at {seen}, missing {}", row[0]));
                assert_eq!(r.at, row[1]);
                for (i, value) in r.values.iter().enumerate() {
                    assert!(
                        (*value - row[i + 2].as_f64().unwrap()).abs() < 1e-9,
                        "snapshot {seen} field {i} expected {row:?}, got {r:?}"
                    );
                }
            }
            history = serde_json::from_value(json!(history)).unwrap();
        }
        assert_eq!(seen, 238);
    }

    #[test]
    fn repeated_damage_is_one_episode_and_kills_are_separate_after_restart() {
        let mut log = Journal::default();
        use Interaction::*;
        for t in [1000, 1001, 1500, 60_999] {
            assert_eq!(log.apply(42, Attacked, true, t, t), t == 1000)
        }
        assert!(log.apply(42, Killed, true, 60000, 60000));
        assert!(!log.apply(42, Killed, true, 60000, 60000));
        let mut reopened = Journal::restore(Some(json!(log)), 500).unwrap();
        assert!(!reopened.apply(42, Attacked, true, 60499, 60499));
        assert!(reopened.apply(42, Attacked, true, 60500, 60500));
        assert_eq!(reopened.revision, 3);
        assert!(reopened.rows[0].player);
        assert_eq!(reopened.rows[0].causes[0].2, 2);
    }
}
