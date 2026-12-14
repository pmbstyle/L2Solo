//! Thin Node-API wrapper over `l2_world_data::StaticWorldData` (`Arc<StaticWorldData>`).
//!
//! Exposes one-time batch construction + cross-thread zero-copy attachment (`tryAttachShared`)
//! plus lazy thread-safe NPC combat population and spot upper-bound aggregation.

use l2_world_data::{
    clear_shared, publish_shared, try_attach_shared, ClassTemplate, ClassVitals, DropGroup,
    DropItemEntry, ExperienceTable, ItemTemplate, NpcEntry, NpcSpotMeta, RevitalizeTable,
    SkillTreeEntry, SkillTreeRow, StaticWorldData, ADENA_ITEM_ID, MAX_WORLD_CLASSES,
    MAX_WORLD_REVITALIZE_LEN, MAX_WORLD_SKILL_TREE_ENTRIES, MAX_WORLD_SKILL_TREE_ROWS,
    NPC_FLAG_BOSS, NPC_FLAG_PROTECTED_RAID,
};
use napi::bindgen_prelude::*;
use napi_derive::napi;
use std::collections::HashMap;
use std::sync::Arc;

const ITEM_U32_STRIDE: usize = 4;
const ITEM_F64_STRIDE: usize = 16;
const CLASS_TEMPLATE_F64_STRIDE: usize = 14;
const SPOT_EXTRA_F64_LEN: usize = 3;
const MAX_WORLD_ITEMS: usize = 100_000;
const MAX_WORLD_REWARDS: usize = 100_000;
const MAX_WORLD_GROUPS: usize = 500_000;
const MAX_WORLD_DROPS: usize = 2_000_000;
const MAX_WORLD_EXP_LEVELS: usize = 1024;

/// Optional flat-buffer batch carrying static C4 class vitals, revitalize curves,
/// class templates, and merged cold-lineage skill trees into `StaticWorldData`.
#[napi(object)]
pub struct WorldCharacterTables {
    pub class_vital_ids: Uint32Array,
    pub class_vital_lens: Uint32Array,
    pub class_vital_f64: Float64Array,
    pub revitalize_hp: Float64Array,
    pub revitalize_mp: Float64Array,
    pub class_template_ids: Uint32Array,
    pub class_template_races: Uint32Array,
    pub class_template_f64: Float64Array,
    pub tree_class_ids: Uint32Array,
    pub tree_entry_counts: Uint32Array,
    pub tree_skill_ids: Uint32Array,
    pub tree_row_counts: Uint32Array,
    pub tree_row_p_levels: Float64Array,
    pub tree_row_skill_levels: Uint32Array,
    pub tree_row_passive_flags: Uint8Array,
}

#[allow(clippy::type_complexity)]
fn parse_character_tables(
    tables: Option<WorldCharacterTables>,
) -> Result<(
    HashMap<u32, ClassVitals>,
    RevitalizeTable,
    HashMap<u32, ClassTemplate>,
    HashMap<u32, Vec<SkillTreeEntry>>,
)> {
    let Some(t) = tables else {
        return Ok((
            HashMap::new(),
            RevitalizeTable::default(),
            HashMap::new(),
            HashMap::new(),
        ));
    };

    let n_vitals = t.class_vital_ids.len();
    if n_vitals > MAX_WORLD_CLASSES {
        return Err(Error::from_reason("class vital count exceeds MAX_WORLD_CLASSES"));
    }
    if t.class_vital_lens.len() < n_vitals.saturating_mul(3) {
        return Err(Error::from_reason("class_vital_lens buffer too small"));
    }
    let mut class_vitals = HashMap::with_capacity(n_vitals);
    let mut v_cursor: usize = 0;
    let v_f64 = t.class_vital_f64.as_ref();
    for i in 0..n_vitals {
        let cid = t.class_vital_ids[i];
        let hp_len = t.class_vital_lens[i * 3] as usize;
        let mp_len = t.class_vital_lens[i * 3 + 1] as usize;
        let cp_len = t.class_vital_lens[i * 3 + 2] as usize;
        if hp_len == 0
            || mp_len == 0
            || cp_len == 0
            || hp_len > MAX_WORLD_REVITALIZE_LEN
            || mp_len > MAX_WORLD_REVITALIZE_LEN
            || cp_len > MAX_WORLD_REVITALIZE_LEN
        {
            return Err(Error::from_reason("invalid class vital curve length"));
        }
        let total = hp_len
            .saturating_add(mp_len)
            .saturating_add(cp_len);
        if v_cursor.saturating_add(total) > v_f64.len() {
            return Err(Error::from_reason("class_vital_f64 cursor out of bounds"));
        }
        let hp = v_f64[v_cursor..v_cursor + hp_len].to_vec();
        v_cursor += hp_len;
        let mp = v_f64[v_cursor..v_cursor + mp_len].to_vec();
        v_cursor += mp_len;
        let cp = v_f64[v_cursor..v_cursor + cp_len].to_vec();
        v_cursor += cp_len;
        class_vitals.entry(cid).or_insert(ClassVitals { hp, mp, cp });
    }

    if t.revitalize_hp.len() > MAX_WORLD_REVITALIZE_LEN
        || t.revitalize_mp.len() > MAX_WORLD_REVITALIZE_LEN
    {
        return Err(Error::from_reason("revitalize table exceeds MAX_WORLD_REVITALIZE_LEN"));
    }
    let revitalize = RevitalizeTable::new(t.revitalize_hp.to_vec(), t.revitalize_mp.to_vec());

    let n_tpls = t.class_template_ids.len();
    if n_tpls > MAX_WORLD_CLASSES {
        return Err(Error::from_reason("class template count exceeds MAX_WORLD_CLASSES"));
    }
    if t.class_template_races.len() < n_tpls
        || t.class_template_f64.len() < n_tpls.saturating_mul(CLASS_TEMPLATE_F64_STRIDE)
    {
        return Err(Error::from_reason("class template buffer length mismatch"));
    }
    let mut class_templates = HashMap::with_capacity(n_tpls);
    let tf = t.class_template_f64.as_ref();
    for i in 0..n_tpls {
        let cid = t.class_template_ids[i];
        let off = i * CLASS_TEMPLATE_F64_STRIDE;
        // First-match-wins matching `ClassProgression.firstClassRow`.
        class_templates.entry(cid).or_insert(ClassTemplate {
            class_id: cid,
            race: t.class_template_races[i],
            base_str: tf[off],
            base_dex: tf[off + 1],
            base_con: tf[off + 2],
            base_int: tf[off + 3],
            base_wit: tf[off + 4],
            base_men: tf[off + 5],
            p_atk: tf[off + 6],
            m_atk: tf[off + 7],
            p_def: tf[off + 8],
            m_def: tf[off + 9],
            crit: tf[off + 10],
            atk_spd: tf[off + 11],
            cast_spd: tf[off + 12],
            run_spd: tf[off + 13],
        });
    }

    let n_t_classes = t.tree_class_ids.len();
    if n_t_classes > MAX_WORLD_CLASSES {
        return Err(Error::from_reason("skill tree class count exceeds MAX_WORLD_CLASSES"));
    }
    if t.tree_entry_counts.len() < n_t_classes {
        return Err(Error::from_reason("tree_entry_counts buffer too small"));
    }
    let n_entries = t.tree_skill_ids.len();
    if n_entries > MAX_WORLD_SKILL_TREE_ENTRIES {
        return Err(Error::from_reason("skill tree entry count exceeds limit"));
    }
    if t.tree_row_counts.len() < n_entries {
        return Err(Error::from_reason("tree_row_counts buffer too small"));
    }
    let n_rows = t.tree_row_p_levels.len();
    if n_rows > MAX_WORLD_SKILL_TREE_ROWS {
        return Err(Error::from_reason("skill tree row count exceeds limit"));
    }
    if t.tree_row_skill_levels.len() < n_rows || t.tree_row_passive_flags.len() < n_rows {
        return Err(Error::from_reason("skill tree row buffer mismatch"));
    }

    let mut skill_trees = HashMap::with_capacity(n_t_classes);
    let mut e_cursor: usize = 0;
    let mut r_cursor: usize = 0;
    for i in 0..n_t_classes {
        let cid = t.tree_class_ids[i];
        let e_count = t.tree_entry_counts[i] as usize;
        if e_cursor.saturating_add(e_count) > n_entries {
            return Err(Error::from_reason("skill tree entry cursor out of bounds"));
        }
        let mut entries = Vec::with_capacity(e_count);
        for _ in 0..e_count {
            let sid = t.tree_skill_ids[e_cursor];
            let r_count = t.tree_row_counts[e_cursor] as usize;
            e_cursor += 1;
            if r_cursor.saturating_add(r_count) > n_rows {
                return Err(Error::from_reason("skill tree row cursor out of bounds"));
            }
            let mut rows = Vec::with_capacity(r_count);
            for _ in 0..r_count {
                let flags = t.tree_row_passive_flags[r_cursor];
                rows.push(SkillTreeRow {
                    p_level: t.tree_row_p_levels[r_cursor],
                    skill_level: t.tree_row_skill_levels[r_cursor],
                    passive_valid: (flags & 1) != 0,
                    level_missing: (flags & 2) != 0,
                });
                r_cursor += 1;
            }
            entries.push(SkillTreeEntry { self_id: sid, rows });
        }
        skill_trees.entry(cid).or_insert(entries);
    }

    Ok((class_vitals, revitalize, class_templates, skill_trees))
}

/// Process-shareable immutable static C4 world data handle (`Arc<StaticWorldData>`).
#[napi]
pub struct NativeWorldData {
    inner: Arc<StaticWorldData>,
}

impl NativeWorldData {
    #[inline]
    pub(crate) fn arc(&self) -> Arc<StaticWorldData> {
        Arc::clone(&self.inner)
    }

    #[inline]
    pub(crate) fn as_world(&self) -> &StaticWorldData {
        &self.inner
    }
}

#[inline]
fn combine_fp(fp_lo: u32, fp_hi: u32) -> u64 {
    ((fp_hi as u64) << 32) | (fp_lo as u64)
}

/// Zero-copy attach to the process-wide shared `Arc<StaticWorldData>` if already
/// published with the exact matching 64-bit canonical datapack fingerprint.
#[napi]
pub fn try_attach_shared_world_data(fp_lo: u32, fp_hi: u32) -> Option<NativeWorldData> {
    try_attach_shared(combine_fp(fp_lo, fp_hi)).map(|inner| NativeWorldData { inner })
}

/// Clear the process-wide shared slot (intended for isolated tests).
#[napi]
pub fn clear_shared_world_data() {
    clear_shared();
}

#[napi]
impl NativeWorldData {
    /// Build a `StaticWorldData` in a single flat-buffer FFI call from canonical
    /// `DataCache` tables (`items`, `npcRewards`, `experience`). When `publish` is
    /// true, atomically deduplicates against the process-wide shared store so all
    /// worker threads converge on a single `Arc<StaticWorldData>`.
    #[napi(factory)]
    #[allow(clippy::too_many_arguments)]
    pub fn build(
        fp_lo: u32,
        fp_hi: u32,
        publish: bool,
        item_ids: Uint32Array,
        item_u32: Uint32Array,
        item_f64: Float64Array,
        reward_npc_ids: Uint32Array,
        reward_group_counts: Uint32Array,
        spoil_group_counts: Uint32Array,
        group_overall_f64: Float64Array,
        group_stream_overall_f64: Float64Array,
        group_flags_u8: Uint8Array,
        group_item_lens: Uint32Array,
        drop_item_ids: Uint32Array,
        drop_min_max_u32: Uint32Array,
        drop_chance_f64: Float64Array,
        exp_f64: Float64Array,
        character_tables: Option<WorldCharacterTables>,
    ) -> Result<Self> {
        let n_items = item_ids.len();
        if n_items > MAX_WORLD_ITEMS {
            return Err(Error::from_reason("item count exceeds MAX_WORLD_ITEMS"));
        }
        if item_u32.len() < n_items.saturating_mul(ITEM_U32_STRIDE)
            || item_f64.len() < n_items.saturating_mul(ITEM_F64_STRIDE)
        {
            return Err(Error::from_reason("item buffer length mismatch"));
        }

        let mut items: HashMap<u32, ItemTemplate> = HashMap::with_capacity(n_items);
        for i in 0..n_items {
            let sid = item_ids[i];
            // First-match-wins matching `ItemTemplateIndex.find`.
            if items.contains_key(&sid) {
                continue;
            }
            let iu = i * ITEM_U32_STRIDE;
            let if64 = i * ITEM_F64_STRIDE;
            let packed_meta = item_u32[iu + 2];
            items.insert(
                sid,
                ItemTemplate {
                    self_id: sid,
                    price: item_f64[if64],
                    mass: item_f64[if64 + 1],
                    p_atk: item_f64[if64 + 2],
                    p_atk_rnd: item_f64[if64 + 3],
                    m_atk: item_f64[if64 + 4],
                    p_def: item_f64[if64 + 5],
                    m_def: item_f64[if64 + 6],
                    crit: item_f64[if64 + 7],
                    atk_spd: item_f64[if64 + 8],
                    accur: item_f64[if64 + 9],
                    evasion: item_f64[if64 + 10],
                    attack_range: item_f64[if64 + 11],
                    reuse_delay: item_f64[if64 + 12],
                    shield_rate: item_f64[if64 + 13],
                    max_mp: item_f64[if64 + 14],
                    bow_mp: item_f64[if64 + 15],
                    cristals: item_u32[iu],
                    slot: item_u32[iu + 1],
                    rank_code: (packed_meta & 0xFF) as u8,
                    soulshots: ((packed_meta >> 8) & 0xFF) as u8,
                    spiritshots: ((packed_meta >> 16) & 0xFF) as u8,
                    flags: (item_u32[iu + 3] & 0xFFFF) as u16,
                },
            );
        }

        let n_rewards = reward_npc_ids.len();
        if n_rewards > MAX_WORLD_REWARDS {
            return Err(Error::from_reason("reward npc count exceeds MAX_WORLD_REWARDS"));
        }
        if reward_group_counts.len() < n_rewards || spoil_group_counts.len() < n_rewards {
            return Err(Error::from_reason("reward group count buffer mismatch"));
        }
        let n_groups = group_item_lens.len();
        if n_groups > MAX_WORLD_GROUPS {
            return Err(Error::from_reason("reward group count exceeds MAX_WORLD_GROUPS"));
        }
        if group_overall_f64.len() < n_groups
            || group_stream_overall_f64.len() < n_groups
            || group_flags_u8.len() < n_groups
        {
            return Err(Error::from_reason("reward group metadata buffer mismatch"));
        }
        if exp_f64.len() > MAX_WORLD_EXP_LEVELS {
            return Err(Error::from_reason("experience table exceeds MAX_WORLD_EXP_LEVELS"));
        }
        let n_drops = drop_item_ids.len();
        if n_drops > MAX_WORLD_DROPS {
            return Err(Error::from_reason("drop item count exceeds MAX_WORLD_DROPS"));
        }
        if drop_min_max_u32.len() < n_drops.saturating_mul(2) || drop_chance_f64.len() < n_drops {
            return Err(Error::from_reason("drop item buffer length mismatch"));
        }

        let mut raw_rewards: Vec<(u32, Vec<DropGroup>, Vec<DropGroup>)> =
            Vec::with_capacity(n_rewards);
        let mut g_cursor: usize = 0;
        let mut d_cursor: usize = 0;

        for i in 0..n_rewards {
            let npc_id = reward_npc_ids[i];
            let n_drop_groups = reward_group_counts[i] as usize;
            let n_spoil_groups = spoil_group_counts[i] as usize;
            let total_npc_groups = n_drop_groups.saturating_add(n_spoil_groups);
            if g_cursor.saturating_add(total_npc_groups) > n_groups {
                return Err(Error::from_reason("reward group cursor out of bounds"));
            }

            let mut drop_groups = Vec::with_capacity(n_drop_groups);
            for _ in 0..n_drop_groups {
                let item_len = group_item_lens[g_cursor] as usize;
                if d_cursor.saturating_add(item_len) > n_drops {
                    return Err(Error::from_reason("drop item cursor out of bounds"));
                }
                let mut g_items = Vec::with_capacity(item_len);
                let mut has_adena = false;
                for _ in 0..item_len {
                    let item_id = drop_item_ids[d_cursor];
                    if item_id == ADENA_ITEM_ID {
                        has_adena = true;
                    }
                    g_items.push(DropItemEntry {
                        item_id,
                        min: drop_min_max_u32[d_cursor * 2],
                        max: drop_min_max_u32[d_cursor * 2 + 1],
                        chance: drop_chance_f64[d_cursor],
                    });
                    d_cursor += 1;
                }
                drop_groups.push(DropGroup {
                    overall: group_overall_f64[g_cursor],
                    stream_overall: group_stream_overall_f64[g_cursor],
                    epic: (group_flags_u8[g_cursor] & 1) != 0,
                    has_adena,
                    items: g_items,
                });
                g_cursor += 1;
            }

            let mut spoil_groups = Vec::with_capacity(n_spoil_groups);
            for _ in 0..n_spoil_groups {
                let item_len = group_item_lens[g_cursor] as usize;
                if d_cursor.saturating_add(item_len) > n_drops {
                    return Err(Error::from_reason("spoil item cursor out of bounds"));
                }
                let mut g_items = Vec::with_capacity(item_len);
                let mut has_adena = false;
                for _ in 0..item_len {
                    let item_id = drop_item_ids[d_cursor];
                    if item_id == ADENA_ITEM_ID {
                        has_adena = true;
                    }
                    g_items.push(DropItemEntry {
                        item_id,
                        min: drop_min_max_u32[d_cursor * 2],
                        max: drop_min_max_u32[d_cursor * 2 + 1],
                        chance: drop_chance_f64[d_cursor],
                    });
                    d_cursor += 1;
                }
                spoil_groups.push(DropGroup {
                    overall: group_overall_f64[g_cursor],
                    stream_overall: group_stream_overall_f64[g_cursor],
                    epic: (group_flags_u8[g_cursor] & 1) != 0,
                    has_adena,
                    items: g_items,
                });
                g_cursor += 1;
            }

            raw_rewards.push((npc_id, drop_groups, spoil_groups));
        }

        let mut exp_levels = Vec::with_capacity(exp_f64.len());
        for &v in exp_f64.as_ref() {
            let clamped = if v.is_finite() && v >= 0.0 {
                v.round() as u64
            } else {
                0
            };
            exp_levels.push(clamped);
        }

        let (class_vitals, revitalize, class_templates, skill_trees) =
            parse_character_tables(character_tables)?;

        let fp = combine_fp(fp_lo, fp_hi);
        let built = Arc::new(StaticWorldData::with_character_data(
            fp,
            items,
            raw_rewards,
            ExperienceTable::new(exp_levels),
            class_vitals,
            revitalize,
            class_templates,
            skill_trees,
        ));
        let inner = if publish {
            publish_shared(built)
        } else {
            built
        };
        Ok(Self { inner })
    }

    #[napi]
    pub fn instance_id(&self) -> f64 {
        self.inner.instance_id() as f64
    }

    #[napi]
    pub fn items_len(&self) -> u32 {
        self.inner.items_len().min(u32::MAX as usize) as u32
    }

    #[napi]
    pub fn rewards_len(&self) -> u32 {
        self.inner.rewards_len().min(u32::MAX as usize) as u32
    }

    #[napi]
    pub fn npc_len(&self) -> u32 {
        self.inner.npc_len().min(u32::MAX as usize) as u32
    }

    #[napi]
    pub fn class_vitals_len(&self) -> u32 {
        self.inner.class_vitals_len().min(u32::MAX as usize) as u32
    }

    #[napi]
    pub fn class_templates_len(&self) -> u32 {
        self.inner.class_templates_len().min(u32::MAX as usize) as u32
    }

    #[napi]
    pub fn skill_trees_len(&self) -> u32 {
        self.inner.skill_trees_len().min(u32::MAX as usize) as u32
    }

    #[napi]
    pub fn tree_skill_level(&self, class_id: u32, level: f64, skill_id: u32) -> u32 {
        self.inner.tree_skill_level(class_id, level, skill_id)
    }

    /// Returns interleaved `[selfId0, level0, selfId1, level1, ...]` of learned passive
    /// skills for `(class_id, level)` directly from shared `StaticWorldData`.
    #[napi]
    pub fn tree_passives(&self, class_id: u32, level: f64) -> Uint32Array {
        let mut ids = Vec::new();
        let mut levels = Vec::new();
        self.inner
            .tree_passives_into(class_id, level, &mut ids, &mut levels);
        let mut interleaved = Vec::with_capacity(ids.len() * 2);
        for i in 0..ids.len() {
            interleaved.push(ids[i]);
            interleaved.push(levels[i]);
        }
        Uint32Array::new(interleaved)
    }

    #[napi]
    pub fn has_npc(&self, self_id: u32) -> bool {
        self.inner.has_npc(self_id)
    }

    #[napi]
    pub fn missing_npc_ids(&self, self_ids: Uint32Array) -> Uint32Array {
        Uint32Array::new(self.inner.missing_npc_ids(&self_ids))
    }

    #[napi]
    pub fn register_unhuntable(&self, self_id: u32) -> Result<()> {
        self.inner
            .register_unhuntable(self_id)
            .map_err(Error::from_reason)
    }

    #[napi]
    #[allow(clippy::too_many_arguments)]
    pub fn register_npc(
        &self,
        self_id: u32,
        flags: u32,
        race_idx: u32,
        mob_weapon_vuln_idx: u32,
        ai_type_code: u32,
        stats_f64: Float64Array,
        vuln_f64: Float64Array,
        spot_extra_f64: Float64Array,
        n_skills_u32: u32,
        skill_i32: Int32Array,
        skill_f64: Float64Array,
        skill_raw_hit_f64: Float64Array,
    ) -> Result<()> {
        if spot_extra_f64.len() < SPOT_EXTRA_F64_LEN {
            return Err(Error::from_reason("spot_extra_f64 buffer too small"));
        }
        let n_skills = n_skills_u32 as usize;
        if skill_raw_hit_f64.len() < n_skills {
            return Err(Error::from_reason("skill_raw_hit_f64 buffer too small"));
        }
        let matchup = crate::build_npc_record(
            flags,
            race_idx,
            mob_weapon_vuln_idx,
            &stats_f64,
            &vuln_f64,
            n_skills,
            &skill_i32,
            &skill_f64,
        )?;
        let protected_raid = (flags & NPC_FLAG_PROTECTED_RAID) != 0;
        let boss = (flags & NPC_FLAG_BOSS) != 0;
        let spot = NpcSpotMeta::from_skills(
            protected_raid,
            boss,
            spot_extra_f64[0],
            (ai_type_code & 0xFF) as u8,
            matchup.level,
            spot_extra_f64[1],
            spot_extra_f64[2],
            &matchup.skills,
            &skill_raw_hit_f64[..n_skills],
        );
        self.inner
            .register_npc(NpcEntry {
                self_id,
                matchup,
                spot,
            })
            .map_err(Error::from_reason)
    }

    #[napi]
    #[allow(clippy::too_many_arguments)]
    pub fn compute_spot_upper_stats(
        &self,
        entry_self_ids: Uint32Array,
        entry_counts: Float64Array,
        entry_productions: Float64Array,
        pull_starts: Uint32Array,
        pull_lens: Uint32Array,
        pull_sizes: Uint32Array,
        pull_parts: Float64Array,
        mut out_f64: Float64Array,
    ) -> Result<()> {
        let n = entry_self_ids.len();
        if entry_counts.len() < n
            || entry_productions.len() < n
            || pull_starts.len() < n
            || pull_lens.len() < n
        {
            return Err(Error::from_reason("spot upper stats buffer mismatch"));
        }
        if pull_parts.len() < pull_sizes.len() {
            return Err(Error::from_reason("pull_parts shorter than pull_sizes"));
        }
        if out_f64.len() < 10 {
            return Err(Error::from_reason("out_f64 must have length >= 10"));
        }
        let stats = self.inner.compute_spot_upper_stats(
            &entry_self_ids,
            &entry_counts[..n],
            &entry_productions[..n],
            &pull_starts[..n],
            &pull_lens[..n],
            &pull_sizes,
            &pull_parts[..pull_sizes.len()],
        );
        out_f64[0] = stats.max_mob_exp;
        out_f64[1] = stats.max_mob_level;
        out_f64[2] = stats.min_mob_hp;
        out_f64[3] = stats.min_mob_p_def;
        out_f64[4] = stats.min_mob_m_def;
        out_f64[5] = stats.max_pull as f64;
        out_f64[6] = stats.max_mob_vuln;
        out_f64[7] = if stats.has_all_production { 1.0 } else { 0.0 };
        out_f64[8] = stats.sum_production;
        out_f64[9] = stats.max_density_mul;
        Ok(())
    }
}
