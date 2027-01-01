//! The same NPC, weapon, skills and pet as the visible pull verdict.
//! Build the two loadouts once per review, never per field or per hit.
use super::*;
use crate::game_server::bots::matchup;
use l2_cold_world_core::npc_choice;
use l2_hot_combat_core::shots::{self, LoadedShots, ShotKind};
use l2_spot_eval_core::{self as sim, BotCombatSpec, MobSpec, PetSpec, SimSkill};
use l2_world_data as data;

pub(super) fn mob(w: &LoadedWorldData, spot: &BotSpot) -> Option<(MobSpec, l2_matchup_core::NpcRecord)> {
    let n = w.npc_templates.get(&spot.npc_id)?;
    let matchup = matchup::npc(w, n);
    let active = w
        .npc_combat_skills
        .get(&spot.npc_id)
        .map_or(&[][..], |x| x.as_ref());
    let mode = match npc_choice::ai_type_for(data::CHOICE_AI_NONE, active, matchup.atk_radius) {
        data::CHOICE_AI_MAGE => data::AI_TYPE_MAGE,
        _ => data::AI_TYPE_FIGHTER,
    };
    let times: Vec<f64> = active
        .iter()
        .filter(|s| s.category == data::SKILL_CAT_DAMAGE && s.power > 0.)
        .map(|s| s.hit_time_ms)
        .collect();
    let spot = data::NpcSpotMeta::from_skills(
        false,
        false,
        n.p_atk_rnd,
        mode,
        matchup.level,
        spot.npc_exp,
        spot.npc_sp,
        &matchup.skills,
        &times,
    );
    let entry = data::NpcEntry {
        self_id: n.self_id,
        matchup,
        spot,
    };
    Some((sim::mob_record_from_world_entry(&entry).spec, entry.matchup))
}

fn pet(w: &LoadedWorldData, b: &BotState, now: i64) -> Option<PetSpec> {
    let p = matchup::pet_profile(w, b, now.max(0) as u64)?;
    let sustain = p.pet_sustain.as_ref();
    Some(PetSpec {
        max_hp: p.hp_effective,
        attacker: p.attacker,
        defender: p.defender,
        accuracy: p.accur,
        evasion: p.evasion,
        swing_ms: p.normal_swing_ms,
        heal_amount: sustain.map_or(0., |s| s.amount),
        heal_mp: sustain.map_or(0., |s| s.mp),
        heal_cast_ms: sustain.map_or(0., |s| s.cast_ms),
        heal_reuse_ms: sustain.map_or(0., |s| s.reuse_ms),
        tanks_pull: true,
    })
}

pub(super) struct Kit {
    pub bare: BotCombatSpec,
    pub charged: Option<BotCombatSpec>,
    pub shot: ShotKind,
    pub shot_id: u32,
    pub potion_id: u32,
    pub speed: f64,
}

impl Kit {
    pub fn new(w: &LoadedWorldData, b: &BotState, now: i64) -> Option<Self> {
        use l2_bot_party_core::gear_potions::{POTIONS, purchase_potion_self_id};
        let p = b.profile.as_ref()?;
        let actor = matchup::profile(b, b.max_hp, b.max_mp)?;
        let shot = economy::earning_shot(b, p.ammo);
        let shot_id = shots::shot_id_for(shot, p.ammo.rank) as u32;
        let portion = shots::weapon_shot_cost(shot, p.ammo.soul, p.ammo.spirit);
        let potion = purchase_potion_self_id(b.level as f64);
        let heal = POTIONS
            .iter()
            .find(|x| x.self_id == potion)
            .map_or(0., |x| x.heal);
        let seated = l2_stat_core::regen_state_multiplier(true, false);
        let standing = l2_stat_core::regen_state_multiplier(false, false);
        let reach = p.tactics.attacks.iter().find(|a| a.forecast(b, b.max_hp, b.max_mp)).map_or(actor.attack_reach, |a| {
            actor.attack_reach.max(a.skill.range)
        });
        let skills = actor
            .skills
            .iter()
            .zip(
                p.tactics
                    .attacks
                    .iter()
                    .filter(|a| a.forecast(b, b.max_hp, b.max_mp)),
            )
            .take(sim::MAX_SIM_SKILLS)
            .map(|(s, a)| SimSkill {
                magic: s.magic,
                blow: s.blow,
                area: s.area,
                undead_only: s.undead_only,
                rolls_magic_level: s.rolls_magic_level,
                vuln_idx: s.vuln_idx,
                power: s.power,
                mp_cost: s.mp_cost,
                cast_ms: s.delay_ms,
                reuse_ms: s.reuse_sec * 1_000.,
                skill_crit_rate: s.skill_crit_rate,
                blow_land_chance: s.blow_land_chance,
                magic_level: s.magic_level,
                level_depend: s.level_depend,
                drain_ratio: a.drain.0,
                shots_per_cast: portion.into(),
            })
            .collect();
        let bare = BotCombatSpec {
            level: actor.level,
            max_hp: b.max_hp,
            max_mp: b.max_mp,
            attacker: actor.attacker,
            defender: actor.defender,
            accuracy: actor.accur,
            evasion: actor.evasion,
            normal_swing_ms: actor.normal_swing_ms,
            normal_mp_per_swing: p.ammo.bow_mp,
            hp_regen_stand_per_s: p.hp_regen * standing,
            mp_regen_stand_per_s: p.mp_regen * standing,
            hp_regen_sit_per_s: p.hp_regen * seated,
            mp_regen_sit_per_s: p.mp_regen * seated,
            sits_for_mana: p.tactics.sits_for_mana(false),
            is_bow: actor.is_bow,
            is_mage: actor.is_mage,
            shot_mode: sim::SHOT_NONE,
            use_soulshot: false,
            use_spiritshot: false,
            use_blessed: false,
            shots_per_hit: portion.into(),
            weapon_vuln_idx: actor.weapon_vuln_idx,
            reflect_dam: actor.reflect_dam,
            reach,
            absorb_dam: p.absorb,
            potion_heal: heal,
            potion_threshold_ratio: 0.35,
            potion_cooldown_s: 1.,
            buff_mp_per_hour: 0.,
            buff_time_s_per_hour: 0.,
            undead_damage_mul: p.modifiers.p_atk_undead_mul,
            skills,
            pet: pet(w, b, now),
        };
        let charged = (portion > 0 && shot_id != 0).then(|| {
            let mut spec = bare.clone();
            let mut load = LoadedShots::default();
            load.set_loaded(shot);
            spec.shot_mode = if load.blessed_spiritshot {
                sim::SHOT_BLESSED
            } else {
                sim::SHOT_PLAIN
            };
            spec.use_soulshot = load.soulshot;
            spec.use_spiritshot = load.spiritshot;
            spec.use_blessed = load.blessed_spiritshot;
            for (s, a) in spec.skills.iter_mut().zip(
                p.tactics
                    .attacks
                    .iter()
                    .filter(|a| a.forecast(b, b.max_hp, b.max_mp)),
            ) {
                if s.magic {
                    s.cast_ms = a.delay(load) as f64;
                }
            }
            spec
        });
        Some(Self {
            bare,
            charged,
            shot,
            shot_id,
            potion_id: potion as u32,
            speed: p.run_speed.max(1.),
        })
    }
}
