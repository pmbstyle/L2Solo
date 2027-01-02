//! ColdCombatProfile: keep only the kit and derived numbers needed between resolves.
use super::living_world::BotState;
use crate::data_loader::{LoadedWorldData, NpcTemplate};
use crate::game_server::{actor_stats, stat_sources};
use crate::persistence::{CharacterRecord, ItemRecord, NewItemSpec, NewSkillSpec};
use l2_hot_combat_core::{WeaponKind, attack_times, magic_critical_rate};
use l2_matchup_core::{CombatView, expected_hit_chance, expected_magic_skill, expected_melee};

pub(super) fn character(
    bot: &BotState,
    items: Vec<ItemRecord>,
    passive_skills: Vec<(u32, i32)>,
) -> CharacterRecord {
    let (face, hair, hair_color) = super::bot_visuals::deterministic_bot_appearance(bot.id, bot.sex);
    CharacterRecord {
        id: bot.id,
        username: bot.account.clone(),
        name: bot.name.clone(),
        title: String::new(),
        class_id: bot.class_id as i32,
        race: bot.race,
        sex: bot.sex,
        face,
        hair,
        hair_color,
        level: bot.level.max(1),
        exp: bot.exp,
        sp: bot.sp,
        hp: bot.hp,
        max_hp: bot.max_hp,
        mp: bot.mp,
        max_mp: bot.max_mp,
        cp: 0.0,
        max_cp: 0.0,
        loc_x: bot.loc_x,
        loc_y: bot.loc_y,
        loc_z: bot.loc_z,
        head: 0,
        pvp: 0,
        pk: 0,
        karma: bot.karma,
        eval_score: 0,
        rec_remain: 0,
        clan_id: bot.clan_id,
        clan_privileges: 0,
        clan_crest_id: 0,
        clan_large_crest_id: 0,
        clan_ally_id: 0,
        clan_ally_crest_id: 0,
        clan_leader_id: 0,
        clan_join_expiry_time: 0,
        clan_create_expiry_time: 0,
        items,
        passive_skills,
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct Kit {
    pub items: Vec<ItemRecord>,
    pub skills: Vec<(i32, i32, bool)>,
}

impl Kit {
    pub fn seed(gear: &[NewItemSpec]) -> Self {
        Self {
            items: gear
                .iter()
                .enumerate()
                .map(|(index, it)| ItemRecord {
                    id: -(index as i64 + 1),
                    self_id: it.self_id,
                    name: String::new(),
                    amount: it.amount,
                    enchant: 0,
                    equipped: it.equipped,
                    slot: it.slot,
                    class1: it.class1,
                    class2: it.class2,
                })
                .collect(),
            skills: Vec::new(),
        }
    }

    // Both source lists are sorted by id. Preserve custom skills and higher
    // ranks just like the monotonic upsert in WorldStore.
    fn learn(&mut self, grants: &[NewSkillSpec]) {
        for sk in grants {
            let id = sk.self_id as i32;
            match self.skills.binary_search_by_key(&id, |s| s.0) {
                Ok(i) if self.skills[i].1 < sk.level => self.skills[i] = (id, sk.level, sk.passive),
                Ok(_) => (),
                Err(i) => self.skills.insert(i, (id, sk.level, sk.passive)),
            }
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct Profile {
    pub resist: resist::Resistance,
    /// Effective CON, MEN and WIT for the shared C4 effect landing roll.
    pub resistance_stats: [i32; 3],
    pub kit: Kit,
    pub equipment_value: i64,
    pub look: l2_bot_travel_core::spot_contest::VisibleLook,
    pub ground_grade: u8,
    /// Reconsider upgrades after a new profile, equipment or scroll. Static
    /// loot and the same losing comparisons need no per-tick evaluation.
    pub gear_reviewed: bool,
    pub ammo: super::loot::Ammunition,
    pub tactics: super::tactics::Tactics,
    pub weapon: WeaponKind,
    pub modifiers: l2_hot_combat_core::DamageModifierStats,
    pub absorb: f64,
    pub reflect: f64,
    pub run_speed: f64,
    pub attack_range: f64,
    pub swing_ms: i64,
    pub stats: CombatView,
    pub accuracy: f64,
    pub evasion: f64,
    pub atk_spd: i32,
    pub cast_spd: i32,
    pub hp_regen: f64,
    pub gain_hp: f64,
    pub mp_regen: f64,
    pub cp_regen: f64,
    pub max_cp: f64,
    pub max_load: f64,
    bow: bool,
    swings_per_sec: f64,
    spell: Option<(f64, f64)>,
    thresholds: Vec<f64>,
    evaluated_hp: f64,
}

pub(super) mod resist;

impl Profile {
    pub fn hp_changed(&self, hp: f64, max_hp: f64) -> bool {
        self.thresholds.iter().any(|&t| {
            stat_sources::hp_condition_holds(self.evaluated_hp, max_hp, t)
                != stat_sources::hp_condition_holds(hp, max_hp, t)
        })
    }

    // Expected sustained damage against this target, without assuming free
    // shots or unlimited mana. Used only to compare hunting spots and raid plans.
    pub fn dps(&self, target: &NpcTemplate) -> f64 {
        self.expected_damage(target, false)
    }

    /// A raid forecast budgets a physical shot for each scheduled swing.
    pub fn charged_dps(&self, target: &NpcTemplate) -> f64 {
        self.expected_damage(target, true)
    }

    fn expected_damage(&self, target: &NpcTemplate, charged: bool) -> f64 {
        let defender = CombatView {
            p_def: target.p_def.max(1.0),
            m_def: target.m_def.max(1.0),
            shield_p_def: 0.0,
            shield_rate: 0.0,
            dex: f64::from(target.base_dex),
            ..self.stats
        };
        let hit = expected_hit_chance(self.accuracy, target.combat_evasion());
        let melee = expected_melee(&self.stats, &defender, charged, self.bow, 1.0, hit)
            * self.swings_per_sec;
        if charged {
            return melee;
        }
        let magic = self.spell.map_or(0.0, |(power, casts)| {
            expected_magic_skill(&self.stats, &defender, power, false, false, 1.0) * casts
        });
        melee.max(magic).max(f64::EPSILON)
    }
}

/// Only the C4 paperdoll is visible from outside the group.
fn appearance(world: &LoadedWorldData, kit: &Kit) -> l2_bot_travel_core::spot_contest::VisibleLook {
    use l2_bot_travel_core::spot_contest::{build_look, grade_rank};
    let mut weapon = None;
    let mut body = None;
    let mut enchant = 0.;
    for it in kit.items.iter().filter(|r|r.equipped && matches!(r.slot,7|10|14|15)) {
        let Some(meta) = world.static_world.get_item_meta(it.self_id) else { continue };
        if matches!(it.slot,7|14) {
            weapon = Some(if meta.rank.is_empty() {"none"} else {meta.rank.as_str()});
            enchant=it.enchant as f64;
        } else if grade_rank(&meta.rank) > body.map_or(0,grade_rank) {
            body=Some(meta.rank.as_str());
        }
    }
    build_look(weapon,enchant,body)
}

pub(super) fn refresh(
    bot: &mut BotState,
    world: &LoadedWorldData,
    kit: Kit,
    grants: &[NewSkillSpec],
    refill: bool,
) {
    recalculate(bot, world, kit, grants, refill);
}

pub(super) fn recalculate(
    bot: &mut BotState,
    world: &LoadedWorldData,
    mut kit: Kit,
    grants: &[NewSkillSpec],
    refill: bool,
) -> l2_hot_combat_core::PlayerCombatStats {
    // An equipment refresh may read the pre-checkpoint database. Suppress
    // individual objects already paid out by a pending inventory cleanup.
    bot.bag.hide_reservations(&mut kit.items);
    kit.learn(grants);
    let passive = kit
        .skills
        .iter()
        .filter(|s| s.2)
        .map(|s| (s.0 as u32, s.1))
        .collect();
    let mut ch = character(bot, std::mem::take(&mut kit.items), passive);
    if refill {
        // Levelling restores HP to the new effective cap. Do not accidentally
        // activate low-HP passives against the old, smaller cap.
        ch.hp = f64::MAX;
    }
    let active = &bot.buffs.active;
    let mods = crate::game_server::effects::compute_modifiers(active, 0);
    let resolved = stat_sources::resolve_stat_additions_with_effects(
        world, &ch, &mods, active, 0, false, false, false,
    );
    let thresholds = stat_sources::hp_condition_thresholds_with_effects(
        world,
        &ch,
        &resolved.situation,
        active,
        0,
    );
    let a = actor_stats::calculate(&ch, world, &resolved.additions, true, None);
    kit.items = ch.items;
    bot.max_hp = a.max_hp;
    bot.max_mp = a.max_mp;
    bot.hp = if refill {
        a.max_hp
    } else {
        bot.hp.min(a.max_hp)
    };
    bot.mp = if refill {
        a.max_mp
    } else {
        bot.mp.min(a.max_mp)
    };
    let c = a.combat;
    let bow = c.weapon_kind == WeaponKind::Bow;
    let cycle = attack_times(f64::from(c.atk_spd), bow, c.reuse_delay, 1.0)
        .cycle_ms
        .max(250.0);
    let stats = CombatView {
        p_atk: c.p_atk,
        p_atk_rnd: c.p_atk_rnd,
        m_atk: c.m_atk,
        p_def: c.p_def,
        m_def: c.m_def,
        crit_rate: c.crit_rate,
        crit_damage_mul: c.crit_damage_mul,
        crit_damage_add: c.crit_damage_add,
        m_crit_rate: magic_critical_rate(
            c.m_crit_rate_mul,
            c.m_crit_rate_add,
            a.effective[4],
            c.weapon_kind != WeaponKind::Unarmed,
        ),
        shield_p_def: c.shield_p_def,
        shield_rate: c.shield_rate,
        dex: f64::from(a.effective[1]),
    };
    let tactics = super::tactics::Tactics::compile(
        world,
        bot,
        &kit,
        c.atk_spd,
        c.cast_spd,
        a.effective[4],
        a.effective[0],
    );
    let mp_regen = a.regen.1;
    let spell = tactics
        .attacks
        .iter()
        .filter(|a| a.skill.magic && !a.conditions.undead && a.conditions.item == 0 && !a.conditions.dynamic())
        .map(|a| {
            let casts = 1_000. / a.ms.max(a.reuse).max(250) as f64;
            let sustained = if a.skill.mp_cost > 0. {
                casts.min(mp_regen / a.skill.mp_cost)
            } else {
                casts
            };
            (a.skill.power, sustained)
        })
        .max_by(|a, b| (a.0 * a.1).total_cmp(&(b.0 * b.1)));
    let profile = Profile {
        resist: resist::Resistance::new(&resolved.additions.mods),
        resistance_stats: [a.effective[2], a.effective[5], a.effective[4]],
        look: appearance(world,&kit),
        equipment_value: crate::persistence::item_value::InventoryValue::of(world, &kit.items).equipment,
        ground_grade: super::hunting_spots::ground_grade(world,&kit),
        gear_reviewed: false,
        ammo: super::loot::Ammunition::from_weapon(world, &kit.items, bow),
        tactics,
        weapon: c.weapon_kind,
        modifiers: c.damage_modifiers,
        absorb: c.absorb_dam,
        reflect: c.reflect_dam,
        run_speed: c.run_speed as f64,
        attack_range: c.attack_range,
        swing_ms: cycle.round() as i64,
        kit,
        stats,
        accuracy: c.accur,
        evasion: c.evasion,
        atk_spd: c.atk_spd,
        cast_spd: c.cast_spd,
        hp_regen: a.regen.0,
        gain_hp: match resolved.additions.mods.gain_hp_mul {
            v if v.is_finite() && v > 0. => v,
            _ => 1.,
        },
        mp_regen: a.regen.1,
        cp_regen: a.regen.2,
        max_cp: a.max_cp,
        max_load: world.max_load_for_con(a.effective[2]) * resolved.additions.mods.max_load_mul
            + resolved.additions.mods.max_load_add,
        bow,
        swings_per_sec: 1000.0 / cycle,
        spell,
        thresholds,
        evaluated_hp: bot.hp,
    };
    if let Some(history) = &mut bot.learning {
        history.refresh_kit(&profile.kit);
    }
    if let Some(plan) = &mut bot.provisions {
        plan.invalidate_encounter();
    }
    bot.profile = Some(Box::new(profile));
    c
}
