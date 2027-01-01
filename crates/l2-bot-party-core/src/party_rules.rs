//! Pure-safe Rust domain rules for bot party composition, goal policy,
//! market-break cleanup/meeting guards, const-party pause/restore rules,
//! and loot agreement proposal/allocation/description formatting.

use std::collections::{HashMap, HashSet};

// ---------------------------------------------------------------------------
// Shared float/equality helpers
// ---------------------------------------------------------------------------

#[inline]
fn f64_key(x: f64) -> u64 {
    if x.is_nan() {
        f64::NAN.to_bits()
    } else if x == 0.0 {
        0.0_f64.to_bits()
    } else {
        x.to_bits()
    }
}

#[inline]
fn js_num_to_string(x: f64) -> String {
    if x.is_nan() {
        "NaN".to_string()
    } else if x.is_infinite() {
        if x.is_sign_positive() {
            "Infinity".to_string()
        } else {
            "-Infinity".to_string()
        }
    } else if x == 0.0 {
        "0".to_string()
    } else if x.fract() == 0.0 && x.abs() < 9_007_199_254_740_992.0 {
        format!("{}", x as i64)
    } else {
        format!("{x}")
    }
}

#[inline]
fn positive(v: f64) -> f64 {
    if v.is_nan() || v <= 0.0 {
        0.0
    } else {
        v
    }
}

// ---------------------------------------------------------------------------
// 1. BackgroundPartyComposition (`bot_party_comp_*`)
// ---------------------------------------------------------------------------

pub const DEFAULT_LEVEL_RANGE: f64 = 4.0;
pub const SUPPORT_ROLES: [&str; 3] = ["tank", "healer", "buffer"];

#[inline]
pub fn is_support_role(role: &str) -> bool {
    matches!(role, "tank" | "healer" | "buffer")
}

#[inline]
pub fn comp_level_of(level: f64) -> f64 {
    crate::js_max(1.0, level)
}

pub fn comp_role_for_state(is_spoiler: bool, explicit_role: Option<&str>) -> String {
    if is_spoiler {
        return "spoiler".to_string();
    }
    match explicit_role {
        None | Some("") | Some("crafter") => "dps".to_string(),
        Some(r) => r.to_string(),
    }
}

pub fn comp_support_role(
    has_objective: bool,
    is_spoiler: bool,
    explicit_role: Option<&str>,
) -> Option<String> {
    if has_objective {
        return None;
    }
    let role = comp_role_for_state(is_spoiler, explicit_role);
    if is_support_role(&role) {
        Some(role)
    } else {
        None
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoleCount {
    pub role: String,
    pub count: u32,
}

pub fn comp_role_coverage<'a, I>(roles: I) -> Vec<RoleCount>
where
    I: IntoIterator<Item = (bool, Option<&'a str>)>,
{
    let mut out: Vec<RoleCount> = Vec::new();
    let mut idx_by_role: HashMap<String, usize> = HashMap::new();
    for (is_spoiler, explicit_role) in roles {
        let role = comp_role_for_state(is_spoiler, explicit_role);
        if let Some(&idx) = idx_by_role.get(&role) {
            out[idx].count += 1;
        } else {
            let idx = out.len();
            idx_by_role.insert(role.clone(), idx);
            out.push(RoleCount { role, count: 1 });
        }
    }
    out
}

pub fn comp_shares_experience(levels: &[f64]) -> bool {
    // Single source of truth for the C4 party cut-off/share math: the pure
    // `l2-party-core` crate used by the native GameServer party runtime and the
    // `exp.party.*` parity vectors.
    l2_party_core::comp_shares_experience(levels)
}

#[derive(Debug, Clone)]
pub struct LeaderCandidate {
    pub is_spoiler: bool,
    pub explicit_role: Option<String>,
    pub level: f64,
    pub character_id: f64,
}

pub fn comp_choose_leader(members: &[LeaderCandidate]) -> Option<usize> {
    let mut best_idx: Option<usize> = None;
    let mut best_tank = false;
    let mut best_level = 0.0;
    let mut best_id = 0.0;

    for (idx, m) in members.iter().enumerate() {
        let cur_tank = comp_role_for_state(m.is_spoiler, m.explicit_role.as_deref()) == "tank";
        let cur_level = comp_level_of(m.level);
        let cur_id = m.character_id;
        match best_idx {
            None => {
                best_idx = Some(idx);
                best_tank = cur_tank;
                best_level = cur_level;
                best_id = cur_id;
            }
            Some(_) => {
                if cur_tank != best_tank {
                    if cur_tank {
                        best_idx = Some(idx);
                        best_tank = cur_tank;
                        best_level = cur_level;
                        best_id = cur_id;
                    }
                } else if cur_level != best_level {
                    if cur_level > best_level {
                        best_idx = Some(idx);
                        best_tank = cur_tank;
                        best_level = cur_level;
                        best_id = cur_id;
                    }
                } else if cur_id < best_id {
                    best_idx = Some(idx);
                    best_tank = cur_tank;
                    best_level = cur_level;
                    best_id = cur_id;
                }
            }
        }
    }
    best_idx
}

#[derive(Debug, Clone)]
pub struct PeerRuns {
    pub peer_id: f64,
    pub runs: f64,
}

#[derive(Debug, Clone)]
pub struct CompCandidate {
    pub character_id: f64,
    pub level: f64,
    pub role: String,
    pub clan_id: f64,
    pub party_history: Vec<PeerRuns>,
    pub has_persona: bool,
    pub sociability: f64,
    pub ambition: f64,
    pub empathy: f64,
    pub commitment: f64,
    pub caution: f64,
}

impl CompCandidate {
    fn affinity_with(&self, all_candidates: &[CompCandidate], peer_indices: &[usize]) -> f64 {
        let mut total = 0.0;
        for &p_idx in peer_indices {
            let peer_id = all_candidates[p_idx].character_id;
            for entry in &self.party_history {
                if entry.peer_id == peer_id {
                    total += entry.runs;
                    break;
                }
            }
        }
        total
    }

    fn persona_score(
        &self,
        all_candidates: &[CompCandidate],
        peer_indices: &[usize],
        support_covered_count: usize,
    ) -> f64 {
        if !self.has_persona {
            return 0.0;
        }
        let familiarity = self.affinity_with(all_candidates, peer_indices);
        let raw = self.sociability * 40.0
            + self.ambition * 12.0
            + self.empathy * 8.0
            + familiarity * (10.0 + self.commitment * 10.0)
            + self.caution * (support_covered_count as f64) * 5.0;
        crate::js_round(raw)
    }
}

struct MemoryCache<'a, E> {
    has_fn: bool,
    cache: HashMap<(u64, u64), f64>,
    pair_fn: &'a mut dyn FnMut(usize, usize) -> Result<f64, E>,
}

impl<'a, E> MemoryCache<'a, E> {
    fn pair(
        &mut self,
        all_candidates: &[CompCandidate],
        idx_a: usize,
        idx_b: usize,
    ) -> Result<f64, E> {
        if !self.has_fn {
            return Ok(0.0);
        }
        let id_a = all_candidates[idx_a].character_id;
        let id_b = all_candidates[idx_b].character_id;
        if id_a == id_b {
            return Ok(0.0);
        }
        let (low_k, high_k) = if id_a < id_b {
            (f64_key(id_a), f64_key(id_b))
        } else {
            (f64_key(id_b), f64_key(id_a))
        };
        if let Some(&v) = self.cache.get(&(low_k, high_k)) {
            return Ok(v);
        }
        let v = (self.pair_fn)(idx_a, idx_b)?;
        self.cache.insert((low_k, high_k), v);
        Ok(v)
    }

    fn score(
        &mut self,
        all_candidates: &[CompCandidate],
        cand_idx: usize,
        peers: &[usize],
    ) -> Result<f64, E> {
        if !self.has_fn || peers.is_empty() {
            return Ok(0.0);
        }
        let mut sum = 0.0;
        for &p in peers {
            sum += self.pair(all_candidates, cand_idx, p)?;
        }
        Ok(sum / (peers.len() as f64))
    }

    fn group_score(
        &mut self,
        all_candidates: &[CompCandidate],
        members: &[usize],
    ) -> Result<f64, E> {
        if !self.has_fn || members.len() < 2 {
            return Ok(0.0);
        }
        let mut total = 0.0;
        let mut count = 0usize;
        for i in 0..members.len() {
            for j in (i + 1)..members.len() {
                total += self.pair(all_candidates, members[i], members[j])?;
                count += 1;
            }
        }
        Ok(if count > 0 {
            total / (count as f64)
        } else {
            0.0
        })
    }
}

fn count_covered_supports(coverage: &HashMap<String, u32>) -> usize {
    SUPPORT_ROLES
        .iter()
        .filter(|&&r| coverage.get(r).copied().unwrap_or(0) > 0)
        .count()
}

fn compare_candidates<E>(
    all: &[CompCandidate],
    anchor_idx: usize,
    coverage: &HashMap<String, u32>,
    peers: &[usize],
    a_idx: usize,
    b_idx: usize,
    mem_cache: &mut MemoryCache<'_, E>,
    mem_step_cache: &mut HashMap<usize, f64>,
    persona_step_cache: &mut HashMap<usize, f64>,
) -> Result<f64, E> {
    let a = &all[a_idx];
    let b = &all[b_idx];
    let anchor = &all[anchor_idx];

    let a_support = if is_support_role(&a.role) && coverage.get(&a.role).copied().unwrap_or(0) == 0 {
        0
    } else {
        1
    };
    let b_support = if is_support_role(&b.role) && coverage.get(&b.role).copied().unwrap_or(0) == 0 {
        0
    } else {
        1
    };
    if a_support != b_support {
        return Ok((a_support - b_support) as f64);
    }

    let anchor_clan = anchor.clan_id;
    if anchor_clan > 0.0 {
        let a_clan = if a.clan_id == anchor_clan { 0 } else { 1 };
        let b_clan = if b.clan_id == anchor_clan { 0 } else { 1 };
        if a_clan != b_clan {
            return Ok((a_clan - b_clan) as f64);
        }
    }

    let mem_b = match mem_step_cache.get(&b_idx) {
        Some(&v) => v,
        None => {
            let v = mem_cache.score(all, b_idx, peers)?;
            mem_step_cache.insert(b_idx, v);
            v
        }
    };
    let mem_a = match mem_step_cache.get(&a_idx) {
        Some(&v) => v,
        None => {
            let v = mem_cache.score(all, a_idx, peers)?;
            mem_step_cache.insert(a_idx, v);
            v
        }
    };
    let mem_diff = mem_b - mem_a;
    if mem_diff != 0.0 && !mem_diff.is_nan() {
        return Ok(mem_diff);
    }

    let a_aff = a.affinity_with(all, peers);
    let b_aff = b.affinity_with(all, peers);
    if a_aff != b_aff {
        return Ok(b_aff - a_aff);
    }

    let anchor_lv = comp_level_of(anchor.level);
    let a_dist = (comp_level_of(a.level) - anchor_lv).abs();
    let b_dist = (comp_level_of(b.level) - anchor_lv).abs();
    if a_dist != b_dist {
        return Ok(a_dist - b_dist);
    }

    let support_cnt = count_covered_supports(coverage);
    let a_pref = *persona_step_cache
        .entry(a_idx)
        .or_insert_with(|| a.persona_score(all, peers, support_cnt));
    let b_pref = *persona_step_cache
        .entry(b_idx)
        .or_insert_with(|| b.persona_score(all, peers, support_cnt));
    if a_pref != b_pref {
        return Ok(b_pref - a_pref);
    }

    Ok(a.character_id - b.character_id)
}

fn best_single_candidate<E>(
    all: &[CompCandidate],
    pool: &[usize],
    anchor_idx: usize,
    coverage: &HashMap<String, u32>,
    peers: &[usize],
    mem_cache: &mut MemoryCache<'_, E>,
) -> Result<Option<usize>, E> {
    let mut best: Option<usize> = None;
    let mut mem_step_cache: HashMap<usize, f64> = HashMap::new();
    let mut persona_step_cache: HashMap<usize, f64> = HashMap::new();

    for &cand_idx in pool {
        match best {
            None => best = Some(cand_idx),
            Some(best_idx) => {
                let cmp = compare_candidates(
                    all,
                    anchor_idx,
                    coverage,
                    peers,
                    cand_idx,
                    best_idx,
                    mem_cache,
                    &mut mem_step_cache,
                    &mut persona_step_cache,
                )?;
                if cmp < 0.0 {
                    best = Some(cand_idx);
                }
            }
        }
    }
    Ok(best)
}

struct BuiltGroup {
    members: Vec<usize>,
    level_spread: f64,
    memory_score: f64,
    score: f64,
}

fn build_around<E>(
    anchor_idx: usize,
    all: &[CompCandidate],
    max_size: f64,
    level_range: f64,
    prefer_damage: bool,
    mem_cache: &mut MemoryCache<'_, E>,
) -> Result<BuiltGroup, E> {
    let anchor_lv = comp_level_of(all[anchor_idx].level);
    let eligible: Vec<usize> = (0..all.len())
        .filter(|&i| (comp_level_of(all[i].level) - anchor_lv).abs() <= level_range)
        .collect();

    let mut selected: Vec<usize> = vec![anchor_idx];
    let mut used: HashSet<u64> = HashSet::new();
    used.insert(f64_key(all[anchor_idx].character_id));
    let mut coverage: HashMap<String, u32> = HashMap::new();
    coverage.insert(all[anchor_idx].role.clone(), 1);
    let mut selected_levels: Vec<f64> = vec![comp_level_of(all[anchor_idx].level)];

    for &role in &SUPPORT_ROLES {
        if (selected.len() as f64) >= max_size || coverage.get(role).copied().unwrap_or(0) > 0 {
            continue;
        }
        let mut pool: Vec<usize> = Vec::new();
        for &idx in &eligible {
            if !used.contains(&f64_key(all[idx].character_id)) && all[idx].role == role {
                selected_levels.push(comp_level_of(all[idx].level));
                let ok = comp_shares_experience(&selected_levels);
                selected_levels.pop();
                if ok {
                    pool.push(idx);
                }
            }
        }
        if let Some(pick) =
            best_single_candidate(all, &pool, anchor_idx, &coverage, &selected, mem_cache)?
        {
            selected.push(pick);
            used.insert(f64_key(all[pick].character_id));
            coverage.insert(role.to_string(), 1);
            selected_levels.push(comp_level_of(all[pick].level));
        }
    }

    while (selected.len() as f64) < max_size {
        let mut available: Vec<usize> = Vec::new();
        for &idx in &eligible {
            if !used.contains(&f64_key(all[idx].character_id)) {
                selected_levels.push(comp_level_of(all[idx].level));
                let ok = comp_shares_experience(&selected_levels);
                selected_levels.pop();
                if ok {
                    available.push(idx);
                }
            }
        }
        let pool: Vec<usize> = if prefer_damage {
            let dmg: Vec<usize> = available
                .iter()
                .copied()
                .filter(|&idx| !is_support_role(&all[idx].role))
                .collect();
            if !dmg.is_empty() {
                dmg
            } else {
                available
            }
        } else {
            available
        };
        let Some(pick) =
            best_single_candidate(all, &pool, anchor_idx, &coverage, &selected, mem_cache)?
        else {
            break;
        };
        selected.push(pick);
        used.insert(f64_key(all[pick].character_id));
        *coverage.entry(all[pick].role.clone()).or_insert(0) += 1;
        selected_levels.push(comp_level_of(all[pick].level));
    }

    let mut min_lv = selected_levels[0];
    let mut max_lv = selected_levels[0];
    for &lv in &selected_levels[1..] {
        min_lv = crate::js_min(min_lv, lv);
        max_lv = crate::js_max(max_lv, lv);
    }
    let level_spread = max_lv - min_lv;
    let support_count = count_covered_supports(&coverage);
    let anchor_clan = all[anchor_idx].clan_id;
    let clan_count = if anchor_clan > 0.0 {
        selected
            .iter()
            .filter(|&&idx| all[idx].clan_id == anchor_clan)
            .count()
    } else {
        0
    };
    let score = (support_count as f64) * 1000.0
        + (clan_count as f64) * 100.0
        + (selected.len() as f64) * 10.0
        - level_spread;
    let memory_score = mem_cache.group_score(all, &selected)?;
    Ok(BuiltGroup {
        members: selected,
        level_spread,
        memory_score,
        score,
    })
}

pub fn comp_select_members<E>(
    unique: &[CompCandidate],
    min_size: f64,
    max_size: f64,
    level_range: f64,
    prefer_damage: bool,
    anchor_ids: Option<&[f64]>,
    has_memory_fn: bool,
    pair_fn: &mut dyn FnMut(usize, usize) -> Result<f64, E>,
) -> Result<Vec<usize>, E> {
    let safe_max = crate::js_max(2.0, max_size);
    let safe_min = crate::js_max(2.0, crate::js_min(safe_max, min_size));
    let safe_range = crate::js_max(0.0, level_range);
    if (unique.len() as f64) < safe_min {
        return Ok(Vec::new());
    }

    let anchor_indices: Vec<usize> = match anchor_ids {
        Some(ids) if !ids.is_empty() => {
            let id_set: HashSet<u64> = ids.iter().map(|&id| f64_key(id)).collect();
            (0..unique.len())
                .filter(|&i| id_set.contains(&f64_key(unique[i].character_id)))
                .collect()
        }
        _ => (0..unique.len()).collect(),
    };

    let mut mem_cache = MemoryCache {
        has_fn: has_memory_fn,
        cache: HashMap::new(),
        pair_fn,
    };

    let mut best: Option<BuiltGroup> = None;
    for anchor_idx in anchor_indices {
        let candidate = build_around(
            anchor_idx,
            unique,
            safe_max,
            safe_range,
            prefer_damage,
            &mut mem_cache,
        )?;
        if (candidate.members.len() as f64) < safe_min {
            continue;
        }
        let take = match &best {
            None => true,
            Some(cur) => {
                if candidate.score > cur.score {
                    true
                } else if candidate.score == cur.score && candidate.level_spread < cur.level_spread
                {
                    true
                } else {
                    candidate.score == cur.score
                        && candidate.level_spread == cur.level_spread
                        && candidate.memory_score > cur.memory_score
                }
            }
        };
        if take {
            best = Some(candidate);
        }
    }

    Ok(best.map(|b| b.members).unwrap_or_default())
}

/// Selects recruits from `all[members_len..]` given existing `all[0..members_len]`.
/// Returns 0-based indices relative to `candidates` (`all[members_len..]`).
pub fn comp_select_recruits<E>(
    all: &[CompCandidate],
    members_len: usize,
    max_size: f64,
    level_range: f64,
    leader_member_idx: Option<usize>,
    has_memory_fn: bool,
    pair_fn: &mut dyn FnMut(usize, usize) -> Result<f64, E>,
) -> Result<Vec<usize>, E> {
    let safe_max = crate::js_max(2.0, max_size);
    let safe_range = crate::js_max(0.0, level_range);
    let Some(leader_idx) = leader_member_idx else {
        return Ok(Vec::new());
    };
    if (members_len as f64) >= safe_max || leader_idx >= members_len {
        return Ok(Vec::new());
    }

    let mut used: HashSet<u64> = HashSet::new();
    let mut coverage: HashMap<String, u32> = HashMap::new();
    let mut party_indices: Vec<usize> = Vec::with_capacity(members_len + 4);
    let mut party_levels: Vec<f64> = Vec::with_capacity(members_len + 4);

    for (idx, m) in all[..members_len].iter().enumerate() {
        used.insert(f64_key(m.character_id));
        *coverage.entry(m.role.clone()).or_insert(0) += 1;
        party_indices.push(idx);
        party_levels.push(comp_level_of(m.level));
    }

    let leader_lv = comp_level_of(all[leader_idx].level);
    let eligible: Vec<usize> = (members_len..all.len())
        .filter(|&i| {
            let c = &all[i];
            !used.contains(&f64_key(c.character_id))
                && (comp_level_of(c.level) - leader_lv).abs() <= safe_range
        })
        .collect();

    let mut mem_cache = MemoryCache {
        has_fn: has_memory_fn,
        cache: HashMap::new(),
        pair_fn,
    };
    let mut recruits: Vec<usize> = Vec::new();

    for &role in &SUPPORT_ROLES {
        if (party_indices.len() as f64) >= safe_max || coverage.get(role).copied().unwrap_or(0) > 0
        {
            continue;
        }
        let mut pool: Vec<usize> = Vec::new();
        for &idx in &eligible {
            if !used.contains(&f64_key(all[idx].character_id)) && all[idx].role == role {
                party_levels.push(comp_level_of(all[idx].level));
                let ok = comp_shares_experience(&party_levels);
                party_levels.pop();
                if ok {
                    pool.push(idx);
                }
            }
        }
        if let Some(pick) = best_single_candidate(
            all,
            &pool,
            leader_idx,
            &coverage,
            &party_indices,
            &mut mem_cache,
        )? {
            recruits.push(pick - members_len);
            party_indices.push(pick);
            party_levels.push(comp_level_of(all[pick].level));
            used.insert(f64_key(all[pick].character_id));
            coverage.insert(role.to_string(), 1);
        }
    }

    while (party_indices.len() as f64) < safe_max {
        let mut pool: Vec<usize> = Vec::new();
        for &idx in &eligible {
            if !used.contains(&f64_key(all[idx].character_id)) {
                party_levels.push(comp_level_of(all[idx].level));
                let ok = comp_shares_experience(&party_levels);
                party_levels.pop();
                if ok {
                    pool.push(idx);
                }
            }
        }
        let Some(pick) = best_single_candidate(
            all,
            &pool,
            leader_idx,
            &coverage,
            &party_indices,
            &mut mem_cache,
        )?
        else {
            break;
        };
        recruits.push(pick - members_len);
        party_indices.push(pick);
        party_levels.push(comp_level_of(all[pick].level));
        used.insert(f64_key(all[pick].character_id));
        *coverage.entry(all[pick].role.clone()).or_insert(0) += 1;
    }

    Ok(recruits)
}

// ---------------------------------------------------------------------------
// 2. PartyGoalPolicy (`bot_party_goal_*`)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct GoalDeclarationInput {
    pub character_id: f64,
    pub wish_focus_0: Option<String>,
    pub request_spot_id: Option<String>,
    pub plan_next_spot_id: Option<String>,
    pub state_spot_id: Option<String>,
    pub request_npc_id: f64,
    pub plan_next_npc_id: f64,
    pub request_item_id: f64,
    pub plan_next_item_id: f64,
    pub request_reason: Option<String>,
    pub plan_status: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GoalDeclaration {
    pub character_id: f64,
    pub wish: Option<String>,
    pub spot_id: Option<String>,
    pub npc_id: Option<f64>,
    pub item_id: Option<f64>,
    pub need: String,
}

fn non_empty_opt(s: Option<String>) -> Option<String> {
    s.filter(|v| !v.is_empty())
}

fn nonzero_or_fallback(primary: f64, secondary: f64) -> Option<f64> {
    let chosen = if primary != 0.0 && !primary.is_nan() {
        primary
    } else {
        secondary
    };
    if chosen != 0.0 && !chosen.is_nan() {
        Some(chosen)
    } else {
        None
    }
}

pub fn goal_declaration(input: GoalDeclarationInput) -> GoalDeclaration {
    let wish = non_empty_opt(input.wish_focus_0);
    let spot_id = non_empty_opt(input.request_spot_id)
        .or_else(|| non_empty_opt(input.plan_next_spot_id))
        .or(input.state_spot_id);
    let npc_id = nonzero_or_fallback(input.request_npc_id, input.plan_next_npc_id);
    let item_id = nonzero_or_fallback(input.request_item_id, input.plan_next_item_id);
    let need = non_empty_opt(input.request_reason).unwrap_or_else(|| {
        if input.plan_status.as_deref() == Some("active") {
            "gear_acquisition".to_string()
        } else {
            "progression".to_string()
        }
    });
    GoalDeclaration {
        character_id: input.character_id,
        wish,
        spot_id,
        npc_id,
        item_id,
        need,
    }
}

pub fn goal_peer_key(peer_ids: &[f64]) -> String {
    let mut sorted = peer_ids.to_vec();
    sorted.sort_by(|&a, &b| crate::f64_cmp_asc(a, b));
    sorted
        .into_iter()
        .map(js_num_to_string)
        .collect::<Vec<_>>()
        .join(":")
}

#[derive(Debug, Clone, PartialEq)]
pub struct GoalParticipation {
    pub accept: bool,
    pub probability: f64,
    pub roll: f64,
    pub goal: GoalDeclaration,
}

pub fn goal_participation(
    input: GoalDeclarationInput,
    sociability: f64,
    empathy: f64,
    commitment: f64,
    roll: f64,
    bonus: f64,
) -> GoalParticipation {
    let score = sociability - 0.5 + empathy * 0.25 + commitment * 0.15;
    let raw_prob = 0.5 + score / (2.0 * (1.0 + score.abs())) + bonus;
    let probability = crate::js_max(0.02, crate::js_min(0.98, raw_prob));
    GoalParticipation {
        accept: roll < probability,
        probability,
        roll,
        goal: goal_declaration(input),
    }
}

#[inline]
pub fn goal_verdict_free(has_clan_goal_key: bool, source_kind: Option<&str>) -> bool {
    has_clan_goal_key || source_kind == Some("raid")
}

#[derive(Debug, Clone)]
pub struct GoalJointActivity {
    pub is_hunting: bool,
    pub spot_id: Option<String>,
    pub npc_id: f64,
    pub item_id: f64,
    pub node_index: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GoalJointObjective {
    pub character_id: Option<f64>,
    pub wish: Option<String>,
    pub spot_id: Option<String>,
    pub npc_id: Option<f64>,
    pub item_id: Option<f64>,
    pub need: Option<String>,
    pub status: String,
    pub priority: String,
    pub objective_key: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GoalJointResult {
    pub keep_previous: bool,
    pub objective: Option<GoalJointObjective>,
    pub member_goals: Vec<GoalDeclaration>,
}

pub fn goal_joint(
    member_inputs: Vec<GoalDeclarationInput>,
    previous_spot_id: Option<&str>,
    previous_keep_existing: bool,
    previous_priority: Option<&str>,
    activity: Option<GoalJointActivity>,
) -> GoalJointResult {
    let goals: Vec<GoalDeclaration> = member_inputs.into_iter().map(goal_declaration).collect();
    if previous_keep_existing {
        return GoalJointResult {
            keep_previous: true,
            objective: None,
            member_goals: goals,
        };
    }

    let mut selected_goal: Option<GoalDeclaration> = None;
    if let Some(act) = activity {
        if act.is_hunting {
            if let Some(spot_id) = act.spot_id.filter(|s| !s.is_empty()) {
                let idx_ok = act.node_index.is_finite()
                    && act.node_index >= 0.0
                    && act.node_index.fract() == 0.0
                    && (act.node_index as usize) < goals.len();
                let base = if idx_ok {
                    Some(&goals[act.node_index as usize])
                } else {
                    goals.first()
                };
                selected_goal = Some(GoalDeclaration {
                    character_id: base.map(|g| g.character_id).unwrap_or(f64::NAN),
                    wish: base.and_then(|g| g.wish.clone()),
                    spot_id: Some(spot_id),
                    npc_id: nonzero_or_fallback(act.npc_id, 0.0),
                    item_id: nonzero_or_fallback(act.item_id, 0.0),
                    need: base.map(|g| g.need.clone()).unwrap_or_default(),
                });
            }
        }
    }

    if selected_goal.is_none() {
        selected_goal = previous_spot_id
            .filter(|prev| !prev.is_empty())
            .and_then(|prev| goals.iter().find(|g| g.spot_id.as_deref() == Some(prev)))
            .cloned()
            .or_else(|| goals.first().cloned());
    }

    let objective = selected_goal.map(|sel| {
        let has_base = !sel.character_id.is_nan() || !sel.need.is_empty();
        let npc_part = sel.npc_id.map(js_num_to_string).unwrap_or_else(|| "0".to_string());
        let spot_part = sel.spot_id.as_deref().unwrap_or("");
        GoalJointObjective {
            character_id: if has_base { Some(sel.character_id) } else { None },
            wish: if has_base { sel.wish } else { None },
            spot_id: sel.spot_id.clone(),
            npc_id: sel.npc_id,
            item_id: sel.item_id,
            need: if has_base { Some(sel.need) } else { None },
            status: "open".to_string(),
            priority: previous_priority
                .filter(|p| !p.is_empty())
                .unwrap_or("preferred")
                .to_string(),
            objective_key: format!("joint:{spot_part}:{npc_part}"),
        }
    });

    GoalJointResult {
        keep_previous: false,
        objective,
        member_goals: goals,
    }
}

// ---------------------------------------------------------------------------
// 3. PartyMarketBreak (`bot_party_break_*`)
// ---------------------------------------------------------------------------

pub const RESERVATION_MS: f64 = 15.0 * 60.0 * 1000.0;
pub const FLOOR_REASONS: [&str; 2] = ["inventory_capacity", "inventory_overweight"];
const CLEANUP_BUSY_ACTIVITIES: [&str; 6] = [
    "traveling",
    "shopping",
    "merchant",
    "crafting",
    "dead",
    "pk_hunting",
];
const CAN_MEET_ACTIVITIES: [&str; 4] = ["grouped", "hunting", "resting", "fighting"];
const READY_ACTIVITIES: [&str; 3] = ["hunting", "party_wait", "grouped"];

pub fn break_floor_need_reason(action: Option<&str>, reason: Option<&str>) -> Option<String> {
    if action != Some("unload") {
        return None;
    }
    Some(
        if reason == Some("no_slot") {
            "inventory_capacity"
        } else {
            "inventory_overweight"
        }
        .to_string(),
    )
}

pub fn break_is_floor_reason(reason: Option<&str>) -> bool {
    matches!(
        reason,
        Some("inventory_capacity") | Some("inventory_overweight")
    )
}

#[allow(clippy::too_many_arguments)]
pub fn break_cleanup_free(
    has_state: bool,
    phase: Option<&str>,
    has_party_id: bool,
    party_market_return_reason: Option<&str>,
    has_travel: bool,
    busy_with_market_return: bool,
    activity: Option<&str>,
) -> bool {
    has_state
        && phase == Some("cold")
        && !has_party_id
        && party_market_return_reason != Some("trade_meeting")
        && !has_travel
        && !busy_with_market_return
        && !activity.is_some_and(|a| CLEANUP_BUSY_ACTIVITIES.contains(&a))
}

#[inline]
pub fn break_should_strip_started_trip(
    before_activity: Option<&str>,
    resolved_activity: Option<&str>,
) -> bool {
    before_activity != Some("traveling") && resolved_activity == Some("traveling")
}

#[inline]
pub fn break_clan_duty(priority: Option<&str>, has_clan_goal_key: bool) -> bool {
    priority == Some("required") && has_clan_goal_key
}

#[inline]
pub fn break_held(until: f64, now: f64) -> bool {
    until > now
}

#[derive(Debug, Clone)]
pub struct MarketAbsenceEntry {
    pub until: f64,
    pub cleanup_reason: Option<String>,
    pub has_current_ticket: bool,
    pub same_party_id: bool,
    pub same_started_at: bool,
}

pub fn break_pending_indexes(absences: &[MarketAbsenceEntry], now: f64) -> Vec<u32> {
    absences
        .iter()
        .enumerate()
        .filter_map(|(idx, item)| {
            if break_held(item.until, now) {
                return Some(idx as u32);
            }
            if item.cleanup_reason.as_deref() != Some("trade_meeting") {
                return None;
            }
            if item.has_current_ticket && item.same_party_id && item.same_started_at {
                Some(idx as u32)
            } else {
                None
            }
        })
        .collect()
}

#[derive(Debug, Clone)]
pub struct CanMeetMember {
    pub exists: bool,
    pub character_id: f64,
    pub same_party_id: bool,
    pub phase: Option<String>,
    pub hp: f64,
    pub activity: Option<String>,
    pub has_travel: bool,
    pub has_pvp_encounter: bool,
    pub has_player_party_takeover: bool,
    pub has_party_market_return: bool,
    pub has_trade_meeting: bool,
    pub same_meeting_id: bool,
    pub role: String,
}

#[derive(Debug, Clone)]
pub struct CanMeetInput {
    pub party_status: Option<String>,
    pub leader_id: f64,
    pub member_id: f64,
    pub member_role: String,
    pub objective_priority: Option<String>,
    pub has_clan_goal_key: bool,
    pub has_raid_boss: bool,
    pub has_opportunistic_raid: bool,
    pub objective_source_kind: Option<String>,
    pub is_material_objective: bool,
    pub has_forming: bool,
    pub has_travel: bool,
    pub has_war_operation: bool,
    pub has_raid_encounter: bool,
    pub has_pending_recruits: bool,
    pub help_status: Option<String>,
    pub has_pending_absence: bool,
    pub member_in_roster: bool,
    pub roster_len: u32,
    pub party_min_size: f64,
    pub members: Vec<CanMeetMember>,
}

pub fn break_can_meet(input: &CanMeetInput) -> bool {
    if input.party_status.as_deref() != Some("active")
        || input.leader_id == input.member_id
        || input.objective_priority.as_deref() == Some("required")
        || input.has_clan_goal_key
        || input.has_raid_boss
        || input.has_opportunistic_raid
        || matches!(
            input.objective_source_kind.as_deref(),
            Some("raid") | Some("war")
        )
        || input.is_material_objective
        || input.has_forming
        || input.has_travel
        || input.has_war_operation
        || input.has_raid_encounter
        || input.has_pending_recruits
        || input.help_status.as_deref() == Some("funded")
        || input.has_pending_absence
    {
        return false;
    }

    if !input.member_in_roster || input.members.len() != input.roster_len as usize {
        return false;
    }

    for state in &input.members {
        if !state.exists
            || !state.same_party_id
            || state.phase.as_deref() != Some("cold")
            || !(state.hp > 0.0)
            || !state
                .activity
                .as_deref()
                .is_some_and(|a| CAN_MEET_ACTIVITIES.contains(&a))
            || state.has_travel
            || state.has_pvp_encounter
            || state.has_player_party_takeover
            || state.has_party_market_return
            || (state.has_trade_meeting
                && !(state.character_id == input.member_id && state.same_meeting_id))
        {
            return false;
        }
    }

    let remaining: Vec<&CanMeetMember> = input
        .members
        .iter()
        .filter(|s| s.character_id != input.member_id)
        .collect();
    if (remaining.len() as f64) < input.party_min_size {
        return false;
    }

    let has_fighter = remaining
        .iter()
        .any(|s| s.role != "healer" && s.role != "buffer");
    if !has_fighter {
        return false;
    }

    if is_support_role(&input.member_role) {
        remaining.iter().any(|s| s.role == input.member_role)
    } else {
        true
    }
}

#[inline]
pub fn break_departure_until(now: f64) -> f64 {
    now + RESERVATION_MS
}

pub fn break_same_objective(
    cleanup_reason: Option<&str>,
    same_party_id: bool,
    party_objective_key: Option<&str>,
    token_objective_key: Option<&str>,
    same_clan_goal_key: bool,
) -> bool {
    if cleanup_reason == Some("trade_meeting") {
        return same_party_id;
    }
    if cleanup_reason == Some("craft_warehouse") {
        party_objective_key.unwrap_or("") == token_objective_key.unwrap_or("")
    } else {
        same_clan_goal_key
    }
}

#[derive(Debug, Clone)]
pub struct TraceCommitInput {
    pub has_before: bool,
    pub has_after: bool,
    pub same_ticket: bool,
    pub before_until: f64,
    pub before_started_at: f64,
    pub before_party_id: String,
    pub after_party_id: String,
    pub after_cleanup_reason: Option<String>,
    pub state_same_party_as_before: bool,
    pub state_activity: Option<String>,
    pub party_exists: bool,
    pub party_status: Option<String>,
    pub same_objective: bool,
    pub now: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TraceCommitResult {
    pub trace_before: bool,
    pub expired: bool,
    pub before_outcome: Option<String>,
    pub before_reason: Option<String>,
    pub before_duration_ms: Option<f64>,
    pub trace_after: bool,
}

pub fn break_trace_commit(input: &TraceCommitInput) -> TraceCommitResult {
    if (!input.has_before && !input.has_after)
        || (input.has_before && input.has_after && input.same_ticket)
    {
        return TraceCommitResult {
            trace_before: false,
            expired: false,
            before_outcome: None,
            before_reason: None,
            before_duration_ms: None,
            trace_after: false,
        };
    }

    let mut expired = false;
    let mut before_outcome = None;
    let mut before_reason = None;
    let mut before_duration_ms = None;

    if input.has_before {
        let end = if input.state_same_party_as_before {
            "returned"
        } else if input.state_activity.as_deref() == Some("party_wait") {
            "return_wait"
        } else {
            "alone"
        };
        let cause = if end == "returned" {
            None
        } else if !input.party_exists {
            Some("party_gone")
        } else if input.party_status.as_deref() == Some("hot") {
            Some("party_hot")
        } else if !input.same_objective {
            Some("objective_changed")
        } else {
            Some("party_live")
        };
        expired = !break_held(input.before_until, input.now);
        before_outcome = Some(if expired { "expired" } else { end }.to_string());
        before_reason = if expired {
            Some(end.to_string())
        } else {
            cause.map(str::to_string)
        };
        before_duration_ms = if input.before_started_at > 0.0 {
            Some(input.now - input.before_started_at)
        } else {
            None
        };
    }

    TraceCommitResult {
        trace_before: input.has_before,
        expired,
        before_outcome,
        before_reason,
        before_duration_ms,
        trace_after: input.has_after,
    }
}

pub fn break_ready(
    has_party_market_return: bool,
    has_party_id: bool,
    has_travel: bool,
    has_market_return: bool,
    activity: Option<&str>,
) -> bool {
    has_party_market_return
        && !has_party_id
        && !has_travel
        && !has_market_return
        && activity.is_some_and(|a| READY_ACTIVITIES.contains(&a))
}

// ---------------------------------------------------------------------------
// 4. ConstPartyActivity (`bot_const_party_*`)
// ---------------------------------------------------------------------------

pub const CONST_PARTY_FIELDS: [&str; 10] = [
    "travel",
    "pvpEncounter",
    "coldCompetition",
    "partyRequest",
    "backgroundPartyId",
    "leaderId",
    "marketStore",
    "supplyErrand",
    "mammonReturn",
    "restUntil",
];

pub const CONST_PARTY_CLOCKS: [&str; 10] = [
    "at",
    "startedAt",
    "startAt",
    "endAt",
    "arrivalAt",
    "until",
    "expiresAt",
    "nextResolveAt",
    "formedAt",
    "restUntil",
];

pub const CONST_PARTY_PAUSE_CLEAR_KEYS: [&str; 6] = [
    "travel",
    "pvpEncounter",
    "coldCompetition",
    "partyRequest",
    "backgroundPartyId",
    "playerPartyTakeover",
];

pub const CONST_PARTY_RESTORE_DELETE_KEYS: [&str; 3] = [
    "constPartySession",
    "playerPartyTakeover",
    "tradeMeeting",
];

pub const CONST_PARTY_RESTORE_SHIFTED_DELETE_KEYS: [&str; 2] =
    ["pvpEncounter", "coldCompetition"];

#[inline]
pub fn const_party_is_clock_field(key: &str) -> bool {
    CONST_PARTY_CLOCKS.contains(&key)
}

#[inline]
pub fn const_party_shift_clock(value: f64, elapsed: f64) -> f64 {
    if value > 0.0 {
        (value + elapsed).ceil()
    } else {
        value
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ConstPausePartyDecision {
    pub use_party: bool,
    pub previous_takeover: bool,
    pub reject_reason: Option<String>,
}

pub fn const_party_pause_party_decision(
    has_selected_party_id: bool,
    has_party: bool,
    party_status: Option<&str>,
    party_takeover_player_id: f64,
    request_player_id: f64,
) -> ConstPausePartyDecision {
    let previous_takeover = !has_selected_party_id
        && has_party
        && party_status == Some("player_taken_over")
        && party_takeover_player_id == request_player_id;
    let use_party = has_party && (has_selected_party_id || previous_takeover);
    if use_party
        && !previous_takeover
        && !matches!(party_status, Some("active") | Some("hot"))
    {
        return ConstPausePartyDecision {
            use_party,
            previous_takeover,
            reject_reason: Some("party_transition_pending".to_string()),
        };
    }
    ConstPausePartyDecision {
        use_party,
        previous_takeover,
        reject_reason: None,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ConstRestorePlan {
    pub elapsed: f64,
    pub due: f64,
    pub activity: String,
    pub activity_started_at: f64,
    pub clear_party_links: bool,
}

pub fn const_party_restore_plan(
    saved_activity: &str,
    saved_at: f64,
    saved_next_resolve_at: f64,
    saved_activity_started_at: f64,
    has_group_id: bool,
    timestamp: f64,
) -> ConstRestorePlan {
    let elapsed = crate::js_max(0.0, timestamp - saved_at);
    let due = if saved_next_resolve_at != 0.0 && !saved_next_resolve_at.is_nan() {
        crate::js_max(timestamp + 1000.0, saved_next_resolve_at + elapsed).ceil()
    } else {
        timestamp + 1000.0
    };
    let activity = if saved_activity == "following"
        || (!has_group_id && saved_activity == "grouped")
    {
        "hunting"
    } else {
        saved_activity
    }
    .to_string();
    let activity_started_at =
        if saved_activity_started_at != 0.0 && !saved_activity_started_at.is_nan() {
            crate::js_round(saved_activity_started_at + elapsed)
        } else {
            timestamp
        };
    ConstRestorePlan {
        elapsed,
        due,
        activity,
        activity_started_at,
        clear_party_links: !has_group_id,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ConstPartyResumeDue {
    pub elapsed: f64,
    pub next_resolve_at: f64,
}

pub fn const_party_party_resume_due(
    pause_at: f64,
    pause_next_resolve_at: f64,
    timestamp: f64,
) -> ConstPartyResumeDue {
    let elapsed = crate::js_max(0.0, timestamp - pause_at);
    let base = if pause_next_resolve_at != 0.0 && !pause_next_resolve_at.is_nan() {
        pause_next_resolve_at
    } else {
        pause_at
    };
    let next_resolve_at = crate::js_max(timestamp + 1000.0, base + elapsed).ceil();
    ConstPartyResumeDue {
        elapsed,
        next_resolve_at,
    }
}

// ---------------------------------------------------------------------------
// 5. PartyAgreement (`bot_party_agree_*`)
// ---------------------------------------------------------------------------

pub const AGREEMENT_MODES: [&str; 3] = ["need", "random", "turn"];

#[derive(Debug, Clone)]
pub struct HelpDealInput {
    pub payer_id: f64,
    pub item_id: f64,
    pub count: f64,
    pub fee: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HelpAgreement {
    pub payer_id: f64,
    pub item_id: f64,
    pub count: f64,
    pub fee: f64,
    pub remaining: f64,
    pub status: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AgreementProposal {
    pub mode: String,
    pub spoil: String,
    pub cursor: u32,
    pub leader_id: f64,
    pub member_ids: Vec<f64>,
    pub help: Option<HelpAgreement>,
}

#[inline]
fn clamp_trait(v: f64) -> f64 {
    crate::clamp(v, 0.0, 1.0)
}

pub fn agree_propose(
    empathy: f64,
    commitment: f64,
    rng_roll: f64,
    affinity: f64,
    leader_id: f64,
    member_ids: Vec<f64>,
    help_deal: Option<HelpDealInput>,
) -> AgreementProposal {
    let e = clamp_trait(empathy);
    let c = clamp_trait(commitment);
    let weights = [
        1.0 + e + crate::js_max(0.0, affinity),
        1.0 + (1.0 - c),
        1.0 + c,
    ];
    let total_weight = weights[0] + weights[1] + weights[2];
    let mut roll = crate::js_max(0.0, crate::js_min(0.999999, rng_roll)) * total_weight;
    let mut chosen = "turn";
    for (idx, &w) in weights.iter().enumerate() {
        roll -= w;
        if roll < 0.0 {
            chosen = AGREEMENT_MODES[idx];
            break;
        }
    }
    let help = help_deal.and_then(|h| {
        let fee = positive(h.fee).floor();
        if fee > 0.0 && h.item_id > 0.0 {
            Some(HelpAgreement {
                payer_id: h.payer_id,
                item_id: h.item_id,
                count: crate::js_max(1.0, positive(h.count).floor()),
                fee,
                remaining: fee,
                status: "proposed".to_string(),
            })
        } else {
            None
        }
    });
    AgreementProposal {
        mode: chosen.to_string(),
        spoil: "spoiler".to_string(),
        cursor: 0,
        leader_id,
        member_ids,
        help,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecipientSelection {
    pub recipient_idx: Option<u32>,
    pub next_cursor: u32,
    pub refused: bool,
}

fn pick_from_slice<E>(
    rows: &[usize],
    rng_fn: &mut dyn FnMut() -> Result<f64, E>,
) -> Result<usize, E> {
    let roll = rng_fn()?;
    let idx = ((roll * (rows.len() as f64)).floor() as usize).min(rows.len().saturating_sub(1));
    Ok(rows[idx])
}

#[allow(clippy::too_many_arguments)]
pub fn agree_select_recipient<E>(
    mode: &str,
    spoil: Option<&str>,
    has_material_needs: bool,
    party_spoil: bool,
    copies_len: usize,
    source_idx: Option<usize>,
    help_owner_idx: Option<usize>,
    fitting: &[bool],
    cursor_in: u32,
    need_scores_fn: &mut dyn FnMut(&[usize]) -> Result<Vec<f64>, E>,
    rng_fn: &mut dyn FnMut() -> Result<f64, E>,
) -> Result<RecipientSelection, E> {
    agree_select_recipient_by(
        mode,
        spoil,
        has_material_needs,
        party_spoil,
        copies_len,
        source_idx,
        help_owner_idx,
        |i| fitting.get(i).copied().unwrap_or(false),
        cursor_in,
        need_scores_fn,
        rng_fn,
    )
}

/// Capacity may require projecting the bag plus this fight's pending
/// drops. Visit only potential recipients and evaluate each at most once.
#[allow(clippy::too_many_arguments)]
pub fn agree_select_recipient_by<E>(
    mode: &str,
    spoil: Option<&str>,
    has_material_needs: bool,
    party_spoil: bool,
    copies_len: usize,
    source_idx: Option<usize>,
    help_owner_idx: Option<usize>,
    mut fits: impl FnMut(usize) -> bool,
    cursor_in: u32,
    need_scores_fn: &mut dyn FnMut(&[usize]) -> Result<Vec<f64>, E>,
    rng_fn: &mut dyn FnMut() -> Result<f64, E>,
) -> Result<RecipientSelection, E> {
    let accepted = |idx: Option<usize>, next_cursor| RecipientSelection {
        recipient_idx: idx.map(|i| i as u32),
        next_cursor,
        refused: idx.is_none(),
    };
    if copies_len == 0 {
        return Ok(accepted(None, cursor_in));
    }
    let source = source_idx.filter(|&i| i < copies_len);
    if let Some(owner) = help_owner_idx.filter(|&i| i < copies_len) {
        return Ok(accepted(fits(owner).then_some(owner), cursor_in));
    }
    if party_spoil && (spoil == Some("spoiler") || has_material_needs) {
        return Ok(accepted(source.filter(|&i| fits(i)), cursor_in));
    }
    if has_material_needs || mode == "turn" {
        let mut cursor = cursor_in;
        for _ in 0..copies_len {
            let idx = (cursor as usize) % copies_len;
            cursor = cursor.wrapping_add(1);
            if fits(idx) {
                return Ok(accepted(Some(idx), cursor));
            }
        }
        return Ok(accepted(None, cursor));
    }

    // C4 teams have at most nine members. The general policy also serves
    // larger inputs from offline tools, so keep the unlimited fallback.
    let mut inline = [0usize; 9];
    let mut large = Vec::new();
    let mut count = 0;
    for i in 0..copies_len {
        if fits(i) {
            if copies_len <= inline.len() {
                inline[count] = i;
            } else {
                large.push(i);
            }
            count += 1;
        }
    }
    let fitting = if copies_len <= inline.len() {
        &mut inline[..count]
    } else {
        large.as_mut_slice()
    };
    let mut choices = count;
    if mode != "random" {
        let scores = need_scores_fn(fitting)?;
        let best = scores
            .iter()
            .copied()
            .fold(f64::NEG_INFINITY, crate::js_max);
        let mut tied = 0;
        for (i, &score) in scores.iter().take(count).enumerate() {
            if score.is_finite() && score == best {
                fitting[tied] = fitting[i];
                tied += 1;
            }
        }
        if tied > 0 {
            choices = tied;
        } else if source.is_some_and(|id| fitting.contains(&id)) {
            return Ok(accepted(source, cursor_in));
        }
    }
    let idx = if choices == 0 {
        None
    } else {
        Some(pick_from_slice(&fitting[..choices], rng_fn)?)
    };
    Ok(accepted(idx, cursor_in))
}

/// Exact ECMAScript `(fee / 1000000).toFixed(1).replace(/\.0$/, '') + 'kk'`
/// for finite `fee >= 999500`.
fn format_millions_kk(fee: f64) -> String {
    let x = fee / 1_000_000.0;
    if !x.is_finite() {
        return format!("{}kk", js_num_to_string(x));
    }
    if !(0.9..1.0e15).contains(&x) {
        let s = format!("{x:.1}");
        return format!("{}kk", s.strip_suffix(".0").unwrap_or(&s));
    }
    let bits = x.to_bits();
    let exp = (((bits >> 52) & 0x7ff) as i32) - 1023;
    let mant = (bits & ((1u64 << 52) - 1)) | (1u64 << 52);
    let shift = exp - 52;
    let tenths = if shift >= 0 {
        let scaled = (mant as u128) << (shift as u32);
        scaled * 10
    } else {
        let k = (-shift) as u32;
        let lhs = 20u128 * (mant as u128);
        let mut n = (x * 10.0).floor() as u128;
        while n > 0 && lhs < ((2 * n) << k) {
            n -= 1;
        }
        while lhs >= ((2 * n + 2) << k) {
            n += 1;
        }
        if lhs >= ((2 * n + 1) << k) {
            n + 1
        } else {
            n
        }
    };
    let whole = tenths / 10;
    let frac = tenths % 10;
    if frac == 0 {
        format!("{whole}kk")
    } else {
        format!("{whole}.{frac}kk")
    }
}

pub fn agree_fee_text(value: f64) -> String {
    let fee = positive(value).floor();
    if fee < 1000.0 {
        js_num_to_string(fee)
    } else if fee < 999_500.0 {
        let k = crate::js_round(fee / 1000.0);
        format!("{}k", js_num_to_string(k))
    } else {
        format_millions_kk(fee)
    }
}

pub fn agree_describe(
    named_item: Option<&str>,
    destination: Option<&str>,
    place: Option<&str>,
    has_goal_item_id: bool,
    help_fee: f64,
    mode: Option<&str>,
) -> String {
    let named = named_item.filter(|s| !s.is_empty());
    let named_place = destination.filter(|&d| !d.is_empty() && d != "my hunting spot" && Some(d) != place);
    let mut target = String::new();
    if let Some(item_name) = named {
        if help_fee > 0.0 {
            target = format!(
                "need help farming {item_name}, paying {}",
                agree_fee_text(help_fee)
            );
        } else {
            target = match named_place {
                Some(dest) => format!("farming {item_name} in {dest}"),
                None => format!("farming {item_name}"),
            };
        }
    } else if !has_goal_item_id {
        if let Some(dest) = named_place {
            target = format!("heading to {dest}");
        }
    }

    let loot = match mode {
        Some("need") => Some("loot by need"),
        Some("random") => Some("loot random"),
        Some("turn") => Some("loot by turn"),
        _ => None,
    };

    match (target.is_empty(), loot) {
        (true, None) => String::new(),
        (false, None) => target,
        (true, Some(l)) => l.to_string(),
        (false, Some(l)) => format!("{target}, {l}"),
    }
}

#[allow(clippy::too_many_arguments)]
pub fn agree_formation_text(
    name: &str,
    place: &str,
    named_item: Option<&str>,
    destination: Option<&str>,
    has_goal_item_id: bool,
    help_fee: f64,
    mode: Option<&str>,
) -> String {
    let clause = agree_describe(
        named_item,
        destination,
        Some(place),
        has_goal_item_id,
        help_fee,
        mode,
    );
    if clause.is_empty() {
        format!("{name} formed a party at {place}.")
    } else {
        format!("{name} formed a party at {place}: {clause}.")
    }
}

// ---------------------------------------------------------------------------
// Unit Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn make_cand(id: f64, level: f64, role: &str) -> CompCandidate {
        CompCandidate {
            character_id: id,
            level,
            role: role.to_string(),
            clan_id: 0.0,
            party_history: Vec::new(),
            has_persona: false,
            sociability: 0.5,
            ambition: 0.5,
            empathy: 0.5,
            commitment: 0.5,
            caution: 0.5,
        }
    }

    fn no_mem(_a: usize, _b: usize) -> Result<f64, ()> {
        Ok(0.0)
    }

    #[test]
    fn test_comp_role_and_coverage() {
        assert_eq!(comp_role_for_state(true, Some("crafter")), "spoiler");
        assert_eq!(comp_role_for_state(false, Some("crafter")), "dps");
        assert_eq!(comp_role_for_state(false, None), "dps");
        assert_eq!(comp_role_for_state(false, Some("mage")), "mage");
        assert_eq!(
            comp_support_role(false, false, Some("healer")),
            Some("healer".to_string())
        );
        assert_eq!(comp_support_role(true, false, Some("healer")), None);
        assert_eq!(comp_support_role(false, false, Some("dps")), None);

        let cov = comp_role_coverage([
            (false, Some("tank")),
            (false, Some("mage")),
            (false, Some("crafter")),
            (false, Some("dps")),
        ]);
        assert_eq!(
            cov,
            vec![
                RoleCount {
                    role: "tank".to_string(),
                    count: 1
                },
                RoleCount {
                    role: "mage".to_string(),
                    count: 1
                },
                RoleCount {
                    role: "dps".to_string(),
                    count: 2
                },
            ]
        );
    }

    #[test]
    fn test_comp_shares_experience_beginners() {
        // Canonical C4 v2.1: gap >= 20 excludes from bonus count; small gaps share.
        assert!(comp_shares_experience(&[1.0, 4.0]));
        assert!(!comp_shares_experience(&[1.0, 21.0]));
        assert!(comp_shares_experience(&[20.0, 21.0, 19.0]));
        assert!(comp_shares_experience(&[1.0]));
        assert!(!comp_shares_experience(&[f64::NAN, 10.0]));
    }

    #[test]
    fn test_comp_select_members_and_recruits() {
        let candidates = vec![
            make_cand(1.0, 20.0, "dps"),
            make_cand(2.0, 20.0, "healer"),
            make_cand(3.0, 21.0, "tank"),
            make_cand(4.0, 19.0, "buffer"),
            make_cand(5.0, 20.0, "mage"),
            make_cand(6.0, 28.0, "dps"),
        ];
        let picked = comp_select_members(&candidates, 2.0, 5.0, 4.0, false, None, false, &mut no_mem)
            .unwrap();
        let ids: Vec<f64> = picked.iter().map(|&i| candidates[i].character_id).collect();
        assert_eq!(ids.len(), 5);
        assert!(ids.contains(&2.0));
        assert!(ids.contains(&3.0));
        assert!(ids.contains(&4.0));
        assert!(!ids.contains(&6.0));

        let leaders = vec![
            LeaderCandidate {
                is_spoiler: false,
                explicit_role: Some("dps".to_string()),
                level: 25.0,
                character_id: 1.0,
            },
            LeaderCandidate {
                is_spoiler: false,
                explicit_role: Some("tank".to_string()),
                level: 21.0,
                character_id: 3.0,
            },
        ];
        assert_eq!(comp_choose_leader(&leaders), Some(1));

        let all = vec![
            make_cand(21.0, 15.0, "tank"),
            make_cand(22.0, 15.0, "healer"),
            make_cand(23.0, 15.0, "dps"),
            make_cand(24.0, 15.0, "buffer"),
            make_cand(25.0, 23.0, "buffer"),
        ];
        let rec = comp_select_recruits(&all, 2, 5.0, 4.0, Some(0), false, &mut no_mem).unwrap();
        let rec_ids: Vec<f64> = rec.iter().map(|&i| all[2 + i].character_id).collect();
        assert_eq!(rec_ids, vec![24.0, 23.0]);
    }

    #[test]
    fn test_comp_nan_range_and_neg_zero_key() {
        let mut c1 = make_cand(-0.0, 20.0, "dps");
        c1.character_id = -0.0;
        let c2 = make_cand(0.0, 20.0, "healer");
        assert_eq!(f64_key(c1.character_id), f64_key(c2.character_id));
        let picked = comp_select_members(
            &[make_cand(1.0, 20.0, "dps"), make_cand(2.0, 20.0, "healer")],
            2.0,
            5.0,
            f64::NAN,
            false,
            None,
            false,
            &mut no_mem,
        )
        .unwrap();
        // With NaN levelRange, anchor's own |lv - lv| <= NaN is false -> empty -> minSize=2 fails
        assert!(picked.is_empty());
    }

    #[test]
    fn test_goal_policy() {
        assert_eq!(goal_peer_key(&[30.0, 10.0, 20.0]), "10:20:30");
        assert_eq!(goal_peer_key(&[f64::NAN, 5.0]), "5:NaN");
        let p = goal_participation(
            GoalDeclarationInput {
                character_id: 1.0,
                wish_focus_0: None,
                request_spot_id: Some("cruma".to_string()),
                plan_next_spot_id: None,
                state_spot_id: None,
                request_npc_id: 0.0,
                plan_next_npc_id: 0.0,
                request_item_id: 0.0,
                plan_next_item_id: 0.0,
                request_reason: None,
                plan_status: Some("active".to_string()),
            },
            0.5,
            0.5,
            0.5,
            0.5,
            0.0,
        );
        assert!((p.probability - 7.0 / 12.0).abs() < 1e-12);
        assert!(p.accept);
        assert_eq!(p.goal.need, "gear_acquisition");
        assert!(goal_verdict_free(true, None));
        assert!(goal_verdict_free(false, Some("raid")));
        assert!(!goal_verdict_free(false, Some("party")));

        // previous_spot_id=None must NOT match g.spot_id=None (must pick goals[0]).
        let joint_res = goal_joint(
            vec![
                GoalDeclarationInput {
                    character_id: 1.0,
                    wish_focus_0: None,
                    request_spot_id: Some("spot_a".to_string()),
                    plan_next_spot_id: None,
                    state_spot_id: None,
                    request_npc_id: 0.0,
                    plan_next_npc_id: 0.0,
                    request_item_id: 0.0,
                    plan_next_item_id: 0.0,
                    request_reason: None,
                    plan_status: None,
                },
                GoalDeclarationInput {
                    character_id: 2.0,
                    wish_focus_0: None,
                    request_spot_id: None,
                    plan_next_spot_id: None,
                    state_spot_id: None,
                    request_npc_id: 0.0,
                    plan_next_npc_id: 0.0,
                    request_item_id: 0.0,
                    plan_next_item_id: 0.0,
                    request_reason: None,
                    plan_status: None,
                },
            ],
            None,
            false,
            None,
            None,
        );
        let obj = joint_res.objective.unwrap();
        assert_eq!(obj.character_id, Some(1.0));
        assert_eq!(obj.spot_id, Some("spot_a".to_string()));
    }

    #[test]
    fn test_market_break() {
        assert_eq!(
            break_floor_need_reason(Some("unload"), Some("no_slot")),
            Some("inventory_capacity".to_string())
        );
        assert_eq!(
            break_floor_need_reason(Some("unload"), Some("overweight")),
            Some("inventory_overweight".to_string())
        );
        assert_eq!(break_floor_need_reason(Some("rest"), Some("no_slot")), None);
        assert!(break_held(200.0, 100.0));
        assert!(!break_held(f64::NAN, 100.0));
        assert!(break_should_strip_started_trip(
            Some("hunting"),
            Some("traveling")
        ));
        assert!(!break_should_strip_started_trip(
            Some("traveling"),
            Some("traveling")
        ));

        let meet = CanMeetInput {
            party_status: Some("active".to_string()),
            leader_id: 1.0,
            member_id: 2.0,
            member_role: "dps".to_string(),
            objective_priority: Some("preferred".to_string()),
            has_clan_goal_key: false,
            has_raid_boss: false,
            has_opportunistic_raid: false,
            objective_source_kind: None,
            is_material_objective: false,
            has_forming: false,
            has_travel: false,
            has_war_operation: false,
            has_raid_encounter: false,
            has_pending_recruits: false,
            help_status: None,
            has_pending_absence: false,
            member_in_roster: true,
            roster_len: 3,
            party_min_size: 2.0,
            members: vec![
                CanMeetMember {
                    exists: true,
                    character_id: 1.0,
                    same_party_id: true,
                    phase: Some("cold".to_string()),
                    hp: 100.0,
                    activity: Some("hunting".to_string()),
                    has_travel: false,
                    has_pvp_encounter: false,
                    has_player_party_takeover: false,
                    has_party_market_return: false,
                    has_trade_meeting: false,
                    same_meeting_id: false,
                    role: "tank".to_string(),
                },
                CanMeetMember {
                    exists: true,
                    character_id: 2.0,
                    same_party_id: true,
                    phase: Some("cold".to_string()),
                    hp: 100.0,
                    activity: Some("grouped".to_string()),
                    has_travel: false,
                    has_pvp_encounter: false,
                    has_player_party_takeover: false,
                    has_party_market_return: false,
                    has_trade_meeting: true,
                    same_meeting_id: true,
                    role: "dps".to_string(),
                },
                CanMeetMember {
                    exists: true,
                    character_id: 3.0,
                    same_party_id: true,
                    phase: Some("cold".to_string()),
                    hp: 100.0,
                    activity: Some("grouped".to_string()),
                    has_travel: false,
                    has_pvp_encounter: false,
                    has_player_party_takeover: false,
                    has_party_market_return: false,
                    has_trade_meeting: false,
                    same_meeting_id: false,
                    role: "healer".to_string(),
                },
            ],
        };
        assert!(break_can_meet(&meet));
        let mut nan_hp = meet.clone();
        nan_hp.members[2].hp = f64::NAN;
        assert!(!break_can_meet(&nan_hp));
    }

    #[test]
    fn test_const_party_clocks_and_restore() {
        assert!(const_party_is_clock_field("restUntil"));
        assert!(!const_party_is_clock_field("level"));
        assert_eq!(const_party_shift_clock(100.2, 50.0), 151.0);
        assert_eq!(const_party_shift_clock(0.0, 50.0), 0.0);
        assert_eq!(const_party_shift_clock(-5.0, 50.0), -5.0);

        let r = const_party_restore_plan("following", 1000.0, 2500.5, 900.4, false, 5000.0);
        assert_eq!(r.elapsed, 4000.0);
        assert_eq!(r.due, 6501.0);
        assert_eq!(r.activity, "hunting");
        assert_eq!(r.activity_started_at, 4900.0);
        assert!(r.clear_party_links);
    }

    #[test]
    fn test_agreement_fee_text_to_fixed_parity() {
        assert_eq!(agree_fee_text(500.0), "500");
        assert_eq!(agree_fee_text(30_000.0), "30k");
        assert_eq!(agree_fee_text(999_499.0), "999k");
        assert_eq!(agree_fee_text(999_500.0), "1kk");
        assert_eq!(agree_fee_text(999_999.0), "1kk");
        assert_eq!(agree_fee_text(1_150_000.0), "1.1kk");
        assert_eq!(agree_fee_text(1_250_000.0), "1.3kk");
        assert_eq!(agree_fee_text(2_000_000.0), "2kk");
        assert_eq!(agree_fee_text(f64::INFINITY), "Infinitykk");

        assert_eq!(
            agree_formation_text(
                "Beto",
                "Cruma Tower",
                Some("Karik Horn"),
                Some("Cruma Tower"),
                true,
                0.0,
                Some("turn"),
            ),
            "Beto formed a party at Cruma Tower: farming Karik Horn, loot by turn."
        );
        assert_eq!(
            agree_describe(Some("Karik Horn"), None, None, true, 30_000.0, Some("need")),
            "need help farming Karik Horn, paying 30k, loot by need"
        );
    }

    #[test]
    fn recipient_checks_stop_as_soon_as_the_rules_allow() {
        for (mode, n, owner, spoil, trials, picked) in [
            ("turn", 9, None, false, 2, 1),
            ("need", 9, Some(7), false, 1, 7),
            ("random", 9, None, true, 1, 4),
            ("random", 9, None, false, 9, 5),
            ("need", 14, None, false, 14, 7),
        ] {
            let mut visited = Vec::new();
            let r = agree_select_recipient_by::<()>(
                mode,
                Some("spoiler"),
                false,
                spoil,
                n,
                Some(4),
                owner,
                |i| {
                    assert!(!visited.contains(&i));
                    visited.push(i);
                    i != 0
                },
                0,
                &mut |rows| Ok(vec![1.; rows.len()]),
                &mut || Ok(0.5),
            )
            .unwrap();
            assert_eq!((visited.len(), r.recipient_idx), (trials, Some(picked)));
        }
    }

    #[test]
    fn test_agreement_select_recipient_edge_cases() {
        let rng_calls = std::cell::Cell::new(0usize);
        let mut rng = || -> Result<f64, ()> {
            rng_calls.set(rng_calls.get() + 1);
            Ok(0.0)
        };
        let mut no_scores = |_: &[usize]| -> Result<Vec<f64>, ()> { Ok(Vec::new()) };

        // Turn mode with no fitting members still advances cursor by copies_len
        let r = agree_select_recipient(
            "turn",
            Some("spoiler"),
            false,
            false,
            3,
            Some(0),
            None,
            &[false, false, false],
            1,
            &mut no_scores,
            &mut rng,
        )
        .unwrap();
        assert_eq!(r.recipient_idx, None);
        assert_eq!(r.next_cursor, 4);
        assert!(r.refused);
        assert_eq!(rng_calls.get(), 0);

        // Need mode with -Infinity scores falls back to source when source fits, without calling rng
        let mut inf_scores = |idxs: &[usize]| -> Result<Vec<f64>, ()> {
            Ok(vec![f64::NEG_INFINITY; idxs.len()])
        };
        let r2 = agree_select_recipient(
            "need",
            Some("spoiler"),
            false,
            false,
            2,
            Some(0),
            None,
            &[true, true],
            0,
            &mut inf_scores,
            &mut rng,
        )
        .unwrap();
        assert_eq!(r2.recipient_idx, Some(0));
        assert!(!r2.refused);
        assert_eq!(rng_calls.get(), 0);

        // Need mode with NaN score ignores tied and falls back to source if fitting
        let mut nan_scores = |_: &[usize]| -> Result<Vec<f64>, ()> { Ok(vec![5.0, f64::NAN]) };
        let r3 = agree_select_recipient(
            "need",
            Some("spoiler"),
            false,
            false,
            2,
            Some(1),
            None,
            &[true, true],
            0,
            &mut nan_scores,
            &mut rng,
        )
        .unwrap();
        assert_eq!(r3.recipient_idx, Some(1));
        assert_eq!(rng_calls.get(), 0);

        // copies_len == 0 safely refuses without modulo by zero
        let r4 = agree_select_recipient(
            "turn",
            Some("spoiler"),
            false,
            false,
            0,
            None,
            None,
            &[],
            3,
            &mut no_scores,
            &mut rng,
        )
        .unwrap();
        assert_eq!(r4.recipient_idx, None);
        assert_eq!(r4.next_cursor, 3);
        assert!(r4.refused);
    }
}
