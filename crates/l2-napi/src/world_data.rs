//! Thin Node-API wrapper over `l2_world_data::StaticWorldData` (`Arc<StaticWorldData>`).
//!
//! Exposes one-time batch construction + cross-thread zero-copy attachment (`tryAttachShared`)
//! plus lazy thread-safe NPC combat population and spot upper-bound aggregation.

use l2_world_data::{
    clear_shared, publish_shared, try_attach_shared, DropGroup, DropItemEntry, ExperienceTable,
    ItemTemplate, NpcEntry, NpcSpotMeta, StaticWorldData, ADENA_ITEM_ID, NPC_FLAG_BOSS,
    NPC_FLAG_PROTECTED_RAID,
};
use napi::bindgen_prelude::*;
use napi_derive::napi;
use std::collections::HashMap;
use std::sync::Arc;

const ITEM_U32_STRIDE: usize = 4;
const ITEM_F64_STRIDE: usize = 16;
const SPOT_EXTRA_F64_LEN: usize = 3;
const MAX_WORLD_ITEMS: usize = 100_000;
const MAX_WORLD_REWARDS: usize = 100_000;
const MAX_WORLD_GROUPS: usize = 500_000;
const MAX_WORLD_DROPS: usize = 2_000_000;
const MAX_WORLD_EXP_LEVELS: usize = 1024;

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

        let fp = combine_fp(fp_lo, fp_hi);
        let built = Arc::new(StaticWorldData::new(
            fp,
            items,
            raw_rewards,
            ExperienceTable::new(exp_levels),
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
