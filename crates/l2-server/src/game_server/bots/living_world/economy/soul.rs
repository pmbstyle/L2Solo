//! Soul acquisition is a real quest (350), not a daily progress roll.
//! The persisted goal uses the JS pair [equipped object, exchange recipe].
//! Both combat executors must resolve the very same held crystal at death.
use super::*;
use crate::data_loader::soul::Install;
use crate::persistence::{
    ItemRecord,
    bot_storage::{
        Debit,
        soul::{Action, broken},
    },
};
use l2_items_core::soul_crystals::Crystal;
mod policy;
pub(in crate::game_server::bots) mod absorption;
pub(in crate::game_server::bots) const QUEST: &str = "soulCrystalQuest";
const GOAL: &str = "soulCrystalGoal";

#[derive(Clone, Copy)]
pub(in crate::game_server::bots) struct Goal<'a> {
    pub object: i64,
    pub key: &'a str,
    pub recipe: &'a Install,
    pub target: Crystal,
}

fn replacing(b: &BotState, slot: i32) -> bool {
    let Some(plan) = b.extra_stats.get("equipmentPlan") else {
        return false;
    };
    matches!(
        plan["status"].as_str(),
        Some("active" | "deferred" | "component_ready" | "ready_to_craft")
    ) && plan["target"]["slot"].as_i64() == Some(i64::from(slot))
}

fn weapon<'a>(w: &LoadedWorldData, b: &'a BotState) -> Option<&'a ItemRecord> {
    b.profile.as_ref()?.kit.items.iter().find(|r| {
        r.equipped
            && r.id > 0
            && r.amount == 1
            && w.souls.weapons.contains_key(&r.self_id)
            && !replacing(b, r.slot)
            && w.static_world
                .get_item_meta(r.self_id)
                .is_some_and(|m| matches!(shots::normalize_rank(&m.rank), "c" | "b"))
    })
}
impl<'a> Goal<'a> {
    fn new(w: &'a LoadedWorldData, object: i64, key: &str) -> Option<Self> {
        let (key, recipe) = w.souls.installs.get_key_value(key)?;
        let target = *w.souls.crystals.get(&recipe.crystal)?;
        (object > 0 && (5..=10).contains(&target.stage)).then_some(Self {
            object,
            key,
            recipe,
            target,
        })
    }
    pub fn current(w: &'a LoadedWorldData, b: &BotState) -> Option<Self> {
        let pair = b.extra_stats.get(GOAL)?.as_array()?;
        let g = Self::new(w, pair.first()?.as_i64()?, pair.get(1)?.as_str()?)?;
        let r = weapon(w, b)?;
        (r.id == g.object && r.self_id == g.recipe.source).then_some(g)
    }
    pub fn named(w: &'a LoadedWorldData, b: &BotState, object: i64, product: u32) -> Option<Self> {
        let r = weapon(w, b)?;
        if r.id != object {
            return None;
        }
        w.souls
            .weapons
            .get(&r.self_id)?
            .iter()
            .filter_map(|k| Self::new(w, r.id, k))
            .find(|g| g.recipe.product == product)
    }
    pub fn matches(self, b: &BotState) -> bool {
        b.extra_stats
            .get(GOAL)
            .is_some_and(|p| p[0].as_i64() == Some(self.object) && p[1].as_str() == Some(self.key))
    }
}

pub(super) fn active(b: &BotState) -> bool {
    b.extra_stats
        .get(QUEST)
        .is_some_and(|v| v.as_bool() == Some(true) || v.as_i64() == Some(1))
}

// None indicates resonance or a pending issue awaiting its database id.
// Some(None) means there is genuinely no crystal in the carried inventory.
pub(super) fn single(w: &LoadedWorldData, b: &BotState) -> Option<Option<Debit>> {
    let affected = |id| broken(id) || w.souls.crystals.contains_key(&id);
    if b.bag.edits.iter().any(|e| affected(e.self_id)) {
        return None;
    }
    let mut held = None;
    for r in &b.profile.as_ref()?.kit.items {
        if r.amount <= 0 || !affected(r.self_id) {
            continue;
        }
        if held.is_some() || r.amount != 1 || r.id <= 0 || r.equipped {
            return None;
        }
        held = Some(Debit {
            object: r.id,
            id: r.self_id,
        });
    }
    Some(held)
}

#[derive(Default)]
pub(super) struct Reviews {
    // Weapons without a measurable gain are revisited after training,
    // inventory changes or a short cooldown, never on every attack.
    skipped: HashMap<i64, (i64, u32, u32, i64)>,
    window: (i64, u8),
}

impl Reviews {
    pub fn choose<'a>(
        &mut self,
        w: &'a LoadedWorldData,
        b: &BotState,
        held: Option<Debit>,
        now: i64,
    ) -> Option<Goal<'a>> {
        if let Some(current) = Goal::current(w, b) {
            return Some(current);
        }
        let r = weapon(w, b)?;
        let id = held.map_or(0, |r| r.id);
        if self
            .skipped
            .get(&b.id)
            .is_some_and(|&(obj, src, prev, due)| {
                obj == r.id && src == r.self_id && prev == id && due > now
            })
        {
            return None;
        }
        if self.window.0 != now {
            self.window = (now, 0);
        }
        if self.window.1 >= 4 {
            return None;
        }
        self.window.1 += 1;
        let goal = policy::choose(w, b, r, w.souls.crystals.get(&id).copied());
        if goal.is_none() {
            self.skipped
                .insert(b.id, (r.id, r.self_id, id, now.saturating_add(1800000)));
        } else {
            self.skipped.remove(&b.id);
        }
        goal
    }
}

pub(super) fn begin(w: &LoadedWorldData, b: &mut BotState, g: Goal<'_>) -> Option<()> {
    let held = single(w, b)?;
    let starter = g.target.color.starter();
    let template = w.item_wire.get(&starter)?;
    if b.level < 40
        || !b.bag.souls.is_empty()
        || Goal::named(w, b, g.object, g.recipe.product)?.key != g.key
    {
        return None;
    }
    let issue = held.is_none_or(|d| broken(d.id));
    if !issue && (active(b) && g.matches(b) || !w.souls.crystals.get(&held?.id)?.fits(g.target)) {
        return None;
    }
    if issue && held.is_none() && !b.can_receive(w, starter, 1, template.stackable) {
        return None;
    }
    b.apply_soul(Action::Begin { starter, held });
    if issue {
        consignment::receive(w, b, starter, 1);
    }
    b.extra_stats.insert(GOAL.into(), json!([g.object, g.key]));
    b.extra_stats.insert(QUEST.into(), json!(true));
    Some(())
}
