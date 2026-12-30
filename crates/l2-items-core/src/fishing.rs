#![forbid(unsafe_code)]
//! Pure-safe Lineage 2 Chronicle 4 fishing rules (`fishing.rod_and_shot`,
//! `fishing.activity`): rod/shot/lure classification, shot charge state machine,
//! start preconditions, bite/fight HP/regen/pump/reel resolution, and catch
//! selection into real extractable fish items.

/// Active skill: Fishing (cast line / cancel).
pub const SKILL_FISHING: i32 = 1312;
/// Active skill: Pumping (pull when fish is resting).
pub const SKILL_PUMPING: i32 = 1313;
/// Active skill: Reeling (wind when fish is pulling).
pub const SKILL_REELING: i32 = 1314;
/// Passive skill: Fishing Expertise (determines fish grade/level tier).
pub const SKILL_FISHING_EXPERTISE: i32 = 1315;

/// C4 `p_fishing_mastery` bonus power by Fishing Expertise (`1315`) level `1..=27`.
pub const FISHING_MASTERY_POWER_BY_LEVEL: [f64; 27] = [
    0.66, 0.9375, 1.26, 1.55, 1.70, 1.85, 2.00, 2.15, 2.30, 2.45, 2.60, 2.75, 2.90, 3.05, 3.20,
    3.35, 3.50, 3.65, 3.80, 3.95, 4.10, 4.25, 4.40, 4.55, 4.70, 4.85, 5.00,
];

/// Returns the C4 `p_fishing_mastery` additive power for Fishing Expertise level `1..=27`
/// (`0.0` when unlearned / `level <= 0`, clamped at level `27`).
#[inline]
pub fn fishing_mastery_power(level: i32) -> f64 {
    if level <= 0 {
        return 0.0;
    }
    let idx = (level as usize).saturating_sub(1).min(FISHING_MASTERY_POWER_BY_LEVEL.len() - 1);
    FISHING_MASTERY_POWER_BY_LEVEL[idx]
}

/// All C4 fishing rod item IDs in ascending order.
pub const FISHING_ROD_IDS: [i32; 7] = [6529, 6530, 6531, 6532, 6533, 6534, 7560];
/// All C4 fishing shot item IDs in grade order (none..=s).
pub const FISHING_SHOT_IDS: [i32; 6] = [6535, 6536, 6537, 6538, 6539, 6540];
/// All C4 fishing shot skill IDs in grade order (none..=s).
pub const FISHING_SHOT_SKILL_IDS: [i32; 6] = [2181, 2182, 2183, 2184, 2185, 2186];
/// All C4 fishing monster (`fishing_blocker`) NPC template IDs (`Lv10..=Lv80`).
pub const FISHING_MONSTER_IDS: [u32; 8] = [13245, 13246, 13247, 13248, 13249, 13250, 13251, 13252];
/// Probability of hooking a fishing monster ambush upon landing a catch.
pub const FISHING_MONSTER_SPAWN_CHANCE: f64 = 0.05;

/// Resolves the C4 fishing monster NPC template ID (`13245..=13252`) for a caught fish level.
#[inline]
pub const fn fishing_monster_id_for_level(fish_level: i32) -> u32 {
    match fish_level {
        ..=15 => 13245,
        16..=25 => 13246,
        26..=35 => 13247,
        36..=45 => 13248,
        46..=55 => 13249,
        56..=65 => 13250,
        66..=75 => 13251,
        _ => 13252,
    }
}

/// Returns `Some(npc_self_id)` when a catch roll triggers a C4 fishing monster spawn.
#[inline]
pub fn roll_fishing_monster_spawn(fish_level: i32, rng: f64) -> Option<u32> {
    if rng.is_finite() && (0.0..FISHING_MONSTER_SPAWN_CHANCE).contains(&rng) {
        Some(fishing_monster_id_for_level(fish_level))
    } else {
        None
    }
}

/// Base bite wait duration range in seconds (`WaitingForBite` phase).
pub const FISHING_WAIT_MIN_SEC: u32 = 5;
pub const FISHING_WAIT_MAX_SEC: u32 = 15;
/// Base fight duration in seconds before line timeout.
pub const FISHING_FIGHT_DURATION_SEC: u32 = 60;
/// Maximum allowed consecutive/accumulated penalty before the line breaks.
pub const FISHING_MAX_PENALTY: i32 = 3;

/// C4 crystal grade for fishing rods and fishing shots.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FishingGrade {
    None,
    D,
    C,
    B,
    A,
    S,
}

impl FishingGrade {
    /// Parses a lowercase or uppercase grade string (`"none"`, `"d"`, ..., `"s"`).
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "none" | "ng" | "no" => Some(Self::None),
            "d" => Some(Self::D),
            "c" => Some(Self::C),
            "b" => Some(Self::B),
            "a" => Some(Self::A),
            "s" => Some(Self::S),
            _ => None,
        }
    }

    /// Lowercase canonical grade label matching oracle vectors.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::D => "d",
            Self::C => "c",
            Self::B => "b",
            Self::A => "a",
            Self::S => "s",
        }
    }

    /// Base pumping/reeling effectiveness bonus for this rod grade.
    pub const fn rod_power(self) -> i32 {
        match self {
            Self::None => 20,
            Self::D => 30,
            Self::C => 45,
            Self::B => 60,
            Self::A => 78,
            Self::S => 95,
        }
    }

    /// Fishing shot item skill ID corresponding to this grade (`2181..=2186`).
    pub const fn shot_skill_id(self) -> i32 {
        FISHING_SHOT_SKILL_IDS[self as usize]
    }
}

/// Returns the C4 grade of a fishing rod item ID, or `None` if not a fishing rod.
pub const fn fishing_rod_grade(self_id: i32) -> Option<FishingGrade> {
    match self_id {
        6529 | 7560 => Some(FishingGrade::None),
        6530 => Some(FishingGrade::D),
        6531 => Some(FishingGrade::C),
        6532 => Some(FishingGrade::B),
        6533 => Some(FishingGrade::A),
        6534 => Some(FishingGrade::S),
        _ => None,
    }
}

/// Returns the C4 grade of a fishing shot item ID, or `None` if not a fishing shot.
pub const fn fishing_shot_grade(self_id: i32) -> Option<FishingGrade> {
    match self_id {
        6535 => Some(FishingGrade::None),
        6536 => Some(FishingGrade::D),
        6537 => Some(FishingGrade::C),
        6538 => Some(FishingGrade::B),
        6539 => Some(FishingGrade::A),
        6540 => Some(FishingGrade::S),
        _ => None,
    }
}

/// Returns the charge skill ID (`2181..=2186`) for a fishing shot item ID.
pub const fn fishing_shot_skill_id(self_id: i32) -> Option<i32> {
    match fishing_shot_grade(self_id) {
        Some(grade) => Some(FISHING_SHOT_SKILL_IDS[grade as usize]),
        None => None,
    }
}

/// Returns `true` for C4 fishing lure item IDs.
pub const fn is_fishing_lure(self_id: i32) -> bool {
    matches!(self_id, 6519..=6528 | 7610..=7613 | 7807..=7809)
}

/// Returns `true` for C4 fishing active skills (`1312` Fishing, `1313` Pumping, `1314` Reeling).
pub const fn is_fishing_active_skill(skill_id: i32) -> bool {
    matches!(skill_id, SKILL_FISHING | SKILL_PUMPING | SKILL_REELING)
}

/// Returns `true` for known C4 Fisherman Guild Member NPC template IDs (`8562..=8579`).
pub const fn is_fisherman_npc(npc_self_id: u32) -> bool {
    matches!(npc_self_id, 8562..=8579)
}

/// Pure outcome of attempting to charge a fishing rod with a fishing shot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FishingShotOutcome {
    pub consumed: bool,
    pub rod_charged: bool,
    pub item_retained: bool,
    pub skill_started_broadcast: bool,
}

/// Evaluates the C4 fishing shot charge state machine (`fishing.rod_and_shot`).
pub fn try_charge_fishing_shot(
    has_rod: bool,
    rod_grade: Option<FishingGrade>,
    shot_grade: FishingGrade,
    rod_charged: bool,
) -> FishingShotOutcome {
    let ok = has_rod && !rod_charged && rod_grade == Some(shot_grade);
    FishingShotOutcome {
        consumed: ok,
        rod_charged: ok,
        item_retained: !ok,
        skill_started_broadcast: ok,
    }
}

/// Preconditions checked when starting a fishing cast (`SKILL_FISHING`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FishingStartInput {
    pub is_alive: bool,
    pub is_busy: bool,
    pub already_fishing: bool,
    pub in_water: bool,
    pub rod_item_id: Option<i32>,
    pub lure_item_id: Option<i32>,
}

/// Rejection reason for [`validate_fishing_start`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FishingStartError {
    Dead,
    Busy,
    AlreadyFishing,
    NotNearWater,
    NoRod,
    NoLure,
}

impl FishingStartError {
    pub const fn message(self) -> &'static str {
        match self {
            Self::Dead => "You cannot fish while dead.",
            Self::Busy => "You cannot fish while performing another action.",
            Self::AlreadyFishing => "You are already fishing.",
            Self::NotNearWater => "You can't fish here. Move closer to water.",
            Self::NoRod => "You need to equip a fishing rod to fish.",
            Self::NoLure => "You need to equip a lure before you can fish.",
        }
    }
}

/// Validates all preconditions for starting a fishing session.
pub fn validate_fishing_start(input: FishingStartInput) -> Result<FishingGrade, FishingStartError> {
    if !input.is_alive {
        return Err(FishingStartError::Dead);
    }
    if input.already_fishing {
        return Err(FishingStartError::AlreadyFishing);
    }
    if input.is_busy {
        return Err(FishingStartError::Busy);
    }
    if !input.in_water {
        return Err(FishingStartError::NotNearWater);
    }
    let Some(rod_id) = input.rod_item_id else {
        return Err(FishingStartError::NoRod);
    };
    let Some(grade) = fishing_rod_grade(rod_id) else {
        return Err(FishingStartError::NoRod);
    };
    let Some(lure_id) = input.lure_item_id else {
        return Err(FishingStartError::NoLure);
    };
    if !is_fishing_lure(lure_id) {
        return Err(FishingStartError::NoLure);
    }
    Ok(grade)
}

/// Current phase of a fishing minigame session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FishingPhase {
    WaitingForBite,
    Fighting,
    Resolved,
}

/// Current fish movement state during [`FishingPhase::Fighting`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FishBehavior {
    /// Fish is resting: **Pumping** (`1313`) deals damage; Reeling penalizes.
    Resting,
    /// Fish is pulling hard: **Reeling** (`1314`) deals damage; Pumping penalizes.
    Pulling,
}

impl FishBehavior {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Resting => "resting",
            Self::Pulling => "pulling",
        }
    }
}

/// Outcome of advancing a [`FishingFightState`] by 1 second.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FishingTickOutcome {
    StillWaiting,
    FishHooked { behavior: FishBehavior, fish_hp: i32 },
    Fighting { behavior: FishBehavior, fish_hp: i32, time_left_sec: u32 },
    EscapedTimeout,
    EscapedLineBreak,
    AlreadyResolved,
}

/// Outcome of applying Pumping (`1313`) or Reeling (`1314`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FishingActionOutcome {
    Hit {
        damage: i32,
        fish_hp: i32,
        shot_used: bool,
    },
    Caught {
        fish_level: i32,
        fish_item_id: u32,
        damage: i32,
        shot_used: bool,
    },
    WrongPhasePenalty {
        regen: i32,
        fish_hp: i32,
        penalty: i32,
        line_broke: bool,
    },
    NotFighting,
}

/// Pure state machine for one active fishing minigame fight.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FishingFightState {
    pub fish_level: i32,
    pub max_hp: i32,
    pub hp: i32,
    /// Fractional remaining fish HP in millionths (`0..1_000_000`) so
    /// `p_fishing_mastery` (`1315`) bonuses like Lv1 (`0.66`) and Lv2 (`0.9375`)
    /// never truncate to zero while keeping `Eq` derived cleanly.
    hp_frac_micros: u32,
    pub wait_remaining_sec: u32,
    pub time_remaining_sec: u32,
    pub phase: FishingPhase,
    pub behavior: FishBehavior,
    pub shot_charged: bool,
    pub penalty_count: i32,
    pub regen_per_sec: i32,
    pub elapsed_ticks: u32,
}

impl FishingFightState {
    /// Creates a new fishing cast waiting for a bite.
    /// `rng` is expected in `[0.0, 1.0)`.
    pub fn new_waiting(fish_level: i32, shot_charged: bool, rng: f64) -> Self {
        let clamped_level = fish_level.clamp(1, 80);
        let r = if rng.is_finite() {
            rng.clamp(0.0, 0.999_999)
        } else {
            0.5
        };
        let wait_span = FISHING_WAIT_MAX_SEC.saturating_sub(FISHING_WAIT_MIN_SEC) + 1;
        let wait_remaining_sec = FISHING_WAIT_MIN_SEC + (r * f64::from(wait_span)) as u32;
        let max_hp = fish_max_hp(clamped_level);
        let regen_per_sec = (2 + clamped_level / 12).max(1);
        Self {
            fish_level: clamped_level,
            max_hp,
            hp: max_hp,
            hp_frac_micros: 0,
            wait_remaining_sec,
            time_remaining_sec: FISHING_FIGHT_DURATION_SEC,
            phase: FishingPhase::WaitingForBite,
            behavior: FishBehavior::Resting,
            shot_charged,
            penalty_count: 0,
            regen_per_sec,
            elapsed_ticks: 0,
        }
    }

    /// Advances the fishing session by 1 second.
    pub fn tick_second(&mut self, rng: f64) -> FishingTickOutcome {
        self.elapsed_ticks = self.elapsed_ticks.saturating_add(1);
        let r = if rng.is_finite() {
            rng.clamp(0.0, 0.999_999)
        } else {
            0.5
        };
        match self.phase {
            FishingPhase::Resolved => FishingTickOutcome::AlreadyResolved,
            FishingPhase::WaitingForBite => {
                if self.wait_remaining_sec <= 1 {
                    self.wait_remaining_sec = 0;
                    self.phase = FishingPhase::Fighting;
                    self.behavior = if r < 0.5 {
                        FishBehavior::Resting
                    } else {
                        FishBehavior::Pulling
                    };
                    FishingTickOutcome::FishHooked {
                        behavior: self.behavior,
                        fish_hp: self.hp,
                    }
                } else {
                    self.wait_remaining_sec -= 1;
                    FishingTickOutcome::StillWaiting
                }
            }
            FishingPhase::Fighting => {
                if self.time_remaining_sec <= 1 {
                    self.time_remaining_sec = 0;
                    self.phase = FishingPhase::Resolved;
                    return FishingTickOutcome::EscapedTimeout;
                }
                self.time_remaining_sec -= 1;
                if self.penalty_count >= FISHING_MAX_PENALTY {
                    self.phase = FishingPhase::Resolved;
                    return FishingTickOutcome::EscapedLineBreak;
                }
                // Fish regenerates while pulling, and periodically toggles state.
                if self.behavior == FishBehavior::Pulling {
                    self.hp = (self.hp + self.regen_per_sec).min(self.max_hp);
                    if self.hp >= self.max_hp {
                        self.hp_frac_micros = 0;
                    }
                }
                if r < 0.35 {
                    self.behavior = match self.behavior {
                        FishBehavior::Resting => FishBehavior::Pulling,
                        FishBehavior::Pulling => FishBehavior::Resting,
                    };
                }
                FishingTickOutcome::Fighting {
                    behavior: self.behavior,
                    fish_hp: self.hp,
                    time_left_sec: self.time_remaining_sec,
                }
            }
        }
    }

    /// Applies **Pumping** (`1313`) — effective while fish is [`FishBehavior::Resting`].
    pub fn apply_pump(
        &mut self,
        skill_level: i32,
        rod_grade: FishingGrade,
        rng: f64,
    ) -> FishingActionOutcome {
        self.apply_action(FishBehavior::Resting, skill_level, rod_grade, 0.0, rng)
    }

    /// Applies **Pumping** (`1313`) including the actor's `p_fishing_mastery` (`1315`) bonus.
    pub fn apply_pump_with_mastery(
        &mut self,
        skill_level: i32,
        rod_grade: FishingGrade,
        expertise_level: i32,
        rng: f64,
    ) -> FishingActionOutcome {
        self.apply_action(
            FishBehavior::Resting,
            skill_level,
            rod_grade,
            fishing_mastery_power(expertise_level),
            rng,
        )
    }

    /// Applies **Reeling** (`1314`) — effective while fish is [`FishBehavior::Pulling`].
    pub fn apply_reel(
        &mut self,
        skill_level: i32,
        rod_grade: FishingGrade,
        rng: f64,
    ) -> FishingActionOutcome {
        self.apply_action(FishBehavior::Pulling, skill_level, rod_grade, 0.0, rng)
    }

    /// Applies **Reeling** (`1314`) including the actor's `p_fishing_mastery` (`1315`) bonus.
    pub fn apply_reel_with_mastery(
        &mut self,
        skill_level: i32,
        rod_grade: FishingGrade,
        expertise_level: i32,
        rng: f64,
    ) -> FishingActionOutcome {
        self.apply_action(
            FishBehavior::Pulling,
            skill_level,
            rod_grade,
            fishing_mastery_power(expertise_level),
            rng,
        )
    }

    /// Returns the remaining fish HP including fractional `p_fishing_mastery` (`1315`) progress.
    pub fn exact_hp(&self) -> f64 {
        (self.hp as f64 + f64::from(self.hp_frac_micros) / 1_000_000.0)
            .clamp(0.0, self.max_hp as f64)
    }

    fn set_exact_hp(&mut self, after_exact: f64) {
        let clamped = after_exact.clamp(0.0, self.max_hp as f64);
        let mut new_hp = clamped.floor() as i32;
        if new_hp == 0 || new_hp >= self.max_hp {
            self.hp = new_hp;
            self.hp_frac_micros = 0;
            return;
        }
        let micros = ((clamped - f64::from(new_hp)) * 1_000_000.0).round() as u32;
        if micros >= 1_000_000 {
            new_hp = (new_hp + 1).min(self.max_hp);
            self.hp = new_hp;
            self.hp_frac_micros = 0;
        } else {
            self.hp = new_hp;
            self.hp_frac_micros = micros;
        }
    }

    fn apply_action(
        &mut self,
        expected_behavior: FishBehavior,
        skill_level: i32,
        rod_grade: FishingGrade,
        mastery_bonus: f64,
        rng: f64,
    ) -> FishingActionOutcome {
        if self.phase != FishingPhase::Fighting {
            return FishingActionOutcome::NotFighting;
        }
        let lvl = skill_level.max(1);
        let bonus = if mastery_bonus.is_finite() && mastery_bonus > 0.0 {
            mastery_bonus
        } else {
            0.0
        };
        let base_power_f64 = (rod_grade.rod_power() + lvl * 8) as f64 + bonus;
        let hp_before = self.hp;
        let hp_exact = self.exact_hp();
        if self.behavior == expected_behavior {
            let shot_used = self.shot_charged;
            self.shot_charged = false;
            let mult = if shot_used { 2.0 } else { 1.0 };
            let damage_exact = (base_power_f64 * mult).max(1.0);
            self.set_exact_hp(hp_exact - damage_exact);
            let damage = (hp_before - self.hp).max(0);
            self.penalty_count = (self.penalty_count - 1).max(0);
            if self.hp == 0 {
                self.phase = FishingPhase::Resolved;
                let fish_item_id = resolve_fish_catch_item(self.fish_level, rng);
                return FishingActionOutcome::Caught {
                    fish_level: self.fish_level,
                    fish_item_id,
                    damage,
                    shot_used,
                };
            }
            FishingActionOutcome::Hit {
                damage,
                fish_hp: self.hp,
                shot_used,
            }
        } else {
            let regen_exact = (base_power_f64 / 3.0).max(5.0);
            self.set_exact_hp(hp_exact + regen_exact);
            let regen = (self.hp - hp_before).max(regen_exact.floor() as i32);
            self.penalty_count = self.penalty_count.saturating_add(1);
            let line_broke = self.penalty_count >= FISHING_MAX_PENALTY;
            if line_broke {
                self.phase = FishingPhase::Resolved;
            }
            FishingActionOutcome::WrongPhasePenalty {
                regen,
                fish_hp: self.hp,
                penalty: self.penalty_count,
                line_broke,
            }
        }
    }
}

/// Computes fish maximum HP from target fish level (`1..=80`).
pub const fn fish_max_hp(fish_level: i32) -> i32 {
    let lvl = if fish_level < 1 {
        1
    } else if fish_level > 80 {
        80
    } else {
        fish_level
    };
    60 + lvl * 12
}

/// Returns `true` for extractable fish item IDs emitted by [`resolve_fish_catch_item`].
pub const fn is_extractable_fish_item(self_id: u32) -> bool {
    matches!(self_id, 6411..=6431 | 6480..=6482 | 7757)
}

/// Returns the quest treasure chest item ID caught when reeling in a catch
/// with a Chronicle 4 special bait lure (`7610..=7613`), or `None` for normal lures.
pub const fn special_lure_chest_item(lure_item_id: u32) -> Option<u32> {
    match lure_item_id {
        7610 => Some(7614), // Wind Fishing Lure -> Chest Caught by Wind Fishing Lure
        7611 => Some(7615), // Icy Air Fishing Lure -> Chest Caught by Icy Air Fishing Lure
        7612 => Some(7616), // Earth Fishing Lure -> Chest Caught by Earth Fishing Lure
        7613 => Some(7617), // Flaming Fishing Lure -> Chest Caught by using a Flaming Fishing Lure
        _ => None,
    }
}

/// Resolves the extractable fish item ID for a caught fish.
/// Every returned ID exists in `data/ExtractableItems/extractable_items.csv`
/// so caught fish feed directly into the runtime `fishing.extractable_catch` flow.
pub fn resolve_fish_catch_item(fish_level: i32, rng: f64) -> u32 {
    let r = if rng.is_finite() {
        rng.clamp(0.0, 0.999_999)
    } else {
        0.0
    };
    let pool: &[u32] = match fish_level {
        ..=25 => &[6411, 6412, 6413],
        26..=45 => &[6414, 6415, 6416, 6417, 6418, 6419],
        46..=60 => &[6420, 6421, 6422, 6423, 6424, 6425],
        61..=75 => &[6426, 6427, 6428, 6429, 6430, 6431],
        _ => &[6480, 6481, 6482, 7757],
    };
    let idx = (r * pool.len() as f64) as usize;
    pool[idx.min(pool.len() - 1)]
}

/// Checks bag slot and weight limits before awarding a caught fish item.
pub fn can_award_fish_catch(
    used_slots: usize,
    slot_limit: usize,
    has_existing_stack: bool,
    current_load: f64,
    item_mass: f64,
    max_load: f64,
) -> bool {
    let slot_ok = has_existing_stack || used_slots < slot_limit;
    let load = if current_load.is_finite() && current_load >= 0.0 {
        current_load
    } else {
        0.0
    };
    let mass = if item_mass.is_finite() && item_mass > 0.0 {
        item_mass
    } else {
        0.0
    };
    let limit = if max_load.is_finite() && max_load > 0.0 {
        max_load
    } else {
        return false;
    };
    slot_ok && (load + mass) <= limit
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rod_and_shot_grades_and_skills_match_c4() {
        assert_eq!(fishing_rod_grade(6529), Some(FishingGrade::None));
        assert_eq!(fishing_rod_grade(6530), Some(FishingGrade::D));
        assert_eq!(fishing_rod_grade(6531), Some(FishingGrade::C));
        assert_eq!(fishing_rod_grade(6532), Some(FishingGrade::B));
        assert_eq!(fishing_rod_grade(6533), Some(FishingGrade::A));
        assert_eq!(fishing_rod_grade(6534), Some(FishingGrade::S));
        assert_eq!(fishing_rod_grade(7560), Some(FishingGrade::None));
        assert_eq!(fishing_rod_grade(1), None);

        for (i, &shot_id) in FISHING_SHOT_IDS.iter().enumerate() {
            assert_eq!(fishing_shot_skill_id(shot_id), Some(FISHING_SHOT_SKILL_IDS[i]));
        }

        assert!(is_fishing_lure(6519));
        assert!(is_fishing_lure(6528));
        assert!(is_fishing_lure(7809));
        assert!(!is_fishing_lure(6529));
    }

    #[test]
    fn shot_charge_state_machine_enforces_rod_grade_and_single_charge() {
        assert_eq!(
            try_charge_fishing_shot(true, Some(FishingGrade::D), FishingGrade::D, false),
            FishingShotOutcome {
                consumed: true,
                rod_charged: true,
                item_retained: false,
                skill_started_broadcast: true,
            }
        );
        assert_eq!(
            try_charge_fishing_shot(false, None, FishingGrade::D, false),
            FishingShotOutcome {
                consumed: false,
                rod_charged: false,
                item_retained: true,
                skill_started_broadcast: false,
            }
        );
        assert_eq!(
            try_charge_fishing_shot(true, Some(FishingGrade::C), FishingGrade::D, false),
            FishingShotOutcome {
                consumed: false,
                rod_charged: false,
                item_retained: true,
                skill_started_broadcast: false,
            }
        );
        assert_eq!(
            try_charge_fishing_shot(true, Some(FishingGrade::D), FishingGrade::D, true),
            FishingShotOutcome {
                consumed: false,
                rod_charged: false,
                item_retained: true,
                skill_started_broadcast: false,
            }
        );
    }

    #[test]
    fn start_validation_blocks_invalid_states_and_accepts_valid_setup() {
        let valid = FishingStartInput {
            is_alive: true,
            is_busy: false,
            already_fishing: false,
            in_water: true,
            rod_item_id: Some(6530),
            lure_item_id: Some(6519),
        };
        assert_eq!(validate_fishing_start(valid), Ok(FishingGrade::D));
        assert_eq!(
            validate_fishing_start(FishingStartInput { is_alive: false, ..valid }),
            Err(FishingStartError::Dead)
        );
        assert_eq!(
            validate_fishing_start(FishingStartInput { is_busy: true, ..valid }),
            Err(FishingStartError::Busy)
        );
        assert_eq!(
            validate_fishing_start(FishingStartInput { already_fishing: true, ..valid }),
            Err(FishingStartError::AlreadyFishing)
        );
        assert_eq!(
            validate_fishing_start(FishingStartInput { in_water: false, ..valid }),
            Err(FishingStartError::NotNearWater)
        );
        assert_eq!(
            validate_fishing_start(FishingStartInput { rod_item_id: None, ..valid }),
            Err(FishingStartError::NoRod)
        );
        assert_eq!(
            validate_fishing_start(FishingStartInput { lure_item_id: None, ..valid }),
            Err(FishingStartError::NoLure)
        );
    }

    #[test]
    fn fight_state_machine_resolves_bite_pump_reel_catch_and_line_break() {
        let mut fight = FishingFightState::new_waiting(20, true, 0.0);
        assert_eq!(fight.phase, FishingPhase::WaitingForBite);
        for _ in 0..4 {
            assert_eq!(fight.tick_second(0.2), FishingTickOutcome::StillWaiting);
        }
        assert!(matches!(
            fight.tick_second(0.1),
            FishingTickOutcome::FishHooked { behavior: FishBehavior::Resting, .. }
        ));
        assert!(fight.shot_charged);

        // Pumping while resting uses the charged shot for 2x damage.
        let hit = fight.apply_pump(5, FishingGrade::D, 0.0);
        match hit {
            FishingActionOutcome::Hit { damage, shot_used, .. } => {
                assert!(shot_used);
                assert_eq!(damage, (FishingGrade::D.rod_power() + 5 * 8) * 2);
            }
            other => panic!("expected Hit, got {other:?}"),
        }
        assert!(!fight.shot_charged);

        // Keep pumping while resting until caught.
        let mut caught_item = None;
        for _ in 0..10 {
            match fight.apply_pump(5, FishingGrade::D, 0.0) {
                FishingActionOutcome::Caught { fish_item_id, shot_used, .. } => {
                    assert!(!shot_used);
                    caught_item = Some(fish_item_id);
                    break;
                }
                FishingActionOutcome::Hit { .. } => {}
                other => panic!("unexpected outcome {other:?}"),
            }
        }
        assert_eq!(caught_item, Some(6411));
        assert_eq!(fight.phase, FishingPhase::Resolved);
        assert_eq!(fight.apply_pump(5, FishingGrade::D, 0.0), FishingActionOutcome::NotFighting);

        // Wrong-phase penalty breaks the line after 3 mistakes.
        let mut bad = FishingFightState::new_waiting(20, false, 0.0);
        bad.phase = FishingPhase::Fighting;
        bad.behavior = FishBehavior::Pulling;
        assert!(matches!(
            bad.apply_pump(1, FishingGrade::None, 0.0),
            FishingActionOutcome::WrongPhasePenalty { penalty: 1, line_broke: false, .. }
        ));
        assert!(matches!(
            bad.apply_pump(1, FishingGrade::None, 0.0),
            FishingActionOutcome::WrongPhasePenalty { penalty: 2, line_broke: false, .. }
        ));
        assert!(matches!(
            bad.apply_pump(1, FishingGrade::None, 0.0),
            FishingActionOutcome::WrongPhasePenalty { penalty: 3, line_broke: true, .. }
        ));
        assert_eq!(bad.phase, FishingPhase::Resolved);
    }

    #[test]
    fn catch_capacity_enforces_slots_and_weight() {
        assert!(can_award_fish_catch(10, 80, false, 100.0, 50.0, 1000.0));
        assert!(!can_award_fish_catch(80, 80, false, 100.0, 50.0, 1000.0));
        assert!(can_award_fish_catch(80, 80, true, 100.0, 50.0, 1000.0));
        assert!(!can_award_fish_catch(10, 80, true, 960.0, 50.0, 1000.0));
        assert_eq!(special_lure_chest_item(7610), Some(7614));
        assert_eq!(special_lure_chest_item(7611), Some(7615));
        assert_eq!(special_lure_chest_item(7612), Some(7616));
        assert_eq!(special_lure_chest_item(7613), Some(7617));
        assert_eq!(special_lure_chest_item(6519), None);
    }

    #[test]
    fn fishing_mastery_power_matches_c4_and_boosts_fight_actions() {
        assert_eq!(fishing_mastery_power(0), 0.0);
        assert_eq!(fishing_mastery_power(-1), 0.0);
        assert!((fishing_mastery_power(1) - 0.66).abs() < 1e-9);
        assert!((fishing_mastery_power(2) - 0.9375).abs() < 1e-9);
        assert!((fishing_mastery_power(3) - 1.26).abs() < 1e-9);
        assert!((fishing_mastery_power(4) - 1.55).abs() < 1e-9);
        assert!((fishing_mastery_power(27) - 5.0).abs() < 1e-9);
        assert!((fishing_mastery_power(99) - 5.0).abs() < 1e-9);

        let make = || {
            let mut f = FishingFightState::new_waiting(20, false, 0.0);
            f.phase = FishingPhase::Fighting;
            f.behavior = FishBehavior::Resting;
            f
        };
        let mut f0 = make();
        let mut f1 = make();
        let mut f2 = make();
        let mut f3 = make();
        let mut f27 = make();
        let hit_dmg = |f: &mut FishingFightState, exp_lv: i32| -> i32 {
            let FishingActionOutcome::Hit { damage, .. } =
                f.apply_pump_with_mastery(1, FishingGrade::None, exp_lv, 0.0)
            else {
                panic!("expected Hit");
            };
            damage
        };
        let d0 = hit_dmg(&mut f0, 0);
        let d1 = hit_dmg(&mut f1, 1);
        let d2 = hit_dmg(&mut f2, 2);
        let d3 = hit_dmg(&mut f3, 3);
        let d27 = hit_dmg(&mut f27, 27);
        assert!(d1 > d0, "Lv1 (0.66) must deal strictly more damage than Lv0: {d1} vs {d0}");
        assert!(d3 > d2, "Lv3 (1.26) must exceed Lv2 (0.9375) on hit 1: {d3} vs {d2}");
        assert_eq!(d27, d0 + 5);
        assert!(f2.exact_hp() < f1.exact_hp() && f1.exact_hp() < f0.exact_hp());
        for _ in 0..2 {
            let _ = hit_dmg(&mut f0, 0);
            let _ = hit_dmg(&mut f1, 1);
            let _ = hit_dmg(&mut f2, 2);
            let _ = hit_dmg(&mut f3, 3);
            let _ = hit_dmg(&mut f27, 27);
        }
        assert!(
            f27.hp < f3.hp && f3.hp < f2.hp && f2.hp < f1.hp && f1.hp < f0.hp,
            "after 3 hits int fish HP must strictly separate Lv0/Lv1/Lv2/Lv3/Lv27: ({}, {}, {}, {}, {})",
            f0.hp, f1.hp, f2.hp, f3.hp, f27.hp
        );
        // Verify reel path preserves fractional mastery too.
        let mut r0 = make();
        r0.behavior = FishBehavior::Pulling;
        let mut r1 = r0;
        let FishingActionOutcome::Hit { damage: rd0, .. } =
            r0.apply_reel_with_mastery(1, FishingGrade::None, 0, 0.0)
        else {
            panic!("expected Hit");
        };
        let FishingActionOutcome::Hit { damage: rd1, .. } =
            r1.apply_reel_with_mastery(1, FishingGrade::None, 1, 0.0)
        else {
            panic!("expected Hit");
        };
        assert!(rd1 > rd0, "reeling Lv1 must exceed Lv0: {rd1} vs {rd0}");
    }

    #[test]
    fn fishing_monster_id_and_roll_match_c4_bands() {
        assert_eq!(FISHING_MONSTER_IDS, [13245, 13246, 13247, 13248, 13249, 13250, 13251, 13252]);
        assert_eq!(fishing_monster_id_for_level(1), 13245);
        assert_eq!(fishing_monster_id_for_level(15), 13245);
        assert_eq!(fishing_monster_id_for_level(20), 13246);
        assert_eq!(fishing_monster_id_for_level(30), 13247);
        assert_eq!(fishing_monster_id_for_level(40), 13248);
        assert_eq!(fishing_monster_id_for_level(50), 13249);
        assert_eq!(fishing_monster_id_for_level(60), 13250);
        assert_eq!(fishing_monster_id_for_level(70), 13251);
        assert_eq!(fishing_monster_id_for_level(80), 13252);
        assert_eq!(roll_fishing_monster_spawn(40, 0.0), Some(13248));
        assert_eq!(roll_fishing_monster_spawn(40, 0.0499), Some(13248));
        assert_eq!(roll_fishing_monster_spawn(40, 0.05), None);
        assert_eq!(roll_fishing_monster_spawn(40, f64::NAN), None);
    }
}
