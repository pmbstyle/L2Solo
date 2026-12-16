//! Hot-world abnormal effects & buff lifecycle: stack displacement, slot limits,
//! tick-clock expiration, stat recompute, `AbnormalStatusUpdate`, and DB persistence.

use std::collections::HashSet;
use std::time::{SystemTime, UNIX_EPOCH};

use l2_c4_protocol::game_responses::encode_short_buff_status_update;
use l2_c4_protocol::social_responses::encode_abnormal_status_update;
use l2_hot_world_core::FLAG_MOVING;
use l2_hot_combat_core::{
    abnormal_mask_for_key, check_effect_displacement, limit_packet_effects, ordered_effect_indices,
    resolve_effect_stack_order, select_slot_evictions, EffectKind, EffectStackMeta,
    EffectStatModifiers, SELF_PACKET_LIMIT,
};
use l2_quest_core::json::JsonValue as OutJson;
use l2_skills_core::skill_rules::{resolve_rule, SkillSemantic, StatValue};

use crate::json::{parse_json, JsonValue};

use super::*;

const EXPAND_INVENTORY_SKILL_ID: i32 = 1372;
const HP_REGEN_SKILL_IDS: [u32; 3] = [1044, 2139, 4326];

/// Gear requirements of one active-effect conditional stat block, kept owned so
/// blocks restored from the saved effects JSON can round-trip unchanged.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct EffectConditionalRequires {
    pub armor_kind: Option<String>,
    pub armor_kinds: Vec<String>,
    pub excluded_armor_kinds: Vec<String>,
}

/// One active-effect conditional stat block (JS `EffectStats` / `C4SkillEffects`
/// `conditionalStats` entry): applies while its HP/posture condition and gear
/// requirement hold, e.g. 292 Totem Spirit: Bison at <= 60% HP.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct EffectConditionalStat {
    pub condition: l2_skills_core::skill_rules::CondStatConditionDef,
    pub requires: Option<EffectConditionalRequires>,
    pub stats: Vec<(String, f64)>,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct ActiveEffect {
    pub key: String,
    pub id: u32,
    pub level: i32,
    pub name: String,
    pub kind: EffectKind,
    pub category: String,
    pub stack_family: Option<String>,
    pub stack_order: f64,
    pub dispellable: bool,
    pub toggle: bool,
    pub stats: Vec<(String, f64)>,
    pub conditional_stats: Vec<EffectConditionalStat>,
    pub expires_at_ms: Option<u64>,
    pub sequence: u64,
}

impl ActiveEffect {
    fn as_stack_meta(&self) -> EffectStackMeta<'_> {
        EffectStackMeta {
            key: &self.key,
            id: self.id,
            level: self.level,
            kind: self.kind,
            toggle: self.toggle,
            stack_family: self.stack_family.as_deref(),
            stack_order: self.stack_order,
            sequence: self.sequence,
        }
    }

    pub(super) fn has_stats(&self) -> bool {
        !self.stats.is_empty() || self.conditional_stats.iter().any(|entry| !entry.stats.is_empty())
    }
}

#[inline]
fn unix_now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Removes expired effects from `effects` at `now_ms`, returning those removed.
pub(super) fn prune_expired(effects: &mut Vec<ActiveEffect>, now_ms: u64) -> Vec<ActiveEffect> {
    let mut removed = Vec::new();
    let mut i = 0;
    while i < effects.len() {
        if effects[i].expires_at_ms.is_some_and(|exp| exp <= now_ms) {
            removed.push(effects.swap_remove(i));
        } else {
            i += 1;
        }
    }
    removed
}

/// Applies `incoming` to `effects` using C4 `CancelLesserEffect` and slot-cap rules.
///
/// Returns `None` if a stronger existing effect blocks `incoming`; otherwise returns
/// `Some(removed)` with any displaced or slot-evicted effects.
pub(super) fn apply_to_store(
    effects: &mut Vec<ActiveEffect>,
    next_seq: &mut u64,
    mut incoming: ActiveEffect,
    now_ms: u64,
) -> Option<Vec<ActiveEffect>> {
    let mut removed = prune_expired(effects, now_ms);

    let metas: Vec<EffectStackMeta<'_>> = effects.iter().map(ActiveEffect::as_stack_meta).collect();
    let incoming_meta = incoming.as_stack_meta();
    let displaced_indices = check_effect_displacement(&metas, &incoming_meta)?;

    if !displaced_indices.is_empty() {
        let mut sorted = displaced_indices;
        sorted.sort_unstable();
        sorted.dedup();
        for idx in sorted.into_iter().rev() {
            removed.push(effects.remove(idx));
        }
    }

    if incoming.sequence == 0 {
        *next_seq = next_seq.saturating_add(1);
        incoming.sequence = *next_seq;
    } else {
        *next_seq = (*next_seq).max(incoming.sequence);
    }
    effects.push(incoming);

    let after_metas: Vec<EffectStackMeta<'_>> =
        effects.iter().map(ActiveEffect::as_stack_meta).collect();
    let evictions = select_slot_evictions(&after_metas);
    if !evictions.is_empty() {
        let mut sorted = evictions;
        sorted.sort_unstable();
        sorted.dedup();
        for idx in sorted.into_iter().rev() {
            removed.push(effects.remove(idx));
        }
    }

    Some(removed)
}

/// Builds an [`ActiveEffect`] from a skill's resolved [`SkillSemantic`].
pub(super) fn build_effect_from_semantic(
    skill_id: u32,
    level: i32,
    name: &str,
    duration_ms: u64,
    semantic: &SkillSemantic,
    now_ms: u64,
) -> Option<ActiveEffect> {
    if duration_ms == 0 {
        return None;
    }
    let key = semantic.effect.as_deref()?.trim();
    if key.is_empty() {
        return None;
    }
    let kind = match semantic.effect_type.as_deref() {
        Some("debuff") => EffectKind::Debuff,
        Some("item_passive") => EffectKind::ItemPassive,
        _ => EffectKind::Buff,
    };
    let mut stats = Vec::new();
    for (k, v) in &semantic.stats {
        if let StatValue::Num(n) = v {
            if n.is_finite() {
                stats.push((k.clone(), *n));
            }
        }
    }
    let conditional_stats = semantic
        .conditional_stats
        .iter()
        .filter_map(|entry| {
            let stats: Vec<(String, f64)> = entry
                .stats
                .iter()
                .filter_map(|(key, value)| match value {
                    StatValue::Num(n) if n.is_finite() => Some((key.clone(), *n)),
                    _ => None,
                })
                .collect();
            if stats.is_empty() {
                return None;
            }
            Some(EffectConditionalStat {
                condition: entry.condition,
                requires: entry.requires.map(|req| EffectConditionalRequires {
                    armor_kind: req.armor_kind.map(str::to_string),
                    armor_kinds: req.armor_kinds.iter().map(|kind| (*kind).to_string()).collect(),
                    excluded_armor_kinds: req
                        .excluded_armor_kinds
                        .iter()
                        .map(|kind| (*kind).to_string())
                        .collect(),
                }),
                stats,
            })
        })
        .collect();
    let stack_family = semantic.stack_family.clone().or_else(|| {
        HP_REGEN_SKILL_IDS
            .contains(&skill_id)
            .then(|| "HP_REGEN_UP".to_string())
    });
    let stats_refs: Vec<(&str, f64)> = stats.iter().map(|(k, v)| (k.as_str(), *v)).collect();
    let stack_order = resolve_effect_stack_order(
        semantic.stack_order,
        stack_family.as_deref(),
        &stats_refs,
        level,
    );
    let category = semantic
        .effect_trait
        .as_deref()
        .unwrap_or(semantic.trait_name.as_str());
    let category = if category.is_empty() { key } else { category };

    Some(ActiveEffect {
        key: key.to_string(),
        id: skill_id,
        level: level.max(1),
        name: if name.is_empty() {
            key.to_string()
        } else {
            name.to_string()
        },
        kind,
        category: category.to_string(),
        stack_family,
        stack_order,
        dispellable: semantic.dispellable.unwrap_or(true),
        toggle: semantic.operate_type.as_deref() == Some("toggle"),
        stats,
        conditional_stats,
        expires_at_ms: Some(now_ms.saturating_add(duration_ms)),
        sequence: 0,
    })
}

/// Computes accumulated [`EffectStatModifiers`] across all non-expired effects.
pub(super) fn compute_modifiers(effects: &[ActiveEffect], now_ms: u64) -> EffectStatModifiers {
    let mut mods = EffectStatModifiers::default();
    for eff in effects {
        if eff.expires_at_ms.is_some_and(|exp| exp <= now_ms) {
            continue;
        }
        for (k, v) in &eff.stats {
            mods.apply_stat(k, *v);
        }
    }
    mods
}

/// Computes the C4 abnormal-effect visual bitmask for `CharInfo`/`UserInfo`/`NpcInfo`.
pub(super) fn compute_abnormal_mask(effects: &[ActiveEffect], now_ms: u64) -> u32 {
    let mut mask = 0u32;
    for eff in effects {
        if eff.kind != EffectKind::Debuff {
            continue;
        }
        if eff.expires_at_ms.is_some_and(|exp| exp <= now_ms) {
            continue;
        }
        mask |= abnormal_mask_for_key(&eff.key) | abnormal_mask_for_key(&eff.category);
    }
    mask
}

/// Returns earliest expiration timestamp in `effects`, if any.
pub(super) fn next_expiry_ms(effects: &[ActiveEffect]) -> Option<u64> {
    effects.iter().filter_map(|e| e.expires_at_ms).min()
}

/// Builds `(skill_id, level, duration_sec)` triples matching `EffectStore.packetEffects`.
pub(super) fn collect_packet_effect_triples(
    effects: &[ActiveEffect],
    now_ms: u64,
    include_short_buffs: bool,
    limit: usize,
) -> Vec<i32> {
    let active: Vec<&ActiveEffect> = effects
        .iter()
        .filter(|e| e.kind != EffectKind::ItemPassive)
        .filter(|e| e.expires_at_ms.is_none_or(|exp| exp > now_ms))
        .filter(|e| include_short_buffs || e.stack_family.as_deref() != Some("life_force_orc"))
        .collect();
    if active.is_empty() {
        return Vec::new();
    }
    let metas: Vec<EffectStackMeta<'_>> = active.iter().map(|e| e.as_stack_meta()).collect();
    let order = ordered_effect_indices(&metas);
    let mut triples = Vec::with_capacity(order.len());
    for idx in order {
        let eff = active[idx];
        let dur_sec = match eff.expires_at_ms {
            None if eff.toggle => i32::MAX,
            None => 0,
            Some(exp) => ((exp.saturating_sub(now_ms) as f64) / 1000.0).round() as i32,
        };
        if dur_sec > 0 {
            triples.push([eff.id as i32, eff.level, dur_sec]);
        }
    }
    let limited = limit_packet_effects(&triples, limit);
    let mut flat = Vec::with_capacity(limited.len() * 3);
    for t in limited {
        flat.extend_from_slice(&t);
    }
    flat
}

pub(super) fn build_abnormal_status_update_packet(effects: &[ActiveEffect], now_ms: u64) -> Vec<u8> {
    let entries = collect_packet_effect_triples(effects, now_ms, false, SELF_PACKET_LIMIT);
    encode_abnormal_status_update(&entries)
}

pub(super) fn build_short_buff_status_update_packet(
    effects: &[ActiveEffect],
    now_ms: u64,
) -> Vec<u8> {
    let active: Vec<&ActiveEffect> = effects
        .iter()
        .filter(|e| e.kind != EffectKind::Debuff)
        .filter(|e| e.stack_family.as_deref() == Some("life_force_orc"))
        .filter(|e| e.expires_at_ms.is_none_or(|exp| exp > now_ms))
        .collect();
    if active.is_empty() {
        return encode_short_buff_status_update(0, 0, 0);
    }
    let metas: Vec<EffectStackMeta<'_>> = active.iter().map(|e| e.as_stack_meta()).collect();
    let order = ordered_effect_indices(&metas);
    if let Some(&idx) = order.first() {
        let eff = active[idx];
        let rem_sec = eff
            .expires_at_ms
            .map(|exp| ((exp.saturating_sub(now_ms) as f64) / 1000.0).round() as i32)
            .unwrap_or(0)
            .max(0);
        return encode_short_buff_status_update(eff.id as i32, eff.level, rem_sec);
    }
    encode_short_buff_status_update(0, 0, 0)
}

/// JS-compatible `conditionalStats` array for one active effect
/// (`EffectStore.normalize` shape: `{condition, requires, stats}`).
fn conditional_stats_to_json(eff: &ActiveEffect) -> OutJson {
    OutJson::Array(
        eff.conditional_stats
            .iter()
            .map(|entry| {
                let mut cond = Vec::new();
                if let Some(v) = entry.condition.actor_hp_percent_at_most {
                    cond.push(("actorHpPercentAtMost".to_string(), OutJson::Number(v)));
                }
                if let Some(v) = entry.condition.moving {
                    cond.push(("moving".to_string(), OutJson::Bool(v)));
                }
                if let Some(v) = entry.condition.seated {
                    cond.push(("seated".to_string(), OutJson::Bool(v)));
                }
                if let Some(v) = entry.condition.walking {
                    cond.push(("walking".to_string(), OutJson::Bool(v)));
                }
                let requires = match &entry.requires {
                    Some(req) => {
                        let mut fields = Vec::new();
                        if let Some(kind) = &req.armor_kind {
                            fields.push(("armorKind".to_string(), OutJson::String(kind.clone())));
                        }
                        if !req.armor_kinds.is_empty() {
                            fields.push((
                                "armorKinds".to_string(),
                                OutJson::Array(
                                    req.armor_kinds
                                        .iter()
                                        .map(|kind| OutJson::String(kind.clone()))
                                        .collect(),
                                ),
                            ));
                        }
                        if !req.excluded_armor_kinds.is_empty() {
                            fields.push((
                                "excludedArmorKinds".to_string(),
                                OutJson::Array(
                                    req.excluded_armor_kinds
                                        .iter()
                                        .map(|kind| OutJson::String(kind.clone()))
                                        .collect(),
                                ),
                            ));
                        }
                        OutJson::Object(fields)
                    }
                    None => OutJson::Null,
                };
                let stats = OutJson::Object(
                    entry
                        .stats
                        .iter()
                        .map(|(k, v)| (k.clone(), OutJson::Number(*v)))
                        .collect(),
                );
                OutJson::Object(vec![
                    ("condition".to_string(), OutJson::Object(cond)),
                    ("requires".to_string(), requires),
                    ("stats".to_string(), stats),
                ])
            })
            .collect(),
    )
}

/// Parses one saved effect's `conditionalStats` array back into conditional
/// stat blocks (missing/invalid entries are ignored, older rows stay valid).
fn parse_conditional_stats(
    obj: &std::collections::BTreeMap<String, JsonValue>,
) -> Vec<EffectConditionalStat> {
    let Some(entries) = obj.get("conditionalStats").and_then(JsonValue::as_array) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries {
        let Some(entry_obj) = entry.as_object() else {
            continue;
        };
        let Some(cond_obj) = entry_obj.get("condition").and_then(JsonValue::as_object) else {
            continue;
        };
        let condition = l2_skills_core::skill_rules::CondStatConditionDef {
            actor_hp_percent_at_most: cond_obj
                .get("actorHpPercentAtMost")
                .and_then(JsonValue::as_f64),
            moving: cond_obj.get("moving").and_then(JsonValue::as_bool),
            seated: cond_obj.get("seated").and_then(JsonValue::as_bool),
            walking: cond_obj.get("walking").and_then(JsonValue::as_bool),
        };
        let requires = entry_obj
            .get("requires")
            .and_then(JsonValue::as_object)
            .map(|req| EffectConditionalRequires {
                armor_kind: req
                    .get("armorKind")
                    .and_then(JsonValue::as_str)
                    .map(str::to_string),
                armor_kinds: req
                    .get("armorKinds")
                    .and_then(JsonValue::as_array)
                    .map(|items| {
                        items
                            .iter()
                            .filter_map(JsonValue::as_str)
                            .map(str::to_string)
                            .collect()
                    })
                    .unwrap_or_default(),
                excluded_armor_kinds: req
                    .get("excludedArmorKinds")
                    .and_then(JsonValue::as_array)
                    .map(|items| {
                        items
                            .iter()
                            .filter_map(JsonValue::as_str)
                            .map(str::to_string)
                            .collect()
                    })
                    .unwrap_or_default(),
            });
        let mut stats = Vec::new();
        if let Some(stats_map) = entry_obj.get("stats").and_then(JsonValue::as_object) {
            for (k, v) in stats_map {
                if let Some(n) = v.as_f64() {
                    stats.push((k.clone(), n));
                }
            }
        }
        if stats.is_empty() {
            continue;
        }
        out.push(EffectConditionalStat {
            condition,
            requires,
            stats,
        });
    }
    out
}

/// Serializes active non-debuff, non-toggle buffs into JS-compatible `characters.effects` JSON.
pub(super) fn serialize_effects_json(effects: &[ActiveEffect], now_ms: u64) -> String {
    let unix_ms = unix_now_ms();
    let mut rows = Vec::new();
    for eff in effects {
        if eff.kind == EffectKind::Debuff || eff.toggle {
            continue;
        }
        let Some(exp) = eff.expires_at_ms else {
            continue;
        };
        if exp <= now_ms {
            continue;
        }
        let abs_expires_at = unix_ms.saturating_add(exp.saturating_sub(now_ms));
        let stats_obj = OutJson::Object(
            eff.stats
                .iter()
                .map(|(k, v)| (k.clone(), OutJson::Number(*v)))
                .collect(),
        );
        let mut fields = vec![
            ("key".to_string(), OutJson::String(eff.key.clone())),
            ("id".to_string(), OutJson::Number(f64::from(eff.id))),
            ("level".to_string(), OutJson::Number(f64::from(eff.level))),
            ("type".to_string(), OutJson::String("buff".to_string())),
            ("name".to_string(), OutJson::String(eff.name.clone())),
            (
                "category".to_string(),
                OutJson::String(eff.category.clone()),
            ),
            (
                "stackFamily".to_string(),
                eff.stack_family
                    .as_ref()
                    .map(|s| OutJson::String(s.clone()))
                    .unwrap_or(OutJson::Null),
            ),
            ("stackOrder".to_string(), OutJson::Number(eff.stack_order)),
            ("dispellable".to_string(), OutJson::Bool(eff.dispellable)),
            ("toggle".to_string(), OutJson::Bool(false)),
            ("stats".to_string(), stats_obj),
            (
                "conditionalStats".to_string(),
                conditional_stats_to_json(eff),
            ),
            (
                "expiresAt".to_string(),
                OutJson::Number(abs_expires_at as f64),
            ),
            ("sequence".to_string(), OutJson::Number(eff.sequence as f64)),
        ];
        fields.shrink_to_fit();
        rows.push(OutJson::Object(fields));
    }
    OutJson::Array(rows).to_json_string()
}

/// Restores non-expired active buffs from `characters.effects` JSON (`CharacterStatus.restoreEffects`).
pub(super) fn restore_effects_from_json(
    raw_json: &str,
    now_ms: u64,
    next_seq: &mut u64,
) -> Vec<ActiveEffect> {
    let trimmed = raw_json.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let Ok(JsonValue::Array(items)) = parse_json(trimmed) else {
        return Vec::new();
    };
    let unix_ms = unix_now_ms();
    let mut restored = Vec::new();
    for entry in items {
        let Some(obj) = entry.as_object() else {
            continue;
        };
        let eff_type = obj.get("type").and_then(JsonValue::as_str).unwrap_or("buff");
        let toggle = obj
            .get("toggle")
            .and_then(JsonValue::as_bool)
            .unwrap_or(false);
        if eff_type == "debuff" || toggle {
            continue;
        }
        let key = obj
            .get("key")
            .and_then(JsonValue::as_str)
            .unwrap_or("")
            .trim();
        let id = obj.get("id").and_then(JsonValue::as_u32).unwrap_or(0);
        let abs_exp = obj
            .get("expiresAt")
            .and_then(JsonValue::as_f64)
            .unwrap_or(0.0);
        if key.is_empty() || id == 0 || !abs_exp.is_finite() || abs_exp <= (unix_ms as f64) {
            continue;
        }
        let remaining_ms = (abs_exp - (unix_ms as f64)).max(1.0).round() as u64;
        let level = obj.get("level").and_then(JsonValue::as_i64).unwrap_or(1) as i32;
        let name = obj
            .get("name")
            .and_then(JsonValue::as_str)
            .unwrap_or(key)
            .to_string();
        let category = obj
            .get("category")
            .and_then(JsonValue::as_str)
            .unwrap_or(key)
            .to_string();
        let stack_family = obj
            .get("stackFamily")
            .and_then(JsonValue::as_str)
            .map(str::to_string);
        let dispellable = obj
            .get("dispellable")
            .and_then(JsonValue::as_bool)
            .unwrap_or(true);
        let mut stats = Vec::new();
        if let Some(stats_map) = obj.get("stats").and_then(JsonValue::as_object) {
            for (k, v) in stats_map {
                if let Some(n) = v.as_f64() {
                    stats.push((k.clone(), n));
                }
            }
        }
        let conditional_stats = parse_conditional_stats(obj);
        let stats_refs: Vec<(&str, f64)> = stats.iter().map(|(k, v)| (k.as_str(), *v)).collect();
        let stack_order = resolve_effect_stack_order(
            obj.get("stackOrder").and_then(JsonValue::as_f64),
            stack_family.as_deref(),
            &stats_refs,
            level,
        );
        let seq = obj
            .get("sequence")
            .and_then(JsonValue::as_f64)
            .filter(|v| v.is_finite() && *v > 0.0)
            .map(|v| v as u64)
            .unwrap_or(0);

        let effect = ActiveEffect {
            key: key.to_string(),
            id,
            level: level.max(1),
            name,
            kind: EffectKind::Buff,
            category,
            stack_family,
            stack_order,
            dispellable,
            toggle: false,
            stats,
            conditional_stats,
            expires_at_ms: Some(now_ms.saturating_add(remaining_ms)),
            sequence: seq,
        };
        let _ = apply_to_store(&mut restored, next_seq, effect, now_ms);
    }
    restored
}

/// Recomputes `PlayerActorView` and live `hot_world` caps, then emits `StatusUpdate`,
/// `AbnormalStatusUpdate`, `ShortBuffStatusUpdate`, `UserInfo`, and `CharInfo` to viewers.
pub(super) fn refresh_player_after_effect_change(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    now_ms: u64,
    recompute_stats: bool,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((
        char_id,
        prev_head,
        prev_store_type,
        prev_seated,
        prev_walking,
        expand_inv_level,
        neighbors,
        mods,
        abnormal_mask,
        pvp_flag,
        abnormal_pkt,
        short_buff_pkt,
        effects,
    )) = state.sessions.get(&conn_id).and_then(|s| {
        let a = s.actor.as_ref()?;
        let expand_inv = s
            .known_skills
            .get(&EXPAND_INVENTORY_SKILL_ID)
            .map_or(0, |&(lv, _)| lv);
        let mods = compute_modifiers(&s.effects, now_ms);
        let mask = compute_abnormal_mask(&s.effects, now_ms);
        let abn = build_abnormal_status_update_packet(&s.effects, now_ms);
        let sb = build_short_buff_status_update_packet(&s.effects, now_ms);
        let pvp_flag = i32::from(now_ms < s.pvp_flag_until_ms);
        Some((
            a.char_id,
            a.head,
            a.private_store_type,
            a.seated,
            s.walking,
            expand_inv,
            s.known_actors.iter().copied().collect::<Vec<_>>(),
            mods,
            mask,
            pvp_flag,
            abn,
            sb,
            s.effects.clone(),
        ))
    })
    else {
        return;
    };

    let entity_id = char_id as u32;
    let mut status_vitals_pkt: Option<Vec<u8>> = None;
    let mut user_info_pkt: Option<Vec<u8>> = None;
    let mut etc_grades: Option<(i32, i32)> = None;

    if recompute_stats {
        let mut ch_opt = store
            .lock()
            .ok()
            .and_then(|st| st.character_by_id(char_id));
        if let Some(ref mut ch) = ch_opt {
            ch.head = prev_head;
            if let Some(snap) = state.hot_world.get_entity(entity_id) {
                ch.loc_x = f64_to_i32(f64::from(snap.x));
                ch.loc_y = f64_to_i32(f64::from(snap.y));
                ch.loc_z = f64_to_i32(f64::from(snap.z));
                ch.hp = f64::from(snap.hp);
                ch.mp = f64::from(snap.mp);
                ch.cp = f64::from(snap.cp);
            }
            let moving = state
                .hot_world
                .get_entity(entity_id)
                .is_some_and(|snap| (snap.flags & FLAG_MOVING) != 0);
            let siege_relation = state
                .hot_world
                .get_entity(entity_id)
                .map(|snap| {
                    super::siege::relation_bits(
                        state,
                        ch.clan_id,
                        f64::from(snap.x),
                        f64::from(snap.y),
                        f64::from(snap.z),
                        None,
                    )
                })
                .unwrap_or(0);
            let ctx = PlayerStatContext {
                expand_inventory_level: expand_inv_level,
                use_computed_stats: true,
                private_store_type: prev_store_type,
                seated: prev_seated,
                walking: prev_walking,
                moving,
                mods: &mods,
                abnormal_mask,
                effects: &effects,
                now_ms,
                pvp_flag,
                siege_relation,
            };
            let (ui_pkt, view, max_hp, max_mp, max_cp) =
                build_user_info_and_view_with_context(ch, world_data, &ctx);
            if let Some(snap) = state.hot_world.get_entity(entity_id) {
                let is_alive = (snap.flags & FLAG_ALIVE) != 0;
                let clamped_hp = if is_alive {
                    f64::from(snap.hp).min(max_hp)
                } else {
                    0.0
                };
                let clamped_mp = f64::from(snap.mp).min(max_mp);
                let clamped_cp = f64::from(snap.cp).min(max_cp);
                let _ = state.hot_world.set_vitals(
                    entity_id,
                    clamped_hp as f32,
                    max_hp as f32,
                    clamped_mp as f32,
                    max_mp as f32,
                    clamped_cp as f32,
                    max_cp as f32,
                );
                let _ = state.hot_world.set_regen(
                    entity_id,
                    view.hp_regen_per_s as f32,
                    view.mp_regen_per_s as f32,
                    view.cp_regen_per_s as f32,
                );
                if (snap.flags & FLAG_MOVING) != 0 {
                    let _ = state.hot_world.set_destination(
                        entity_id,
                        snap.dest_x,
                        snap.dest_y,
                        snap.dest_z,
                        if prev_walking {
                            view.walk_speed
                        } else {
                            view.run_speed
                        } as f32,
                    );
                }
                status_vitals_pkt = Some(build_vitals_status_update(
                    entity_id as i32,
                    clamped_hp,
                    max_hp,
                    clamped_mp,
                    max_mp,
                    clamped_cp,
                    max_cp,
                ));
            }
            let weight_penalty = view.weight_penalty;
            if let Some(s) = state.sessions.get_mut(&conn_id) {
                s.actor = Some(view);
            }
            etc_grades = Some((
                super::stat_sources::expertise_penalty_grade(world_data, ch),
                weight_penalty,
            ));
            user_info_pkt = Some(ui_pkt);
        }
    } else if let Some(s) = state.sessions.get_mut(&conn_id) {
        if let Some(actor) = s.actor.as_mut() {
            actor.abnormal_mask = abnormal_mask;
        }
    }

    if let Some((expertise, weight_penalty)) = etc_grades {
        sync_etc_status_grades(state, conn_id, expertise, weight_penalty, outbound);
    }
    if let Some(vitals) = status_vitals_pkt {
        queue_send(&mut state.sessions, conn_id, &vitals, outbound);
    }
    queue_send(&mut state.sessions, conn_id, &abnormal_pkt, outbound);
    queue_send(&mut state.sessions, conn_id, &short_buff_pkt, outbound);
    if let Some(ui) = user_info_pkt {
        queue_send(&mut state.sessions, conn_id, &ui, outbound);
    }

    if let Some((_, char_info_pkt)) = live_char_info_for_session(state, conn_id) {
        for other_id in neighbors {
            if let Some(&other_conn) = state.char_to_conn.get(&other_id) {
                queue_send(&mut state.sessions, other_conn, &char_info_pkt, outbound);
            }
        }
    }
}

/// Applies a skill's abnormal effect to `target_id` (player or NPC/summon).
#[allow(clippy::too_many_arguments)]
pub(super) fn apply_skill_effect_to_target(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    caster_id: u32,
    target_id: u32,
    skill_id: u32,
    skill_level: i32,
    now_ms: u64,
    show_monster_level: bool,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let Some(def) = world_data.skill_def(skill_id) else {
        return false;
    };
    let Some(level_def) = def.resolve_level_def(skill_level) else {
        return false;
    };
    let semantic = resolve_rule(
        skill_id as i32,
        level_def.level,
        &def.name,
        level_def.power,
        f64::from(def.buff),
        def.spell,
        f64::from(def.distance),
    );
    let duration_ms = semantic
        .duration_ms
        .unwrap_or(f64::from(def.buff))
        .round()
        .max(0.0) as u64;
    let Some(effect) = build_effect_from_semantic(
        skill_id,
        level_def.level,
        &def.name,
        duration_ms,
        &semantic,
        now_ms,
    ) else {
        return false;
    };
    let new_has_stats = effect.has_stats();

    if let Some(&target_conn) = state.char_to_conn.get(&i64::from(target_id)) {
        let mut next_seq = state.npc_world.next_effect_seq;
        let removed_opt = state
            .sessions
            .get_mut(&target_conn)
            .and_then(|s| apply_to_store(&mut s.effects, &mut next_seq, effect, now_ms));
        state.npc_world.next_effect_seq = next_seq;
        let Some(removed) = removed_opt else {
            return false;
        };
        if let Some(s) = state.sessions.get_mut(&target_conn) {
            s.next_effect_expiry_ms = next_expiry_ms(&s.effects);
        }
        let recompute = new_has_stats || removed.iter().any(ActiveEffect::has_stats);
        refresh_player_after_effect_change(
            world_data,
            store,
            state,
            target_conn,
            now_ms,
            recompute,
            outbound,
        );
        return true;
    }

    if state.npc_world.npcs.get(&target_id).is_some_and(|n| !n.dead) {
        let mut next_seq = state.npc_world.next_effect_seq;
        let entry = state.npc_world.npc_effects.entry(target_id).or_default();
        let applied = apply_to_store(entry, &mut next_seq, effect, now_ms);
        state.npc_world.next_effect_seq = next_seq;
        if applied.is_none() {
            return false;
        }
        let next_exp = next_expiry_ms(entry);
        state.npc_world.schedule_effect_expiry(target_id, next_exp);
        if let (Some(npc), Some(snap)) = (
            state.npc_world.npcs.get(&target_id),
            state.hot_world.get_entity(target_id),
        ) {
            let effs = state
                .npc_world
                .npc_effects
                .get(&target_id)
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            let npc_pkt =
                build_npc_info_packet_with_effects(npc, &snap, show_monster_level, effs, now_ms);
            broadcast_to_npc_viewers(state, target_id, Some(caster_id), &npc_pkt, outbound);
            if state.npc_world.summons.contains_key(&target_id) {
                super::summon::send_summon_status_to_owner(state, target_id, now_ms, outbound);
            }
        }
        return true;
    }

    false
}

#[cfg(test)]
pub(super) fn clear_player_effects_on_death(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let had_any = state.sessions.get_mut(&conn_id).is_some_and(|s| {
        if s.effects.is_empty() {
            false
        } else {
            s.effects.clear();
            s.next_effect_expiry_ms = None;
            true
        }
    });
    if had_any {
        refresh_player_after_effect_change(
            world_data, store, state, conn_id, now_ms, true, outbound,
        );
    }
}

/// Processes due effect expirations and pending death-effect stat recomputes on the tick clock.
pub(super) fn tick_effects(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    now_ms: u64,
    show_monster_level: bool,
    outbound: &mut Vec<OutboundCmd>,
) {
    let mut refresh_conns: Vec<(u64, bool)> = Vec::new();
    for (&conn_id, session) in &mut state.sessions {
        if session.phase != ConnPhase::InWorld {
            continue;
        }
        if session.pending_death_effect_recompute {
            session.pending_death_effect_recompute = false;
            refresh_conns.push((conn_id, true));
            continue;
        }
        let Some(due_ms) = session.next_effect_expiry_ms else {
            continue;
        };
        if now_ms < due_ms {
            continue;
        }
        let removed = prune_expired(&mut session.effects, now_ms);
        session.next_effect_expiry_ms = next_expiry_ms(&session.effects);
        if !removed.is_empty() {
            let recompute = removed.iter().any(ActiveEffect::has_stats);
            refresh_conns.push((conn_id, recompute));
        }
    }

    for (conn_id, recompute) in refresh_conns {
        refresh_player_after_effect_change(
            world_data, store, state, conn_id, now_ms, recompute, outbound,
        );
    }

    let mut expired_npcs: Vec<u32> = Vec::new();
    let mut seen_npcs: HashSet<u32> = HashSet::new();
    while let Some(top) = state.npc_world.pending_effect_expiries.peek() {
        if top.0.at_ms > now_ms {
            break;
        }
        let npc_id = state.npc_world.pending_effect_expiries.pop().unwrap().0.npc_id;
        if !seen_npcs.insert(npc_id) {
            continue;
        }
        let Some(npc) = state.npc_world.npcs.get(&npc_id) else {
            state.npc_world.npc_effects.remove(&npc_id);
            continue;
        };
        if npc.dead {
            state.npc_world.npc_effects.remove(&npc_id);
            continue;
        }
        let mut next_ms = None;
        let mut any_removed = false;
        if let Some(effs) = state.npc_world.npc_effects.get_mut(&npc_id) {
            let removed = prune_expired(effs, now_ms);
            any_removed = !removed.is_empty();
            next_ms = next_expiry_ms(effs);
            if effs.is_empty() {
                state.npc_world.npc_effects.remove(&npc_id);
            }
        }
        state.npc_world.schedule_effect_expiry(npc_id, next_ms);
        if any_removed {
            expired_npcs.push(npc_id);
        }
    }

    for npc_id in expired_npcs {
        if let (Some(npc), Some(snap)) = (
            state.npc_world.npcs.get(&npc_id),
            state.hot_world.get_entity(npc_id),
        ) {
            let effs = state
                .npc_world
                .npc_effects
                .get(&npc_id)
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            let npc_pkt =
                build_npc_info_packet_with_effects(npc, &snap, show_monster_level, effs, now_ms);
            broadcast_to_npc_viewers(state, npc_id, None, &npc_pkt, outbound);
            if state.npc_world.summons.contains_key(&npc_id) {
                super::summon::send_summon_status_to_owner(state, npc_id, now_ms, outbound);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data_loader::{SkillDef, SkillLevelDef};
    use crate::persistence::{NewCharacterSpec, NewSkillSpec, WorldStore};
    use l2_c4_protocol::wire::PacketReader;
    use l2_hot_world_core::{EntitySpec, DEFAULT_SPATIAL_CELL_SIZE, FLAG_REAL_PLAYER};
    use std::time::{SystemTime, UNIX_EPOCH};

    fn buff_test_world() -> (LoadedWorldData, Arc<Mutex<WorldStore>>, WorldState, u32) {
        let mut world_data = LoadedWorldData::minimal_builtin();
        world_data.add_test_skill(SkillDef {
            self_id: 1040,
            name: "Shield".to_string(),
            passive: false,
            spell: true,
            distance: 400,
            hit_time: 4000,
            reuse: 6000,
            buff: 1_200_000,
            summon_total_life_time: 0,
            summon_time_lost_idle: 0,
            summon_time_lost_active: 0,
            summon_item_id_ot: 0,
            summon_item_consume_steps: 0,
            summon_is_cubic: false,
            levels: vec![1, 2, 3],
            level_defs: vec![
                SkillLevelDef { level: 1, power: 1.0, mp: 10.0, hp: 0.0, item_id: 0, item_count: 0, item_count_ot: 0, npc_id: 0, reuse: None },
                SkillLevelDef { level: 2, power: 1.0, mp: 23.0, hp: 0.0, item_id: 0, item_count: 0, item_count_ot: 0, npc_id: 0, reuse: None },
                SkillLevelDef { level: 3, power: 1.0, mp: 39.0, hp: 0.0, item_id: 0, item_count: 0, item_count_ot: 0, npc_id: 0, reuse: None },
            ],
        });
        world_data.add_test_skill(SkillDef {
            self_id: 1068,
            name: "Might".to_string(),
            passive: false,
            spell: true,
            distance: 400,
            hit_time: 4000,
            reuse: 6000,
            buff: 1_200_000,
            summon_total_life_time: 0,
            summon_time_lost_idle: 0,
            summon_time_lost_active: 0,
            summon_item_id_ot: 0,
            summon_item_consume_steps: 0,
            summon_is_cubic: false,
            levels: vec![1, 2, 3],
            level_defs: vec![
                SkillLevelDef { level: 1, power: 1.0, mp: 10.0, hp: 0.0, item_id: 0, item_count: 0, item_count_ot: 0, npc_id: 0, reuse: None },
                SkillLevelDef { level: 2, power: 1.0, mp: 20.0, hp: 0.0, item_id: 0, item_count: 0, item_count_ot: 0, npc_id: 0, reuse: None },
                SkillLevelDef { level: 3, power: 1.0, mp: 35.0, hp: 0.0, item_id: 0, item_count: 0, item_count_ot: 0, npc_id: 0, reuse: None },
            ],
        });

        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let db_path = std::env::temp_dir().join(format!(
            "l2_effects_unit_{}_{nanos}.sqlite",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&db_path);
        let (mut store, _) = WorldStore::open(&db_path).unwrap();
        let _ = std::fs::remove_file(&db_path);

        store.ensure_account("headless_3", "").unwrap();
        let ch = store
            .create_character(NewCharacterSpec {
                username: "headless_3".to_string(),
                name: "WireMystic3".to_string(),
                class_id: 10,
                race: 0,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 20,
                hp: 300.0,
                max_hp: 300.0,
                mp: 400.0,
                max_mp: 400.0,
                cp: 120.0,
                max_cp: 120.0,
                loc_x: -81392,
                loc_y: 243424,
                loc_z: -3720,
                starter_items: Vec::new(),
                starter_skills: vec![
                    NewSkillSpec { self_id: 1040, name: "Shield".to_string(), passive: false, level: 1 },
                    NewSkillSpec { self_id: 1068, name: "Might".to_string(), passive: false, level: 1 },
                ],
                starter_shortcuts: Vec::new(),
            })
            .unwrap();
        let player_id = ch.id as u32;
        let ch_rec = store.character_by_id(ch.id).unwrap();
        let (_, view, max_hp, max_mp, max_cp) = build_user_info_and_view_with_effects(
            &ch_rec,
            &world_data,
            0,
            true,
            0,
            false,
            &EffectStatModifiers::default(),
            0,
            false,
        );

        let mut hot_world = HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        let mut aoi_grid = SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        let npc_world = NpcWorld::new(7);
        hot_world
            .upsert_entity(EntitySpec {
                entity_id: player_id,
                flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
                hp: max_hp as f32,
                max_hp: max_hp as f32,
                mp: max_mp as f32,
                max_mp: max_mp as f32,
                cp: max_cp as f32,
                max_cp: max_cp as f32,
                hp_regen: 2.0,
                mp_regen: 1.0,
                cp_regen: 1.0,
                x: -81392.0,
                y: 243424.0,
                z: -3720.0,
                move_speed: view.run_speed as f32,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();
        aoi_grid.upsert(player_id, -81392.0, 243424.0);

        let mut session = ConnSession::new([0u8; 8]);
        session.phase = ConnPhase::InWorld;
        session.actor = Some(view);
        session.known_skills.insert(1040, (1, false));
        session.known_skills.insert(1068, (1, false));
        session.target_id = Some(player_id as i32);

        let mut sessions = HashMap::new();
        sessions.insert(1u64, session);
        let mut char_to_conn = HashMap::new();
        char_to_conn.insert(ch.id, 1u64);

        let wall_clock = WallClock::new();
        let start_ms = wall_clock.now_ms();
        let state = WorldState {
            sim: WorldSim::default(),
            sessions,
            char_to_conn,
            hot_world,
            aoi_grid,
            npc_world,
            ground_items: GroundItemWorld::new(),
            clock: MultiRateClock::new(start_ms),
            wall_clock,
            tick_count: 0,
            last_committed_pos: HashMap::new(),
            last_checkpoint_ms: start_ms,
            closing: false,
            scratch_combat_conns: Vec::new(),
            aoi_online_scratch: Vec::new(),
            aoi_scratch_ids: Vec::new(),
            aoi_desired_actors: HashSet::new(),
            aoi_desired_npcs: HashSet::new(),
            aoi_desired_ground_items: HashSet::new(),
            aoi_arrived_actors: Vec::new(),
            aoi_departed_actors: Vec::new(),
            aoi_arrived_npcs: Vec::new(),
            aoi_departed_npcs: Vec::new(),
            aoi_arrived_ground_items: Vec::new(),
            aoi_departed_ground_items: Vec::new(),
        };
        (world_data, Arc::new(Mutex::new(store)), state, player_id)
    }

    fn packets_of(outbound: &[OutboundCmd]) -> Vec<Vec<u8>> {
        outbound
            .iter()
            .filter_map(|cmd| match cmd {
                OutboundCmd::Send(_, frame) => l2_c4_protocol::unframe_body(frame).ok().map(|b| b.to_vec()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn self_buff_updates_stats_emits_abnormal_expires_and_persists() {
        let (world_data, store, mut state, player_id) = buff_test_world();
        let base_p_def = state.sessions.get(&1).unwrap().actor.as_ref().unwrap().combat.p_def;
        let t0 = state.wall_clock.now_ms();

        // 1. Cast Shield Lv1 (1040) on self via handle_skill_use_request + tick_combat
        let mut out = Vec::new();
        handle_skill_use_request(&world_data, &store, &mut state, 1, 1040, false, &mut out);
        assert!(packets_of(&out).iter().any(|p| p[0] == 0x48)); // SkillStarted
        out.clear();
        tick_combat(&world_data, &store, &mut state, t0 + 4000, &mut out);
        let pkts = packets_of(&out);
        let abn = pkts.iter().find(|p| p[0] == 0x7f).expect("AbnormalStatusUpdate");
        let mut r = PacketReader::new(abn);
        assert_eq!(r.read_h().unwrap(), 1);
        assert_eq!(r.read_d().unwrap(), 1040);
        assert_eq!(r.read_h().unwrap(), 1);
        assert_eq!(r.read_d().unwrap(), 1200);

        let buffed_p_def = state.sessions.get(&1).unwrap().actor.as_ref().unwrap().combat.p_def;
        assert!(
            buffed_p_def > base_p_def,
            "Shield must raise p_def ({base_p_def} -> {buffed_p_def})"
        );

        // 2. Serialization + DB persistence + restoration roundtrip preserves remaining buff
        let json = serialize_effects_json(&state.sessions.get(&1).unwrap().effects, t0 + 4000);
        {
            let mut st = store.lock().unwrap();
            st.save_character_effects(i64::from(player_id), &json).unwrap();
            assert_eq!(st.fetch_character_effects(i64::from(player_id)), json);
        }
        let mut seq = 10;
        let restored = restore_effects_from_json(&json, t0 + 5000, &mut seq);
        assert_eq!(restored.len(), 1);
        assert_eq!(restored[0].id, 1040);

        // 3. Expiry on tick clock removes buff, emits empty AbnormalStatusUpdate, reverts p_def
        out.clear();
        tick_effects(&world_data, &store, &mut state, t0 + 4000 + 1_200_000, true, &mut out);
        let exp_pkts = packets_of(&out);
        let empty_abn = exp_pkts
            .iter()
            .find(|p| p[0] == 0x7f)
            .expect("empty AbnormalStatusUpdate on expiry");
        assert_eq!(PacketReader::new(empty_abn).read_h().unwrap(), 0);
        assert_eq!(
            state.sessions.get(&1).unwrap().actor.as_ref().unwrap().combat.p_def,
            base_p_def
        );

        // 4. Death clears active effects too
        out.clear();
        assert!(apply_skill_effect_to_target(
            &world_data,
            &store,
            &mut state,
            player_id,
            player_id,
            1068,
            1,
            t0 + 2_000_000,
            true,
            &mut out,
        ));
        assert!(!state.sessions.get(&1).unwrap().effects.is_empty());
        out.clear();
        clear_player_effects_on_death(
            &world_data,
            &store,
            &mut state,
            1,
            t0 + 2_000_100,
            &mut out,
        );
        assert!(state.sessions.get(&1).unwrap().effects.is_empty());
        let death_abn = packets_of(&out)
            .into_iter()
            .find(|p| p[0] == 0x7f)
            .expect("empty AbnormalStatusUpdate on death");
        assert_eq!(PacketReader::new(&death_abn).read_h().unwrap(), 0);
    }
}
