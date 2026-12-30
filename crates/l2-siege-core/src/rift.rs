#![forbid(unsafe_code)]
//! Pure-safe Lineage 2 Chronicle 4 Dimensional Rift rules (`rift.passage_access`):
//! six brackets (Recruit..Hero), party size/level/per-member Dimensional Fragment (`7079`)
//! entry guards, room allocation/locking (one party per room), exact C4 room
//! coordinates and in-room Gatekeeper NPCs (`12901..=12954`), strict 1x `change-room`
//! invariant, Anakazel boss room chance, and expiration/exit helpers.
//!
//! Public reference: <https://l2hub.info/c4/quests/635-in-the-dimensional-rift>

/// Dimensional Fragment item ID (`data/Items/Others/others.json`).
pub const DIMENSION_FRAGMENT_ID: u32 = 7079;

/// Dimensional Rift outpost coordinates (matching `Q635_OUTPOST`).
pub const RIFT_OUTPOST: (i32, i32, i32) = (-114_790, -180_576, -6_781);

/// Rift Post NPC IDs (`8488..=8493`) in `data/Npcs/Spawns/c4_quest_content.json`.
pub const RIFT_POST_NPC_IDS: [u32; 6] = [8488, 8489, 8490, 8491, 8492, 8493];

/// Dimension Keeper NPC IDs (`8494..=8507`) in `data/Npcs/Spawns/c4_quest_content.json`.
pub const DIMENSION_KEEPER_NPC_IDS: [u32; 14] = [
    8494, 8495, 8496, 8497, 8498, 8499, 8500, 8501, 8502, 8503, 8504, 8505, 8506, 8507,
];

/// First in-room Dimensional Rift Gatekeeper NPC template ID (`Recruit`, Room 1).
pub const RIFT_GATEKEEPER_NPC_START: u32 = 12901;

/// Last in-room Dimensional Rift Gatekeeper NPC template ID (`Hero`, Room 9 / Anakazel).
pub const RIFT_GATEKEEPER_NPC_END: u32 = 12954;

/// Total rooms per bracket (8 standard hunting rooms + 1 Anakazel boss chamber).
pub const RIFT_ROOMS_PER_BRACKET: usize = 9;

/// Minimum party size required to enter a Dimensional Rift bracket.
pub const RIFT_MIN_PARTY_SIZE: usize = 2;

/// Minimum character level required for Dimension Keeper passage (`Q635`).
pub const RIFT_PASSAGE_MIN_LEVEL: i32 = 20;

/// Number of standard hunting rooms per bracket (`0..RIFT_STANDARD_ROOMS`).
pub const RIFT_STANDARD_ROOMS: usize = 8;

/// Room index reserved for the Anakazel boss room (`room 9`).
pub const RIFT_BOSS_ROOM_INDEX: usize = 8;

/// Default room duration in milliseconds before automatic party rotation (8 minutes).
pub const RIFT_ROOM_DURATION_MS: i64 = 480_000;

/// Default maximum rotations before a party is returned to the outpost.
pub const RIFT_MAX_ROTATIONS: u32 = 4;

/// Probability of jumping to the Anakazel boss room during a room change/rotation.
pub const RIFT_BOSS_ROOM_CHANCE: f64 = 0.15;

const BRACKET_0_ROOM_COORDS: [(i32, i32, i32); RIFT_ROOMS_PER_BRACKET] = [
    (-111_967, -182_222, -6_755), // room 1
    (-111_082, -182_225, -6_755), // room 2
    (-110_277, -180_349, -6_755), // room 3
    (-109_393, -180_354, -6_755), // room 4
    (-113_283, -181_321, -6_755), // room 5
    (-111_575, -180_738, -6_755), // room 6
    (-109_778, -182_240, -6_755), // room 7
    (-111_567, -181_706, -6_755), // room 8
    (-109_894, -181_691, -6_755), // room 9 (Anakazel)
];

const BRACKET_1_ROOM_COORDS: [(i32, i32, i32); RIFT_ROOMS_PER_BRACKET] = [
    (-111_970, -179_396, -6_755), // room 1
    (-111_086, -179_399, -6_755), // room 2
    (-110_280, -177_523, -6_755), // room 3
    (-109_396, -177_528, -6_755), // room 4
    (-113_287, -178_495, -6_755), // room 5
    (-111_578, -177_912, -6_755), // room 6
    (-109_781, -179_414, -6_755), // room 7
    (-111_570, -178_879, -6_755), // room 8
    (-109_897, -178_865, -6_755), // room 9 (Anakazel)
];

const BRACKET_2_ROOM_COORDS: [(i32, i32, i32); RIFT_ROOMS_PER_BRACKET] = [
    (-114_045, -175_816, -6_755), // room 1
    (-113_861, -174_938, -6_755), // room 2
    (-115_945, -174_147, -6_755), // room 3
    (-115_969, -173_229, -6_755), // room 4
    (-115_011, -177_070, -6_755), // room 5
    (-115_945, -175_401, -6_755), // room 6
    (-114_045, -173_604, -6_755), // room 7
    (-114_955, -175_377, -6_755), // room 8
    (-114_971, -173_724, -6_755), // room 9 (Anakazel)
];

const BRACKET_3_ROOM_COORDS: [(i32, i32, i32); RIFT_ROOMS_PER_BRACKET] = [
    (-117_618, -177_514, -6_755), // room 1
    (-118_475, -177_531, -6_755), // room 2
    (-119_254, -179_440, -6_755), // room 3
    (-120_160, -179_457, -6_755), // room 4
    (-116_310, -178_469, -6_755), // room 5
    (-117_982, -179_447, -6_755), // room 6
    (-119_762, -177_523, -6_755), // room 7
    (-117_976, -178_496, -6_755), // room 8
    (-119_671, -178_471, -6_755), // room 9 (Anakazel)
];

const BRACKET_4_ROOM_COORDS: [(i32, i32, i32); RIFT_ROOMS_PER_BRACKET] = [
    (-117_660, -180_342, -6_755), // room 1
    (-118_516, -180_359, -6_755), // room 2
    (-119_296, -182_269, -6_755), // room 3
    (-120_201, -182_285, -6_755), // room 4
    (-116_351, -181_298, -6_755), // room 5
    (-118_023, -182_276, -6_755), // room 6
    (-119_803, -180_352, -6_755), // room 7
    (-118_018, -181_325, -6_755), // room 8
    (-119_713, -181_300, -6_755), // room 9 (Anakazel)
];

const BRACKET_5_ROOM_COORDS: [(i32, i32, i32); RIFT_ROOMS_PER_BRACKET] = [
    (-115_932, -184_391, -6_755), // room 1
    (-115_958, -185_264, -6_755), // room 2
    (-114_051, -186_047, -6_755), // room 3
    (-114_062, -186_920, -6_755), // room 4
    (-114_979, -183_034, -6_755), // room 5
    (-114_054, -184_729, -6_755), // room 6
    (-115_921, -186_487, -6_755), // room 7
    (-115_003, -184_725, -6_755), // room 8
    (-115_012, -186_389, -6_755), // room 9 (Anakazel)
];

/// Six C4 Dimensional Rift brackets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RiftBracket {
    Recruit,
    Soldier,
    Officer,
    Captain,
    Commander,
    Hero,
}

impl RiftBracket {
    /// All six brackets in ascending difficulty order.
    pub const ALL: [Self; 6] = [
        Self::Recruit,
        Self::Soldier,
        Self::Officer,
        Self::Captain,
        Self::Commander,
        Self::Hero,
    ];

    /// Parses a lowercase/mixed-case bracket slug.
    pub fn from_slug(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "recruit" => Some(Self::Recruit),
            "soldier" => Some(Self::Soldier),
            "officer" => Some(Self::Officer),
            "captain" => Some(Self::Captain),
            "commander" => Some(Self::Commander),
            "hero" => Some(Self::Hero),
            _ => None,
        }
    }

    /// Maps a Rift Post NPC template ID (`8488..=8493`) to its bracket.
    pub const fn from_post_npc(npc_self_id: u32) -> Option<Self> {
        match npc_self_id {
            8488 => Some(Self::Recruit),
            8489 => Some(Self::Soldier),
            8490 => Some(Self::Officer),
            8491 => Some(Self::Captain),
            8492 => Some(Self::Commander),
            8493 => Some(Self::Hero),
            _ => None,
        }
    }

    /// Canonical lowercase slug used in bypass commands.
    pub const fn slug(self) -> &'static str {
        match self {
            Self::Recruit => "recruit",
            Self::Soldier => "soldier",
            Self::Officer => "officer",
            Self::Captain => "captain",
            Self::Commander => "commander",
            Self::Hero => "hero",
        }
    }

    /// Display label for NPC dialog HTML.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Recruit => "Recruit",
            Self::Soldier => "Soldier",
            Self::Officer => "Officer",
            Self::Captain => "Captain",
            Self::Commander => "Commander",
            Self::Hero => "Hero",
        }
    }

    /// Rift Post NPC template ID (`8488..=8493`).
    pub const fn post_npc_id(self) -> u32 {
        match self {
            Self::Recruit => 8488,
            Self::Soldier => 8489,
            Self::Officer => 8490,
            Self::Captain => 8491,
            Self::Commander => 8492,
            Self::Hero => 8493,
        }
    }

    /// Inclusive `(min_level, max_level)` bracket range.
    pub const fn level_range(self) -> (i32, i32) {
        match self {
            Self::Recruit => (20, 39),
            Self::Soldier => (30, 49),
            Self::Officer => (40, 59),
            Self::Captain => (50, 69),
            Self::Commander => (60, 79),
            Self::Hero => (70, 80),
        }
    }

    /// Dimensional Fragment (`7079`) entry cost **per party member** (C4 retail).
    pub const fn fragment_cost(self) -> i64 {
        match self {
            Self::Recruit => 21,
            Self::Soldier => 24,
            Self::Officer => 27,
            Self::Captain => 30,
            Self::Commander => 33,
            Self::Hero => 36,
        }
    }

    /// Anakazel boss NPC ID for this bracket (`10333..=10338`).
    pub const fn boss_npc_id(self) -> u32 {
        match self {
            Self::Recruit => 10333,
            Self::Soldier => 10334,
            Self::Officer => 10335,
            Self::Captain => 10336,
            Self::Commander => 10337,
            Self::Hero => 10338,
        }
    }

    /// Zero-based bracket index (`0..=5`) for room lookup and spawn key formatting.
    pub const fn index(self) -> i32 {
        match self {
            Self::Recruit => 0,
            Self::Soldier => 1,
            Self::Officer => 2,
            Self::Captain => 3,
            Self::Commander => 4,
            Self::Hero => 5,
        }
    }

    /// In-room Rift Gatekeeper NPC template ID (`12901..=12954`) for `room_index` (`0..=8`).
    pub const fn gatekeeper_npc_id(self, room_index: usize) -> u32 {
        let clamped = if room_index >= RIFT_ROOMS_PER_BRACKET {
            RIFT_BOSS_ROOM_INDEX
        } else {
            room_index
        };
        RIFT_GATEKEEPER_NPC_START
            + (self.index() as u32) * (RIFT_ROOMS_PER_BRACKET as u32)
            + (clamped as u32)
    }

    /// Inverse lookup from an in-room Gatekeeper NPC template ID (`12901..=12954`)
    /// to `(bracket, room_index)`.
    pub const fn from_gatekeeper_npc(npc_self_id: u32) -> Option<(Self, usize)> {
        if npc_self_id < RIFT_GATEKEEPER_NPC_START || npc_self_id > RIFT_GATEKEEPER_NPC_END {
            return None;
        }
        let offset = (npc_self_id - RIFT_GATEKEEPER_NPC_START) as usize;
        let b = offset / RIFT_ROOMS_PER_BRACKET;
        let room_index = offset % RIFT_ROOMS_PER_BRACKET;
        let bracket = match b {
            0 => Self::Recruit,
            1 => Self::Soldier,
            2 => Self::Officer,
            3 => Self::Captain,
            4 => Self::Commander,
            5 => Self::Hero,
            _ => return None,
        };
        Some((bracket, room_index))
    }

    /// Exact C4 coordinates inside the Dimensional Rift for `room_index` (`0..=8`).
    /// Room `RIFT_BOSS_ROOM_INDEX` (8) is the Anakazel boss chamber.
    pub const fn room_coords(self, room_index: usize) -> (i32, i32, i32) {
        let idx = if room_index >= RIFT_ROOMS_PER_BRACKET {
            RIFT_BOSS_ROOM_INDEX
        } else {
            room_index
        };
        match self {
            Self::Recruit => BRACKET_0_ROOM_COORDS[idx],
            Self::Soldier => BRACKET_1_ROOM_COORDS[idx],
            Self::Officer => BRACKET_2_ROOM_COORDS[idx],
            Self::Captain => BRACKET_3_ROOM_COORDS[idx],
            Self::Commander => BRACKET_4_ROOM_COORDS[idx],
            Self::Hero => BRACKET_5_ROOM_COORDS[idx],
        }
    }
}

/// Returns `true` for Dimensional Rift Post NPCs (`8488..=8493`).
pub const fn is_rift_post_npc(npc_self_id: u32) -> bool {
    matches!(npc_self_id, 8488..=8493)
}

/// Returns `true` for Dimension Keeper NPCs (`8494..=8507`).
pub const fn is_dimension_keeper_npc(npc_self_id: u32) -> bool {
    matches!(npc_self_id, 8494..=8507)
}

/// Returns `true` for in-room Dimensional Rift Gatekeeper NPCs (`12901..=12954`).
pub const fn is_rift_gatekeeper_npc(npc_self_id: u32) -> bool {
    matches!(npc_self_id, RIFT_GATEKEEPER_NPC_START..=RIFT_GATEKEEPER_NPC_END)
}

/// Returns `true` for any Dimensional Rift NPC (`8488..=8507`, `12901..=12954`).
pub const fn is_rift_npc(npc_self_id: u32) -> bool {
    is_rift_post_npc(npc_self_id)
        || is_dimension_keeper_npc(npc_self_id)
        || is_rift_gatekeeper_npc(npc_self_id)
}

/// Preconditions checked when a party requests entry into a Rift bracket.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RiftEntryInput<'a> {
    pub bracket: RiftBracket,
    pub is_in_party: bool,
    pub is_leader: bool,
    pub already_in_rift: bool,
    pub member_levels: &'a [i32],
    pub all_alive: bool,
    pub fragments_held: i64,
}

/// Rejection reason for [`validate_rift_entry`] / [`validate_rift_entry_party`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RiftEntryError {
    NotInParty,
    PartyTooSmall,
    NotPartyLeader,
    AlreadyInRift,
    MemberDead,
    LevelOutOfRange { level: i32, min: i32, max: i32 },
    InsufficientFragments { required: i64, held: i64 },
    MemberInsufficientFragments { member_index: usize, required: i64, held: i64 },
    AllRoomsOccupied,
}

impl RiftEntryError {
    pub const fn message(self) -> &'static str {
        match self {
            Self::NotInParty => "You must be in a party to enter the Dimensional Rift.",
            Self::PartyTooSmall => "Your party needs at least 2 members to enter the Dimensional Rift.",
            Self::NotPartyLeader => "Only the party leader may initiate entry into the Dimensional Rift.",
            Self::AlreadyInRift => "Your party is already inside the Dimensional Rift.",
            Self::MemberDead => "All party members must be alive to enter the Dimensional Rift.",
            Self::LevelOutOfRange { .. } => "A party member is outside this Rift bracket's level range.",
            Self::InsufficientFragments { .. } | Self::MemberInsufficientFragments { .. } => {
                "You do not have enough Fragments of Dimension to enter this Rift."
            }
            Self::AllRoomsOccupied => {
                "All rooms in this Rift bracket are currently occupied. Please wait your turn."
            }
        }
    }
}

/// Validates all preconditions for entering a Dimensional Rift bracket (leader fragment check).
pub fn validate_rift_entry(input: RiftEntryInput<'_>) -> Result<i64, RiftEntryError> {
    if !input.is_in_party {
        return Err(RiftEntryError::NotInParty);
    }
    if input.member_levels.len() < RIFT_MIN_PARTY_SIZE {
        return Err(RiftEntryError::PartyTooSmall);
    }
    if !input.is_leader {
        return Err(RiftEntryError::NotPartyLeader);
    }
    if input.already_in_rift {
        return Err(RiftEntryError::AlreadyInRift);
    }
    if !input.all_alive {
        return Err(RiftEntryError::MemberDead);
    }
    let (min, max) = input.bracket.level_range();
    for &lvl in input.member_levels {
        if lvl < min || lvl > max {
            return Err(RiftEntryError::LevelOutOfRange { level: lvl, min, max });
        }
    }
    let required = input.bracket.fragment_cost();
    if input.fragments_held < required {
        return Err(RiftEntryError::InsufficientFragments {
            required,
            held: input.fragments_held,
        });
    }
    Ok(required)
}

/// Validates all preconditions for party entry including **per-member** Dimensional
/// Fragment (`7079`) counts required by C4 retail rules.
pub fn validate_rift_entry_party(
    input: RiftEntryInput<'_>,
    member_fragments: &[i64],
) -> Result<i64, RiftEntryError> {
    if member_fragments.len() != input.member_levels.len() {
        return Err(RiftEntryError::PartyTooSmall);
    }
    let required = validate_rift_entry(RiftEntryInput {
        fragments_held: i64::MAX,
        ..input
    })?;
    for (idx, &held) in member_fragments.iter().enumerate() {
        if held < required {
            return Err(RiftEntryError::MemberInsufficientFragments {
                member_index: idx,
                required,
                held,
            });
        }
    }
    Ok(required)
}

/// Preconditions checked when passing from a necropolis/catacomb Dimension Keeper
/// into the Rift outpost.
pub fn validate_rift_passage(level: i32, fragments_held: i64) -> Result<(), &'static str> {
    if level < RIFT_PASSAGE_MIN_LEVEL {
        return Err("The rift will not hold anyone below level 20.");
    }
    if fragments_held <= 0 {
        return Err("You need at least one Fragment of Dimension to cross to the Rift outpost.");
    }
    Ok(())
}

/// Rejection reason for attempting `change-room`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RiftChangeRoomError {
    AlreadyChangedRoom,
    NotInRift,
    NotPartyLeader,
    NoFreeRoomAvailable,
}

impl RiftChangeRoomError {
    pub const fn message(self) -> &'static str {
        match self {
            Self::AlreadyChangedRoom => "Your party has already changed rooms once in this Rift.",
            Self::NotInRift => "Your party is not currently inside the Dimensional Rift.",
            Self::NotPartyLeader => "Only the party leader may change rooms.",
            Self::NoFreeRoomAvailable => {
                "No other room is currently available in this Rift bracket."
            }
        }
    }
}

/// Destination returned when a party enters, changes, or rotates rooms.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RiftRoomMove {
    pub room_index: usize,
    pub is_boss_room: bool,
    pub coords: (i32, i32, i32),
}

/// Outcome of advancing a [`RiftRoomState`] timer tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RiftTickOutcome {
    Unchanged,
    Rotated(RiftRoomMove),
    Expired,
}

/// Active Dimensional Rift room state for one party.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RiftRoomState {
    pub bracket: RiftBracket,
    pub party_id: u64,
    pub room_index: usize,
    pub in_boss_room: bool,
    pub changed_room_once: bool,
    pub entered_at_ms: i64,
    pub next_rotate_ms: i64,
    pub room_duration_ms: i64,
    pub rotation_count: u32,
    pub max_rotations: u32,
}

impl RiftRoomState {
    /// Creates a new Rift room state picking an initial standard room (`0..8`)
    /// without checking room occupancy.
    pub fn new_entry(
        bracket: RiftBracket,
        party_id: u64,
        now_ms: i64,
        room_rng: f64,
    ) -> Self {
        Self::new_entry_available(bracket, party_id, now_ms, room_rng, 0)
            .expect("empty occupancy mask always leaves room 0..8 free")
    }

    /// Creates a new Rift room state picking an unoccupied standard room (`0..8`)
    /// where bit `i` of `occupied_mask` marks room `i` already locked by another party.
    /// Returns `None` when all 8 standard rooms in this bracket are occupied.
    pub fn new_entry_available(
        bracket: RiftBracket,
        party_id: u64,
        now_ms: i64,
        room_rng: f64,
        occupied_mask: u16,
    ) -> Option<Self> {
        let r = clamp_unit_rng(room_rng);
        let start = ((r * RIFT_STANDARD_ROOMS as f64) as usize).min(RIFT_STANDARD_ROOMS - 1);
        let room_index = (0..RIFT_STANDARD_ROOMS)
            .map(|offset| (start + offset) % RIFT_STANDARD_ROOMS)
            .find(|&idx| (occupied_mask & (1u16 << idx)) == 0)?;
        Some(Self {
            bracket,
            party_id,
            room_index,
            in_boss_room: false,
            changed_room_once: false,
            entered_at_ms: now_ms,
            next_rotate_ms: now_ms.saturating_add(RIFT_ROOM_DURATION_MS),
            room_duration_ms: RIFT_ROOM_DURATION_MS,
            rotation_count: 0,
            max_rotations: RIFT_MAX_ROTATIONS,
        })
    }

    /// Current destination coordinates inside this bracket.
    pub const fn current_coords(&self) -> (i32, i32, i32) {
        self.bracket.room_coords(self.room_index)
    }

    /// Changes rooms at most once per Rift entry (`1x change-room` invariant)
    /// without checking room occupancy.
    pub fn try_change_room(
        &mut self,
        now_ms: i64,
        room_rng: f64,
        boss_rng: f64,
    ) -> Result<RiftRoomMove, RiftChangeRoomError> {
        self.try_change_room_available(now_ms, room_rng, boss_rng, 0)
    }

    /// Changes rooms at most once per Rift entry (`1x change-room` invariant),
    /// skipping any room locked in `occupied_mask`. Returns
    /// [`RiftChangeRoomError::NoFreeRoomAvailable`] without consuming the 1x
    /// jump when no other room in the bracket is free.
    pub fn try_change_room_available(
        &mut self,
        now_ms: i64,
        room_rng: f64,
        boss_rng: f64,
        occupied_mask: u16,
    ) -> Result<RiftRoomMove, RiftChangeRoomError> {
        if self.changed_room_once {
            return Err(RiftChangeRoomError::AlreadyChangedRoom);
        }
        let Some(mv) = self.select_next_room_available(room_rng, boss_rng, occupied_mask) else {
            return Err(RiftChangeRoomError::NoFreeRoomAvailable);
        };
        self.changed_room_once = true;
        self.room_index = mv.room_index;
        self.in_boss_room = mv.is_boss_room;
        self.next_rotate_ms = now_ms.saturating_add(self.room_duration_ms);
        Ok(mv)
    }

    /// Advances the room timer without checking room occupancy.
    pub fn tick_timer(&mut self, now_ms: i64, room_rng: f64, boss_rng: f64) -> RiftTickOutcome {
        self.tick_timer_available(now_ms, room_rng, boss_rng, 0)
    }

    /// Hard run expiration deadline (`entered_at_ms + room_duration_ms * (max_rotations + 1)`).
    /// Ensures a party stuck inside a full bracket still exits on time.
    pub fn hard_deadline_ms(&self) -> i64 {
        let total_rooms = i64::from(self.max_rotations.saturating_add(1));
        self.entered_at_ms
            .saturating_add(self.room_duration_ms.saturating_mul(total_rooms))
    }

    /// Advances the room timer, skipping rooms already locked in `occupied_mask`.
    /// Expires cleanly after `max_rotations` OR once [`Self::hard_deadline_ms`]
    /// is reached (even if no other room is free to rotate into).
    pub fn tick_timer_available(
        &mut self,
        now_ms: i64,
        room_rng: f64,
        boss_rng: f64,
        occupied_mask: u16,
    ) -> RiftTickOutcome {
        if now_ms >= self.hard_deadline_ms() {
            return RiftTickOutcome::Expired;
        }
        if now_ms < self.next_rotate_ms {
            return RiftTickOutcome::Unchanged;
        }
        if self.rotation_count >= self.max_rotations {
            return RiftTickOutcome::Expired;
        }
        let Some(mv) = self.select_next_room_available(room_rng, boss_rng, occupied_mask) else {
            return RiftTickOutcome::Unchanged;
        };
        self.rotation_count = self.rotation_count.saturating_add(1);
        self.room_index = mv.room_index;
        self.in_boss_room = mv.is_boss_room;
        self.next_rotate_ms = now_ms.saturating_add(self.room_duration_ms);
        RiftTickOutcome::Rotated(mv)
    }

    fn select_next_room_available(
        &self,
        room_rng: f64,
        boss_rng: f64,
        occupied_mask: u16,
    ) -> Option<RiftRoomMove> {
        let br = clamp_unit_rng(boss_rng);
        let boss_free = (occupied_mask & (1u16 << RIFT_BOSS_ROOM_INDEX)) == 0;
        if !self.in_boss_room && boss_free && br < RIFT_BOSS_ROOM_CHANCE {
            return Some(RiftRoomMove {
                room_index: RIFT_BOSS_ROOM_INDEX,
                is_boss_room: true,
                coords: self.bracket.room_coords(RIFT_BOSS_ROOM_INDEX),
            });
        }
        let rr = clamp_unit_rng(room_rng);
        let start = ((rr * RIFT_STANDARD_ROOMS as f64) as usize).min(RIFT_STANDARD_ROOMS - 1);
        let next = (0..RIFT_STANDARD_ROOMS)
            .map(|offset| (start + offset) % RIFT_STANDARD_ROOMS)
            .find(|&idx| idx != self.room_index && (occupied_mask & (1u16 << idx)) == 0)?;
        Some(RiftRoomMove {
            room_index: next,
            is_boss_room: next == RIFT_BOSS_ROOM_INDEX,
            coords: self.bracket.room_coords(next),
        })
    }
}

fn clamp_unit_rng(v: f64) -> f64 {
    if v.is_finite() {
        v.clamp(0.0, 0.999_999)
    } else {
        0.5
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bracket_metadata_and_npc_mapping_match_c4() {
        assert_eq!(RiftBracket::ALL.len(), 6);
        assert_eq!(RiftBracket::from_post_npc(8488), Some(RiftBracket::Recruit));
        assert_eq!(RiftBracket::from_post_npc(8493), Some(RiftBracket::Hero));
        assert_eq!(RiftBracket::from_post_npc(8494), None);
        assert!(is_dimension_keeper_npc(8494));
        assert!(is_dimension_keeper_npc(8507));
        assert!(!is_dimension_keeper_npc(8508));
        assert_eq!(RiftBracket::from_slug("commander"), Some(RiftBracket::Commander));
        assert_eq!(RiftBracket::from_slug("invalid"), None);
        assert_eq!(
            RiftBracket::ALL.map(RiftBracket::fragment_cost),
            [21, 24, 27, 30, 33, 36]
        );
        for (bi, &bracket) in RiftBracket::ALL.iter().enumerate() {
            for r in 0..RIFT_ROOMS_PER_BRACKET {
                let gk = bracket.gatekeeper_npc_id(r);
                assert_eq!(gk, 12901 + (bi as u32) * 9 + r as u32);
                assert!(is_rift_gatekeeper_npc(gk));
                assert!(is_rift_npc(gk));
                assert_eq!(RiftBracket::from_gatekeeper_npc(gk), Some((bracket, r)));
            }
        }
        assert!(!is_rift_gatekeeper_npc(12900));
        assert!(!is_rift_gatekeeper_npc(12955));
    }

    #[test]
    fn entry_validation_enforces_party_leader_level_alive_and_fragments() {
        let levels = [30, 32];
        let base = RiftEntryInput {
            bracket: RiftBracket::Recruit,
            is_in_party: true,
            is_leader: true,
            already_in_rift: false,
            member_levels: &levels,
            all_alive: true,
            fragments_held: 21,
        };
        assert_eq!(validate_rift_entry(base), Ok(21));
        assert_eq!(validate_rift_entry_party(base, &[21, 21]), Ok(21));
        assert_eq!(
            validate_rift_entry_party(base, &[21, 20]),
            Err(RiftEntryError::MemberInsufficientFragments {
                member_index: 1,
                required: 21,
                held: 20,
            })
        );
        assert_eq!(
            validate_rift_entry(RiftEntryInput { is_in_party: false, ..base }),
            Err(RiftEntryError::NotInParty)
        );
        assert_eq!(
            validate_rift_entry(RiftEntryInput { member_levels: &[30], ..base }),
            Err(RiftEntryError::PartyTooSmall)
        );
        assert_eq!(
            validate_rift_entry(RiftEntryInput { is_leader: false, ..base }),
            Err(RiftEntryError::NotPartyLeader)
        );
        assert_eq!(
            validate_rift_entry(RiftEntryInput { already_in_rift: true, ..base }),
            Err(RiftEntryError::AlreadyInRift)
        );
        assert_eq!(
            validate_rift_entry(RiftEntryInput { all_alive: false, ..base }),
            Err(RiftEntryError::MemberDead)
        );
        assert_eq!(
            validate_rift_entry(RiftEntryInput { member_levels: &[30, 50], ..base }),
            Err(RiftEntryError::LevelOutOfRange { level: 50, min: 20, max: 39 })
        );
        assert_eq!(
            validate_rift_entry(RiftEntryInput { fragments_held: 20, ..base }),
            Err(RiftEntryError::InsufficientFragments { required: 21, held: 20 })
        );
    }

    #[test]
    fn room_lock_prevents_collisions_and_rejects_full_bracket() {
        let full_std = (1u16 << RIFT_STANDARD_ROOMS) - 1;
        assert!(RiftRoomState::new_entry_available(RiftBracket::Recruit, 1, 0, 0.0, full_std).is_none());
        let occupied = 0b0000_0001; // room 0 taken
        let r = RiftRoomState::new_entry_available(RiftBracket::Recruit, 2, 0, 0.0, occupied)
            .expect("room 1 must be allocated");
        assert_eq!(r.room_index, 1);

        // When boss chamber is occupied, boss roll falls back to a free standard room.
        let mut r2 = r;
        let boss_taken = (1u16 << RIFT_BOSS_ROOM_INDEX) | (1u16 << 0);
        let mv = r2.try_change_room_available(1000, 0.0, 0.01, boss_taken).unwrap();
        assert!(!mv.is_boss_room);
        assert_ne!(mv.room_index, 0);
        assert_ne!(mv.room_index, 1);

        // When ALL other rooms (including boss chamber) are occupied, change-room rejects
        // without consuming changed_room_once, and tick_timer returns Unchanged without rotating.
        let mut full_r = RiftRoomState::new_entry(RiftBracket::Recruit, 3, 1000, 0.0);
        let all_others = ((1u16 << RIFT_ROOMS_PER_BRACKET) - 1) & !(1u16 << full_r.room_index);
        assert_eq!(
            full_r.try_change_room_available(2000, 0.5, 0.01, all_others),
            Err(RiftChangeRoomError::NoFreeRoomAvailable)
        );
        assert!(!full_r.changed_room_once, "rejected change-room must not consume 1x jump");
        assert_eq!(full_r.room_index, 0);
        assert_eq!(
            full_r.tick_timer_available(1000 + RIFT_ROOM_DURATION_MS + 1, 0.5, 0.01, all_others),
            RiftTickOutcome::Unchanged
        );
        assert_eq!(full_r.room_index, 0);
        assert_eq!(full_r.rotation_count, 0);
        // Hard deadline STILL expires a party stuck inside a full bracket.
        assert_eq!(
            full_r.tick_timer_available(full_r.hard_deadline_ms(), 0.5, 0.01, all_others),
            RiftTickOutcome::Expired
        );

        // Boss chamber chance boundary: 0.20 must NOT enter boss chamber under C4 0.15 chance.
        let mut b_r = RiftRoomState::new_entry(RiftBracket::Recruit, 4, 1000, 0.0);
        let mv_b = b_r.try_change_room_available(2000, 0.5, 0.20, 0).unwrap();
        assert!(!mv_b.is_boss_room);
        assert_ne!(mv_b.room_index, RIFT_BOSS_ROOM_INDEX);
    }

    #[test]
    fn change_room_once_boss_room_and_rotation_expiration_work() {
        let mut room = RiftRoomState::new_entry(RiftBracket::Officer, 7, 1000, 0.0);
        assert_eq!(room.room_index, 0);
        assert!(!room.in_boss_room);

        // First change-room with boss_rng < 0.15 lands in Anakazel boss room.
        let mv = room.try_change_room(2000, 0.5, 0.1).expect("first change succeeds");
        assert!(mv.is_boss_room);
        assert_eq!(mv.room_index, RIFT_BOSS_ROOM_INDEX);
        assert!(room.in_boss_room);
        assert!(room.changed_room_once);

        // Second change-room is strictly rejected.
        assert_eq!(
            room.try_change_room(3000, 0.2, 0.9),
            Err(RiftChangeRoomError::AlreadyChangedRoom)
        );

        // Timer before deadline does nothing.
        assert_eq!(room.tick_timer(2000 + RIFT_ROOM_DURATION_MS - 1, 0.5, 0.9), RiftTickOutcome::Unchanged);

        // Rotations advance until max_rotations, then expire.
        let mut now = 2000;
        for _ in 0..RIFT_MAX_ROTATIONS {
            now += RIFT_ROOM_DURATION_MS;
            assert!(matches!(
                room.tick_timer(now, 0.25, 0.9),
                RiftTickOutcome::Rotated(_)
            ));
        }
        now += RIFT_ROOM_DURATION_MS;
        assert_eq!(room.tick_timer(now, 0.25, 0.9), RiftTickOutcome::Expired);
    }
}
