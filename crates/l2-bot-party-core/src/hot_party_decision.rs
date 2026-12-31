//! Pure, deterministic decision logic for hot player-party bot companions
//! (heal priority, buff/song/dance refresh reusing `support_revival`,
//! rest interruption, follow/tether gating, and canonical town-errand rule).

use crate::support_revival::{
    support_plan_can_start_cast, support_plan_has_buff_capacity,
    support_plan_individual_role_allowed, support_plan_is_party_music, support_plan_needs_skill,
    support_plan_pick_best_action, SupportActionKey, SupportEffectEntry, SupportSkillMeta,
    MIN_SUPPORT_MP_RATIO,
};

pub const HOT_PARTY_HEAL_URGENT_HP_RATIO: f64 = 0.55;
pub const HOT_PARTY_HEAL_NORMAL_HP_RATIO: f64 = 0.80;
pub const HOT_PARTY_HEAL_BUFFER_HP_RATIO: f64 = 0.70;
pub const HOT_PARTY_FOLLOW_STOP_RADIUS: f64 = 220.0;
pub const HOT_PARTY_TETHER_RADIUS: f64 = 900.0;
pub const HOT_PARTY_DEFAULT_AURA_RADIUS: f64 = 1_000.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HotPartyRole {
    Healer,
    Buffer,
    DancerSinger,
    Tank,
    Mage,
    MeleeDd,
}

impl HotPartyRole {
    /// Canonical role tag compatible with `support_revival::support_plan_individual_role_allowed`.
    pub fn support_role_tag(self) -> &'static str {
        match self {
            Self::Healer => "healer",
            Self::Buffer => "buffer",
            Self::DancerSinger => "dps",
            Self::Tank => "tank",
            Self::Mage => "mage",
            Self::MeleeDd => "dps",
        }
    }

    pub fn is_healer(self) -> bool {
        matches!(self, Self::Healer)
    }

    /// Primary healers heal at `0.80`; healing-capable buffers (Prophet/WC/OL)
    /// assist on deeper wounds (`0.70`) so they prioritize buffs first when safe.
    pub fn heal_threshold_ratio(self) -> Option<f64> {
        match self {
            Self::Healer => Some(HOT_PARTY_HEAL_NORMAL_HP_RATIO),
            Self::Buffer => Some(HOT_PARTY_HEAL_BUFFER_HP_RATIO),
            Self::DancerSinger | Self::Tank | Self::Mage | Self::MeleeDd => None,
        }
    }

    pub fn is_music_support(self) -> bool {
        matches!(self, Self::DancerSinger)
    }
}

/// Classifies a C4 class id into a hot player-party combat/support role.
/// Matches `l2-bot-ops-core::bot_roles` class sets plus splits Bladedancer/Swordsinger.
pub fn classify_hot_party_role(class_id: u32) -> HotPartyRole {
    match class_id {
        15 | 16 | 29 | 30 | 42 | 43 | 97 | 105 | 112 => HotPartyRole::Healer,
        21 | 34 | 100 | 107 => HotPartyRole::DancerSinger,
        17 | 49 | 50 | 51 | 52 | 98 | 115 | 116 => HotPartyRole::Buffer,
        4 | 5 | 6 | 19 | 20 | 32 | 33 | 90 | 91 | 99 | 106 => HotPartyRole::Tank,
        10..=14 | 25..=28 | 38..=41 | 94..=96 | 103 | 104 | 110 | 111 => HotPartyRole::Mage,
        _ => HotPartyRole::MeleeDd,
    }
}

/// Canonical L2Solo errand rule: bots in a human player's party never abandon
/// the party for autonomous town errands — they ask the player via party chat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HotPartyErrandAction {
    PromptPlayerAndHold,
    AllowTownRun,
}

pub fn hot_party_errand_action(in_human_party: bool, activity: &str) -> HotPartyErrandAction {
    let is_errand = matches!(
        activity,
        "town" | "unload" | "supply" | "shopping" | "merchant"
    );
    if in_human_party && is_errand {
        HotPartyErrandAction::PromptPlayerAndHold
    } else {
        HotPartyErrandAction::AllowTownRun
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HotPartyFollowDecision {
    HoldDead,
    HoldForCombat,
    HoldWithinStopRadius,
    FollowLeader { break_rest: bool },
}

pub fn hot_party_follow_decision(
    bot_dead: bool,
    dist_to_leader: f64,
    in_combat: bool,
    resting: bool,
    stop_radius: f64,
    tether_radius: f64,
) -> HotPartyFollowDecision {
    if bot_dead {
        return HotPartyFollowDecision::HoldDead;
    }
    if !dist_to_leader.is_finite() {
        return HotPartyFollowDecision::HoldWithinStopRadius;
    }
    if dist_to_leader > tether_radius {
        return HotPartyFollowDecision::FollowLeader {
            break_rest: resting,
        };
    }
    if in_combat || resting {
        return HotPartyFollowDecision::HoldForCombat;
    }
    if dist_to_leader <= stop_radius {
        HotPartyFollowDecision::HoldWithinStopRadius
    } else {
        HotPartyFollowDecision::FollowLeader { break_rest: false }
    }
}

pub fn should_interrupt_rest_for_party(
    dist_to_leader: f64,
    tether_radius: f64,
    has_party_engaged_mob: bool,
    has_urgent_heal: bool,
) -> bool {
    !dist_to_leader.is_finite()
        || dist_to_leader > tether_radius
        || has_party_engaged_mob
        || has_urgent_heal
}

#[derive(Debug, Clone)]
pub struct HotPartyMemberSnap<'a> {
    pub id: i64,
    pub is_leader: bool,
    pub is_human: bool,
    pub role: HotPartyRole,
    pub alive: bool,
    pub hp: f64,
    pub max_hp: f64,
    pub x: f64,
    pub y: f64,
    pub effects: &'a [SupportEffectEntry],
}

impl HotPartyMemberSnap<'_> {
    pub fn hp_ratio(&self) -> f64 {
        if !self.alive || !self.hp.is_finite() || !self.max_hp.is_finite() || self.max_hp <= 0.0 {
            return 1.0;
        }
        (self.hp / self.max_hp).clamp(0.0, 1.0)
    }
}

#[derive(Debug, Clone)]
pub struct HotPartyHealSkill {
    pub skill_id: u32,
    pub mp_cost: f64,
    pub range: f64,
    pub power: f64,
    pub is_party: bool,
    pub ready: bool,
}

#[derive(Debug, Clone)]
pub struct HotPartyBuffSkill {
    pub meta: SupportSkillMeta,
    pub effect_type: String,
    pub toggle: bool,
    pub mp_cost: f64,
    pub range: f64,
    pub aura_radius: f64,
    pub is_party: bool,
    pub ready: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HotPartySupportAction {
    Heal {
        target_id: i64,
        skill_idx: usize,
        is_party: bool,
    },
    Buff {
        target_id: i64,
        skill_idx: usize,
        is_party: bool,
    },
}

fn dist_2d(ax: f64, ay: f64, bx: f64, by: f64) -> f64 {
    let dx = ax - bx;
    let dy = ay - by;
    (dx * dx + dy * dy).sqrt()
}

/// Decides the single highest-priority heal or buff/song/dance action for a hot
/// party-companion bot on this tick.
///
/// Priority order:
/// 1. Urgent heal (`hp_ratio <= 0.55`) on any living in-range party member.
/// 2. Normal heal (`hp_ratio <= role threshold`, `0.80` healer / `0.70` buffer).
/// 3. Missing or expiring buffs/songs/dances (reusing `support_revival` rules:
///    MP reserve `>= 35%`, buff-slot capacity, refresh threshold, role fit,
///    and casting party music once per aura instead of spamming per member).
#[allow(clippy::too_many_arguments)]
pub fn decide_hot_party_support(
    caster_id: i64,
    caster_role: HotPartyRole,
    caster_x: f64,
    caster_y: f64,
    caster_mp: f64,
    caster_max_mp: f64,
    silenced: bool,
    members: &[HotPartyMemberSnap<'_>],
    heals: &[HotPartyHealSkill],
    buffs: &[HotPartyBuffSkill],
    wall_now_ms: f64,
) -> Option<HotPartySupportAction> {
    if silenced || members.is_empty() {
        return None;
    }

    // 1 & 2. Heal injured party members (prefer lowest HP ratio, human leader on tie).
    let heal_threshold = caster_role.heal_threshold_ratio();
    if !heals.is_empty() {
        let hurt_count = members
            .iter()
            .filter(|o| o.alive && o.hp_ratio() <= HOT_PARTY_HEAL_NORMAL_HP_RATIO)
            .count();
        let mut best_target: Option<(bool, i64, usize, f64, i64)> = None;
        for m in members {
            if !m.alive || m.max_hp <= 0.0 || m.hp >= m.max_hp {
                continue;
            }
            let ratio = m.hp_ratio();
            let urgent = ratio <= HOT_PARTY_HEAL_URGENT_HP_RATIO;
            let allowed = if urgent {
                caster_role.is_healer() || matches!(caster_role, HotPartyRole::Buffer)
            } else {
                heal_threshold.is_some_and(|thr| ratio <= thr)
            };
            if !allowed {
                continue;
            }
            let d = dist_2d(caster_x, caster_y, m.x, m.y);
            // Pick highest-power ready affordable heal in range (prefer single-target
            // unless multiple members are hurt).
            let mut best_heal: Option<(usize, bool, f64)> = None;
            for (h_idx, h) in heals.iter().enumerate() {
                if !h.ready || h.mp_cost > caster_mp {
                    continue;
                }
                let eff_range = if h.is_party {
                    h.range.max(300.0)
                } else {
                    h.range.max(150.0)
                };
                if m.id != caster_id && d > eff_range {
                    continue;
                }
                if h.is_party && hurt_count < 2 && m.id != caster_id {
                    // Only prefer party heals automatically when 2+ members need healing,
                    // or when it is the bot's sole available heal.
                    let has_single_in_range = heals.iter().any(|s| {
                        !s.is_party
                            && s.ready
                            && s.mp_cost <= caster_mp
                            && (m.id == caster_id || d <= s.range.max(150.0))
                    });
                    if has_single_in_range {
                        continue;
                    }
                }
                let better = best_heal.is_none_or(|(_, prev_party, prev_pow)| {
                    if hurt_count >= 2 && h.is_party != prev_party {
                        h.is_party
                    } else {
                        h.power > prev_pow
                    }
                });
                if better {
                    best_heal = Some((h_idx, h.is_party, h.power));
                }
            }
            let Some((skill_idx, _is_party, _)) = best_heal else {
                continue;
            };
            let cand = (
                urgent,
                // Prioritize human leader slightly on near-identical wounds.
                if m.is_human && m.is_leader { 0 } else if m.is_human { 1 } else { 2 },
                skill_idx,
                ratio,
                m.id,
            );
            let better = best_target.is_none_or(|prev| {
                if cand.0 != prev.0 {
                    cand.0
                } else if (cand.3 - prev.3).abs() > 0.05 {
                    cand.3 < prev.3
                } else if cand.1 != prev.1 {
                    cand.1 < prev.1
                } else {
                    cand.4 < prev.4
                }
            });
            if better {
                best_target = Some(cand);
            }
        }
        if let Some((_, _, skill_idx, _, target_id)) = best_target {
            return Some(HotPartySupportAction::Heal {
                target_id,
                skill_idx,
                is_party: heals[skill_idx].is_party,
            });
        }
    }

    // 3. Buffs / songs / dances (MP floor >= MIN_SUPPORT_MP_RATIO, no spamming active buffs).
    if buffs.is_empty()
        || !support_plan_can_start_cast(
            true,
            true,
            caster_mp,
            caster_max_mp,
            false,
            false,
            false,
            false,
            true,
        )
    {
        return None;
    }

    let mut action_keys: Vec<SupportActionKey> = Vec::new();
    let mut action_targets: Vec<(i64, usize, bool)> = Vec::new();
    for (b_idx, buff) in buffs.iter().enumerate() {
        if !buff.ready || buff.mp_cost > caster_mp {
            continue;
        }
        let is_music = support_plan_is_party_music(buff.meta.is_dance, buff.meta.effect.as_deref());
        let is_party_aura = buff.is_party || is_music;
        if is_party_aura {
            let aura_r = if buff.aura_radius > 0.0 {
                buff.aura_radius
            } else {
                HOT_PARTY_DEFAULT_AURA_RADIUS
            };
            // Cast party buff/song/dance once when at least one living in-range member
            // (preferring human leader) needs it and has buff-slot capacity.
            let mut needs_any = false;
            let mut any_leader = false;
            for m in members {
                if !m.alive {
                    continue;
                }
                if m.id != caster_id && dist_2d(caster_x, caster_y, m.x, m.y) > aura_r {
                    continue;
                }
                if !support_plan_needs_skill(&buff.meta, m.effects, wall_now_ms) {
                    continue;
                }
                if !support_plan_has_buff_capacity(
                    buff.meta.effect.as_deref(),
                    Some(buff.effect_type.as_str()),
                    buff.toggle,
                    buff.meta.stack_family.as_deref(),
                    m.effects,
                ) {
                    continue;
                }
                needs_any = true;
                if m.is_leader {
                    any_leader = true;
                }
            }
            if !needs_any {
                continue;
            }
            action_keys.push(SupportActionKey {
                is_party_target: true,
                is_party_music: is_music,
                puller: false,
                leader: any_leader,
                skill_level: buff.meta.level,
                provider_is_healer: caster_role.is_healer(),
                provider_mp: caster_mp,
                provider_order: b_idx as f64,
            });
            action_targets.push((caster_id, b_idx, true));
            continue;
        }

        let eff_range = buff.range.max(150.0);
        for m in members {
            if !m.alive {
                continue;
            }
            if m.id != caster_id && dist_2d(caster_x, caster_y, m.x, m.y) > eff_range {
                continue;
            }
            if !support_plan_individual_role_allowed(
                buff.meta.effect.as_deref(),
                m.role.support_role_tag(),
            ) {
                continue;
            }
            if !support_plan_needs_skill(&buff.meta, m.effects, wall_now_ms) {
                continue;
            }
            if !support_plan_has_buff_capacity(
                buff.meta.effect.as_deref(),
                Some(buff.effect_type.as_str()),
                buff.toggle,
                buff.meta.stack_family.as_deref(),
                m.effects,
            ) {
                continue;
            }
            action_keys.push(SupportActionKey {
                is_party_target: false,
                is_party_music: false,
                puller: matches!(m.role, HotPartyRole::Tank),
                leader: m.is_leader,
                skill_level: buff.meta.level,
                provider_is_healer: caster_role.is_healer(),
                provider_mp: caster_mp,
                provider_order: b_idx as f64,
            });
            action_targets.push((m.id, b_idx, false));
        }
    }

    let chosen = support_plan_pick_best_action(&action_keys, true)?;
    let (target_id, skill_idx, is_party) = action_targets[chosen];
    Some(HotPartySupportAction::Buff {
        target_id,
        skill_idx,
        is_party,
    })
}

/// Checks whether a caster bot has sufficient MP ratio to cast non-urgent buffs.
#[inline]
pub fn has_support_mp_reserve(mp: f64, max_mp: f64) -> bool {
    let eff_max = max_mp.max(1.0);
    mp.is_finite() && eff_max.is_finite() && (mp / eff_max) >= MIN_SUPPORT_MP_RATIO
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_member<'a>(
        id: i64,
        is_leader: bool,
        is_human: bool,
        role: HotPartyRole,
        alive: bool,
        hp: f64,
        max_hp: f64,
        x: f64,
        y: f64,
        effects: &'a [SupportEffectEntry],
    ) -> HotPartyMemberSnap<'a> {
        HotPartyMemberSnap {
            id,
            is_leader,
            is_human,
            role,
            alive,
            hp,
            max_hp,
            x,
            y,
            effects,
        }
    }

    fn mk_buff(
        self_id: u32,
        level: i32,
        effect: &str,
        duration_ms: f64,
        is_dance: bool,
        is_party: bool,
        mp_cost: f64,
    ) -> HotPartyBuffSkill {
        HotPartyBuffSkill {
            meta: SupportSkillMeta {
                self_id: f64::from(self_id),
                level: f64::from(level),
                duration_ms,
                effect: Some(effect.to_string()),
                stack_family: None,
                stack_order: 0.0,
                is_dance,
                stat_keys: Vec::new(),
            },
            effect_type: "buff".to_string(),
            toggle: false,
            mp_cost,
            range: if is_party { 0.0 } else { 400.0 },
            aura_radius: if is_party { 1_000.0 } else { 0.0 },
            is_party,
            ready: true,
        }
    }

    fn mk_effect(id: u32, key: &str, level: i32, expires_at: f64) -> SupportEffectEntry {
        SupportEffectEntry {
            id: f64::from(id),
            key: key.to_string(),
            category: Some(key.to_string()),
            effect_type: "buff".to_string(),
            stack_family: None,
            stack_order: 0.0,
            level: f64::from(level),
            toggle: false,
            expires_at,
            stat_keys: Vec::new(),
        }
    }

    #[test]
    fn errand_rule_holds_in_human_party_and_allows_bot_only_party() {
        for act in ["town", "unload", "supply", "shopping", "merchant"] {
            assert_eq!(
                hot_party_errand_action(true, act),
                HotPartyErrandAction::PromptPlayerAndHold,
                "human party must hold on {act}"
            );
            assert_eq!(
                hot_party_errand_action(false, act),
                HotPartyErrandAction::AllowTownRun,
                "bot-only party may run {act}"
            );
        }
        assert_eq!(
            hot_party_errand_action(true, "hunting"),
            HotPartyErrandAction::AllowTownRun
        );
    }

    #[test]
    fn follow_decision_breaks_rest_beyond_tether_and_holds_in_stop_radius() {
        assert_eq!(
            hot_party_follow_decision(true, 500.0, false, false, 220.0, 900.0),
            HotPartyFollowDecision::HoldDead
        );
        assert_eq!(
            hot_party_follow_decision(false, 180.0, false, false, 220.0, 900.0),
            HotPartyFollowDecision::HoldWithinStopRadius
        );
        assert_eq!(
            hot_party_follow_decision(false, 500.0, true, false, 220.0, 900.0),
            HotPartyFollowDecision::HoldForCombat
        );
        assert_eq!(
            hot_party_follow_decision(false, 950.0, true, true, 220.0, 900.0),
            HotPartyFollowDecision::FollowLeader { break_rest: true }
        );
        assert!(should_interrupt_rest_for_party(950.0, 900.0, false, false));
        assert!(should_interrupt_rest_for_party(200.0, 900.0, true, false));
        assert!(should_interrupt_rest_for_party(200.0, 900.0, false, true));
        assert!(!should_interrupt_rest_for_party(200.0, 900.0, false, false));
    }

    #[test]
    fn healer_prioritizes_injured_leader_and_respects_range_and_mp() {
        let empty: [SupportEffectEntry; 0] = [];
        let heals = [HotPartyHealSkill {
            skill_id: 1011,
            mp_cost: 20.0,
            range: 600.0,
            power: 150.0,
            is_party: false,
            ready: true,
        }];
        let buffs = [mk_buff(1040, 1, "shield", 1_200_000.0, false, false, 15.0)];

        // Positive control: leader at 50% HP triggers heal over buff.
        let members = [
            mk_member(1, true, true, HotPartyRole::MeleeDd, true, 500.0, 1000.0, 100.0, 0.0, &empty),
            mk_member(2, false, false, HotPartyRole::Healer, true, 900.0, 1000.0, 0.0, 0.0, &empty),
        ];
        assert_eq!(
            decide_hot_party_support(2, HotPartyRole::Healer, 0.0, 0.0, 500.0, 500.0, false, &members, &heals, &buffs, 10_000.0),
            Some(HotPartySupportAction::Heal {
                target_id: 1,
                skill_idx: 0,
                is_party: false,
            })
        );

        // Negative control: leader at full HP falls through to missing buff.
        let healthy = [
            mk_member(1, true, true, HotPartyRole::MeleeDd, true, 1000.0, 1000.0, 100.0, 0.0, &empty),
            mk_member(2, false, false, HotPartyRole::Healer, true, 1000.0, 1000.0, 0.0, 0.0, &empty),
        ];
        assert_eq!(
            decide_hot_party_support(2, HotPartyRole::Healer, 0.0, 0.0, 500.0, 500.0, false, &healthy, &heals, &buffs, 10_000.0),
            Some(HotPartySupportAction::Buff {
                target_id: 1,
                skill_idx: 0,
                is_party: false,
            })
        );

        // Negative control: out-of-range injured target is skipped.
        let far = [
            mk_member(1, true, true, HotPartyRole::MeleeDd, true, 300.0, 1000.0, 1200.0, 0.0, &empty),
            mk_member(2, false, false, HotPartyRole::Healer, true, 1000.0, 1000.0, 0.0, 0.0, &empty),
        ];
        assert_eq!(
            decide_hot_party_support(2, HotPartyRole::Healer, 0.0, 0.0, 500.0, 500.0, false, &far, &heals, &[], 10_000.0),
            None
        );

        // Negative control: silenced or insufficient MP cannot heal.
        assert_eq!(
            decide_hot_party_support(2, HotPartyRole::Healer, 0.0, 0.0, 500.0, 500.0, true, &members, &heals, &buffs, 10_000.0),
            None
        );
        assert_eq!(
            decide_hot_party_support(2, HotPartyRole::Healer, 0.0, 0.0, 5.0, 500.0, false, &members, &heals, &buffs, 10_000.0),
            None
        );
    }

    #[test]
    fn buffer_does_not_spam_active_buffs_and_refreshes_only_when_expiring() {
        let buffs = [mk_buff(1068, 3, "might", 1_200_000.0, false, false, 35.0)];
        let fresh_eff = [mk_effect(1068, "might", 3, 1_100_000.0)];
        let expiring_eff = [mk_effect(1068, "might", 3, 90_000.0)];

        let fresh_members = [mk_member(1, true, true, HotPartyRole::MeleeDd, true, 1000.0, 1000.0, 100.0, 0.0, &fresh_eff)];
        // Negative control: active non-expiring buff is NOT re-cast (saves MP).
        assert_eq!(
            decide_hot_party_support(2, HotPartyRole::Buffer, 0.0, 0.0, 500.0, 500.0, false, &fresh_members, &[], &buffs, 10_000.0),
            None
        );

        // Positive control: expiring buff within 120s refresh window IS refreshed.
        let exp_members = [mk_member(1, true, true, HotPartyRole::MeleeDd, true, 1000.0, 1000.0, 100.0, 0.0, &expiring_eff)];
        assert_eq!(
            decide_hot_party_support(2, HotPartyRole::Buffer, 0.0, 0.0, 500.0, 500.0, false, &exp_members, &[], &buffs, 10_000.0),
            Some(HotPartySupportAction::Buff {
                target_id: 1,
                skill_idx: 0,
                is_party: false,
            })
        );

        // Negative control: MP below 35% reserve blocks non-urgent buffing.
        let empty: [SupportEffectEntry; 0] = [];
        let needs_members = [mk_member(1, true, true, HotPartyRole::MeleeDd, true, 1000.0, 1000.0, 100.0, 0.0, &empty)];
        assert_eq!(
            decide_hot_party_support(2, HotPartyRole::Buffer, 0.0, 0.0, 100.0, 500.0, false, &needs_members, &[], &buffs, 10_000.0),
            None
        );

        // Negative control: physical-only buff (might) is skipped for pure mage targets.
        let mage_members = [mk_member(1, true, true, HotPartyRole::Mage, true, 1000.0, 1000.0, 100.0, 0.0, &empty)];
        assert_eq!(
            decide_hot_party_support(2, HotPartyRole::Buffer, 0.0, 0.0, 500.0, 500.0, false, &mage_members, &[], &buffs, 10_000.0),
            None
        );
    }

    #[test]
    fn dance_and_song_cast_once_for_party_and_do_not_spam_when_active() {
        let dances = [mk_buff(271, 1, "dance_of_warrior", 120_000.0, true, true, 60.0)];
        let empty: [SupportEffectEntry; 0] = [];
        let active_dance = [mk_effect(271, "dance_of_warrior", 1, 90_000.0)];

        let members_need = [
            mk_member(1, true, true, HotPartyRole::MeleeDd, true, 1000.0, 1000.0, 100.0, 0.0, &empty),
            mk_member(2, false, false, HotPartyRole::DancerSinger, true, 1000.0, 1000.0, 0.0, 0.0, &empty),
        ];
        assert_eq!(
            decide_hot_party_support(2, HotPartyRole::DancerSinger, 0.0, 0.0, 500.0, 500.0, false, &members_need, &[], &dances, 10_000.0),
            Some(HotPartySupportAction::Buff {
                target_id: 2,
                skill_idx: 0,
                is_party: true,
            })
        );

        // Remaining = 80s > 25% of 120s (30s) -> must NOT re-dance.
        let members_have = [
            mk_member(1, true, true, HotPartyRole::MeleeDd, true, 1000.0, 1000.0, 100.0, 0.0, &active_dance),
            mk_member(2, false, false, HotPartyRole::DancerSinger, true, 1000.0, 1000.0, 0.0, 0.0, &active_dance),
        ];
        assert_eq!(
            decide_hot_party_support(2, HotPartyRole::DancerSinger, 0.0, 0.0, 500.0, 500.0, false, &members_have, &[], &dances, 10_000.0),
            None
        );

        // Refresh window: remaining = 20s <= 30s -> re-dances.
        let expiring = [mk_effect(271, "dance_of_warrior", 1, 30_000.0)];
        let members_exp = [
            mk_member(1, true, true, HotPartyRole::MeleeDd, true, 1000.0, 1000.0, 100.0, 0.0, &expiring),
            mk_member(2, false, false, HotPartyRole::DancerSinger, true, 1000.0, 1000.0, 0.0, 0.0, &expiring),
        ];
        assert_eq!(
            decide_hot_party_support(2, HotPartyRole::DancerSinger, 0.0, 0.0, 500.0, 500.0, false, &members_exp, &[], &dances, 10_000.0),
            Some(HotPartySupportAction::Buff {
                target_id: 2,
                skill_idx: 0,
                is_party: true,
            })
        );
    }

    #[test]
    fn class_role_classification_covers_core_c4_archetypes() {
        assert_eq!(classify_hot_party_role(16), HotPartyRole::Healer);
        assert_eq!(classify_hot_party_role(30), HotPartyRole::Healer);
        assert_eq!(classify_hot_party_role(43), HotPartyRole::Healer);
        assert_eq!(classify_hot_party_role(17), HotPartyRole::Buffer);
        assert_eq!(classify_hot_party_role(52), HotPartyRole::Buffer);
        assert_eq!(classify_hot_party_role(21), HotPartyRole::DancerSinger);
        assert_eq!(classify_hot_party_role(34), HotPartyRole::DancerSinger);
        assert_eq!(classify_hot_party_role(5), HotPartyRole::Tank);
        assert_eq!(classify_hot_party_role(12), HotPartyRole::Mage);
        assert_eq!(classify_hot_party_role(8), HotPartyRole::MeleeDd);
    }
}
