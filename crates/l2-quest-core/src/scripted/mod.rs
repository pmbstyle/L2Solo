//! Pure-safe Rust engine for scripted C4 starter and profession quests.
//!
//! Each quest returns a deterministic sequence of `QuestAction` side effects plus
//! an optional HTML page, executed in order by the thin JS host facade
//! (`src/GameServer/Quest/ScriptedQuest.js`).

pub mod first_prof_401_409;
pub mod first_prof_410_418;
pub mod formal_wear;
pub mod pet_ticket;
pub mod starter_001_039;
pub mod starter_101_170;
pub mod traveler;

use std::collections::{BTreeMap, HashMap};

use crate::declarative::QuestStatus;

pub const SOUND_ACCEPT: &str = "ItemSound.quest_accept";
pub const SOUND_ITEMGET: &str = "ItemSound.quest_itemget";
pub const SOUND_MIDDLE: &str = "ItemSound.quest_middle";
pub const SOUND_FINISH: &str = "ItemSound.quest_finish";

pub const COND_ONLY: &[&str] = &["cond"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScriptedMeta {
    pub id: i32,
    pub name: &'static str,
    pub npcs: &'static [i32],
    pub start_npcs: &'static [i32],
    pub kill_npcs: &'static [i32],
    pub quest_items: &'static [i32],
    pub quest_spawns: &'static [i32],
    pub relevant_items: &'static [i32],
    pub var_keys: &'static [&'static str],
    pub has_can_talk: bool,
    pub has_on_kill: bool,
    pub has_on_abort: bool,
    pub needs_formal_cond: bool,
    pub needs_equipped_weapon: bool,
}

#[derive(Clone, Debug, Default)]
pub struct ScriptedContext {
    pub status: QuestStatus,
    pub level: i32,
    pub race: i32,
    pub class_id: i32,
    pub equipped_weapon_id: i32,
    pub formal_cond: i32,
    pub npc_is_spoil: bool,
    pub variables: BTreeMap<String, i32>,
    pub item_counts: HashMap<i32, i64>,
}

impl ScriptedContext {
    pub fn is_started(&self) -> bool {
        self.status == QuestStatus::Started
    }

    pub fn is_completed(&self) -> bool {
        self.status == QuestStatus::Completed
    }

    pub fn get_int(&self, key: &str) -> i32 {
        self.variables.get(key).copied().unwrap_or(0)
    }

    pub fn cond(&self) -> i32 {
        self.get_int("cond")
    }

    pub fn count(&self, item_id: i32) -> i64 {
        self.item_counts.get(&item_id).copied().unwrap_or(0)
    }

    pub fn has(&self, item_id: i32) -> bool {
        self.count(item_id) > 0
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TakeFail {
    Ignore,
    AbortNone,
    AbortHtml(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum QuestAction {
    SetState(QuestStatus),
    SetVar {
        key: &'static str,
        value: i32,
    },
    TakeItem {
        item_id: i32,
        amount: i64,
        explicit_amount: bool,
        on_fail: TakeFail,
    },
    GiveItem {
        item_id: i32,
        amount: i64,
    },
    RewardAdena(i64),
    RewardExpSp {
        exp: i64,
        sp: i64,
    },
    PlaySound(&'static str),
    Exit {
        repeatable: bool,
    },
    AddSpawn(i32),
    AddRadar {
        x: i32,
        y: i32,
        z: i32,
    },
    RemoveRadar {
        x: i32,
        y: i32,
        z: i32,
    },
    Abandon {
        quest_items: Vec<i32>,
    },
    AwardFirstProfession {
        target_class_id: i32,
        fail_level_html: Option<String>,
        fail_other_html: String,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScriptedOutcome {
    pub actions: Vec<QuestAction>,
    pub html: Option<String>,
}

impl ScriptedOutcome {
    pub fn none() -> Self {
        Self {
            actions: Vec::new(),
            html: None,
        }
    }

    pub fn html_only(html: String) -> Self {
        Self {
            actions: Vec::new(),
            html: Some(html),
        }
    }

    pub fn set_state(&mut self, status: QuestStatus) -> &mut Self {
        self.actions.push(QuestAction::SetState(status));
        self
    }

    pub fn set_var(&mut self, key: &'static str, value: i32) -> &mut Self {
        self.actions.push(QuestAction::SetVar { key, value });
        self
    }

    pub fn set_cond(&mut self, cond: i32) -> &mut Self {
        self.set_var("cond", cond)
    }

    pub fn take(&mut self, item_id: i32) -> &mut Self {
        self.actions.push(QuestAction::TakeItem {
            item_id,
            amount: 1,
            explicit_amount: false,
            on_fail: TakeFail::Ignore,
        });
        self
    }

    pub fn take_qty(&mut self, item_id: i32, amount: i64) -> &mut Self {
        self.actions.push(QuestAction::TakeItem {
            item_id,
            amount,
            explicit_amount: true,
            on_fail: TakeFail::Ignore,
        });
        self
    }

    pub fn take_all(&mut self, item_id: i32) -> &mut Self {
        self.take_qty(item_id, -1)
    }

    pub fn take_or_none(&mut self, item_id: i32) -> &mut Self {
        self.actions.push(QuestAction::TakeItem {
            item_id,
            amount: 1,
            explicit_amount: false,
            on_fail: TakeFail::AbortNone,
        });
        self
    }

    pub fn take_qty_or_none(&mut self, item_id: i32, amount: i64) -> &mut Self {
        self.actions.push(QuestAction::TakeItem {
            item_id,
            amount,
            explicit_amount: true,
            on_fail: TakeFail::AbortNone,
        });
        self
    }

    pub fn take_or_html(&mut self, item_id: i32, html: String) -> &mut Self {
        self.actions.push(QuestAction::TakeItem {
            item_id,
            amount: 1,
            explicit_amount: false,
            on_fail: TakeFail::AbortHtml(html),
        });
        self
    }

    pub fn take_qty_or_html(&mut self, item_id: i32, amount: i64, html: String) -> &mut Self {
        self.actions.push(QuestAction::TakeItem {
            item_id,
            amount,
            explicit_amount: true,
            on_fail: TakeFail::AbortHtml(html),
        });
        self
    }

    pub fn give(&mut self, item_id: i32, amount: i64) -> &mut Self {
        self.actions.push(QuestAction::GiveItem { item_id, amount });
        self
    }

    pub fn reward_adena(&mut self, amount: i64) -> &mut Self {
        self.actions.push(QuestAction::RewardAdena(amount));
        self
    }

    pub fn reward_exp_sp(&mut self, exp: i64, sp: i64) -> &mut Self {
        self.actions.push(QuestAction::RewardExpSp { exp, sp });
        self
    }

    pub fn sound(&mut self, sound: &'static str) -> &mut Self {
        self.actions.push(QuestAction::PlaySound(sound));
        self
    }

    pub fn exit(&mut self, repeatable: bool) -> &mut Self {
        self.actions.push(QuestAction::Exit { repeatable });
        self
    }

    pub fn spawn(&mut self, npc_id: i32) -> &mut Self {
        self.actions.push(QuestAction::AddSpawn(npc_id));
        self
    }

    pub fn add_radar(&mut self, x: i32, y: i32, z: i32) -> &mut Self {
        self.actions.push(QuestAction::AddRadar { x, y, z });
        self
    }

    pub fn remove_radar(&mut self, x: i32, y: i32, z: i32) -> &mut Self {
        self.actions.push(QuestAction::RemoveRadar { x, y, z });
        self
    }

    pub fn abandon(&mut self, quest_items: &[i32]) -> &mut Self {
        self.actions.push(QuestAction::Abandon {
            quest_items: quest_items.to_vec(),
        });
        self
    }

    pub fn award_first_prof(
        &mut self,
        target_class_id: i32,
        fail_level_html: Option<String>,
        fail_other_html: String,
    ) -> &mut Self {
        self.actions.push(QuestAction::AwardFirstProfession {
            target_class_id,
            fail_level_html,
            fail_other_html,
        });
        self
    }

    pub fn with_html(mut self, html: String) -> Self {
        self.html = Some(html);
        self
    }
}

pub fn page(title: &str, text: &str, action: &str) -> String {
    format!("<html><body>{title}:<br>{text}<br><br>{action}</body></html>")
}

pub fn link(quest_id: i32, event: &str, label: &str) -> String {
    format!(r#"<a action="bypass -h quest {quest_id} {event}">{label}</a>"#)
}

pub fn quest_drop_amount(amount: i64, needed: i64, current: i64) -> i64 {
    if amount <= 0 || current >= needed {
        return 0;
    }
    amount.min(needed.saturating_sub(current))
}

/// Shared `ProfessionQuestSteps.collect` helper: checks `current < needed`,
/// rolls `rng() < chance`, computes `quest_drop_amount(1, needed, current)`,
/// pushes `GiveItem`, and returns `(dropped, completed_stack)`.
pub fn collect_drop(
    out: &mut ScriptedOutcome,
    ctx: &ScriptedContext,
    item_id: i32,
    needed: i64,
    chance: f64,
    rng: &mut impl FnMut() -> f64,
) -> (bool, bool) {
    let current = ctx.count(item_id);
    if current >= needed || rng() >= chance {
        return (false, false);
    }
    let amount = quest_drop_amount(1, needed, current);
    if amount <= 0 {
        return (false, false);
    }
    out.give(item_id, amount);
    (true, current.saturating_add(amount) >= needed)
}

/// Shared `ProfessionQuestSteps.exchange` helper: takes each item in order
/// (`AbortHtml(html)` on failure so partial takes stop cleanly without giving or
/// changing state while still returning the caller's dialogue page), then gives
/// 1 `give_id`, sets `cond`, and plays `SOUND_MIDDLE`.
pub fn exchange_items(remove: &[i32], give_id: i32, cond: i32, html: String) -> ScriptedOutcome {
    let mut out = ScriptedOutcome::none();
    for &id in remove {
        out.take_or_html(id, html.clone());
    }
    out.give(give_id, 1);
    out.set_cond(cond);
    out.sound(SOUND_MIDDLE);
    out.with_html(html)
}

pub fn all_ids() -> Vec<i32> {
    let mut ids = Vec::new();
    ids.extend_from_slice(starter_001_039::IDS);
    ids.extend_from_slice(formal_wear::IDS);
    ids.extend_from_slice(pet_ticket::IDS);
    ids.extend_from_slice(traveler::IDS);
    ids.extend_from_slice(starter_101_170::IDS);
    ids.extend_from_slice(first_prof_401_409::IDS);
    ids.extend_from_slice(first_prof_410_418::IDS);
    ids
}

pub fn meta(id: i32) -> Option<ScriptedMeta> {
    if let Some(m) = starter_001_039::meta(id) {
        return Some(m);
    }
    if let Some(m) = formal_wear::meta(id) {
        return Some(m);
    }
    if let Some(m) = pet_ticket::meta(id) {
        return Some(m);
    }
    if let Some(m) = traveler::meta(id) {
        return Some(m);
    }
    if let Some(m) = starter_101_170::meta(id) {
        return Some(m);
    }
    if let Some(m) = first_prof_401_409::meta(id) {
        return Some(m);
    }
    first_prof_410_418::meta(id)
}

pub fn reward_items(id: i32) -> Vec<i32> {
    let mut items = if starter_001_039::IDS.contains(&id) {
        starter_001_039::reward_items(id)
    } else if starter_101_170::IDS.contains(&id) {
        starter_101_170::reward_items(id)
    } else {
        Vec::new()
    };
    items.sort_unstable();
    items.dedup();
    items
}

pub fn event_npc(id: i32, event: &str) -> Option<i32> {
    if starter_001_039::IDS.contains(&id) {
        return starter_001_039::event_npc(id, event);
    }
    if formal_wear::IDS.contains(&id) {
        return formal_wear::event_npc(id, event);
    }
    if pet_ticket::IDS.contains(&id) {
        return pet_ticket::event_npc(id, event);
    }
    if traveler::IDS.contains(&id) {
        return traveler::event_npc(id, event);
    }
    if starter_101_170::IDS.contains(&id) {
        return starter_101_170::event_npc(id, event);
    }
    if first_prof_401_409::IDS.contains(&id) {
        return first_prof_401_409::event_npc(id, event);
    }
    if first_prof_410_418::IDS.contains(&id) {
        return first_prof_410_418::event_npc(id, event);
    }
    None
}

pub fn can_talk(id: i32, ctx: &ScriptedContext) -> bool {
    if traveler::IDS.contains(&id) {
        return traveler::can_talk(id, ctx);
    }
    true
}

pub fn on_event(
    id: i32,
    ctx: &ScriptedContext,
    event: &str,
    rng: &mut impl FnMut() -> f64,
) -> ScriptedOutcome {
    if starter_001_039::IDS.contains(&id) {
        return starter_001_039::on_event(id, ctx, event, rng);
    }
    if formal_wear::IDS.contains(&id) {
        return formal_wear::on_event(id, ctx, event);
    }
    if pet_ticket::IDS.contains(&id) {
        return pet_ticket::on_event(id, ctx, event);
    }
    if traveler::IDS.contains(&id) {
        return traveler::on_event(id, ctx, event);
    }
    if starter_101_170::IDS.contains(&id) {
        return starter_101_170::on_event(id, ctx, event, rng);
    }
    if first_prof_401_409::IDS.contains(&id) {
        return first_prof_401_409::on_event(id, ctx, event);
    }
    if first_prof_410_418::IDS.contains(&id) {
        return first_prof_410_418::on_event(id, ctx, event, rng);
    }
    ScriptedOutcome::none()
}

pub fn on_talk(
    id: i32,
    ctx: &ScriptedContext,
    npc_id: i32,
    rng: &mut impl FnMut() -> f64,
) -> ScriptedOutcome {
    if starter_001_039::IDS.contains(&id) {
        return starter_001_039::on_talk(id, ctx, npc_id);
    }
    if formal_wear::IDS.contains(&id) {
        return formal_wear::on_talk(id, ctx, npc_id);
    }
    if pet_ticket::IDS.contains(&id) {
        return pet_ticket::on_talk(id, ctx, npc_id);
    }
    if traveler::IDS.contains(&id) {
        return traveler::on_talk(id, ctx, npc_id);
    }
    if starter_101_170::IDS.contains(&id) {
        return starter_101_170::on_talk(id, ctx, npc_id, rng);
    }
    if first_prof_401_409::IDS.contains(&id) {
        return first_prof_401_409::on_talk(id, ctx, npc_id);
    }
    if first_prof_410_418::IDS.contains(&id) {
        return first_prof_410_418::on_talk(id, ctx, npc_id, rng);
    }
    ScriptedOutcome::none()
}

pub fn on_kill(
    id: i32,
    ctx: &ScriptedContext,
    npc_id: i32,
    rng: &mut impl FnMut() -> f64,
) -> ScriptedOutcome {
    if starter_001_039::IDS.contains(&id) {
        return starter_001_039::on_kill(id, ctx, npc_id, rng);
    }
    if formal_wear::IDS.contains(&id) {
        return formal_wear::on_kill(id, ctx, rng);
    }
    if pet_ticket::IDS.contains(&id) {
        return pet_ticket::on_kill(id, ctx);
    }
    if starter_101_170::IDS.contains(&id) {
        return starter_101_170::on_kill(id, ctx, npc_id, rng);
    }
    if first_prof_401_409::IDS.contains(&id) {
        return first_prof_401_409::on_kill(id, ctx, npc_id, rng);
    }
    if first_prof_410_418::IDS.contains(&id) {
        return first_prof_410_418::on_kill(id, ctx, npc_id, rng);
    }
    ScriptedOutcome::none()
}

pub fn on_abort(id: i32, ctx: &ScriptedContext) -> ScriptedOutcome {
    if first_prof_410_418::IDS.contains(&id) {
        return first_prof_410_418::on_abort(id, ctx);
    }
    ScriptedOutcome::none()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn all_82_scripted_quests_have_unique_ids_and_valid_metadata() {
        let ids = all_ids();
        assert_eq!(ids.len(), 82);
        let unique: HashSet<i32> = ids.iter().copied().collect();
        assert_eq!(unique.len(), 82);
        for id in ids {
            let m = meta(id).expect("every listed id must return metadata");
            assert_eq!(m.id, id);
            assert!(!m.name.trim().is_empty(), "Q{id} missing name");
            assert!(!m.npcs.is_empty(), "Q{id} missing npcs");
            assert!(!m.start_npcs.is_empty(), "Q{id} missing start_npcs");
            assert_eq!(
                !m.kill_npcs.is_empty(),
                m.has_on_kill,
                "Q{id} kill_npcs / has_on_kill mismatch"
            );
            assert!(
                event_npc(id, "start").is_some(),
                "Q{id} must map start event"
            );
            assert_eq!(event_npc(id, "__nonexistent__"), None);
        }
        assert!(meta(999_999).is_none());
    }

    #[test]
    fn exchange_items_and_drop_amount_and_special_hooks_match_c4() {
        assert_eq!(quest_drop_amount(1, 20, 0), 1);
        assert_eq!(quest_drop_amount(3, 20, 19), 1);
        assert_eq!(quest_drop_amount(1, 20, 20), 0);
        assert_eq!(quest_drop_amount(0, 20, 0), 0);

        let ex = exchange_items(&[1280, 1281], 1282, 4, page("Test", "Done.", ""));
        assert_eq!(ex.actions.len(), 5);
        assert!(matches!(
            &ex.actions[0],
            QuestAction::TakeItem {
                item_id: 1280,
                on_fail: TakeFail::AbortHtml(_),
                ..
            }
        ));
        assert!(matches!(
            &ex.actions[1],
            QuestAction::TakeItem {
                item_id: 1281,
                on_fail: TakeFail::AbortHtml(_),
                ..
            }
        ));

        // Q414 onAbort clears Umbar radar and abandons quest items.
        let abort = on_abort(414, &ScriptedContext::default());
        assert!(matches!(
            abort.actions.first(),
            Some(QuestAction::RemoveRadar {
                x: -16760,
                y: 78268,
                z: -3480
            })
        ));
        assert!(matches!(abort.actions.get(1), Some(QuestAction::Abandon { .. })));

        // Q045 TravelerRoute race-gated can_talk.
        let mut tctx = ScriptedContext {
            race: 0,
            ..ScriptedContext::default()
        };
        assert!(can_talk(45, &tctx));
        tctx.race = 1;
        assert!(!can_talk(45, &tctx));
        tctx.status = QuestStatus::Started;
        assert!(can_talk(45, &tctx));

        // Q104 Oak Wand gate on on_kill.
        let mut q104_ctx = ScriptedContext {
            status: QuestStatus::Started,
            equipped_weapon_id: 0,
            ..ScriptedContext::default()
        };
        q104_ctx.variables.insert("cond".to_owned(), 1);
        let mut zero_rng = || 0.0;
        assert!(on_kill(104, &q104_ctx, 5003, &mut zero_rng).actions.is_empty());
        q104_ctx.equipped_weapon_id = 748;
        let dropped = on_kill(104, &q104_ctx, 5003, &mut zero_rng);
        assert!(dropped
            .actions
            .iter()
            .any(|a| matches!(a, QuestAction::GiveItem { item_id: 1135, amount: 1 })));

        // Q417 Scavenger spoil gate on Honey Bear kill.
        let mut q417_ctx = ScriptedContext {
            status: QuestStatus::Started,
            npc_is_spoil: false,
            ..ScriptedContext::default()
        };
        q417_ctx.item_counts.insert(1653, 1);
        assert!(on_kill(417, &q417_ctx, 5058, &mut zero_rng).actions.is_empty());
        q417_ctx.npc_is_spoil = true;
        let spoiled = on_kill(417, &q417_ctx, 5058, &mut zero_rng);
        assert!(spoiled
            .actions
            .iter()
            .any(|a| matches!(a, QuestAction::GiveItem { item_id: 1655, amount: 1 })));
    }

    #[test]
    fn completed_one_time_starter_quests_cannot_be_reaccepted() {
        let cases: &[(i32, i32, i32, i32)] = &[
            (38, 7342, 0, 19),
            (39, 7334, 0, 20),
            (101, 7008, 0, 9),
            (102, 7284, 1, 12),
            (103, 7307, 2, 10),
            (104, 7017, 0, 10),
            (105, 7218, 1, 10),
            (106, 7137, 2, 10),
            (107, 7568, 3, 12),
            (108, 7523, 4, 10),
            (151, 7050, 0, 15),
            (152, 7035, 0, 10),
            (155, 7042, 0, 3),
            (156, 7368, 0, 15),
            (157, 7005, 0, 5),
            (158, 7031, 0, 21),
            (159, 7154, 1, 12),
            (160, 7147, 1, 3),
            (161, 7362, 1, 3),
            (162, 7147, 0, 12),
            (163, 7220, 0, 11),
            (164, 7149, 0, 21),
        ];
        let mut zero_rng = || 0.0;
        for &(qid, _npc_id, race, level) in cases {
            // Positive control: eligible uncompleted character CAN start the quest.
            let fresh = ScriptedContext {
                status: QuestStatus::Created,
                race,
                level,
                ..ScriptedContext::default()
            };
            let started = on_event(qid, &fresh, "start", &mut zero_rng);
            assert!(
                started
                    .actions
                    .iter()
                    .any(|a| matches!(a, QuestAction::SetState(QuestStatus::Started))),
                "positive control failed: Q{qid} refused start for eligible race={race} lv={level}"
            );

            // Negative control: completed character CANNOT re-start via on_event.
            let done = ScriptedContext {
                status: QuestStatus::Completed,
                race,
                level,
                ..ScriptedContext::default()
            };
            let restarted = on_event(qid, &done, "start", &mut zero_rng);
            assert!(
                restarted.actions.is_empty(),
                "Q{qid} allowed re-start after completion: {:?}",
                restarted.actions
            );
        }

        // Talk negative controls for the 6 quests whose on_talk previously lacked is_completed()/level checks.
        for &(qid, npc_id, race, level) in &[
            (38, 7342, 0, 19),
            (39, 7334, 0, 20),
            (151, 7050, 0, 15),
            (156, 7368, 0, 15),
            (158, 7031, 0, 21),
            (164, 7149, 0, 21),
        ] {
            let done = ScriptedContext {
                status: QuestStatus::Completed,
                race,
                level,
                ..ScriptedContext::default()
            };
            let talk_done = on_talk(qid, &done, npc_id, &mut zero_rng);
            let html_done = talk_done.html.unwrap_or_default();
            assert!(
                !html_done.contains(&format!("quest {qid} start")),
                "Q{qid} on_talk offered Accept after completion: {html_done}"
            );

            let low_lv = ScriptedContext {
                status: QuestStatus::Created,
                race,
                level: level - 1,
                ..ScriptedContext::default()
            };
            let talk_low = on_talk(qid, &low_lv, npc_id, &mut zero_rng);
            let html_low = talk_low.html.unwrap_or_default();
            assert!(
                !html_low.contains(&format!("quest {qid} start")),
                "Q{qid} on_talk offered Accept below min_level {level}: {html_low}"
            );
        }
        let low_103 = on_talk(103, &ScriptedContext { race: 2, level: 9, ..Default::default() }, 7307, &mut zero_rng);
        assert!(low_103.html.is_some_and(|h| !h.contains("Accept")));
        let ok_103 = on_talk(103, &ScriptedContext { race: 2, level: 10, ..Default::default() }, 7307, &mut zero_rng);
        assert!(ok_103.html.is_some_and(|h| h.contains("Accept")));
        assert!(on_event(103, &ScriptedContext { race: 2, level: 9, ..Default::default() }, "start", &mut zero_rng).actions.is_empty());
        assert!(!on_event(103, &ScriptedContext { race: 2, level: 10, ..Default::default() }, "start", &mut zero_rng).actions.is_empty());
    }

    #[test]
    fn reenabled_high_level_starter_quests_enforce_c4_min_levels() {
        let cases: &[(i32, i32, i32)] = &[
            (11, 8296, 74),
            (12, 8296, 74),
            (13, 8274, 74),
            (14, 8263, 74),
            (15, 8302, 60),
            (16, 8517, 62),
            (17, 8517, 61),
            (18, 8314, 66),
            (19, 8302, 63),
            (31, 8555, 66),
            (32, 7120, 45),
        ];
        let mut zero_rng = || 0.0;
        for &(qid, start_npc, min_level) in cases {
            let below = ScriptedContext {
                status: QuestStatus::Created,
                level: min_level - 1,
                ..ScriptedContext::default()
            };
            let talk_below = on_talk(qid, &below, start_npc, &mut zero_rng);
            let html_below = talk_below.html.unwrap_or_default();
            assert!(
                !html_below.contains(&format!("quest {qid} start")),
                "Q{qid} offered Accept below C4 min_level {min_level}: {html_below}"
            );
            assert!(
                on_event(qid, &below, "start", &mut zero_rng).actions.is_empty(),
                "Q{qid} accepted below C4 min_level {min_level}"
            );

            let eligible = ScriptedContext {
                status: QuestStatus::Created,
                level: min_level,
                ..ScriptedContext::default()
            };
            let talk_ok = on_talk(qid, &eligible, start_npc, &mut zero_rng);
            let html_ok = talk_ok.html.unwrap_or_default();
            assert!(
                html_ok.contains(&format!("quest {qid} start")),
                "Q{qid} did not offer Accept at C4 min_level {min_level}: {html_ok}"
            );
            let start_ok = on_event(qid, &eligible, "start", &mut zero_rng);
            assert!(
                start_ok
                    .actions
                    .iter()
                    .any(|a| matches!(a, QuestAction::SetState(QuestStatus::Started))),
                "Q{qid} failed to start at C4 min_level {min_level}"
            );
        }
    }

    #[test]
    fn q2_and_q107_grant_expected_c4_rewards() {
        let mut zero_rng = || 0.0;

        let mut q2 = ScriptedContext {
            status: QuestStatus::Started,
            race: 0,
            level: 5,
            ..ScriptedContext::default()
        };
        q2.variables.insert("cond".to_owned(), 5);
        q2.item_counts.insert(693, 1);
        let q2_done = on_talk(2, &q2, 7223, &mut zero_rng);
        assert!(q2_done.actions.iter().any(|a| matches!(
            a,
            QuestAction::GiveItem {
                item_id: 113,
                amount: 1
            }
        )));
        assert!(!q2_done.actions.iter().any(|a| matches!(
            a,
            QuestAction::GiveItem { item_id: 1073, .. }
        )));

        let mut q107_c3 = ScriptedContext {
            status: QuestStatus::Started,
            race: 3,
            level: 12,
            ..ScriptedContext::default()
        };
        q107_c3.variables.insert("cond".to_owned(), 3);
        q107_c3.item_counts.insert(1553, 1);
        q107_c3.item_counts.insert(1557, 1);
        let step3 = on_talk(107, &q107_c3, 7568, &mut zero_rng);
        assert!(step3.actions.iter().any(|a| matches!(a, QuestAction::RewardAdena(100))));
        assert!(step3.actions.iter().any(|a| matches!(
            a,
            QuestAction::GiveItem {
                item_id: 1554,
                amount: 1
            }
        )));

        let mut q107_c5 = ScriptedContext {
            status: QuestStatus::Started,
            race: 3,
            level: 12,
            ..ScriptedContext::default()
        };
        q107_c5.variables.insert("cond".to_owned(), 5);
        q107_c5.item_counts.insert(1554, 1);
        q107_c5.item_counts.insert(1556, 1);
        let step5 = on_talk(107, &q107_c5, 7568, &mut zero_rng);
        assert!(step5.actions.iter().any(|a| matches!(a, QuestAction::RewardAdena(200))));
        assert!(step5.actions.iter().any(|a| matches!(
            a,
            QuestAction::GiveItem {
                item_id: 1555,
                amount: 1
            }
        )));

        // Negative controls: 0 letters held must never award Adena, next order, or advance cond.
        let mut q107_c3_empty = q107_c3;
        q107_c3_empty.item_counts.remove(&1557);
        let empty3 = on_talk(107, &q107_c3_empty, 7568, &mut zero_rng);
        assert!(empty3.actions.is_empty(), "cond 3 without 1557 must not mutate state");
        assert!(empty3.html.unwrap_or_default().contains("Letter to Human"));

        let mut q107_c5_empty = q107_c5;
        q107_c5_empty.item_counts.remove(&1556);
        let empty5 = on_talk(107, &q107_c5_empty, 7568, &mut zero_rng);
        assert!(empty5.actions.is_empty(), "cond 5 without 1556 must not mutate state");
        assert!(empty5.html.unwrap_or_default().contains("Letter to Dark Elf"));
    }
}
