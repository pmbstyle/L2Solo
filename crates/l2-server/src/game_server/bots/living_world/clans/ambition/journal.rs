//! Personal Q503 progress is committed with the same signed inventory delta
//! and SP as the leader. Process-local NPC handles never survive a restart.
use super::*;
use crate::persistence::AddItemSpec;
use l2_bot_ai_planning_core::clan_quest_buffs::{
    AmbitionActionPlan, AmbitionItemCount, AmbitionStateSnapshot, ambition_next_action,
};
use l2_clan_core::clan_rules_ext::{
    AMBITION_CORPSES, AMBITION_ITEM, AMBITION_NAMES, AMBITION_TALK, ambition_can_talk_event,
    evaluate_clan_sp_reward,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Spawn {
    Fritz,
    Lutz,
    Keymaster,
    Coffer,
    Guard,
}

impl Spawn {
    pub(super) fn template(self) -> u32 {
        match self {
            Self::Fritz | Self::Lutz => 5178,
            Self::Keymaster => 5179,
            Self::Coffer => 7765,
            Self::Guard => 5180,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::game_server::bots) struct Journal {
    pub(super) clan: i64,
    pub(super) attempt: i64,
    pub(super) cond: u32,
    pub(super) fritz: Option<u32>,
    pub(super) lutz: Option<u32>,
    pub(super) kurtz: Option<u32>,
    pub(in crate::game_server::bots) active: bool,
    pub(super) retry: i64,
    pub(super) progress: i64,
    // Resume only unvisited lines after a paid journey or a server restart.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) supply: Option<u8>,
    #[serde(skip)]
    pub(super) next: i64,
    #[serde(skip)]
    pub(super) target: Option<u32>,
    #[serde(skip)]
    pub(super) owned: Vec<(u32, Spawn)>,
    #[serde(skip)]
    pub(super) recovering: bool,
    #[serde(skip)]
    pub(super) checked: i64,
    #[serde(skip)]
    pub(super) guardian: Option<(u32, i64)>,
    #[serde(skip)]
    pub(in crate::game_server::bots::living_world::clans) at_manager: bool,
}

impl Journal {
    pub(super) fn new(clan: i64, now: i64) -> Self {
        Self {
            clan,
            attempt: now,
            cond: 0,
            fritz: None,
            lutz: None,
            kurtz: None,
            active: true,
            retry: 0,
            progress: now,
            supply: None,
            next: 0,
            target: None,
            owned: vec![],
            recovering: false,
            checked: now,
            guardian: None,
            at_manager: false,
        }
    }
    pub(in crate::game_server::bots::living_world) fn restore(
        v: Option<Value>,
        now: i64,
        rewind: i64,
    ) -> Option<Box<Self>> {
        let mut q: Self = serde_json::from_value(v?).ok()?;
        if q.cond > 13 || q.clan <= 0 || q.fritz > Some(2) || q.lutz > Some(2) || q.kurtz > Some(0)
        {
            return None;
        }
        q.retry = q
            .retry
            .saturating_sub(rewind)
            .min(now.saturating_add(3_600_000));
        // Time spent with the world stopped is never an active travel timeout.
        q.progress = now;
        Some(Box::new(q))
    }

    pub(super) fn inputs(&self, b: &BotState) -> (AmbitionStateSnapshot, Vec<AmbitionItemCount>) {
        let counts = AMBITION_ITEM
            .iter()
            .filter_map(|&(_, id)| {
                let amount = b.spare(id);
                (amount > 0).then_some(AmbitionItemCount { id, amount })
            })
            .collect();
        (
            AmbitionStateSnapshot {
                attempt: Some(self.attempt.to_string()),
                cond: self.cond.into(),
                fritz_kills: self.fritz,
                lutz_kills: self.lutz,
                kurtz_kills: self.kurtz,
            },
            counts,
        )
    }

    pub(super) fn plan(&self, b: &BotState) -> Option<AmbitionActionPlan> {
        let (snapshot, items) = self.inputs(b);
        ambition_next_action(
            &snapshot,
            &items,
            b.sp as f64,
            clan_level_requirement(4)?.sp as f64,
        )
    }

    pub(super) fn talk(
        &mut self,
        b: &mut BotState,
        npc: u32,
        event: &str,
        coffer: bool,
        sp_rate: f64,
        now: i64,
    ) -> bool {
        if self.clan != b.clan_id || !self.active || b.dead || (event == "coffer" && !coffer) {
            return false;
        }
        let Some(step) = AMBITION_TALK
            .iter()
            .find(|s| s.key == event && s.npc == npc)
        else {
            return false;
        };
        let items: Vec<_> = AMBITION_ITEM
            .iter()
            .map(|&(_, id)| (id, b.spare(id) as f64))
            .collect();
        if !ambition_can_talk_event(Some(f64::from(self.cond)), &items, event) {
            return false;
        }
        let mut delta = Bag::default();
        if event == "start" && b.spare(3870) > 0 {
            return false;
        }
        let clear: &[u32] = match event {
            "start" => &[3866, 3867, 3868, 3869],
            "finish" => &[3843, 3871, 3838, 3845],
            _ => &[],
        };
        for &id in clear {
            let n = b.spare(id);
            if n > 0 && !delta.spend(b, id, n) {
                return false;
            }
        }
        for &(id, n) in step.take.unwrap_or_default() {
            if !delta.spend(b, id, n as i64) {
                return false;
            }
        }
        let corpse = AMBITION_CORPSES.iter().find(|c| c.key == event);
        let give = if let Some(def) = corpse {
            let first = match event {
                "fritz" => self.fritz.is_none(),
                "lutz" => self.lutz.is_none(),
                "kurtz" => self.kurtz.is_none(),
                _ => false,
            };
            if !first {
                return false;
            }
            def.give
        } else {
            step.give.unwrap_or_default()
        };
        for &(id, qty) in give {
            if !award(&mut delta, b, id, i64::from(qty)) {
                return false;
            }
        }
        if event == "finish" {
            let Some(out) = evaluate_clan_sp_reward(503, sp_rate, b.sp) else {
                return false;
            };
            b.sp = out.sp_after;
        }
        match event {
            "fritz" => self.fritz = Some(0),
            "lutz" => self.lutz = Some(0),
            "kurtz" => self.kurtz = Some(0),
            _ => (),
        }
        self.cond = step.next.unwrap_or(self.cond);
        self.progress = now;
        b.spend_bag(delta);
        true
    }
}

/// These are journal items, not normal loot or dealer goods. Preserve
/// their C4 identity even on a server with a reduced item catalogue.
pub(super) fn award(delta: &mut Bag, b: &BotState, id: u32, amount: i64) -> bool {
    let Some((_, name)) = AMBITION_NAMES.iter().find(|(i, _)| *i == id) else {
        return false;
    };
    let total = b
        .spare(id)
        .saturating_add(delta.amount(id))
        .saturating_add(amount);
    if amount <= 0 || total > i64::from(i32::MAX) {
        return false;
    }
    delta.push(AddItemSpec {
        self_id: id,
        name: (*name).into(),
        amount,
        stackable: true,
        slot: 0,
        enchant: 0,
    });
    true
}
