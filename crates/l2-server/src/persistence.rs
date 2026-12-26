#![forbid(unsafe_code)]

//! SQLite-backed persistence store (`WorldStore`) for `l2-server`.
//!
//! The database file uses exactly the schema of the JS server (`database/sql/sqlite.sql`
//! baseline plus whatever migrations the JS server has applied), so a `nodel2.sqlite`
//! written by either server can be opened by the other. `l2-server` writes the
//! `accounts`, `characters`, `items`, `skills`, `shortcuts`, `character_quests` and
//! `character_death_experience` tables (plus its own clan/bot-life/warehouse rows);
//! the remaining JS tables are read-only or left alone.
//!
//! Hot fields (location, vitals, experience, item amounts) are coalesced in memory and
//! written to SQLite in a single transaction by [`WorldStore::flush_hot_wal`] (called from
//! the game tick) or immediately when `wait_durable` is requested. Reads overlay the pending
//! hot values, and always hit SQLite, so rows changed externally between two logins are
//! visible on the next load. WAL journaling makes a `SIGKILL` lose at most the not-yet-flushed
//! hot updates; committed rows are never corrupted.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use l2_economy_verified::{merge_stacks, split_stack, warehouse_deposit_fee, MAX_ADENA, MAX_STACK};
use l2_items_core::trade_capacity::{
    combine_trade_capacity_failures, project_trade_receiver_capacity, TradeBagRow,
    TradeCapacityFailure, TradeIncomingLine, TradeOutgoingLine, TradeReceiverProjection,
};
use l2_progression_verified::{level_for_experience, resolve_exp_progression};
use l2_quest_core::beginner_reward::{flag_for_new_character, NewbiePolicy};
use l2_quest_core::json::write_json_escaped;
use rusqlite::{params, Connection, OptionalExtension, Transaction};

use crate::data_loader::LoadedWorldData;
use crate::game_server::perf::SharedPerfCollector;

/// Baseline schema shared with the JS server.
const BASE_SCHEMA_SQL: &str = include_str!("../../../database/sql/sqlite.sql");

const MAX_CHARACTERS_PER_ACCOUNT: usize = 7;

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccountRecord {
    pub username: String,
    pub password: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemRecord {
    pub id: i64,
    pub self_id: u32,
    pub name: String,
    pub amount: i64,
    pub enchant: i16,
    pub equipped: bool,
    pub slot: i32,
    pub class1: i16,
    pub class2: i16,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CharacterRecord {
    pub id: i64,
    pub username: String,
    pub name: String,
    pub title: String,
    pub class_id: i32,
    pub race: i32,
    pub sex: i32,
    pub face: i32,
    pub hair: i32,
    pub hair_color: i32,
    pub level: i32,
    pub exp: i64,
    pub sp: i64,
    pub hp: f64,
    pub max_hp: f64,
    pub mp: f64,
    pub max_mp: f64,
    pub cp: f64,
    pub max_cp: f64,
    pub loc_x: i32,
    pub loc_y: i32,
    pub loc_z: i32,
    pub head: i32,
    pub pvp: i32,
    pub pk: i32,
    pub karma: i32,
    pub eval_score: i32,
    pub rec_remain: i32,
    pub clan_id: i64,
    pub clan_privileges: i32,
    /// Clan display fields resolved from the `clans` row when the character is
    /// loaded (crest ids, ally, leader); zero when clanless. Kept on the loaded
    /// record so every UserInfo/CharInfo rebuild resolves them without a second
    /// store lookup.
    pub clan_crest_id: i32,
    pub clan_large_crest_id: i32,
    pub clan_ally_id: i64,
    pub clan_ally_crest_id: i32,
    pub clan_leader_id: i64,
    pub clan_join_expiry_time: i64,
    pub clan_create_expiry_time: i64,
    pub items: Vec<ItemRecord>,
    /// Learned passive skills (`(self_id, level)`, ordered by skill id) loaded
    /// with the record so stat builders can apply passive skill stats without
    /// an extra `skills` query in every UserInfo/combat refresh path.
    pub passive_skills: Vec<(u32, i32)>,
}

/// One row of the `clans` table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClanRecord {
    pub id: i64,
    pub name: String,
    pub level: i32,
    pub leader_id: i64,
    pub crest_id: i32,
    pub crest_large_id: i32,
    pub ally_id: i64,
    pub ally_name: String,
    pub ally_crest_id: i32,
    pub dissolving_expiry_time: i64,
    pub char_penalty_expiry_time: i64,
    pub ally_dissolve_at: i64,
    pub ally_oust_at: i64,
}

/// One row of the `alliances` table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AllianceRecord {
    pub id: i64,
    pub name: String,
    pub leader_clan_id: i64,
    pub crest_id: i32,
    pub created_at: i64,
    pub oust_penalty_expiry: i64,
}

/// One row of the `clan_halls` table.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ClanHallRow {
    pub hall_id: i64,
    pub owner_clan_id: i64,
    pub state: i64,
    pub auction_end_at: i64,
    pub minimum_bid: i64,
    pub deposit: i64,
    pub rent_due_at: i64,
    pub cost_fail: i64,
    pub auto_sell_flag: bool,
    pub auto_sell_at: i64,
    pub last_cancel_at: i64,
    pub round: i64,
    pub door_open: bool,
    pub hp_level: i64,
    pub mp_level: i64,
    pub exp_level: i64,
    pub support_level: i64,
    pub teleport_level: i64,
    pub item_level: i64,
    pub service_due_at: i64,
    pub next_rent_retry_at: i64,
}

/// One row of the `clan_hall_bids` table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClanHallBidRow {
    pub hall_id: i64,
    pub clan_id: i64,
    pub amount: i64,
    pub placed_at: i64,
}

/// One row of the `castle_functions` table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CastleFunctionRow {
    pub castle_id: i64,
    pub func_type: i32,
    pub level: i32,
    pub lease: i64,
    pub rate: i64,
    pub end_time: i64,
}

/// Persisted castle ownership snapshot stored inside `castle_sieges.state`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CastleOwnershipRow {
    pub castle_id: i64,
    pub owner_clan_id: i64,
    pub former_owners: Vec<i64>,
    pub original_owner: Option<i64>,
    pub battle_ends_at: Option<i64>,
}

/// One clan member in `PledgeShowMemberListAll` order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClanMemberRow {
    pub id: i64,
    pub name: String,
    pub title: String,
    pub level: i32,
    pub class_id: i32,
    pub privileges: i32,
    /// True when the member's account is a bot (`bot_%`) or the character has a
    /// persisted `bot_life_state` row. Used by the observer to tell legacy bot
    /// clans from real player-managed clans.
    pub is_bot: bool,
}

/// One persisted native bot life row (`bot_life_state`).
#[derive(Clone, Debug, PartialEq)]
pub struct BotLifeRow {
    pub character_id: i64,
    pub account_name: String,
    pub character_name: String,
    pub level: i32,
    /// Current character classId. Mirrored into `characters.classId` by
    /// `upsert_bot_life_states` so promotions survive restarts without adding a
    /// column to `bot_life_state`.
    pub class_id: i32,
    pub exp: i64,
    pub sp: i64,
    pub adena: i64,
    pub home_region: Option<String>,
    pub current_region: Option<String>,
    pub spot_id: Option<String>,
    pub activity: String,
    pub phase: String,
    pub loc_x: i32,
    pub loc_y: i32,
    pub loc_z: i32,
    pub hp: f64,
    pub max_hp: f64,
    pub mp: f64,
    pub max_mp: f64,
    pub party_id: Option<String>,
    pub stats_json: String,
    pub activity_started_at: Option<i64>,
    pub next_resolve_at: Option<i64>,
    pub last_resolved_at: Option<i64>,
    pub updated_at: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct NewCharacterSpec {
    pub username: String,
    pub name: String,
    pub class_id: i32,
    pub race: i32,
    pub sex: i32,
    pub face: i32,
    pub hair: i32,
    pub hair_color: i32,
    pub level: i32,
    pub hp: f64,
    pub max_hp: f64,
    pub mp: f64,
    pub max_mp: f64,
    pub cp: f64,
    pub max_cp: f64,
    pub loc_x: i32,
    pub loc_y: i32,
    pub loc_z: i32,
    pub starter_items: Vec<NewItemSpec>,
    pub starter_skills: Vec<NewSkillSpec>,
    pub starter_shortcuts: Vec<NewShortcutSpec>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewItemSpec {
    pub self_id: u32,
    pub name: String,
    pub amount: i64,
    pub equipped: bool,
    pub slot: i32,
    pub class1: i16,
    pub class2: i16,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewSkillSpec {
    pub self_id: u32,
    pub name: String,
    pub passive: bool,
    pub level: i32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SubclassRecord {
    pub class_index: i32,
    pub class_id: i32,
    pub level: i32,
    pub exp: i64,
    pub sp: i64,
    pub hp: f64,
    pub mp: f64,
    pub cp: f64,
    pub active: bool,
}

/// Error returned by [`WorldStore::acquire_skill_atomic`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AcquireSkillError {
    InsufficientSp,
    MissingItem,
    UnexpectedLevel { current: i32 },
    InvalidInput(&'static str),
    Io(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AcquireSkillOutcome {
    pub new_sp: i64,
    pub consumed_book: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SubclassError {
    LevelTooLow,
    MaxSubclasses,
    SlotNotFound,
    AlreadyActive,
    InvalidSlot,
    Io(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedLocationRecord {
    pub id: i64,
    pub character_id: i64,
    pub name: String,
    pub loc_x: i32,
    pub loc_y: i32,
    pub loc_z: i32,
    pub head: i32,
}

/// Single item stored inside a persistent pet inventory (`pet_data.inventory_json`).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PetInventoryItemRecord {
    pub id: i64,
    pub self_id: u32,
    pub name: String,
    pub amount: i64,
    pub enchant: i16,
    pub equipped: bool,
}

/// Atomic operation executed by [`WorldStore::transfer_pet_inventory`].
#[derive(Clone, Debug)]
pub enum PetInventoryTransfer<'a> {
    Deposit {
        source_item_id: i64,
        amount: i64,
        stackable: bool,
        item_mass: f64,
        is_restricted: bool,
        max_pet_load: f64,
        max_pet_slots: usize,
    },
    Withdraw {
        pet_item_id: i64,
        amount: i64,
        stackable: bool,
        item_mass: f64,
        max_player_load: Option<f64>,
    },
    ToggleEquip {
        pet_item_id: i64,
        same_slot_self_ids: &'a [u32],
    },
    ConsumeFood {
        pet_item_id: i64,
        amount: i64,
        feed_gain: i32,
        max_feed: i32,
    },
}

/// Result returned by [`WorldStore::transfer_pet_inventory`].
#[derive(Clone, Debug)]
pub struct PetInventoryTransferResult {
    pub pet: PetDataRecord,
    pub moved_self_id: u32,
    pub equipped_after: bool,
    pub consumed_feed_gain: i32,
}

/// Persisted state for a pet control item (collar/flute/horn) in `pet_data`.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PetDataRecord {
    pub object_id: i64,
    pub npc_id: u32,
    pub level: i32,
    pub exp: i64,
    pub sp: i64,
    pub hp: f64,
    pub mp: f64,
    pub fed: i32,
    pub dead: bool,
    pub lost_exp: i64,
    pub name: String,
    pub inventory: Vec<PetInventoryItemRecord>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewShortcutSpec {
    pub id: i32,
    pub kind: i32,
    pub slot: i32,
    pub unknown: i32,
}

/// One command entry of a persisted C4 macro (`macros.commands` JSON array).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MacroCommandRecord {
    pub entry: i32,
    pub cmd_type: i32,
    pub d1: i32,
    pub d2: i32,
    pub command: String,
}

/// One row of the `macros` table with its commands parsed from JSON.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MacroRecord {
    pub id: i32,
    pub icon: i32,
    pub name: String,
    pub descr: String,
    pub acronym: String,
    pub commands: Vec<MacroCommandRecord>,
}

/// One row of the `clan_crests` table.
/// Maximum Community Board memos stored per character.
pub const MAX_BBS_MEMOS_PER_CHAR: usize = 50;
/// Maximum Community Board favorites stored per character.
pub const MAX_BBS_FAVORITES_PER_CHAR: usize = 12;
/// Maximum petitions a character may submit per UTC day (C4 limit).
pub const MAX_PETITIONS_PER_DAY: i32 = 5;


/// Maximum Community Board inbox mail messages stored per recipient.
pub const MAX_BBS_MAIL_INBOX: usize = 50;

/// One row of the `bbs_mail` table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BbsMailRecord {
    pub id: i64,
    pub sender_id: i64,
    pub sender_name: String,
    pub recipient_id: i64,
    pub recipient_name: String,
    pub title: String,
    pub body: String,
    pub is_read: bool,
    pub created_at: i64,
}

/// Typed failure reasons for Community Board mail sending.
#[derive(Debug, PartialEq, Eq)]
pub enum BbsMailError {
    InvalidInput,
    RecipientNotFound,
    InboxFull,
    Io(String),
}

/// One row of the `bbs_memos` table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BbsMemoRecord {
    pub id: i64,
    pub char_id: i64,
    pub title: String,
    pub body: String,
    pub created_at: i64,
}

/// One row of the `bbs_clan_notices` table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BbsClanNoticeRecord {
    pub clan_id: i64,
    pub notice: String,
    pub enabled: bool,
    pub updated_at: i64,
}

/// One row of the `bbs_favorites` table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BbsFavoriteRecord {
    pub slot: i32,
    pub title: String,
    pub bypass: String,
}

/// One row of the `petitions` table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PetitionRecord {
    pub id: i32,
    pub char_id: i64,
    pub char_name: String,
    pub kind: i32,
    pub content: String,
    pub status: String,
    pub day: i64,
    pub handler_char_id: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
}

/// Result of submitting a new petition into the persistent GM queue.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PetitionSubmitOutcome {
    pub petition_id: i32,
    pub queue_len: i32,
    pub remaining_today: i32,
}

/// Typed failure reasons for petition lifecycle operations.
#[derive(Debug)]
pub enum PetitionError {
    InvalidInput,
    AlreadyActive,
    DailyLimitReached,
    NotFound,
    InvalidTransition,
    Overflow,
    Io(io::Error),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClanCrestRecord {
    pub id: i32,
    pub clan_id: i64,
    pub kind: String,
    pub data: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AccountAuthOutcome {
    Authenticated(String),
    WrongPassword,
    NotFound,
}

#[derive(Debug)]
pub enum CreateCharError {
    TooManyCharacters,
    NameAlreadyExists,
    InvalidName,
    Io(io::Error),
}

impl PartialEq for CreateCharError {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::TooManyCharacters, Self::TooManyCharacters)
            | (Self::NameAlreadyExists, Self::NameAlreadyExists)
            | (Self::InvalidName, Self::InvalidName) => true,
            (Self::Io(a), Self::Io(b)) => a.kind() == b.kind(),
            _ => false,
        }
    }
}

impl fmt::Display for CreateCharError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooManyCharacters => write!(f, "account already has maximum characters"),
            Self::NameAlreadyExists => write!(f, "character name already exists"),
            Self::InvalidName => write!(f, "invalid character name"),
            Self::Io(err) => write!(f, "persistence I/O error: {err}"),
        }
    }
}

impl std::error::Error for CreateCharError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(err) => Some(err),
            _ => None,
        }
    }
}

impl From<io::Error> for CreateCharError {
    fn from(err: io::Error) -> Self {
        Self::Io(err)
    }
}

/// Counts of rows found when the database was opened.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StoreRecoveryStats {
    /// `true` when the database file already existed (and therefore was recovered by SQLite).
    pub snapshot_loaded: bool,
    pub accounts: usize,
    pub characters: usize,
}

fn sql_err(err: rusqlite::Error) -> io::Error {
    io::Error::other(format!("sqlite: {err}"))
}

fn is_valid_character_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 16 && name.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// Parses the C4 macro command JSON stored in `macros.commands`.
/// Malformed rows degrade to an empty list, matching JS `Macro.fetchMacros`.
fn parse_macro_commands(raw: &str) -> Vec<MacroCommandRecord> {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(raw) else {
        return Vec::new();
    };
    let Some(items) = value.as_array() else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| {
            let obj = item.as_object()?;
            let int = |key: &str| -> i32 {
                obj.get(key)
                    .and_then(serde_json::Value::as_i64)
                    .and_then(|v| i32::try_from(v).ok())
                    .unwrap_or(0)
            };
            Some(MacroCommandRecord {
                entry: int("entry"),
                cmd_type: int("type"),
                d1: int("d1"),
                d2: int("d2"),
                command: obj
                    .get("command")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .to_string(),
            })
        })
        .collect()
}

/// Serializes macro commands into the JS-compatible JSON array stored in `macros.commands`.
fn serialize_macro_commands(commands: &[MacroCommandRecord]) -> String {
    let items: Vec<serde_json::Value> = commands
        .iter()
        .map(|c| {
            serde_json::json!({
                "entry": c.entry,
                "type": c.cmd_type,
                "d1": c.d1,
                "d2": c.d2,
                "command": c.command,
            })
        })
        .collect();
    serde_json::Value::Array(items).to_string()
}

use l2_clan_core::lifecycle::{
    clan_crest_id_from_seed, CLAN_CREST_CLEARED_ID, MAX_CLAN_CREST_ID, MIN_CLAN_CREST_ID,
};
#[cfg(test)]
use l2_clan_core::lifecycle::CLAN_CREST_ID_SPAN;

const CLAN_CREST_RETRY_LIMIT: u64 = 32;

/// Builds an unpredictable-enough seed without adding an RNG dependency:
/// `RandomState` is OS/thread seeded and mixed with the wall-clock nanoseconds
/// and clan id. This is a cache-busting uniqueness id, not a secret token.
fn clan_crest_seed(clan_id: i64) -> u64 {
    use std::hash::{BuildHasher, Hasher};
    let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
    hasher.write_i64(clan_id);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or(0);
    hasher.write_u128(nanos);
    hasher.finish()
}

/// Allocates a free high crest id inside the open transaction. It retries a
/// bounded number of seeded candidates, then falls back to one past the current
/// high-id maximum so uniqueness is guaranteed until the i32 high range is full.
fn allocate_clan_crest_id(tx: &Transaction<'_>, base_seed: u64) -> io::Result<i32> {
    for attempt in 0..CLAN_CREST_RETRY_LIMIT {
        let candidate = clan_crest_id_from_seed(
            base_seed.wrapping_add(attempt.wrapping_mul(0x9E37_79B9_7F4A_7C15)),
        );
        let taken: Option<i64> = tx
            .query_row(
                "SELECT id FROM clan_crests WHERE id = ?1",
                params![candidate],
                |row| row.get(0),
            )
            .optional()
            .map_err(sql_err)?;
        if taken.is_none() {
            return Ok(candidate);
        }
    }
    let max_existing: i64 = tx
        .query_row(
            "SELECT COALESCE(MAX(id), 0) FROM clan_crests WHERE id >= ?1",
            params![MIN_CLAN_CREST_ID],
            |row| row.get(0),
        )
        .map_err(sql_err)?;
    let next = max_existing
        .max(i64::from(MIN_CLAN_CREST_ID) - 1)
        .checked_add(1)
        .filter(|id| *id <= i64::from(MAX_CLAN_CREST_ID))
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::AlreadyExists,
                "clan crest id space exhausted",
            )
        })?;
    i32::try_from(next).map_err(|_| {
        io::Error::new(
            io::ErrorKind::AlreadyExists,
            "clan crest id space exhausted",
        )
    })
}

#[derive(Clone, Debug, Default)]
struct PendingHot {
    location: Option<(i32, i32, i32, i32)>,
    vitals: Option<(f64, f64, f64, f64, f64)>,
    experience: Option<(i32, i64, i64)>,
    item_amounts: HashMap<i64, i64>,
}

pub struct WorldStore {
    conn: Connection,
    db_path: PathBuf,
    world_data: Option<Arc<LoadedWorldData>>,
    newbie_policy: NewbiePolicy,
    pending: HashMap<i64, PendingHot>,
    flush_seq: u64,
    perf: Option<SharedPerfCollector>,
}

/// Extra atomic side-effects executed inside `WorldStore::apply_quest_step_with_extras`'s
/// single `IMMEDIATE` SQLite transaction.
#[derive(Clone, Debug, Default)]
pub struct QuestStepExtras {
    /// Atomic PK CAS `(expected_pk, next_pk)` (Q422 Sin Eater).
    pub pk_cas: Option<(i32, i32)>,
    /// Atomic pet item grant + `pet_data` insert (Q419 Wolf Collar).
    /// Fails with `"quest_reward_slots"` / `"quest_reward_weight"` if capacity is exceeded.
    pub pet_give: Option<(AddItemSpec, PetDataRecord, f64)>,
    /// Atomic hatchling -> strider evolution `(hatch_item_id, expected_hatch_self_id, strider_spec, strider_npc_id, min_level, base_hp, base_mp)` (Q421).
    pub pet_evolve: Option<(i64, u32, AddItemSpec, u32, i32, f64, f64)>,
    /// Atomic class promotion to `target_class_id` using POST-EXP-AWARD `level` (Q401-Q418, Q1001).
    pub promote_class_to: Option<i32>,
    /// In-transaction capacity check against `max_load` for every `gives` entry (`RecipeContract` claim).
    pub check_capacity_max_load: Option<f64>,
    /// Recipes deleted from `character_recipes` inside the same transaction (Q216/abort cleanup).
    pub delete_recipes: Vec<i32>,
}

fn tx_check_reward_capacity(
    tx: &Transaction<'_>,
    world_data: Option<&LoadedWorldData>,
    character_id: i64,
    race: i32,
    self_id: u32,
    amount: i64,
    stackable: bool,
    mass: f64,
    max_load: f64,
) -> io::Result<()> {
    let slot_limit = tx_inventory_slot_limit(tx, character_id, race)?;
    let used_slots: i64 = tx
        .query_row(
            "SELECT COUNT(*) FROM items WHERE characterId = ?1 AND amount > 0",
            params![character_id],
            |r| r.get(0),
        )
        .map_err(sql_err)?;
    let existing_stack: Option<i64> = if stackable {
        tx.query_row(
            "SELECT amount FROM items \
             WHERE characterId = ?1 AND selfId = ?2 AND enchant = 0 AND petData IS NULL AND amount > 0 \
             ORDER BY id LIMIT 1",
            params![character_id, i64::from(self_id)],
            |r| r.get(0),
        )
        .optional()
        .map_err(sql_err)?
    } else {
        None
    };
    if let Some(cur_amt) = existing_stack {
        if cur_amt
            .checked_add(amount)
            .is_none_or(|total| total > i64::from(i32::MAX))
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "quest_reward_stack",
            ));
        }
    } else if used_slots.max(0) as usize >= slot_limit {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "quest_reward_slots",
        ));
    }
    let add_weight = mass.max(0.0) * (amount.max(0) as f64);
    if max_load.is_finite() && max_load > 0.0 && add_weight > 0.0 {
        let mut stmt = tx
            .prepare("SELECT selfId, amount FROM items WHERE characterId = ?1 AND amount > 0")
            .map_err(sql_err)?;
        let rows: Vec<(u32, i64)> = stmt
            .query_map(params![character_id], |r| {
                let sid: i64 = r.get(0)?;
                let amt: i64 = r.get(1)?;
                Ok((sid.max(0) as u32, amt))
            })
            .map_err(sql_err)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(sql_err)?;
        drop(stmt);
        let cur_weight: f64 = rows
            .into_iter()
            .map(|(sid, amt)| {
                let m = world_data
                    .and_then(|wd| wd.item_wire.get(&sid))
                    .map(|w| w.mass.max(0.0))
                    .unwrap_or(0.0);
                m * (amt as f64)
            })
            .sum();
        if cur_weight + add_weight > max_load {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "quest_reward_weight",
            ));
        }
    }
    Ok(())
}

fn tx_verify_adena_transfer(
    tx: &Transaction<'_>,
    from_char_id: i64,
    to_char_id: i64,
    amount: i64,
) -> io::Result<()> {
    if amount <= 0 {
        return Ok(());
    }
    let has_negative_adena: bool = tx
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM items WHERE characterId IN (?1, ?2) AND selfId = 57 AND equipped = 0 AND amount < 0)",
            params![from_char_id, to_char_id],
            |r| r.get(0),
        )
        .map_err(sql_err)?;
    if has_negative_adena {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "negative_adena_balance",
        ));
    }
    let mut from_stmt = tx
        .prepare_cached(
            "SELECT amount FROM items \
             WHERE characterId = ?1 AND selfId = 57 AND equipped = 0 AND petData IS NULL AND amount > 0 \
             ORDER BY id",
        )
        .map_err(sql_err)?;
    let from_rows: Vec<i64> = from_stmt
        .query_map(params![from_char_id], |r| r.get(0))
        .map_err(sql_err)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(sql_err)?;
    drop(from_stmt);
    let to_first_row: i64 = tx
        .query_row(
            "SELECT COALESCE((SELECT amount FROM items \
             WHERE characterId = ?1 AND selfId = 57 AND equipped = 0 AND petData IS NULL AND amount > 0 \
             ORDER BY id LIMIT 1), 0)",
            params![to_char_id],
            |r| r.get(0),
        )
        .map_err(sql_err)?;
    let mut running_dest = u64::try_from(to_first_row).map_err(|_| {
        io::Error::new(io::ErrorKind::InvalidInput, "invalid_adena_balance")
    })?;
    let mut remaining = u64::try_from(amount).map_err(|_| {
        io::Error::new(io::ErrorKind::InvalidInput, "invalid_adena_transfer_amount")
    })?;
    for row_bal in from_rows {
        if remaining == 0 {
            break;
        }
        let row_u64 = u64::try_from(row_bal).map_err(|_| {
            io::Error::new(io::ErrorKind::InvalidInput, "invalid_adena_balance")
        })?;
        let take = remaining.min(row_u64);
        let next = l2_economy_verified::transfer_adena(row_u64, running_dest, take).ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "adena_transfer_rejected")
        })?;
        running_dest = next.to_adena;
        remaining -= take;
    }
    if remaining > 0 {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "not_enough_adena"));
    }
    Ok(())
}

impl WorldStore {
    /// Opens (creating when absent) the SQLite database at `db_path`.
    pub fn open(db_path: &Path) -> io::Result<(Self, StoreRecoveryStats)> {
        if let Some(parent) = db_path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }
        let existed = db_path.exists();
        let conn = Connection::open(db_path).map_err(sql_err)?;
        // Set the busy timeout before switching journal mode: changing to WAL
        // takes a write lock and otherwise fails immediately with SQLITE_BUSY
        // when another connection (or a parallel test process) holds the file.
        conn.execute_batch(
            "PRAGMA busy_timeout = 5000; PRAGMA foreign_keys = ON; PRAGMA temp_store = MEMORY;",
        )
        .map_err(sql_err)?;
        conn.execute_batch("PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL;")
            .map_err(sql_err)?;
        let has_accounts: bool = conn
            .query_row(
                "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'accounts'",
                [],
                |_| Ok(true),
            )
            .optional()
            .map_err(sql_err)?
            .unwrap_or(false);
        if !has_accounts {
            conn.execute_batch(BASE_SCHEMA_SQL).map_err(sql_err)?;
        }
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS character_saved_locations (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                characterId INTEGER NOT NULL REFERENCES characters(id) ON DELETE CASCADE,
                name TEXT NOT NULL,
                locX INTEGER NOT NULL,
                locY INTEGER NOT NULL,
                locZ INTEGER NOT NULL,
                head INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS character_saved_locations_owner
                ON character_saved_locations(characterId, id);
            CREATE TABLE IF NOT EXISTS character_hennas (
                characterId INTEGER NOT NULL REFERENCES characters(id) ON DELETE CASCADE,
                slot INTEGER NOT NULL,
                symbolId INTEGER NOT NULL,
                PRIMARY KEY (characterId, slot)
            ) WITHOUT ROWID;",
        )
        .map_err(sql_err)?;
        // Castle residence finance and 24h tax-income buckets. The JS server
        // installs the same two tables in its siege repository; keeping the
        // names/shapes identical lets either server read the other's rows.
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS castle_sieges (
                castleId INTEGER PRIMARY KEY,
                state TEXT NOT NULL CHECK(json_valid(state))
            );
            CREATE TABLE IF NOT EXISTS castle_tax_income (
                minute INTEGER NOT NULL,
                castleId INTEGER NOT NULL,
                amount INTEGER NOT NULL,
                PRIMARY KEY (minute, castleId)
            ) WITHOUT ROWID;
            CREATE TABLE IF NOT EXISTS clan_wars (
                attackerClanId INTEGER NOT NULL,
                defenderClanId INTEGER NOT NULL,
                startedAt INTEGER NOT NULL,
                PRIMARY KEY (attackerClanId, defenderClanId)
            ) WITHOUT ROWID;
            CREATE TABLE IF NOT EXISTS alliances (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                name TEXT NOT NULL COLLATE NOCASE UNIQUE,
                leaderClanId INTEGER NOT NULL,
                crestId INTEGER NOT NULL DEFAULT 0,
                createdAt INTEGER NOT NULL DEFAULT 0,
                oustPenaltyExpiry INTEGER NOT NULL DEFAULT 0
            );
            CREATE TABLE IF NOT EXISTS clan_halls (
                hallId INTEGER PRIMARY KEY,
                ownerClanId INTEGER NOT NULL DEFAULT 0,
                state INTEGER NOT NULL DEFAULT 0,
                auctionEndAt INTEGER NOT NULL DEFAULT 0,
                minimumBid INTEGER NOT NULL DEFAULT 0,
                deposit INTEGER NOT NULL DEFAULT 0,
                rentDueAt INTEGER NOT NULL DEFAULT 0,
                costFail INTEGER NOT NULL DEFAULT 0,
                autoSellFlag INTEGER NOT NULL DEFAULT 0,
                autoSellAt INTEGER NOT NULL DEFAULT 0,
                lastCancelAt INTEGER NOT NULL DEFAULT 0,
                round INTEGER NOT NULL DEFAULT 0,
                doorOpen INTEGER NOT NULL DEFAULT 0,
                hpLevel INTEGER NOT NULL DEFAULT 0,
                mpLevel INTEGER NOT NULL DEFAULT 0,
                expLevel INTEGER NOT NULL DEFAULT 0,
                supportLevel INTEGER NOT NULL DEFAULT 0,
                teleportLevel INTEGER NOT NULL DEFAULT 0,
                itemLevel INTEGER NOT NULL DEFAULT 0,
                serviceDueAt INTEGER NOT NULL DEFAULT 0,
                nextRentRetryAt INTEGER NOT NULL DEFAULT 0
            );
            CREATE TABLE IF NOT EXISTS clan_hall_bids (
                hallId INTEGER NOT NULL,
                clanId INTEGER NOT NULL,
                amount INTEGER NOT NULL,
                placedAt INTEGER NOT NULL,
                PRIMARY KEY (hallId, clanId)
            ) WITHOUT ROWID;
            CREATE TABLE IF NOT EXISTS pet_data (
                object_id INTEGER PRIMARY KEY,
                npc_id INTEGER NOT NULL,
                level INTEGER NOT NULL,
                exp INTEGER NOT NULL DEFAULT 0,
                sp INTEGER NOT NULL DEFAULT 0,
                hp REAL NOT NULL,
                mp REAL NOT NULL,
                fed INTEGER NOT NULL DEFAULT 0,
                dead INTEGER NOT NULL DEFAULT 0,
                lost_exp INTEGER NOT NULL DEFAULT 0,
                name TEXT NOT NULL DEFAULT '',
                inventory_json TEXT NOT NULL DEFAULT '[]'
            );
            CREATE TABLE IF NOT EXISTS seven_signs_certificates (
                castleId INTEGER NOT NULL,
                cycle INTEGER NOT NULL,
                issued INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY (castleId, cycle)
            ) WITHOUT ROWID;
            CREATE TABLE IF NOT EXISTS seven_signs_festival_scores (
                cycle INTEGER NOT NULL,
                bracket INTEGER NOT NULL,
                side INTEGER NOT NULL,
                score INTEGER NOT NULL,
                membersJson TEXT NOT NULL CHECK(json_valid(membersJson)),
                updatedAt INTEGER NOT NULL,
                PRIMARY KEY (cycle, bracket, side)
            ) WITHOUT ROWID;
            CREATE TABLE IF NOT EXISTS seven_signs_festival_prizes (
                cycle INTEGER NOT NULL,
                bracket INTEGER NOT NULL,
                characterId INTEGER NOT NULL,
                amount INTEGER NOT NULL,
                claimed INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY (cycle, bracket, characterId)
            ) WITHOUT ROWID;
            CREATE TABLE IF NOT EXISTS seven_signs_festival_pots (
                cycle INTEGER NOT NULL,
                bracket INTEGER NOT NULL,
                pot INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY (cycle, bracket)
            ) WITHOUT ROWID;
            CREATE TABLE IF NOT EXISTS clan_warehouse_items (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                clanId INTEGER NOT NULL REFERENCES clans(id) ON DELETE CASCADE,
                selfId INTEGER NOT NULL,
                name TEXT NOT NULL DEFAULT '',
                kind TEXT NOT NULL DEFAULT '',
                amount INTEGER NOT NULL DEFAULT 1 CHECK(amount > 0),
                enchant INTEGER NOT NULL DEFAULT 0 CHECK(enchant >= 0),
                petData TEXT,
                reservedAmount INTEGER NOT NULL DEFAULT 0 CHECK(reservedAmount >= 0),
                createdAt INTEGER NOT NULL DEFAULT 0,
                updatedAt INTEGER NOT NULL DEFAULT 0
            );
            CREATE INDEX IF NOT EXISTS clan_warehouse_items_clan_self
                ON clan_warehouse_items(clanId, selfId, amount);
            CREATE TABLE IF NOT EXISTS freight_items (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                accountName TEXT NOT NULL,
                ownerCharacterId INTEGER NOT NULL REFERENCES characters(id) ON DELETE CASCADE,
                senderCharacterId INTEGER NOT NULL DEFAULT 0,
                selfId INTEGER NOT NULL,
                name TEXT NOT NULL DEFAULT '',
                kind TEXT NOT NULL DEFAULT '',
                amount INTEGER NOT NULL DEFAULT 1 CHECK(amount > 0),
                enchant INTEGER NOT NULL DEFAULT 0 CHECK(enchant >= 0),
                petData TEXT,
                createdAt INTEGER NOT NULL DEFAULT 0,
                updatedAt INTEGER NOT NULL DEFAULT 0
            );
            CREATE INDEX IF NOT EXISTS freight_items_owner_self
                ON freight_items(ownerCharacterId, selfId, amount);
            CREATE TABLE IF NOT EXISTS castle_manor_production (
                castleId INTEGER NOT NULL,
                seedId INTEGER NOT NULL,
                canProduce INTEGER NOT NULL,
                startProduce INTEGER NOT NULL,
                seedPrice INTEGER NOT NULL,
                period INTEGER NOT NULL,
                PRIMARY KEY (castleId, seedId, period)
            ) WITHOUT ROWID;
            CREATE TABLE IF NOT EXISTS castle_manor_procure (
                castleId INTEGER NOT NULL,
                cropId INTEGER NOT NULL,
                canBuy INTEGER NOT NULL,
                startBuy INTEGER NOT NULL,
                price INTEGER NOT NULL,
                rewardType INTEGER NOT NULL,
                period INTEGER NOT NULL,
                PRIMARY KEY (castleId, cropId, period)
            ) WITHOUT ROWID;
            CREATE TABLE IF NOT EXISTS castle_manor_state (
                castleId INTEGER PRIMARY KEY,
                nextTurnoverMs INTEGER NOT NULL,
                lastTurnoverMs INTEGER NOT NULL,
                approved INTEGER NOT NULL DEFAULT 0,
                reservedBudget INTEGER NOT NULL DEFAULT 0,
                spentBudget INTEGER NOT NULL DEFAULT 0
            );
            CREATE TABLE IF NOT EXISTS castle_functions (
                castleId INTEGER NOT NULL,
                type INTEGER NOT NULL,
                level INTEGER NOT NULL DEFAULT 0,
                lease INTEGER NOT NULL DEFAULT 0,
                rate INTEGER NOT NULL DEFAULT 0,
                endTime INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY (castleId, type)
            ) WITHOUT ROWID;
            CREATE TABLE IF NOT EXISTS olympiad_meta (
                key TEXT PRIMARY KEY,
                value INTEGER NOT NULL
            ) WITHOUT ROWID;
            CREATE TABLE IF NOT EXISTS olympiad_nobles (
                char_id INTEGER PRIMARY KEY,
                class_id INTEGER NOT NULL,
                char_name TEXT NOT NULL,
                olympiad_points INTEGER NOT NULL,
                competitions_done INTEGER NOT NULL DEFAULT 0,
                competitions_won INTEGER NOT NULL DEFAULT 0,
                competitions_lost INTEGER NOT NULL DEFAULT 0,
                is_noblesse INTEGER NOT NULL DEFAULT 0,
                hero_cycle INTEGER NOT NULL DEFAULT 0,
                hero_win_count INTEGER NOT NULL DEFAULT 0,
                previous_point INTEGER NOT NULL DEFAULT 0,
                standby_bonus_claimed_cycle INTEGER NOT NULL DEFAULT 0,
                updated_at INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS olympiad_fights (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                cycle INTEGER NOT NULL,
                fight_type TEXT NOT NULL,
                char_a_id INTEGER NOT NULL,
                char_b_id INTEGER NOT NULL,
                winner_id INTEGER,
                point_delta INTEGER NOT NULL DEFAULT 0,
                started_at INTEGER NOT NULL,
                ended_at INTEGER
            );
            CREATE TABLE IF NOT EXISTS heroes (
                char_id INTEGER PRIMARY KEY,
                class_id INTEGER NOT NULL,
                char_name TEXT NOT NULL,
                cycle INTEGER NOT NULL,
                stand_by INTEGER NOT NULL DEFAULT 1,
                abilities_active INTEGER NOT NULL DEFAULT 0,
                weapon_item_id INTEGER,
                win_count INTEGER NOT NULL DEFAULT 1,
                updated_at INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS raid_boss_state (
                boss_id INTEGER PRIMARY KEY,
                respawn_at_ms INTEGER NOT NULL,
                updated_at INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS character_friends (
                char_id INTEGER NOT NULL REFERENCES characters(id) ON DELETE CASCADE,
                friend_id INTEGER NOT NULL REFERENCES characters(id) ON DELETE CASCADE,
                PRIMARY KEY (char_id, friend_id)
            ) WITHOUT ROWID;
            CREATE TABLE IF NOT EXISTS character_blocks (
                char_id INTEGER NOT NULL REFERENCES characters(id) ON DELETE CASCADE,
                blocked_id INTEGER NOT NULL REFERENCES characters(id) ON DELETE CASCADE,
                PRIMARY KEY (char_id, blocked_id)
            ) WITHOUT ROWID;
            CREATE TABLE IF NOT EXISTS character_block_settings (
                char_id INTEGER PRIMARY KEY REFERENCES characters(id) ON DELETE CASCADE,
                all_block INTEGER NOT NULL DEFAULT 0
            ) WITHOUT ROWID;
            CREATE TABLE IF NOT EXISTS character_saved_cubics (
                char_id INTEGER PRIMARY KEY REFERENCES characters(id) ON DELETE CASCADE,
                cubics_json TEXT NOT NULL
            ) WITHOUT ROWID;
            CREATE TABLE IF NOT EXISTS character_recommendations (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                day INTEGER NOT NULL,
                sourceId INTEGER NOT NULL REFERENCES characters(id) ON DELETE CASCADE,
                targetId INTEGER NOT NULL REFERENCES characters(id) ON DELETE CASCADE,
                reason TEXT NOT NULL,
                createdAt INTEGER NOT NULL,
                UNIQUE(day, sourceId, targetId)
            );
            CREATE TABLE IF NOT EXISTS bbs_memos (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                char_id INTEGER NOT NULL REFERENCES characters(id) ON DELETE CASCADE,
                title TEXT NOT NULL,
                body TEXT NOT NULL,
                created_at INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS bbs_memos_owner
                ON bbs_memos(char_id, id DESC);
            CREATE TABLE IF NOT EXISTS bbs_mail (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                sender_id INTEGER NOT NULL REFERENCES characters(id) ON DELETE CASCADE,
                sender_name TEXT NOT NULL,
                recipient_id INTEGER NOT NULL REFERENCES characters(id) ON DELETE CASCADE,
                recipient_name TEXT NOT NULL,
                title TEXT NOT NULL,
                body TEXT NOT NULL,
                is_read INTEGER NOT NULL DEFAULT 0,
                created_at INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS bbs_mail_recipient
                ON bbs_mail(recipient_id, id DESC);
            CREATE TABLE IF NOT EXISTS bbs_clan_notices (
                clan_id INTEGER PRIMARY KEY REFERENCES clans(id) ON DELETE CASCADE,
                notice TEXT NOT NULL,
                enabled INTEGER NOT NULL DEFAULT 0,
                updated_at INTEGER NOT NULL
            ) WITHOUT ROWID;
            CREATE TABLE IF NOT EXISTS bbs_favorites (
                char_id INTEGER NOT NULL REFERENCES characters(id) ON DELETE CASCADE,
                slot INTEGER NOT NULL,
                title TEXT NOT NULL,
                bypass TEXT NOT NULL,
                PRIMARY KEY (char_id, slot)
            ) WITHOUT ROWID;
            CREATE TABLE IF NOT EXISTS petitions (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                char_id INTEGER NOT NULL REFERENCES characters(id) ON DELETE CASCADE,
                char_name TEXT NOT NULL,
                kind INTEGER NOT NULL,
                content TEXT NOT NULL,
                status TEXT NOT NULL,
                day INTEGER NOT NULL,
                handler_char_id INTEGER,
                created_at INTEGER NOT NULL,
                updated_at INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS petitions_char_day
                ON petitions(char_id, day);
            CREATE INDEX IF NOT EXISTS petitions_status_id
                ON petitions(status, id ASC);
            CREATE TABLE IF NOT EXISTS character_subclasses (
                characterId INTEGER NOT NULL REFERENCES characters(id) ON DELETE CASCADE,
                classIndex INTEGER NOT NULL,
                classId INTEGER NOT NULL,
                level INTEGER NOT NULL,
                exp INTEGER NOT NULL,
                sp INTEGER NOT NULL,
                hp REAL NOT NULL,
                mp REAL NOT NULL,
                cp REAL NOT NULL,
                active INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY(characterId, classIndex)
            );
            CREATE TABLE IF NOT EXISTS character_subclass_skills (
                characterId INTEGER NOT NULL REFERENCES characters(id) ON DELETE CASCADE,
                classIndex INTEGER NOT NULL,
                selfId INTEGER NOT NULL,
                name TEXT NOT NULL,
                passive INTEGER NOT NULL,
                level INTEGER NOT NULL,
                PRIMARY KEY(characterId, classIndex, selfId)
            );",
        )
        .map_err(sql_err)?;
        // Idempotent column migrations for older saves.
        let ensure_column = |table: &str, column: &str, ddl: &str| -> io::Result<()> {
            let exists = {
                let pragma = format!("PRAGMA table_info({table})");
                let mut stmt = conn.prepare(&pragma).map_err(sql_err)?;
                let names = stmt
                    .query_map([], |r| r.get::<_, String>(1))
                    .map_err(sql_err)?;
                let cols: Vec<String> = names.flatten().collect();
                cols.iter().any(|name| name == column)
            };
            if !exists {
                conn.execute(ddl, []).map_err(sql_err)?;
            }
            Ok(())
        };
        ensure_column(
            "characters",
            "skillCooldowns",
            "ALTER TABLE characters ADD COLUMN skillCooldowns TEXT NOT NULL DEFAULT '[]'",
        )?;
        ensure_column(
            "clans",
            "allyDissolveAt",
            "ALTER TABLE clans ADD COLUMN allyDissolveAt INTEGER NOT NULL DEFAULT 0",
        )?;
        ensure_column(
            "clans",
            "allyOustAt",
            "ALTER TABLE clans ADD COLUMN allyOustAt INTEGER NOT NULL DEFAULT 0",
        )?;
        ensure_column(
            "alliances",
            "oustPenaltyExpiry",
            "ALTER TABLE alliances ADD COLUMN oustPenaltyExpiry INTEGER NOT NULL DEFAULT 0",
        )?;
        ensure_column(
            "clan_halls",
            "nextRentRetryAt",
            "ALTER TABLE clan_halls ADD COLUMN nextRentRetryAt INTEGER NOT NULL DEFAULT 0",
        )?;
        ensure_column(
            "clan_halls",
            "teleportLevel",
            "ALTER TABLE clan_halls ADD COLUMN teleportLevel INTEGER NOT NULL DEFAULT 0",
        )?;
        ensure_column(
            "clan_halls",
            "itemLevel",
            "ALTER TABLE clan_halls ADD COLUMN itemLevel INTEGER NOT NULL DEFAULT 0",
        )?;
        ensure_column(
            "pet_data",
            "lost_exp",
            "ALTER TABLE pet_data ADD COLUMN lost_exp INTEGER NOT NULL DEFAULT 0",
        )?;
        ensure_column(
            "pet_data",
            "inventory_json",
            "ALTER TABLE pet_data ADD COLUMN inventory_json TEXT NOT NULL DEFAULT '[]'",
        )?;
        for (col, fallback) in [
            ("evalScore", 0),
            ("recRemain", 0),
            ("recDay", -1),
            ("recSpent", 0),
            ("recRevision", 0),
        ] {
            let ddl = format!(
                "ALTER TABLE characters ADD COLUMN {col} INTEGER NOT NULL DEFAULT {fallback}"
            );
            ensure_column("characters", col, &ddl)?;
        }
        let accounts: i64 = conn
            .query_row("SELECT COUNT(*) FROM accounts", [], |r| r.get(0))
            .map_err(sql_err)?;
        let characters: i64 = conn
            .query_row("SELECT COUNT(*) FROM characters", [], |r| r.get(0))
            .map_err(sql_err)?;
        let stats = StoreRecoveryStats {
            snapshot_loaded: existed && has_accounts,
            accounts: accounts.max(0) as usize,
            characters: characters.max(0) as usize,
        };
        Ok((
            Self {
                conn,
                db_path: db_path.to_path_buf(),
                world_data: None,
                newbie_policy: NewbiePolicy::Strict,
                pending: HashMap::new(),
                flush_seq: 0,
                perf: None,
            },
            stats,
        ))
    }

    /// Attaches the runtime hot-path profiler to time SQLite writes.
    pub fn set_perf_collector(&mut self, perf: SharedPerfCollector) {
        self.perf = Some(perf);
    }

    #[inline]
    fn sqlite_write_start(&self) -> Option<Instant> {
        self.perf.as_ref().map(|_| Instant::now())
    }

    #[inline]
    fn record_sqlite_write_since(&self, start: Instant) {
        if let Some(perf) = &self.perf {
            let us = u64::try_from(start.elapsed().as_micros()).unwrap_or(u64::MAX);
            perf.record_sqlite_write_us(us);
        }
    }

    #[inline]
    fn finish_sqlite_write(&self, start: Option<Instant>) {
        if let Some(t0) = start {
            self.record_sqlite_write_since(t0);
        }
    }

    /// Supplies static item/vitals data used to fill fields the SQL schema does not store.
    pub fn set_world_data(&mut self, world_data: Arc<LoadedWorldData>) {
        self.world_data = Some(world_data);
    }

    pub fn set_newbie_policy(&mut self, policy: NewbiePolicy) {
        self.newbie_policy = policy;
    }

    pub fn db_path(&self) -> &Path {
        &self.db_path
    }

    /// Persists a Grand Boss respawn deadline (epoch ms) so restarts preserve remaining cooldown.
    pub fn save_raid_boss_respawn(
        &self,
        boss_id: u32,
        respawn_at_ms: i64,
        updated_at: i64,
    ) -> io::Result<()> {
        let t0 = self.sqlite_write_start();
        self.conn
            .execute(
                "INSERT INTO raid_boss_state (boss_id, respawn_at_ms, updated_at)
                 VALUES (?1, ?2, ?3)
                 ON CONFLICT(boss_id) DO UPDATE SET
                   respawn_at_ms = excluded.respawn_at_ms,
                   updated_at = excluded.updated_at",
                params![i64::from(boss_id), respawn_at_ms, updated_at],
            )
            .map_err(sql_err)?;
        self.finish_sqlite_write(t0);
        Ok(())
    }

    /// Loads all persisted Grand Boss respawn deadlines (`boss_id -> respawn_at_ms`).
    pub fn load_raid_boss_respawns(&self) -> io::Result<Vec<(u32, i64)>> {
        let mut stmt = self
            .conn
            .prepare("SELECT boss_id, respawn_at_ms FROM raid_boss_state")
            .map_err(sql_err)?;
        let rows = stmt
            .query_map([], |r| {
                let id: i64 = r.get(0)?;
                let at: i64 = r.get(1)?;
                Ok((u32::try_from(id).unwrap_or(0), at))
            })
            .map_err(sql_err)?;
        let mut out = Vec::new();
        for row in rows {
            let (id, at) = row.map_err(sql_err)?;
            if id > 0 {
                out.push((id, at));
            }
        }
        Ok(out)
    }

    /// Deletes a Grand Boss respawn deadline once the boss has respawned.
    pub fn delete_raid_boss_respawn(&self, boss_id: u32) -> io::Result<()> {
        let t0 = self.sqlite_write_start();
        self.conn
            .execute(
                "DELETE FROM raid_boss_state WHERE boss_id = ?1",
                params![i64::from(boss_id)],
            )
            .map_err(sql_err)?;
        self.finish_sqlite_write(t0);
        Ok(())
    }

    fn build_item_record_with(
        world_data: Option<&LoadedWorldData>,
        id: i64,
        self_id: u32,
        name: String,
        amount: i64,
        enchant: i64,
        equipped: bool,
        db_slot: i64,
    ) -> ItemRecord {
        let wire = world_data.and_then(|wd| wd.item_wire.get(&self_id));
        let (class1, class2) = wire.map(|w| (w.class1, w.class2)).unwrap_or((0, 0));
        let canonical_slot = wire.map(|w| w.slot as i32);
        let raw_slot = db_slot.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
        let slot = if equipped {
            if (0..=31).contains(&raw_slot) {
                raw_slot
            } else {
                canonical_slot.unwrap_or(raw_slot)
            }
        } else {
            canonical_slot.unwrap_or(raw_slot)
        };
        ItemRecord {
            id,
            self_id,
            name,
            amount,
            enchant: enchant.clamp(0, i64::from(i16::MAX)) as i16,
            equipped,
            slot,
            class1,
            class2,
        }
    }

    fn build_item_record(
        &self,
        id: i64,
        self_id: u32,
        name: String,
        amount: i64,
        enchant: i64,
        equipped: bool,
        db_slot: i64,
    ) -> ItemRecord {
        Self::build_item_record_with(
            self.world_data.as_deref(),
            id,
            self_id,
            name,
            amount,
            enchant,
            equipped,
            db_slot,
        )
    }

    fn load_items(&self, character_id: i64) -> io::Result<Vec<ItemRecord>> {
        let mut stmt = self
            .conn
            .prepare_cached(
                "SELECT id, selfId, name, amount, enchant, equipped, slot FROM items \
                 WHERE characterId = ?1 ORDER BY id",
            )
            .map_err(sql_err)?;
        let rows = stmt
            .query_map(params![character_id], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, i64>(4)?,
                    r.get::<_, i64>(5)?,
                    r.get::<_, i64>(6)?,
                ))
            })
            .map_err(sql_err)?;
        let mut items = Vec::new();
        for row in rows {
            let (id, self_id, name, amount, enchant, equipped, slot) = row.map_err(sql_err)?;
            let self_id = u32::try_from(self_id).unwrap_or(0);
            items.push(self.build_item_record(
                id,
                self_id,
                name,
                amount,
                enchant,
                equipped != 0,
                slot,
            ));
        }
        Ok(items)
    }

    fn character_from_row(&self, r: &rusqlite::Row<'_>) -> rusqlite::Result<CharacterRecord> {
        let class_id: i32 = r.get(4)?;
        let level: i32 = r.get(10)?;
        let stored_cp: Option<f64> = r.get(15)?;
        let (cp, max_cp) = if let Some(wd) = &self.world_data {
            let (_, _, sim_max_cp) = wd.vitals_for(class_id.max(0) as u32, level.max(1) as u32);
            // NULL means the row predates CP persistence: fill the base maximum.
            // A stored finite value (including an explicit 0) is restored exactly
            // and clamped to the effective maximum where it is consumed.
            let init_cp = match stored_cp {
                Some(value) if value.is_finite() => value.max(0.0),
                _ => sim_max_cp,
            };
            (init_cp, sim_max_cp)
        } else {
            let stored = stored_cp
                .filter(|value| value.is_finite())
                .map(|value| value.max(0.0))
                .unwrap_or(0.0);
            (stored, stored)
        };
        Ok(CharacterRecord {
            id: r.get(0)?,
            username: r.get(1)?,
            name: r.get(2)?,
            title: r.get(3)?,
            class_id,
            race: r.get(5)?,
            sex: r.get(6)?,
            face: r.get(7)?,
            hair: r.get(8)?,
            hair_color: r.get(9)?,
            level,
            exp: r.get(11)?,
            sp: r.get(12)?,
            hp: r.get(13)?,
            max_hp: r.get(14)?,
            mp: r.get(16)?,
            max_mp: r.get(17)?,
            cp,
            max_cp,
            loc_x: r.get(18)?,
            loc_y: r.get(19)?,
            loc_z: r.get(20)?,
            head: r.get(21)?,
            pvp: r.get(22)?,
            pk: r.get(23)?,
            karma: r.get(24)?,
            eval_score: r.get(29)?,
            rec_remain: r.get(30)?,
            clan_id: r.get(25)?,
            clan_privileges: r.get(26)?,
            clan_crest_id: 0,
            clan_large_crest_id: 0,
            clan_ally_id: 0,
            clan_ally_crest_id: 0,
            clan_leader_id: 0,
            clan_join_expiry_time: r.get(27)?,
            clan_create_expiry_time: r.get(28)?,
            items: Vec::new(),
            passive_skills: Vec::new(),
        })
    }

    /// Resolves the character's clan display fields (crest, large crest, ally,
    /// ally crest, leader id) from the `clans` row.
    fn fill_clan_display(&self, ch: &mut CharacterRecord) {
        if ch.clan_id == 0 {
            return;
        }
        let Ok(mut stmt) = self.conn.prepare_cached(
            "SELECT leaderId, crestId, crestLargeId, allyId, allyCrestId \
             FROM clans WHERE id = ?1",
        ) else {
            return;
        };
        if let Ok((leader_id, crest_id, crest_large_id, ally_id, ally_crest_id)) = stmt
            .query_row(params![ch.clan_id], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i32>(1)?,
                    r.get::<_, i32>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, i32>(4)?,
                ))
            })
        {
            ch.clan_leader_id = leader_id;
            ch.clan_crest_id = crest_id;
            ch.clan_large_crest_id = crest_large_id;
            ch.clan_ally_id = ally_id;
            ch.clan_ally_crest_id = ally_crest_id;
        }
    }

    const CHARACTER_COLUMNS: &'static str = "id, username, name, title, classId, race, sex, face, \
        hair, hairColor, level, exp, sp, hp, maxHp, cp, mp, maxMp, locX, locY, locZ, head, pvp, \
        pk, karma, clanId, clanPrivileges, clanJoinExpiryTime, clanCreateExpiryTime, evalScore, \
        recRemain";

    fn apply_pending(&self, ch: &mut CharacterRecord) {
        let Some(p) = self.pending.get(&ch.id) else {
            return;
        };
        if let Some((x, y, z, head)) = p.location {
            ch.loc_x = x;
            ch.loc_y = y;
            ch.loc_z = z;
            ch.head = head;
        }
        if let Some((hp, max_hp, mp, max_mp, cp)) = p.vitals {
            ch.hp = hp;
            ch.max_hp = max_hp;
            ch.mp = mp;
            ch.max_mp = max_mp;
            ch.cp = cp;
        }
        if let Some((level, exp, sp)) = p.experience {
            ch.level = level;
            ch.exp = exp;
            ch.sp = sp;
        }
        for item in &mut ch.items {
            if let Some(amount) = p.item_amounts.get(&item.id) {
                item.amount = *amount;
            }
        }
    }

    fn query_characters(
        &self,
        where_clause: &str,
        param: &dyn rusqlite::ToSql,
    ) -> io::Result<Vec<CharacterRecord>> {
        let sql = format!(
            "SELECT {} FROM characters WHERE {} ORDER BY id",
            Self::CHARACTER_COLUMNS,
            where_clause
        );
        let mut stmt = self.conn.prepare_cached(&sql).map_err(sql_err)?;
        let rows = stmt
            .query_map([param], |r| self.character_from_row(r))
            .map_err(sql_err)?;
        let mut out = Vec::new();
        for row in rows {
            let mut ch = row.map_err(sql_err)?;
            ch.items = self.load_items(ch.id)?;
            ch.passive_skills = self
                .skills_for_character(ch.id)
                .into_iter()
                .filter(|row| row.2)
                .map(|(self_id, level, _)| (self_id.max(0) as u32, level))
                .collect();
            self.apply_pending(&mut ch);
            self.fill_clan_display(&mut ch);
            out.push(ch);
        }
        Ok(out)
    }

    /// `(self_id, level, passive)` rows of the `skills` table, ordered by skill id.
    pub fn skills_for_character(&self, character_id: i64) -> Vec<(i32, i32, bool)> {
        let Ok(mut stmt) = self.conn.prepare_cached(
            "SELECT selfId, level, passive FROM skills WHERE characterId = ?1 ORDER BY selfId",
        ) else {
            return Vec::new();
        };
        let Ok(rows) = stmt.query_map(params![character_id], |r| {
            Ok((r.get::<_, i32>(0)?, r.get::<_, i32>(1)?, r.get::<_, i64>(2)? != 0))
        }) else {
            return Vec::new();
        };
        rows.flatten().collect()
    }

    /// Upsert one or more skill rows for `character_id` inside a single transaction.
    pub fn upsert_skills(&mut self, character_id: i64, skills: &[NewSkillSpec]) -> io::Result<()> {
        if skills.is_empty() {
            return Ok(());
        }
        let t0 = self.sqlite_write_start();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        for skill in skills {
            tx.execute(
                "INSERT INTO skills (selfId, name, passive, level, characterId) VALUES (?1, ?2, ?3, ?4, ?5) \
                 ON CONFLICT(characterId, selfId) DO UPDATE SET name = excluded.name, passive = excluded.passive, level = excluded.level",
                params![
                    i64::from(skill.self_id),
                    skill.name,
                    i64::from(skill.passive),
                    skill.level,
                    character_id
                ],
            )
            .map_err(sql_err)?;
        }
        tx.commit().map_err(sql_err)?;
        self.finish_sqlite_write(t0);
        Ok(())
    }

    /// Removes one or more skill rows for `character_id` inside a single transaction.
    pub fn delete_skills(&mut self, character_id: i64, skill_ids: &[i32]) -> io::Result<()> {
        if skill_ids.is_empty() {
            return Ok(());
        }
        let t0 = self.sqlite_write_start();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        for &skill_id in skill_ids {
            tx.execute(
                "DELETE FROM skills WHERE characterId = ?1 AND selfId = ?2",
                params![character_id, i64::from(skill_id)],
            )
            .map_err(sql_err)?;
        }
        tx.commit().map_err(sql_err)?;
        self.finish_sqlite_write(t0);
        Ok(())
    }

    /// Atomically consumes `amount` of stackable item `self_id` across unequipped stacks.
    pub fn consume_item_atomic(
        &mut self,
        character_id: i64,
        self_id: u32,
        amount: i64,
    ) -> io::Result<Vec<ItemRecord>> {
        if amount <= 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "consume amount must be positive",
            ));
        }
        let t0 = self.sqlite_write_start();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        flush_pending_chars_in_tx(&tx, &self.pending, &[character_id])?;
        tx_consume_item_across_stacks(&tx, character_id, self_id, amount)?;
        tx.commit().map_err(sql_err)?;
        self.pending.remove(&character_id);
        self.finish_sqlite_write(t0);
        self.load_items(character_id)
    }

    /// Atomically debits `sp_cost` from `characters.sp` and upserts `skills`
    /// inside a single `IMMEDIATE` transaction, flushing any pending WAL entry
    /// for `character_id` inside that transaction first so stale SP cannot
    /// overwrite the debit. Rolls back completely on insufficient SP or any
    /// SQLite error without mutating `self.pending`.
    #[must_use = "check the returned debit/mutation result; discarding it risks silent C4 economy dupes"]
    pub fn upsert_skills_with_sp_debit(
        &mut self,
        character_id: i64,
        sp_cost: i64,
        skills: &[NewSkillSpec],
    ) -> io::Result<i64> {
        if skills.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "no skills to upsert",
            ));
        }
        if sp_cost < 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "SP cost must be non-negative",
            ));
        }
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        flush_pending_chars_in_tx(&tx, &self.pending, &[character_id])?;
        tx_require_character(&tx, character_id)?;
        let updated = tx
            .execute(
                "UPDATE characters SET sp = sp - ?1 WHERE id = ?2 AND sp >= ?1",
                params![sp_cost, character_id],
            )
            .map_err(sql_err)?;
        if updated != 1 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "insufficient SP",
            ));
        }
        for skill in skills {
            tx.execute(
                "INSERT INTO skills (selfId, name, passive, level, characterId) VALUES (?1, ?2, ?3, ?4, ?5) \
                 ON CONFLICT(characterId, selfId) DO UPDATE SET name = excluded.name, passive = excluded.passive, level = excluded.level",
                params![
                    i64::from(skill.self_id),
                    skill.name,
                    i64::from(skill.passive),
                    skill.level,
                    character_id
                ],
            )
            .map_err(sql_err)?;
        }
        let new_sp: i64 = tx
            .query_row(
                "SELECT sp FROM characters WHERE id = ?1",
                params![character_id],
                |r| r.get(0),
            )
            .map_err(sql_err)?;
        tx.commit().map_err(sql_err)?;
        self.pending.remove(&character_id);
        Ok(new_sp)
    }

    /// Atomically applies one C4 skill-enchant attempt inside a single
    /// `IMMEDIATE` transaction: flushes pending WAL state for `character_id`,
    /// verifies `sp >= sp_cost` and `exp - exp_cost >= min_exp_floor` (checked
    /// arithmetic), recomputes `characters.level` from `level_floors` so the
    /// `(level, exp)` invariant can never drift, optionally consumes 1
    /// unequipped Secret Book of Giants (`6622`), and upserts the target
    /// `skills` row. Rolls back completely on any error.
    #[must_use = "check the returned mutation result; discarding it risks silent economy or skill desync"]
    #[allow(clippy::too_many_arguments)]
    pub fn enchant_skill_atomic(
        &mut self,
        character_id: i64,
        sp_cost: i64,
        exp_cost: i64,
        min_exp_floor: i64,
        level_floors: &[(i32, i64)],
        book_item_id: Option<i64>,
        skill: &NewSkillSpec,
    ) -> io::Result<(i64, i64, i32, i32)> {
        if sp_cost < 0 || exp_cost < 0 || min_exp_floor < 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "negative skill enchant cost or floor",
            ));
        }
        let min_exp_required = min_exp_floor.checked_add(exp_cost).ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "EXP floor overflow")
        })?;
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        flush_pending_chars_in_tx(&tx, &self.pending, &[character_id])?;
        tx_require_character(&tx, character_id)?;
        let (cur_sp, cur_exp, cur_level): (i64, i64, i32) = tx
            .query_row(
                "SELECT sp, exp, level FROM characters WHERE id = ?1",
                params![character_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .map_err(sql_err)?;
        if cur_sp < sp_cost || cur_exp < min_exp_required {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "insufficient SP or EXP",
            ));
        }
        let new_exp = cur_exp.checked_sub(exp_cost).ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "EXP underflow")
        })?;
        let new_level = level_floors
            .iter()
            .filter(|&&(_, floor)| new_exp >= floor)
            .map(|&(lv, _)| lv)
            .max()
            .unwrap_or(cur_level);
        let updated = tx
            .execute(
                "UPDATE characters SET sp = sp - ?1, exp = exp - ?2, level = ?5 WHERE id = ?3 AND sp >= ?1 AND exp >= ?4",
                params![sp_cost, exp_cost, character_id, min_exp_required, new_level],
            )
            .map_err(sql_err)?;
        if updated != 1 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "insufficient SP or EXP",
            ));
        }
        if let Some(obj_id) = book_item_id {
            let row: Option<(i64, i64, i64)> = tx
                .query_row(
                    "SELECT selfId, amount, equipped FROM items WHERE id = ?1 AND characterId = ?2",
                    params![obj_id, character_id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .ok();
            let Some((self_id, amount, equipped)) = row else {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "missing Secret Book of Giants",
                ));
            };
            if self_id != i64::from(l2_skills_core::skill_enchant::SECRET_BOOK_OF_GIANTS_ITEM_ID)
                || equipped != 0
                || amount < 1
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "invalid Secret Book of Giants",
                ));
            }
            let book_updated = if amount == 1 {
                tx.execute(
                    "DELETE FROM items WHERE id = ?1 AND characterId = ?2 AND amount = 1",
                    params![obj_id, character_id],
                )
                .map_err(sql_err)?
            } else {
                tx.execute(
                    "UPDATE items SET amount = amount - 1 WHERE id = ?1 AND characterId = ?2 AND amount >= 1",
                    params![obj_id, character_id],
                )
                .map_err(sql_err)?
            };
            if book_updated != 1 {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "failed to consume Secret Book of Giants",
                ));
            }
        }
        tx.execute(
            "INSERT INTO skills (selfId, name, passive, level, characterId) VALUES (?1, ?2, ?3, ?4, ?5)              ON CONFLICT(characterId, selfId) DO UPDATE SET name = excluded.name, passive = excluded.passive, level = excluded.level",
            params![
                i64::from(skill.self_id),
                skill.name,
                i64::from(skill.passive),
                skill.level,
                character_id
            ],
        )
        .map_err(sql_err)?;
        let (new_sp, committed_exp, committed_level): (i64, i64, i32) = tx
            .query_row(
                "SELECT sp, exp, level FROM characters WHERE id = ?1",
                params![character_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .map_err(sql_err)?;
        tx.commit().map_err(sql_err)?;
        self.pending.remove(&character_id);
        Ok((new_sp, committed_exp, committed_level, skill.level))
    }

    /// Atomically verifies sequential skill level progression, debits `sp_cost`,
    /// optionally consumes 1 unequipped non-pet spellbook across stacks, and upserts
    /// `skill` inside a single `IMMEDIATE` transaction.
    /// Rolls back completely on bad level, insufficient SP, missing spellbook, or any SQLite error.
    #[must_use = "check the returned acquire result; discarding it risks silent SP/book desync"]
    pub fn acquire_skill_atomic(
        &mut self,
        character_id: i64,
        sp_cost: i64,
        book_item_id: Option<u32>,
        skill: &NewSkillSpec,
    ) -> Result<AcquireSkillOutcome, AcquireSkillError> {
        if skill.level < 1 || sp_cost < 0 {
            return Err(AcquireSkillError::InvalidInput("invalid_skill_level_or_sp_cost"));
        }
        let t0 = self.sqlite_write_start();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(|e| AcquireSkillError::Io(e.to_string()))?;
        flush_pending_chars_in_tx(&tx, &self.pending, &[character_id])
            .map_err(|e| AcquireSkillError::Io(e.to_string()))?;
        tx_require_character(&tx, character_id)
            .map_err(|e| AcquireSkillError::Io(e.to_string()))?;
        let current_level: i32 = tx
            .query_row(
                "SELECT level FROM skills WHERE characterId = ?1 AND selfId = ?2",
                params![character_id, i64::from(skill.self_id)],
                |r| r.get::<_, i32>(0),
            )
            .optional()
            .map_err(|e| AcquireSkillError::Io(e.to_string()))?
            .unwrap_or(0);
        if current_level.checked_add(1) != Some(skill.level) {
            return Err(AcquireSkillError::UnexpectedLevel {
                current: current_level,
            });
        }
        let updated = tx
            .execute(
                "UPDATE characters SET sp = sp - ?1 WHERE id = ?2 AND sp >= ?1",
                params![sp_cost, character_id],
            )
            .map_err(|e| AcquireSkillError::Io(e.to_string()))?;
        if updated != 1 {
            return Err(AcquireSkillError::InsufficientSp);
        }
        let mut consumed_book = false;
        if let Some(bid) = book_item_id {
            if let Err(err) = tx_consume_item_across_stacks(&tx, character_id, bid, 1) {
                return if err.kind() == io::ErrorKind::InvalidInput {
                    Err(AcquireSkillError::MissingItem)
                } else {
                    Err(AcquireSkillError::Io(err.to_string()))
                };
            }
            consumed_book = true;
        }
        tx.execute(
            "INSERT INTO skills (selfId, name, passive, level, characterId) VALUES (?1, ?2, ?3, ?4, ?5)              ON CONFLICT(characterId, selfId) DO UPDATE SET name = excluded.name, passive = excluded.passive, level = excluded.level",

            params![
                i64::from(skill.self_id),
                skill.name,
                i64::from(skill.passive),
                skill.level,
                character_id
            ],
        )
        .map_err(|e| AcquireSkillError::Io(e.to_string()))?;
        let new_sp: i64 = tx
            .query_row(
                "SELECT sp FROM characters WHERE id = ?1",
                params![character_id],
                |r| r.get(0),
            )
            .map_err(|e| AcquireSkillError::Io(e.to_string()))?;
        tx.commit().map_err(|e| AcquireSkillError::Io(e.to_string()))?;
        self.pending.remove(&character_id);
        self.finish_sqlite_write(t0);
        Ok(AcquireSkillOutcome {
            new_sp,
            consumed_book,
        })
    }

    /// Returns all subclass rows (including base class `classIndex = 0` once initialized), ordered by slot.
    pub fn fetch_subclasses(&self, character_id: i64) -> Vec<SubclassRecord> {
        let Ok(mut stmt) = self.conn.prepare_cached(
            "SELECT classIndex, classId, level, exp, sp, hp, mp, cp, active              FROM character_subclasses WHERE characterId = ?1 ORDER BY classIndex",
        ) else {
            return Vec::new();
        };
        let Ok(rows) = stmt.query_map(params![character_id], |r| {
            Ok(SubclassRecord {
                class_index: r.get(0)?,
                class_id: r.get(1)?,
                level: r.get(2)?,
                exp: r.get(3)?,
                sp: r.get(4)?,
                hp: r.get(5)?,
                mp: r.get(6)?,
                cp: r.get(7)?,
                active: r.get::<_, i64>(8)? != 0,
            })
        }) else {
            return Vec::new();
        };
        rows.flatten().collect()
    }

    /// Active subclass slot index (`0` = base class, `1..=3` = subclass).
    pub fn active_subclass_index(&self, character_id: i64) -> i32 {
        self.conn
            .query_row(
                "SELECT classIndex FROM character_subclasses WHERE characterId = ?1 AND active != 0 LIMIT 1",
                params![character_id],
                |r| r.get::<_, i32>(0),
            )
            .optional()
            .ok()
            .flatten()
            .unwrap_or(0)
    }

    /// Atomically snapshots the currently active class + skills, inserts a new subclass row
    /// in the lowest free slot `1..=max_subclasses`, and activates it on `characters` + `skills`.
    #[allow(clippy::too_many_arguments)]
    pub fn add_subclass_atomic(
        &mut self,
        character_id: i64,
        min_level: i32,
        max_subclasses: usize,
        new_class_id: i32,
        start_level: i32,
        start_exp: i64,
        start_hp: f64,
        start_mp: f64,
        start_cp: f64,
        effects_json: &str,
        initial_skills: &[NewSkillSpec],
    ) -> Result<i32, SubclassError> {
        let t0 = self.sqlite_write_start();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(|e| SubclassError::Io(e.to_string()))?;
        flush_pending_chars_in_tx(&tx, &self.pending, &[character_id])
            .map_err(|e| SubclassError::Io(e.to_string()))?;
        tx_require_character(&tx, character_id)
            .map_err(|e| SubclassError::Io(e.to_string()))?;
        let (cur_class, cur_level, cur_exp, cur_sp, cur_hp, cur_mp, cur_cp): (
            i32,
            i32,
            i64,
            i64,
            f64,
            f64,
            f64,
        ) = tx
            .query_row(
                "SELECT classId, level, exp, sp, hp, mp, COALESCE(cp, 0.0)                  FROM characters WHERE id = ?1",
                params![character_id],
                |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                        r.get(6)?,
                    ))
                },
            )
            .map_err(|e| SubclassError::Io(e.to_string()))?;
        if cur_level < min_level {
            return Err(SubclassError::LevelTooLow);
        }
        let existing_slots: Vec<(i32, i32, bool)> = {
            let mut stmt = tx
                .prepare("SELECT classIndex, level, active FROM character_subclasses WHERE characterId = ?1 ORDER BY classIndex")
                .map_err(|e| SubclassError::Io(e.to_string()))?;
            let rows = stmt
                .query_map(params![character_id], |r| Ok((r.get(0)?, r.get(1)?, r.get::<_, i64>(2)? != 0)))
                .map_err(|e| SubclassError::Io(e.to_string()))?;
            rows.collect::<Result<Vec<_>, _>>()
                .map_err(|e| SubclassError::Io(e.to_string()))?
        };
        let cur_idx = existing_slots
            .iter()
            .find(|(_, _, active)| *active)
            .map_or(0, |(idx, _, _)| *idx);
        // C4 rule: every existing subclass must also have reached min_level (75) before adding another.
        if existing_slots
            .iter()
            .filter(|(idx, _, _)| *idx > 0)
            .any(|(_, lv, active)| (if *active { cur_level } else { *lv }) < min_level)
        {
            return Err(SubclassError::LevelTooLow);
        }
        let sub_count = existing_slots.iter().filter(|(idx, _, _)| *idx > 0).count();
        if sub_count >= max_subclasses {
            return Err(SubclassError::MaxSubclasses);
        }
        let mut new_slot = None;
        for cand in 1..=(max_subclasses as i32) {
            if !existing_slots.iter().any(|(idx, _, _)| *idx == cand) {
                new_slot = Some(cand);
                break;
            }
        }
        let Some(new_slot) = new_slot else {
            return Err(SubclassError::MaxSubclasses);
        };
        // Snapshot currently active class (creates base slot 0 row on first subclass add).
        tx.execute(
            "INSERT INTO character_subclasses (characterId, classIndex, classId, level, exp, sp, hp, mp, cp, active)              VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 0)              ON CONFLICT(characterId, classIndex) DO UPDATE SET                classId = excluded.classId, level = excluded.level, exp = excluded.exp, sp = excluded.sp,                hp = excluded.hp, mp = excluded.mp, cp = excluded.cp, active = 0",
            params![character_id, cur_idx, cur_class, cur_level, cur_exp, cur_sp, cur_hp, cur_mp, cur_cp],
        )
        .map_err(|e| SubclassError::Io(e.to_string()))?;
        tx.execute(
            "UPDATE character_subclasses SET active = 0 WHERE characterId = ?1",
            params![character_id],
        )
        .map_err(|e| SubclassError::Io(e.to_string()))?;
        tx.execute(
            "DELETE FROM character_subclass_skills WHERE characterId = ?1 AND classIndex = ?2",
            params![character_id, cur_idx],
        )
        .map_err(|e| SubclassError::Io(e.to_string()))?;
        tx.execute(
            "INSERT INTO character_subclass_skills (characterId, classIndex, selfId, name, passive, level)              SELECT characterId, ?2, selfId, name, passive, level FROM skills WHERE characterId = ?1",
            params![character_id, cur_idx],
        )
        .map_err(|e| SubclassError::Io(e.to_string()))?;
        // Insert and activate new subclass slot.
        tx.execute(
            "INSERT INTO character_subclasses (characterId, classIndex, classId, level, exp, sp, hp, mp, cp, active)              VALUES (?1, ?2, ?3, ?4, ?5, 0, ?6, ?7, ?8, 1)",
            params![character_id, new_slot, new_class_id, start_level, start_exp, start_hp, start_mp, start_cp],
        )
        .map_err(|e| SubclassError::Io(e.to_string()))?;
        tx.execute(
            "DELETE FROM character_subclass_skills WHERE characterId = ?1 AND classIndex = ?2",
            params![character_id, new_slot],
        )
        .map_err(|e| SubclassError::Io(e.to_string()))?;
        tx.execute("DELETE FROM skills WHERE characterId = ?1", params![character_id])
            .map_err(|e| SubclassError::Io(e.to_string()))?;
        for sk in initial_skills {
            tx.execute(
                "INSERT INTO skills (selfId, name, passive, level, characterId) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![i64::from(sk.self_id), sk.name, i64::from(sk.passive), sk.level, character_id],
            )
            .map_err(|e| SubclassError::Io(e.to_string()))?;
            tx.execute(
                "INSERT INTO character_subclass_skills (characterId, classIndex, selfId, name, passive, level)                  VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![character_id, new_slot, i64::from(sk.self_id), sk.name, i64::from(sk.passive), sk.level],
            )
            .map_err(|e| SubclassError::Io(e.to_string()))?;
        }
        tx.execute(
            "UPDATE characters SET classId = ?1, level = ?2, exp = ?3, sp = 0,              hp = ?4, maxHp = ?4, mp = ?5, maxMp = ?5, cp = ?6, effects = ?7 WHERE id = ?8",
            params![new_class_id, start_level, start_exp, start_hp, start_mp, start_cp, effects_json, character_id],
        )
        .map_err(|e| SubclassError::Io(e.to_string()))?;
        tx.commit().map_err(|e| SubclassError::Io(e.to_string()))?;
        self.pending.remove(&character_id);
        self.finish_sqlite_write(t0);
        Ok(new_slot)
    }

    /// Atomically swaps active class + skills between the current slot and `target_index`.
    pub fn switch_subclass_atomic(
        &mut self,
        character_id: i64,
        target_index: i32,
        effects_json: &str,
    ) -> Result<SubclassRecord, SubclassError> {
        let t0 = self.sqlite_write_start();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(|e| SubclassError::Io(e.to_string()))?;
        flush_pending_chars_in_tx(&tx, &self.pending, &[character_id])
            .map_err(|e| SubclassError::Io(e.to_string()))?;
        tx_require_character(&tx, character_id)
            .map_err(|e| SubclassError::Io(e.to_string()))?;
        let cur_idx: Option<i32> = tx
            .query_row(
                "SELECT classIndex FROM character_subclasses WHERE characterId = ?1 AND active != 0 LIMIT 1",
                params![character_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| SubclassError::Io(e.to_string()))?;
        let Some(cur_idx) = cur_idx else {
            return Err(SubclassError::SlotNotFound);
        };
        if cur_idx == target_index {
            return Err(SubclassError::AlreadyActive);
        }
        let target: Option<SubclassRecord> = tx
            .query_row(
                "SELECT classIndex, classId, level, exp, sp, hp, mp, cp, active                  FROM character_subclasses WHERE characterId = ?1 AND classIndex = ?2",
                params![character_id, target_index],
                |r| {
                    Ok(SubclassRecord {
                        class_index: r.get(0)?,
                        class_id: r.get(1)?,
                        level: r.get(2)?,
                        exp: r.get(3)?,
                        sp: r.get(4)?,
                        hp: r.get(5)?,
                        mp: r.get(6)?,
                        cp: r.get(7)?,
                        active: r.get::<_, i64>(8)? != 0,
                    })
                },
            )
            .optional()
            .map_err(|e| SubclassError::Io(e.to_string()))?;
        let Some(mut target) = target else {
            return Err(SubclassError::SlotNotFound);
        };
        let (cur_class, cur_level, cur_exp, cur_sp, cur_hp, cur_mp, cur_cp): (
            i32,
            i32,
            i64,
            i64,
            f64,
            f64,
            f64,
        ) = tx
            .query_row(
                "SELECT classId, level, exp, sp, hp, mp, COALESCE(cp, 0.0)                  FROM characters WHERE id = ?1",
                params![character_id],
                |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                        r.get(6)?,
                    ))
                },
            )
            .map_err(|e| SubclassError::Io(e.to_string()))?;
        tx.execute(
            "UPDATE character_subclasses SET classId = ?1, level = ?2, exp = ?3, sp = ?4,              hp = ?5, mp = ?6, cp = ?7, active = 0 WHERE characterId = ?8 AND classIndex = ?9",
            params![cur_class, cur_level, cur_exp, cur_sp, cur_hp, cur_mp, cur_cp, character_id, cur_idx],
        )
        .map_err(|e| SubclassError::Io(e.to_string()))?;
        tx.execute(
            "DELETE FROM character_subclass_skills WHERE characterId = ?1 AND classIndex = ?2",
            params![character_id, cur_idx],
        )
        .map_err(|e| SubclassError::Io(e.to_string()))?;
        tx.execute(
            "INSERT INTO character_subclass_skills (characterId, classIndex, selfId, name, passive, level)              SELECT characterId, ?2, selfId, name, passive, level FROM skills WHERE characterId = ?1",
            params![character_id, cur_idx],
        )
        .map_err(|e| SubclassError::Io(e.to_string()))?;
        tx.execute(
            "UPDATE character_subclasses SET active = 1 WHERE characterId = ?1 AND classIndex = ?2",
            params![character_id, target_index],
        )
        .map_err(|e| SubclassError::Io(e.to_string()))?;
        tx.execute(
            "UPDATE characters SET classId = ?1, level = ?2, exp = ?3, sp = ?4,              hp = ?5, maxHp = ?5, mp = ?6, maxMp = ?6, cp = ?7, effects = ?8 WHERE id = ?9",
            params![
                target.class_id,
                target.level,
                target.exp,
                target.sp,
                target.hp,
                target.mp,
                target.cp,
                effects_json,
                character_id
            ],
        )
        .map_err(|e| SubclassError::Io(e.to_string()))?;
        tx.execute("DELETE FROM skills WHERE characterId = ?1", params![character_id])
            .map_err(|e| SubclassError::Io(e.to_string()))?;
        tx.execute(
            "INSERT INTO skills (selfId, name, passive, level, characterId)              SELECT selfId, name, passive, level, characterId FROM character_subclass_skills              WHERE characterId = ?1 AND classIndex = ?2",
            params![character_id, target_index],
        )
        .map_err(|e| SubclassError::Io(e.to_string()))?;
        tx.commit().map_err(|e| SubclassError::Io(e.to_string()))?;
        self.pending.remove(&character_id);
        self.finish_sqlite_write(t0);
        target.active = true;
        Ok(target)
    }

    /// Atomically replaces subclass slot `target_index` (must be `>= 1`) with a fresh Lv40 class.
    /// If `target_index` is currently active, updates `characters`, `skills`, and `effects` in lockstep.
    #[allow(clippy::too_many_arguments)]
    pub fn cancel_and_replace_subclass_atomic(
        &mut self,
        character_id: i64,
        target_index: i32,
        new_class_id: i32,
        start_level: i32,
        start_exp: i64,
        start_hp: f64,
        start_mp: f64,
        start_cp: f64,
        effects_json: &str,
        initial_skills: &[NewSkillSpec],
    ) -> Result<bool, SubclassError> {
        if target_index <= 0 {
            return Err(SubclassError::InvalidSlot);
        }
        let t0 = self.sqlite_write_start();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(|e| SubclassError::Io(e.to_string()))?;
        flush_pending_chars_in_tx(&tx, &self.pending, &[character_id])
            .map_err(|e| SubclassError::Io(e.to_string()))?;
        tx_require_character(&tx, character_id)
            .map_err(|e| SubclassError::Io(e.to_string()))?;
        let active_flag: Option<i64> = tx
            .query_row(
                "SELECT active FROM character_subclasses WHERE characterId = ?1 AND classIndex = ?2",
                params![character_id, target_index],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| SubclassError::Io(e.to_string()))?;
        let Some(active_flag) = active_flag else {
            return Err(SubclassError::SlotNotFound);
        };
        let was_active = active_flag != 0;
        tx.execute(
            "UPDATE character_subclasses SET classId = ?1, level = ?2, exp = ?3, sp = 0,              hp = ?4, mp = ?5, cp = ?6 WHERE characterId = ?7 AND classIndex = ?8",
            params![new_class_id, start_level, start_exp, start_hp, start_mp, start_cp, character_id, target_index],
        )
        .map_err(|e| SubclassError::Io(e.to_string()))?;
        tx.execute(
            "DELETE FROM character_subclass_skills WHERE characterId = ?1 AND classIndex = ?2",
            params![character_id, target_index],
        )
        .map_err(|e| SubclassError::Io(e.to_string()))?;
        for sk in initial_skills {
            tx.execute(
                "INSERT INTO character_subclass_skills (characterId, classIndex, selfId, name, passive, level)                  VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![character_id, target_index, i64::from(sk.self_id), sk.name, i64::from(sk.passive), sk.level],
            )
            .map_err(|e| SubclassError::Io(e.to_string()))?;
        }
        if was_active {
            tx.execute("DELETE FROM skills WHERE characterId = ?1", params![character_id])
                .map_err(|e| SubclassError::Io(e.to_string()))?;
            for sk in initial_skills {
                tx.execute(
                    "INSERT INTO skills (selfId, name, passive, level, characterId) VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![i64::from(sk.self_id), sk.name, i64::from(sk.passive), sk.level, character_id],
                )
                .map_err(|e| SubclassError::Io(e.to_string()))?;
            }
            tx.execute(
                "UPDATE characters SET classId = ?1, level = ?2, exp = ?3, sp = 0,                  hp = ?4, maxHp = ?4, mp = ?5, maxMp = ?5, cp = ?6, effects = ?7 WHERE id = ?8",
                params![new_class_id, start_level, start_exp, start_hp, start_mp, start_cp, effects_json, character_id],
            )
            .map_err(|e| SubclassError::Io(e.to_string()))?;
        }
        tx.commit().map_err(|e| SubclassError::Io(e.to_string()))?;
        self.pending.remove(&character_id);
        self.finish_sqlite_write(t0);
        Ok(was_active)
    }

    /// Shortcut rows of the `shortcuts` table for `character_id`, ordered by slot.
    pub fn shortcuts_for_character(&self, character_id: i64) -> Vec<NewShortcutSpec> {
        let Ok(mut stmt) = self.conn.prepare_cached(
            "SELECT id, kind, slot, unknown FROM shortcuts WHERE characterId = ?1 ORDER BY slot",
        ) else {
            return Vec::new();
        };
        let Ok(rows) = stmt.query_map(params![character_id], |r| {
            Ok(NewShortcutSpec {
                id: r.get(0)?,
                kind: r.get(1)?,
                slot: r.get(2)?,
                unknown: r.get(3)?,
            })
        }) else {
            return Vec::new();
        };
        rows.flatten().collect()
    }

    /// Upserts one shortcut row for `character_id`. The `shortcuts` primary key is
    /// `(characterId, slot)`, so an existing slot is replaced (matching JS `Database.setShortcut`).
    pub fn set_shortcut(&mut self, character_id: i64, shortcut: &NewShortcutSpec) -> io::Result<()> {
        let t0 = self.sqlite_write_start();
        self.conn
            .execute(
                "INSERT INTO shortcuts (id, kind, slot, unknown, characterId) VALUES (?1, ?2, ?3, ?4, ?5) \
                 ON CONFLICT(characterId, slot) DO UPDATE SET id = excluded.id, kind = excluded.kind, unknown = excluded.unknown",
                params![shortcut.id, shortcut.kind, shortcut.slot, shortcut.unknown, character_id],
            )
            .map_err(sql_err)?;
        self.finish_sqlite_write(t0);
        Ok(())
    }

    /// Deletes one shortcut row for `character_id`; returns whether a row was removed.
    pub fn delete_shortcut(&mut self, character_id: i64, slot: i32) -> io::Result<bool> {
        let t0 = self.sqlite_write_start();
        let removed = self
            .conn
            .execute(
                "DELETE FROM shortcuts WHERE slot = ?1 AND characterId = ?2",
                params![slot, character_id],
            )
            .map_err(sql_err)?;
        self.finish_sqlite_write(t0);
        Ok(removed > 0)
    }

    /// Rows of the `macros` table for `character_id`, ordered by macro id.
    /// Invalid JSON in `commands` degrades to an empty list (matching JS `fetchMacros`).
    pub fn fetch_macros(&self, character_id: i64) -> Vec<MacroRecord> {
        let Ok(mut stmt) = self.conn.prepare_cached(
            "SELECT id, icon, name, descr, acronym, commands FROM macros WHERE characterId = ?1 ORDER BY id",
        ) else {
            return Vec::new();
        };
        let Ok(rows) = stmt.query_map(params![character_id], |r| {
            Ok((
                r.get::<_, i32>(0)?,
                r.get::<_, i32>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, String>(5)?,
            ))
        }) else {
            return Vec::new();
        };
        rows.flatten()
            .map(|(id, icon, name, descr, acronym, commands)| MacroRecord {
                id,
                icon,
                name,
                descr,
                acronym,
                commands: parse_macro_commands(&commands),
            })
            .collect()
    }

    /// Upserts one `macros` row for `character_id` (matching JS `Database.setMacro`).
    pub fn set_macro(&mut self, character_id: i64, macro_rec: &MacroRecord) -> io::Result<()> {
        let t0 = self.sqlite_write_start();
        let commands = serialize_macro_commands(&macro_rec.commands);
        self.conn
            .execute(
                "INSERT INTO macros (characterId, id, icon, name, descr, acronym, commands) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) \
                 ON CONFLICT(characterId, id) DO UPDATE SET icon = excluded.icon, name = excluded.name, \
                     descr = excluded.descr, acronym = excluded.acronym, commands = excluded.commands",
                params![
                    character_id,
                    macro_rec.id,
                    macro_rec.icon,
                    macro_rec.name,
                    macro_rec.descr,
                    macro_rec.acronym,
                    commands
                ],
            )
            .map_err(sql_err)?;
        self.finish_sqlite_write(t0);
        Ok(())
    }

    /// Deletes one macro row for `character_id`; returns whether a row was removed.
    pub fn delete_macro(&mut self, character_id: i64, macro_id: i32) -> io::Result<bool> {
        let t0 = self.sqlite_write_start();
        let removed = self
            .conn
            .execute(
                "DELETE FROM macros WHERE characterId = ?1 AND id = ?2",
                params![character_id, macro_id],
            )
            .map_err(sql_err)?;
        self.finish_sqlite_write(t0);
        Ok(removed > 0)
    }

    /// Deletes the `kind = 4` shortcut rows that reference macro `macro_id`
    /// (matching JS `Database.deleteMacroShortcuts`); returns the removed row count.
    pub fn delete_macro_shortcuts(&mut self, character_id: i64, macro_id: i32) -> io::Result<usize> {
        let removed = self
            .conn
            .execute(
                "DELETE FROM shortcuts WHERE characterId = ?1 AND kind = 4 AND id = ?2",
                params![character_id, macro_id],
            )
            .map_err(sql_err)?;
        Ok(removed)
    }

    /// Atomically removes a macro and any `kind = 4` shortcuts referencing it.
    pub fn delete_macro_and_shortcuts(
        &mut self,
        character_id: i64,
        macro_id: i32,
    ) -> io::Result<(bool, usize)> {
        let t0 = self.sqlite_write_start();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        let macro_removed = tx
            .execute(
                "DELETE FROM macros WHERE characterId = ?1 AND id = ?2",
                params![character_id, macro_id],
            )
            .map_err(sql_err)?;
        let shortcuts_removed = tx
            .execute(
                "DELETE FROM shortcuts WHERE characterId = ?1 AND kind = 4 AND id = ?2",
                params![character_id, macro_id],
            )
            .map_err(sql_err)?;
        tx.commit().map_err(sql_err)?;
        self.finish_sqlite_write(t0);
        Ok((macro_removed > 0, shortcuts_removed))
    }

    /// Updates a character's title; returns whether the character exists.
    pub fn set_character_title(&mut self, character_id: i64, title: &str) -> io::Result<bool> {
        let updated = self
            .conn
            .execute(
                "UPDATE characters SET title = ?1 WHERE id = ?2",
                params![title, character_id],
            )
            .map_err(sql_err)?;
        Ok(updated > 0)
    }

    /// Updates a character's clan privileges; returns whether the character exists.
    pub fn set_character_clan_privileges(
        &mut self,
        character_id: i64,
        privileges: i32,
    ) -> io::Result<bool> {
        let updated = self
            .conn
            .execute(
                "UPDATE characters SET clanPrivileges = ?1 WHERE id = ?2",
                params![privileges, character_id],
            )
            .map_err(sql_err)?;
        Ok(updated > 0)
    }

    /// Updates a character's persisted PvP/PK tally and karma
    /// (`PvpRules.tallyAfterKill` -> `Database.updateCharacterPvpPkKarma`).
    pub fn update_character_pvp_pk_karma(
        &mut self,
        character_id: i64,
        pvp: i32,
        pk: i32,
        karma: i32,
    ) -> io::Result<()> {
        self.require_character(character_id)?;
        let updated = self
            .conn
            .execute(
                "UPDATE characters SET pvp = ?1, pk = ?2, karma = ?3 WHERE id = ?4",
                params![pvp, pk, karma, character_id],
            )
            .map_err(sql_err)?;
        if updated == 0 {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "character not found",
            ));
        }
        Ok(())
    }

    /// Reads one `clan_crests` row by id (server-side crest id stored in `clans.crestId`).
    pub fn fetch_clan_crest(&self, crest_id: i32) -> Option<ClanCrestRecord> {
        self.conn
            .query_row(
                "SELECT id, clanId, kind, data FROM clan_crests WHERE id = ?1",
                params![crest_id],
                |r| {
                    Ok(ClanCrestRecord {
                        id: r.get(0)?,
                        clan_id: r.get(1)?,
                        kind: r.get(2)?,
                        data: r.get(3)?,
                    })
                },
            )
            .optional()
            .ok()
            .flatten()
    }

    /// Stores a player-uploaded pledge crest for `clan_id` and points `clans.crestId` at it.
    /// Empty `data` clears the clan crest; returns the new crest id, or `None` when cleared.
    pub fn set_clan_crest(&mut self, clan_id: i64, data: &[u8]) -> io::Result<Option<i32>> {
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        let exists: Option<i64> = tx
            .query_row(
                "SELECT id FROM clans WHERE id = ?1",
                params![clan_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(sql_err)?;
        if exists.is_none() {
            return Err(io::Error::new(io::ErrorKind::NotFound, "clan not found"));
        }
        let crest_id = if data.is_empty() {
            tx.execute(
                "UPDATE clans SET crestId = ?1 WHERE id = ?2",
                params![CLAN_CREST_CLEARED_ID, clan_id],
            )
            .map_err(sql_err)?;
            None
        } else {
            let now_ms = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0);
            let crest_id = allocate_clan_crest_id(&tx, clan_crest_seed(clan_id))?;
            tx.execute(
                "INSERT INTO clan_crests (id, clanId, kind, data, createdAt) VALUES (?1, ?2, 'pledge', ?3, ?4)",
                params![crest_id, clan_id, data, now_ms],
            )
            .map_err(sql_err)?;
            tx.execute(
                "UPDATE clans SET crestId = ?1 WHERE id = ?2",
                params![crest_id, clan_id],
            )
            .map_err(sql_err)?;
            Some(crest_id)
        };
        tx.commit().map_err(sql_err)?;
        Ok(crest_id)
    }

    /// Learned recipe `(recipeId, type)` pairs from `character_recipes`, ordered by insertion (`rowid`).
    pub fn fetch_character_recipes(&self, character_id: i64) -> Vec<(i32, String)> {
        let Ok(mut stmt) = self.conn.prepare_cached(
            "SELECT recipeId, type FROM character_recipes WHERE characterId = ?1 ORDER BY rowid",
        ) else {
            return Vec::new();
        };
        let Ok(rows) = stmt.query_map(params![character_id], |r| Ok((r.get(0)?, r.get(1)?))) else {
            return Vec::new();
        };
        rows.flatten().collect()
    }

    /// Persists one learned recipe in `character_recipes` (`ON CONFLICT DO NOTHING`).
    pub fn set_character_recipe(
        &mut self,
        character_id: i64,
        recipe_id: i32,
        recipe_type: &str,
    ) -> io::Result<()> {
        if recipe_type != "dwarven" && recipe_type != "common" {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid recipe type",
            ));
        }
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        tx_require_character(&tx, character_id)?;
        tx.execute(
            "INSERT INTO character_recipes (characterId, recipeId, type) VALUES (?1, ?2, ?3) \
             ON CONFLICT(characterId, recipeId, type) DO NOTHING",
            params![character_id, recipe_id, recipe_type],
        )
        .map_err(sql_err)?;
        tx.commit().map_err(sql_err)?;
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn conn_execute_for_test(&self, sql: &str) {
        self.conn.execute(sql, []).expect("test sql failed");
    }

    /// Removes a learned recipe (both dwarven/common entries if present) from `character_recipes`.
    pub fn delete_character_recipe(
        &mut self,
        character_id: i64,
        recipe_id: i32,
    ) -> io::Result<bool> {
        let deleted = self
            .conn
            .execute(
                "DELETE FROM character_recipes WHERE characterId = ?1 AND recipeId = ?2",
                params![character_id, recipe_id],
            )
            .map_err(sql_err)?;
        Ok(deleted > 0)
    }

    /// Reads the serialized `characters.effects` JSON column for `character_id` (empty string if NULL).
    pub fn fetch_character_effects(&self, character_id: i64) -> String {
        self.conn
            .query_row(
                "SELECT COALESCE(effects, '') FROM characters WHERE id = ?1",
                params![character_id],
                |r| r.get::<_, String>(0),
            )
            .unwrap_or_default()
    }

    /// Persists the serialized `characters.effects` JSON column for `character_id`.
    pub fn save_character_effects(&mut self, character_id: i64, effects_json: &str) -> io::Result<()> {
        let t0 = self.sqlite_write_start();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        tx_require_character(&tx, character_id)?;
        tx.execute(
            "UPDATE characters SET effects = ?1 WHERE id = ?2",
            params![effects_json, character_id],
        )
        .map_err(sql_err)?;
        tx.commit().map_err(sql_err)?;
        self.finish_sqlite_write(t0);
        Ok(())
    }

    /// Reads the serialized `characters.skillCooldowns` JSON column for `character_id`
    /// (empty string when absent). The value is a JS-compatible array of
    /// `{id, until, level, duration}` rows.
    pub fn fetch_character_skill_cooldowns(&self, character_id: i64) -> String {
        self.conn
            .query_row(
                "SELECT COALESCE(skillCooldowns, '') FROM characters WHERE id = ?1",
                params![character_id],
                |r| r.get::<_, String>(0),
            )
            .unwrap_or_default()
    }

    /// Persists the serialized `characters.skillCooldowns` JSON column for `character_id`.
    pub fn save_character_skill_cooldowns(
        &mut self,
        character_id: i64,
        cooldowns_json: &str,
    ) -> io::Result<()> {
        let t0 = self.sqlite_write_start();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        tx_require_character(&tx, character_id)?;
        tx.execute(
            "UPDATE characters SET skillCooldowns = ?1 WHERE id = ?2",
            params![cooldowns_json, character_id],
        )
        .map_err(sql_err)?;
        tx.commit().map_err(sql_err)?;
        self.finish_sqlite_write(t0);
        Ok(())
    }

    pub fn account_exists(&self, username: &str) -> bool {
        self.conn
            .query_row(
                "SELECT 1 FROM accounts WHERE username = ?1 COLLATE NOCASE",
                params![username],
                |_| Ok(()),
            )
            .optional()
            .map(|o| o.is_some())
            .unwrap_or(false)
    }

    fn fetch_account(&self, username: &str) -> io::Result<Option<AccountRecord>> {
        self.conn
            .query_row(
                "SELECT username, password FROM accounts WHERE username = ?1 COLLATE NOCASE",
                params![username],
                |r| {
                    Ok(AccountRecord {
                        username: r.get(0)?,
                        password: r.get(1)?,
                    })
                },
            )
            .optional()
            .map_err(sql_err)
    }

    pub fn authenticate_account(
        &mut self,
        username: &str,
        password: &str,
        auto_create: bool,
    ) -> io::Result<AccountAuthOutcome> {
        if let Some(existing) = self.fetch_account(username)? {
            if constant_time_eq(existing.password.as_bytes(), password.as_bytes()) {
                return Ok(AccountAuthOutcome::Authenticated(existing.username));
            }
            return Ok(AccountAuthOutcome::WrongPassword);
        }
        if !auto_create {
            return Ok(AccountAuthOutcome::NotFound);
        }
        let lower = username.to_ascii_lowercase();
        if lower.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "username cannot be empty",
            ));
        }
        self.conn
            .execute(
                "INSERT INTO accounts(username, password) VALUES (?1, ?2)",
                params![lower, password],
            )
            .map_err(sql_err)?;
        Ok(AccountAuthOutcome::Authenticated(lower))
    }

    pub fn ensure_account(&mut self, username: &str, password: &str) -> io::Result<()> {
        if self.account_exists(username) {
            return Ok(());
        }
        let lower = username.to_ascii_lowercase();
        if lower.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "username cannot be empty",
            ));
        }
        let t0 = self.sqlite_write_start();
        self.conn
            .execute(
                "INSERT INTO accounts(username, password) VALUES (?1, ?2)",
                params![lower, password],
            )
            .map_err(sql_err)?;
        self.finish_sqlite_write(t0);
        Ok(())
    }

    pub fn characters_for_account(&self, username: &str) -> Vec<CharacterRecord> {
        self.query_characters("username = ?1 COLLATE NOCASE", &username)
            .unwrap_or_else(|err| {
                eprintln!("l2-server: characters_for_account failed: {err}");
                Vec::new()
            })
    }

    pub fn character_by_id(&self, id: i64) -> Option<CharacterRecord> {
        match self.query_characters("id = ?1", &id) {
            Ok(v) => v.into_iter().next(),
            Err(err) => {
                eprintln!("l2-server: character_by_id failed: {err}");
                None
            }
        }
    }

    pub fn character_by_name(&self, name: &str) -> Option<CharacterRecord> {
        match self.query_characters("name = ?1 COLLATE NOCASE", &name) {
            Ok(v) => v.into_iter().next(),
            Err(err) => {
                eprintln!("l2-server: character_by_name failed: {err}");
                None
            }
        }
    }

    /// Case-insensitive substring search over character names, ordered by id.
    pub fn search_characters(&self, query: &str, limit: usize) -> Vec<CharacterRecord> {
        let trimmed = query.trim();
        let escaped = trimmed
            .replace('\\', "\\\\")
            .replace('%', "\\%")
            .replace('_', "\\_");
        let pattern = format!("%{escaped}%");
        let lim = limit.clamp(1, 200) as i64;
        let sql = format!(
            "SELECT {} FROM characters WHERE name LIKE ?1 ESCAPE '\\' COLLATE NOCASE ORDER BY id LIMIT ?2",
            Self::CHARACTER_COLUMNS
        );
        let mut out = Vec::new();
        let Ok(mut stmt) = self.conn.prepare_cached(&sql) else {
            return out;
        };
        let Ok(rows) = stmt.query_map(params![pattern, lim], |r| self.character_from_row(r))
        else {
            return out;
        };
        for row in rows {
            let Ok(mut ch) = row else { continue };
            ch.items = self.load_items(ch.id).unwrap_or_default();
            ch.passive_skills = self
                .skills_for_character(ch.id)
                .into_iter()
                .filter(|row| row.2)
                .map(|(self_id, level, _)| (self_id.max(0) as u32, level))
                .collect();
            self.apply_pending(&mut ch);
            self.fill_clan_display(&mut ch);
            out.push(ch);
        }
        out
    }

    /// All clan rows ordered by id.
    pub fn fetch_clans(&self) -> Vec<ClanRecord> {
        let Ok(mut stmt) = self.conn.prepare_cached(
            "SELECT id, name, level, leaderId, crestId, crestLargeId, allyId, allyName, \
             allyCrestId, dissolvingExpiryTime, charPenaltyExpiryTime, allyDissolveAt, allyOustAt \
             FROM clans ORDER BY id",
        ) else {
            return Vec::new();
        };
        let Ok(rows) = stmt.query_map([], |r| {
            Ok(ClanRecord {
                id: r.get(0)?,
                name: r.get(1)?,
                level: r.get(2)?,
                leader_id: r.get(3)?,
                crest_id: r.get(4)?,
                crest_large_id: r.get(5)?,
                ally_id: r.get(6)?,
                ally_name: r.get(7)?,
                ally_crest_id: r.get(8)?,
                dissolving_expiry_time: r.get(9)?,
                char_penalty_expiry_time: r.get(10)?,
                ally_dissolve_at: r.get(11)?,
                ally_oust_at: r.get(12)?,
            })
        }) else {
            return Vec::new();
        };
        rows.filter_map(Result::ok).collect()
    }

    pub fn clan_by_id(&self, clan_id: i64) -> Option<ClanRecord> {
        self.fetch_clans().into_iter().find(|c| c.id == clan_id)
    }

    pub fn clan_by_name(&self, name: &str) -> Option<ClanRecord> {
        self.fetch_clans()
            .into_iter()
            .find(|c| c.name.eq_ignore_ascii_case(name))
    }

    /// Members of one clan ordered by id.
    pub fn fetch_clan_members(&self, clan_id: i64) -> Vec<ClanMemberRow> {
        let Ok(mut stmt) = self.conn.prepare_cached(
            "SELECT c.id, c.name, c.title, c.level, c.classId, c.clanPrivileges, \
             (c.username LIKE 'bot\\_%' ESCAPE '\\' \
              OR EXISTS (SELECT 1 FROM bot_life_state l WHERE l.characterId = c.id)) \
             FROM characters c WHERE c.clanId = ?1 ORDER BY c.id",
        ) else {
            return Vec::new();
        };
        let Ok(rows) = stmt.query_map(params![clan_id], |r| {
            Ok(ClanMemberRow {
                id: r.get(0)?,
                name: r.get(1)?,
                title: r.get(2)?,
                level: r.get(3)?,
                class_id: r.get(4)?,
                privileges: r.get(5)?,
                is_bot: r.get(6)?,
            })
        }) else {
            return Vec::new();
        };
        rows.filter_map(Result::ok).collect()
    }

    /// True when `character_id` belongs to a bot account (`bot_%`) or has a
    /// persisted native bot life row.
    pub fn character_is_bot(&self, character_id: i64) -> bool {
        self.conn
            .query_row(
                "SELECT 1 FROM characters c WHERE c.id = ?1 AND (c.username LIKE 'bot\\_%' ESCAPE '\\' \
                 OR EXISTS (SELECT 1 FROM bot_life_state l WHERE l.characterId = c.id))",
                params![character_id],
                |_| Ok(()),
            )
            .is_ok()
    }

    /// Clan ids registered in the autonomous `clan_simulation_clans` table.
    pub fn autonomous_clan_ids(&self) -> HashSet<i64> {
        let Ok(mut stmt) = self.conn.prepare_cached("SELECT clanId FROM clan_simulation_clans") else {
            return HashSet::new();
        };
        let Ok(rows) = stmt.query_map([], |r| r.get::<_, i64>(0)) else {
            return HashSet::new();
        };
        rows.filter_map(Result::ok).collect()
    }

    /// Creates a clan and makes `leader_id` its leader with full privileges in one transaction.
    pub fn create_clan(&mut self, name: &str, leader_id: i64) -> io::Result<ClanRecord> {
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        let current_clan: i64 = tx
            .query_row(
                "SELECT clanId FROM characters WHERE id = ?1",
                params![leader_id],
                |r| r.get(0),
            )
            .map_err(sql_err)?;
        if current_clan != 0 {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "leader already in a clan",
            ));
        }
        tx.execute(
            "INSERT INTO clans(name, level, leaderId) VALUES (?1, 0, ?2)",
            params![name, leader_id],
        )
        .map_err(sql_err)?;
        let clan_id = tx.last_insert_rowid();
        let updated = tx
            .execute(
                "UPDATE characters SET clanId = ?1, clanPrivileges = 2047, \
                 clanJoinExpiryTime = 0, clanCreateExpiryTime = 0 WHERE id = ?2",
                params![clan_id, leader_id],
            )
            .map_err(sql_err)?;
        if updated == 0 {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "leader character does not exist",
            ));
        }
        tx.commit().map_err(sql_err)?;
        Ok(ClanRecord {
            id: clan_id,
            name: name.to_string(),
            level: 0,
            leader_id,
            crest_id: 0,
            crest_large_id: 0,
            ally_id: 0,
            ally_name: String::new(),
            ally_crest_id: 0,
            dissolving_expiry_time: 0,
            char_penalty_expiry_time: 0,
            ally_dissolve_at: 0,
            ally_oust_at: 0,
        })
    }

    pub fn alliance_by_id(&self, ally_id: i64) -> Option<AllianceRecord> {
        if ally_id <= 0 {
            return None;
        }
        self.conn
            .query_row(
                "SELECT id, name, leaderClanId, crestId, createdAt, oustPenaltyExpiry FROM alliances WHERE id = ?1",
                params![ally_id],
                |r| {
                    Ok(AllianceRecord {
                        id: r.get(0)?,
                        name: r.get(1)?,
                        leader_clan_id: r.get(2)?,
                        crest_id: r.get(3)?,
                        created_at: r.get(4)?,
                        oust_penalty_expiry: r.get(5)?,
                    })
                },
            )
            .ok()
    }

    pub fn alliance_by_name(&self, name: &str) -> Option<AllianceRecord> {
        self.conn
            .query_row(
                "SELECT id, name, leaderClanId, crestId, createdAt, oustPenaltyExpiry FROM alliances WHERE name = ?1 COLLATE NOCASE",
                params![name.trim()],
                |r| {
                    Ok(AllianceRecord {
                        id: r.get(0)?,
                        name: r.get(1)?,
                        leader_clan_id: r.get(2)?,
                        crest_id: r.get(3)?,
                        created_at: r.get(4)?,
                        oust_penalty_expiry: r.get(5)?,
                    })
                },
            )
            .ok()
    }

    pub fn alliance_member_clans(&self, ally_id: i64) -> Vec<i64> {
        if ally_id <= 0 {
            return Vec::new();
        }
        let Ok(mut stmt) = self
            .conn
            .prepare_cached("SELECT id FROM clans WHERE allyId = ?1 ORDER BY id")
        else {
            return Vec::new();
        };
        let Ok(rows) = stmt.query_map(params![ally_id], |r| r.get::<_, i64>(0)) else {
            return Vec::new();
        };
        rows.filter_map(Result::ok).collect()
    }

    pub fn create_alliance(
        &mut self,
        name: &str,
        leader_clan_id: i64,
        now_ms: i64,
    ) -> io::Result<AllianceRecord> {
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        tx.execute(
            "INSERT INTO alliances (name, leaderClanId, crestId, createdAt, oustPenaltyExpiry) VALUES (?1, ?2, 0, ?3, 0)",
            params![name, leader_clan_id, now_ms],
        )
        .map_err(sql_err)?;
        let ally_id = tx.last_insert_rowid();
        let updated = tx
            .execute(
                "UPDATE clans SET allyId = ?1, allyName = ?2, allyCrestId = 0 WHERE id = ?3 AND allyId = 0",
                params![ally_id, name, leader_clan_id],
            )
            .map_err(sql_err)?;
        if updated == 0 {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "clan already in alliance or missing",
            ));
        }
        tx.commit().map_err(sql_err)?;
        Ok(AllianceRecord {
            id: ally_id,
            name: name.to_string(),
            leader_clan_id,
            crest_id: 0,
            created_at: now_ms,
            oust_penalty_expiry: 0,
        })
    }

    pub fn add_clan_to_alliance(&mut self, ally_id: i64, clan_id: i64) -> io::Result<()> {
        let Some(ally) = self.alliance_by_id(ally_id) else {
            return Err(io::Error::new(io::ErrorKind::NotFound, "alliance not found"));
        };
        let updated = self
            .conn
            .execute(
                "UPDATE clans SET allyId = ?1, allyName = ?2, allyCrestId = ?3 WHERE id = ?4 AND allyId = 0",
                params![ally.id, ally.name, ally.crest_id, clan_id],
            )
            .map_err(sql_err)?;
        if updated == 0 {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "clan already in alliance or missing",
            ));
        }
        Ok(())
    }

    pub fn oust_clan_from_alliance(
        &mut self,
        ally_id: i64,
        clan_id: i64,
        now_ms: i64,
        oust_penalty_expiry: i64,
    ) -> io::Result<bool> {
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        let updated = tx
            .execute(
                "UPDATE clans SET allyId = 0, allyName = '', allyCrestId = 0, allyOustAt = ?1 WHERE id = ?2 AND allyId = ?3",
                params![now_ms, clan_id, ally_id],
            )
            .map_err(sql_err)?;
        if updated > 0 {
            tx.execute(
                "UPDATE clans SET allyOustAt = ?1 WHERE allyId = ?2 AND id = (SELECT leaderClanId FROM alliances WHERE id = ?2)",
                params![now_ms, ally_id],
            )
            .map_err(sql_err)?;
            tx.execute(
                "UPDATE alliances SET oustPenaltyExpiry = ?1 WHERE id = ?2",
                params![oust_penalty_expiry, ally_id],
            )
            .map_err(sql_err)?;
        }
        tx.commit().map_err(sql_err)?;
        Ok(updated > 0)
    }

    pub fn leave_alliance(
        &mut self,
        ally_id: i64,
        clan_id: i64,
        now_ms: i64,
    ) -> io::Result<bool> {
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        let leader_clan_id: Option<i64> = tx
            .query_row(
                "SELECT leaderClanId FROM alliances WHERE id = ?1",
                params![ally_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(sql_err)?;
        if leader_clan_id == Some(clan_id) {
            return Ok(false);
        }
        let updated = tx
            .execute(
                "UPDATE clans SET allyId = 0, allyName = '', allyCrestId = 0, allyOustAt = ?1 WHERE id = ?2 AND allyId = ?3",
                params![now_ms, clan_id, ally_id],
            )
            .map_err(sql_err)?;
        tx.commit().map_err(sql_err)?;
        Ok(updated > 0)
    }

    pub fn dismiss_alliance(&mut self, ally_id: i64, now_ms: i64) -> io::Result<Vec<i64>> {
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        let members: Vec<i64> = {
            let mut stmt = tx
                .prepare("SELECT id FROM clans WHERE allyId = ?1 ORDER BY id")
                .map_err(sql_err)?;
            let rows = stmt
                .query_map(params![ally_id], |r| r.get::<_, i64>(0))
                .map_err(sql_err)?;
            rows.filter_map(Result::ok).collect()
        };
        let old_crest: i32 = tx
            .query_row(
                "SELECT crestId FROM alliances WHERE id = ?1",
                params![ally_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(sql_err)?
            .unwrap_or(0);
        if old_crest != 0 {
            tx.execute(
                "DELETE FROM clan_crests WHERE id = ?1 AND kind = 'ally'",
                params![old_crest],
            )
            .map_err(sql_err)?;
        }
        tx.execute(
            "UPDATE clans SET allyId = 0, allyName = '', allyCrestId = 0, allyDissolveAt = ?1, allyOustAt = ?1 WHERE allyId = ?2",
            params![now_ms, ally_id],
        )
        .map_err(sql_err)?;
        tx.execute("DELETE FROM alliances WHERE id = ?1", params![ally_id])
            .map_err(sql_err)?;
        tx.commit().map_err(sql_err)?;
        Ok(members)
    }

    pub fn set_alliance_crest(
        &mut self,
        ally_id: i64,
        leader_clan_id: i64,
        data: Option<&[u8]>,
        now_ms: i64,
    ) -> io::Result<(Vec<i64>, i32)> {
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        let members: Vec<i64> = {
            let mut stmt = tx
                .prepare("SELECT id FROM clans WHERE allyId = ?1 ORDER BY id")
                .map_err(sql_err)?;
            let rows = stmt
                .query_map(params![ally_id], |r| r.get::<_, i64>(0))
                .map_err(sql_err)?;
            rows.filter_map(Result::ok).collect()
        };
        let old_crest: i32 = tx
            .query_row(
                "SELECT crestId FROM alliances WHERE id = ?1",
                params![ally_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(sql_err)?
            .unwrap_or(0);
        if old_crest != 0 {
            tx.execute(
                "DELETE FROM clan_crests WHERE id = ?1 AND kind = 'ally'",
                params![old_crest],
            )
            .map_err(sql_err)?;
        }
        let crest_id = match data {
            Some(bytes) if !bytes.is_empty() => {
                let seed = (ally_id as u64)
                    .wrapping_mul(0x9E37_79B9_7F4A_7C15)
                    .wrapping_add(now_ms as u64);
                let allocated = allocate_clan_crest_id(&tx, seed)?;
                tx.execute(
                    "INSERT INTO clan_crests (id, clanId, kind, data, createdAt) VALUES (?1, ?2, 'ally', ?3, ?4)",
                    params![allocated, leader_clan_id, bytes, now_ms],
                )
                .map_err(sql_err)?;
                allocated
            }
            _ => 0,
        };
        tx.execute(
            "UPDATE alliances SET crestId = ?1 WHERE id = ?2",
            params![crest_id, ally_id],
        )
        .map_err(sql_err)?;
        tx.execute(
            "UPDATE clans SET allyCrestId = ?1 WHERE allyId = ?2",
            params![crest_id, ally_id],
        )
        .map_err(sql_err)?;
        tx.commit().map_err(sql_err)?;
        Ok((members, crest_id))
    }

    pub fn fetch_clan_halls(&self) -> Vec<ClanHallRow> {
        let Ok(mut stmt) = self.conn.prepare_cached(
            "SELECT hallId, ownerClanId, state, auctionEndAt, minimumBid, deposit, rentDueAt, \
             costFail, autoSellFlag, autoSellAt, lastCancelAt, round, doorOpen, \
             hpLevel, mpLevel, expLevel, supportLevel, teleportLevel, itemLevel, serviceDueAt, nextRentRetryAt \
             FROM clan_halls ORDER BY hallId",
        ) else {
            return Vec::new();
        };
        let Ok(rows) = stmt.query_map([], |r| {
            Ok(ClanHallRow {
                hall_id: r.get(0)?,
                owner_clan_id: r.get(1)?,
                state: r.get(2)?,
                auction_end_at: r.get(3)?,
                minimum_bid: r.get(4)?,
                deposit: r.get(5)?,
                rent_due_at: r.get(6)?,
                cost_fail: r.get(7)?,
                auto_sell_flag: r.get::<_, i64>(8)? != 0,
                auto_sell_at: r.get(9)?,
                last_cancel_at: r.get(10)?,
                round: r.get(11)?,
                door_open: r.get::<_, i64>(12)? != 0,
                hp_level: r.get(13)?,
                mp_level: r.get(14)?,
                exp_level: r.get(15)?,
                support_level: r.get(16)?,
                teleport_level: r.get(17)?,
                item_level: r.get(18)?,
                service_due_at: r.get(19)?,
                next_rent_retry_at: r.get(20)?,
            })
        }) else {
            return Vec::new();
        };
        rows.filter_map(Result::ok).collect()
    }

    pub fn clan_hall_by_id(&self, hall_id: i64) -> Option<ClanHallRow> {
        self.conn
            .query_row(
                "SELECT hallId, ownerClanId, state, auctionEndAt, minimumBid, deposit, rentDueAt, \
                 costFail, autoSellFlag, autoSellAt, lastCancelAt, round, doorOpen, \
                 hpLevel, mpLevel, expLevel, supportLevel, teleportLevel, itemLevel, serviceDueAt, nextRentRetryAt \
                 FROM clan_halls WHERE hallId = ?1",
                params![hall_id],
                |r| {
                    Ok(ClanHallRow {
                        hall_id: r.get(0)?,
                        owner_clan_id: r.get(1)?,
                        state: r.get(2)?,
                        auction_end_at: r.get(3)?,
                        minimum_bid: r.get(4)?,
                        deposit: r.get(5)?,
                        rent_due_at: r.get(6)?,
                        cost_fail: r.get(7)?,
                        auto_sell_flag: r.get::<_, i64>(8)? != 0,
                        auto_sell_at: r.get(9)?,
                        last_cancel_at: r.get(10)?,
                        round: r.get(11)?,
                        door_open: r.get::<_, i64>(12)? != 0,
                        hp_level: r.get(13)?,
                        mp_level: r.get(14)?,
                        exp_level: r.get(15)?,
                        support_level: r.get(16)?,
                        teleport_level: r.get(17)?,
                        item_level: r.get(18)?,
                        service_due_at: r.get(19)?,
                        next_rent_retry_at: r.get(20)?,
                    })
                },
            )
            .ok()
    }

    pub fn clan_hall_for_clan(&self, clan_id: i64) -> Option<ClanHallRow> {
        if clan_id <= 0 {
            return None;
        }
        self.fetch_clan_halls()
            .into_iter()
            .find(|h| h.owner_clan_id == clan_id)
    }

    pub fn upsert_clan_hall(&mut self, row: &ClanHallRow) -> io::Result<()> {
        tx_upsert_clan_hall(&self.conn, row)
    }

    pub fn place_clan_hall_bid_atomic(
        &mut self,
        hall_row: &ClanHallRow,
        clan_id: i64,
        char_id: i64,
        amount: i64,
        previous: i64,
        now_sec: i64,
    ) -> io::Result<()> {
        let delta = amount.saturating_sub(previous);
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        flush_pending_chars_in_tx(&tx, &self.pending, &[char_id])?;
        if delta > 0 {
            tx_debit_adena(&tx, char_id, delta)?;
        }
        tx_upsert_clan_hall(&tx, hall_row)?;
        tx.execute(
            "INSERT INTO clan_hall_bids (hallId, clanId, amount, placedAt) \
             VALUES (?1, ?2, ?3, ?4) \
             ON CONFLICT(hallId, clanId) DO UPDATE SET \
                amount = excluded.amount, placedAt = excluded.placedAt",
            params![hall_row.hall_id, clan_id, amount, now_sec],
        )
        .map_err(sql_err)?;
        tx.commit().map_err(sql_err)?;
        self.pending.remove(&char_id);
        Ok(())
    }

    pub fn cancel_clan_hall_bid_atomic(
        &mut self,
        hall_id: i64,
        clan_id: i64,
        char_id: i64,
        refund_for: impl FnOnce(i64) -> i64,
    ) -> io::Result<Option<(ClanHallBidRow, i64)>> {
        let world_data = self.world_data.clone();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        flush_pending_chars_in_tx(&tx, &self.pending, &[char_id])?;
        let bid: Option<ClanHallBidRow> = tx
            .query_row(
                "SELECT hallId, clanId, amount, placedAt FROM clan_hall_bids WHERE hallId = ?1 AND clanId = ?2",
                params![hall_id, clan_id],
                |r| {
                    Ok(ClanHallBidRow {
                        hall_id: r.get(0)?,
                        clan_id: r.get(1)?,
                        amount: r.get(2)?,
                        placed_at: r.get(3)?,
                    })
                },
            )
            .optional()
            .map_err(sql_err)?;
        let Some(bid) = bid else {
            return Ok(None);
        };
        let deleted = tx
            .execute(
                "DELETE FROM clan_hall_bids WHERE hallId = ?1 AND clanId = ?2",
                params![hall_id, clan_id],
            )
            .map_err(sql_err)?;
        if deleted == 0 {
            return Ok(None);
        }
        let refund = refund_for(bid.amount);
        if refund > 0 {
            tx_credit_adena(&tx, world_data.as_deref(), char_id, refund)?;
        }
        tx.commit().map_err(sql_err)?;
        self.pending.remove(&char_id);
        Ok(Some((bid, refund)))
    }

    pub fn list_clan_hall_for_sale_atomic(
        &mut self,
        next_row: &ClanHallRow,
        char_id: i64,
        deposit: i64,
    ) -> io::Result<()> {
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        flush_pending_chars_in_tx(&tx, &self.pending, &[char_id])?;
        if deposit > 0 {
            tx_debit_adena(&tx, char_id, deposit)?;
        }
        tx_upsert_clan_hall(&tx, next_row)?;
        tx.commit().map_err(sql_err)?;
        self.pending.remove(&char_id);
        Ok(())
    }

    pub fn settle_clan_hall_auction_atomic(
        &mut self,
        hall_id: i64,
        winner: Option<(i64, i64)>,
        next_row: &ClanHallRow,
        prev_owner_clan_id: i64,
        deposit: i64,
        return_deposit_on_no_sale: bool,
    ) -> io::Result<()> {
        let world_data = self.world_data.clone();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        let bids = tx_clan_hall_bids(&tx, hall_id)?;
        let mut touched_chars = Vec::new();
        let winner_clan_id = winner.map(|(cid, _)| cid);
        for bid in &bids {
            if Some(bid.clan_id) != winner_clan_id && bid.amount > 0 {
                if let Some(leader_id) = tx_clan_leader_id(&tx, bid.clan_id)? {
                    flush_pending_chars_in_tx(&tx, &self.pending, &[leader_id])?;
                    tx_credit_adena(&tx, world_data.as_deref(), leader_id, bid.amount)?;
                    touched_chars.push(leader_id);
                }
            }
        }
        if prev_owner_clan_id > 0 {
            let payout = match winner {
                Some((_, win_amt)) => win_amt.saturating_add(deposit.max(0)),
                None if return_deposit_on_no_sale => deposit.max(0),
                None => 0,
            };
            if payout > 0 {
                if let Some(seller_id) = tx_clan_leader_id(&tx, prev_owner_clan_id)? {
                    flush_pending_chars_in_tx(&tx, &self.pending, &[seller_id])?;
                    tx_credit_adena(&tx, world_data.as_deref(), seller_id, payout)?;
                    touched_chars.push(seller_id);
                }
            }
        }
        tx.execute(
            "DELETE FROM clan_hall_bids WHERE hallId = ?1",
            params![hall_id],
        )
        .map_err(sql_err)?;
        tx_upsert_clan_hall(&tx, next_row)?;
        tx.commit().map_err(sql_err)?;
        for cid in touched_chars {
            self.pending.remove(&cid);
        }
        Ok(())
    }

    pub fn cancel_clan_hall_sale_atomic(&mut self, next_row: &ClanHallRow) -> io::Result<usize> {
        let world_data = self.world_data.clone();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        let bids = tx_clan_hall_bids(&tx, next_row.hall_id)?;
        let mut touched_chars = Vec::new();
        for bid in &bids {
            if bid.amount > 0 {
                if let Some(leader_id) = tx_clan_leader_id(&tx, bid.clan_id)? {
                    flush_pending_chars_in_tx(&tx, &self.pending, &[leader_id])?;
                    tx_credit_adena(&tx, world_data.as_deref(), leader_id, bid.amount)?;
                    touched_chars.push(leader_id);
                }
            }
        }
        tx.execute(
            "DELETE FROM clan_hall_bids WHERE hallId = ?1",
            params![next_row.hall_id],
        )
        .map_err(sql_err)?;
        tx_upsert_clan_hall(&tx, next_row)?;
        tx.commit().map_err(sql_err)?;
        for cid in touched_chars {
            self.pending.remove(&cid);
        }
        Ok(bids.len())
    }

    pub fn collect_clan_hall_rent_atomic(
        &mut self,
        leader_id: i64,
        total_due: i64,
        next_row: &ClanHallRow,
    ) -> io::Result<i64> {
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        flush_pending_chars_in_tx(&tx, &self.pending, &[leader_id])?;
        let spendable = tx_total_adena(&tx, leader_id)?;
        if total_due > 0 {
            tx_debit_adena(&tx, leader_id, total_due)?;
        }
        tx_upsert_clan_hall(&tx, next_row)?;
        tx.commit().map_err(sql_err)?;
        self.pending.remove(&leader_id);
        Ok(spendable.saturating_sub(total_due.max(0)))
    }

    #[cfg(test)]
    pub(crate) fn insert_adena_stack_for_test(&mut self, character_id: i64, amount: i64) {
        self.conn
            .execute(
                "INSERT INTO items (selfId, name, amount, enchant, equipped, slot, characterId) \
                 VALUES (57, 'Adena', ?1, 0, 0, 0, ?2)",
                params![amount, character_id],
            )
            .expect("seed adena stack");
    }

    pub fn clan_hall_bids(&self, hall_id: i64) -> Vec<ClanHallBidRow> {
        let Ok(mut stmt) = self.conn.prepare_cached(
            "SELECT hallId, clanId, amount, placedAt FROM clan_hall_bids \
             WHERE hallId = ?1 ORDER BY amount DESC, placedAt ASC, clanId ASC",
        ) else {
            return Vec::new();
        };
        let Ok(rows) = stmt.query_map(params![hall_id], |r| {
            Ok(ClanHallBidRow {
                hall_id: r.get(0)?,
                clan_id: r.get(1)?,
                amount: r.get(2)?,
                placed_at: r.get(3)?,
            })
        }) else {
            return Vec::new();
        };
        rows.filter_map(Result::ok).collect()
    }

    pub fn clan_hall_bid_for_clan(&self, hall_id: i64, clan_id: i64) -> Option<ClanHallBidRow> {
        self.conn
            .query_row(
                "SELECT hallId, clanId, amount, placedAt FROM clan_hall_bids WHERE hallId = ?1 AND clanId = ?2",
                params![hall_id, clan_id],
                |r| {
                    Ok(ClanHallBidRow {
                        hall_id: r.get(0)?,
                        clan_id: r.get(1)?,
                        amount: r.get(2)?,
                        placed_at: r.get(3)?,
                    })
                },
            )
            .ok()
    }

    pub fn clan_hall_has_bid_for_clan(&self, clan_id: i64) -> bool {
        if clan_id <= 0 {
            return false;
        }
        self.conn
            .query_row(
                "SELECT 1 FROM clan_hall_bids WHERE clanId = ?1 LIMIT 1",
                params![clan_id],
                |_| Ok(true),
            )
            .unwrap_or(false)
    }

    pub fn upsert_clan_hall_bid(
        &mut self,
        hall_id: i64,
        clan_id: i64,
        amount: i64,
        placed_at: i64,
    ) -> io::Result<()> {
        self.conn
            .execute(
                "INSERT INTO clan_hall_bids (hallId, clanId, amount, placedAt) \
                 VALUES (?1, ?2, ?3, ?4) \
                 ON CONFLICT(hallId, clanId) DO UPDATE SET \
                    amount = excluded.amount, placedAt = excluded.placedAt",
                params![hall_id, clan_id, amount, placed_at],
            )
            .map_err(sql_err)?;
        Ok(())
    }

    pub fn delete_clan_hall_bid(&mut self, hall_id: i64, clan_id: i64) -> io::Result<Option<ClanHallBidRow>> {
        let existing = self.clan_hall_bid_for_clan(hall_id, clan_id);
        if existing.is_some() {
            self.conn
                .execute(
                    "DELETE FROM clan_hall_bids WHERE hallId = ?1 AND clanId = ?2",
                    params![hall_id, clan_id],
                )
                .map_err(sql_err)?;
        }
        Ok(existing)
    }

    pub fn clear_clan_hall_bids(&mut self, hall_id: i64) -> io::Result<()> {
        self.conn
            .execute(
                "DELETE FROM clan_hall_bids WHERE hallId = ?1",
                params![hall_id],
            )
            .map_err(sql_err)?;
        Ok(())
    }

    /// Assigns many `(character_id, clan_id)` pairs to unclanned characters in one
    /// transaction. Returns one success flag per requested assignment.
    pub fn assign_clan_members_batch(&mut self, assignments: &[(i64, i64)]) -> io::Result<Vec<bool>> {
        if assignments.is_empty() {
            return Ok(Vec::new());
        }
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        let mut results = Vec::with_capacity(assignments.len());
        {
            let mut stmt = tx
                .prepare_cached(
                    "UPDATE characters SET clanId = ?1, clanPrivileges = 0, \
                     clanJoinExpiryTime = 0, clanCreateExpiryTime = 0 \
                     WHERE id = ?2 AND clanId = 0",
                )
                .map_err(sql_err)?;
            for (character_id, clan_id) in assignments {
                let changed = stmt.execute(params![clan_id, character_id]).map_err(sql_err)?;
                results.push(changed > 0);
            }
        }
        tx.commit().map_err(sql_err)?;
        Ok(results)
    }

    /// Adds several unclanned characters to `clan_id` in one transaction.
    /// Returns one success flag per requested id.
    pub fn add_clan_members_batch(
        &mut self,
        clan_id: i64,
        member_ids: &[i64],
    ) -> io::Result<Vec<bool>> {
        if member_ids.is_empty() {
            return Ok(Vec::new());
        }
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        let mut results = Vec::with_capacity(member_ids.len());
        {
            let mut stmt = tx
                .prepare_cached(
                    "UPDATE characters SET clanId = ?1, clanPrivileges = 0, \
                     clanJoinExpiryTime = 0, clanCreateExpiryTime = 0 \
                     WHERE id = ?2 AND clanId = 0",
                )
                .map_err(sql_err)?;
            for id in member_ids {
                let changed = stmt.execute(params![clan_id, id]).map_err(sql_err)?;
                results.push(changed > 0);
            }
        }
        tx.commit().map_err(sql_err)?;
        Ok(results)
    }

    /// `(character_id, clan_id)` for bot characters that already belong to a clan.
    pub fn bot_clan_ids(&self) -> HashMap<i64, i64> {
        let Ok(mut stmt) = self.conn.prepare_cached(
            "SELECT id, clanId FROM characters \
             WHERE username LIKE 'bot\\_%' ESCAPE '\\' AND clanId != 0",
        ) else {
            return HashMap::new();
        };
        let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))) else {
            return HashMap::new();
        };
        rows.filter_map(Result::ok).collect()
    }

    /// Adds `character_id` to `clan_id` with the given privileges.
    pub fn add_clan_member(
        &mut self,
        character_id: i64,
        clan_id: i64,
        privileges: i32,
    ) -> io::Result<bool> {
        let updated = self
            .conn
            .execute(
                "UPDATE characters SET clanId = ?1, clanPrivileges = ?2, \
                 clanJoinExpiryTime = 0, clanCreateExpiryTime = 0 \
                 WHERE id = ?3 AND clanId = 0",
                params![clan_id, privileges, character_id],
            )
            .map_err(sql_err)?;
        Ok(updated > 0)
    }

    /// Test-only seed for the clan alliance and large-crest display columns
    /// (the native server has no alliance or large-crest management flow yet).
    #[cfg(test)]
    pub(crate) fn set_clan_display_for_test(
        &mut self,
        clan_id: i64,
        ally_id: i64,
        ally_name: &str,
        ally_crest_id: i32,
        crest_large_id: i32,
    ) -> io::Result<()> {
        self.conn
            .execute(
                "UPDATE clans SET allyId = ?1, allyName = ?2, allyCrestId = ?3, \
                 crestLargeId = ?4 WHERE id = ?5",
                params![ally_id, ally_name, ally_crest_id, crest_large_id, clan_id],
            )
            .map_err(sql_err)?;
        Ok(())
    }

    /// Updates a clan's level.
    pub fn set_clan_level(&mut self, clan_id: i64, level: i32) -> io::Result<()> {
        self.conn
            .execute(
                "UPDATE clans SET level = ?1 WHERE id = ?2",
                params![level, clan_id],
            )
            .map_err(sql_err)?;
        Ok(())
    }

    /// Atomically verifies clan leadership/level/dissolve state, debits SP, Adena,
    /// and an optional proof item from `leader_id`, and sets the clan's new level.
    ///
    /// Returns `Ok(Ok((sp_after, adena_after)))` on success or `Ok(Err(code))` when
    /// state changed concurrently or the transaction preconditions failed.
    #[allow(clippy::too_many_arguments)]
    pub fn level_up_clan_atomic(
        &mut self,
        clan_id: i64,
        leader_id: i64,
        expected_level: i32,
        next_level: i32,
        sp_cost: i64,
        adena_cost: i64,
        proof_item_self_id: Option<u32>,
        _now_ms: i64,
    ) -> io::Result<Result<(i64, i64), &'static str>> {
        if sp_cost < 0 || adena_cost < 0 {
            return Ok(Err("invalid_cost"));
        }
        if expected_level < 0
            || expected_level >= l2_clan_core::lifecycle::CLAN_MAX_LEVEL
            || next_level != expected_level.saturating_add(1)
        {
            return Ok(Err("invalid_level"));
        }
        let world_data = self.world_data.clone();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        flush_pending_chars_in_tx(&tx, &self.pending, &[leader_id])?;

        let clan_row: Option<(i64, i32, i64)> = tx
            .query_row(
                "SELECT leaderId, level, dissolvingExpiryTime FROM clans WHERE id = ?1",
                params![clan_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .map_err(sql_err)?;
        let Some((db_leader, db_level, dissolving_expiry)) = clan_row else {
            return Ok(Err("no_clan"));
        };
        if db_leader != leader_id {
            return Ok(Err("not_leader"));
        }
        if dissolving_expiry > 0 {
            return Ok(Err("clan_dissolving"));
        }
        if db_level != expected_level {
            return Ok(Err("level_changed"));
        }

        let current_sp: i64 = tx
            .query_row(
                "SELECT sp FROM characters WHERE id = ?1",
                params![leader_id],
                |r| r.get(0),
            )
            .map_err(sql_err)?;
        if current_sp < sp_cost {
            return Ok(Err("insufficient_sp"));
        }

        let mut adena_rows: Vec<(i64, i64)> = Vec::new();
        {
            let mut stmt = tx
                .prepare(
                    "SELECT id, amount FROM items \
                     WHERE characterId = ?1 AND selfId = 57 AND petData IS NULL AND amount > 0 \
                     ORDER BY id",
                )
                .map_err(sql_err)?;
            let mapped = stmt
                .query_map(params![leader_id], |r| Ok((r.get(0)?, r.get(1)?)))
                .map_err(sql_err)?;
            for row in mapped {
                adena_rows.push(row.map_err(sql_err)?);
            }
        }
        let total_adena: i64 = adena_rows
            .iter()
            .fold(0i64, |acc, &(_, amt)| acc.saturating_add(amt));
        if total_adena < adena_cost {
            return Ok(Err("insufficient_adena"));
        }

        let proof_row: Option<(i64, bool)> = if let Some(pid) = proof_item_self_id {
            let row: Option<i64> = tx
                .query_row(
                    "SELECT id FROM items \
                     WHERE characterId = ?1 AND selfId = ?2 AND petData IS NULL \
                       AND equipped = 0 AND amount > 0 \
                     ORDER BY id LIMIT 1",
                    params![leader_id, i64::from(pid)],
                    |r| r.get(0),
                )
                .optional()
                .map_err(sql_err)?;
            let Some(item_row_id) = row else {
                return Ok(Err("missing_proof_item"));
            };
            let stackable = world_data
                .as_deref()
                .and_then(|wd| wd.item_wire.get(&pid))
                .is_some_and(|w| w.stackable);
            Some((item_row_id, stackable))
        } else {
            None
        };

        let mut remaining_adena = adena_cost;
        for (item_row_id, amt) in adena_rows {
            if remaining_adena <= 0 {
                break;
            }
            let take = amt.min(remaining_adena).min(i64::from(i32::MAX));
            if take <= 0 {
                continue;
            }
            tx_consume_item(&tx, world_data.as_deref(), leader_id, item_row_id, take, true)?;
            remaining_adena -= take;
        }
        if remaining_adena > 0 {
            return Ok(Err("insufficient_adena"));
        }

        if let Some((item_row_id, stackable)) = proof_row {
            tx_consume_item(
                &tx,
                world_data.as_deref(),
                leader_id,
                item_row_id,
                1,
                stackable,
            )?;
        }

        let sp_after = current_sp - sp_cost;
        tx.execute(
            "UPDATE characters SET sp = ?1 WHERE id = ?2",
            params![sp_after, leader_id],
        )
        .map_err(sql_err)?;
        tx.execute(
            "UPDATE clans SET level = ?1 WHERE id = ?2",
            params![next_level, clan_id],
        )
        .map_err(sql_err)?;

        tx.commit().map_err(sql_err)?;
        self.pending.remove(&leader_id);
        Ok(Ok((sp_after, total_adena - adena_cost)))
    }

    /// Removes one character from its clan (voluntary leave or oust) and records
    /// the C4 `clanJoinExpiryTime` penalty timestamp.
    pub fn remove_clan_member(
        &mut self,
        character_id: i64,
        join_expiry_time: i64,
    ) -> io::Result<bool> {
        self.remove_clan_member_with_penalty(character_id, 0, join_expiry_time, None)
    }

    /// Removes one character from its clan atomically, optionally recording the
    /// clan-side `charPenaltyExpiryTime` lockout (set on leader oust, not voluntary leave).
    pub fn remove_clan_member_with_penalty(
        &mut self,
        character_id: i64,
        expected_clan_id: i64,
        join_expiry_time: i64,
        char_penalty_expiry: Option<i64>,
    ) -> io::Result<bool> {
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        let updated = if expected_clan_id > 0 {
            tx.execute(
                "UPDATE characters SET clanId = 0, clanPrivileges = 0, title = '', \
                 clanJoinExpiryTime = ?2 WHERE id = ?1 AND clanId = ?3",
                params![character_id, join_expiry_time, expected_clan_id],
            )
            .map_err(sql_err)?
        } else {
            tx.execute(
                "UPDATE characters SET clanId = 0, clanPrivileges = 0, title = '', \
                 clanJoinExpiryTime = ?2 WHERE id = ?1 AND clanId != 0",
                params![character_id, join_expiry_time],
            )
            .map_err(sql_err)?
        };
        if updated > 0 {
            if let (true, Some(penalty_exp)) = (expected_clan_id > 0, char_penalty_expiry) {
                tx.execute(
                    "UPDATE clans SET charPenaltyExpiryTime = ?2 WHERE id = ?1",
                    params![expected_clan_id, penalty_exp],
                )
                .map_err(sql_err)?;
            }
        }
        tx.commit().map_err(sql_err)?;
        Ok(updated > 0)
    }

    /// Schedules a C4 7-day pending clan dissolution and records the leader's
    /// 10-day `clanCreateExpiryTime` penalty atomically.
    pub fn schedule_clan_dissolve(
        &mut self,
        clan_id: i64,
        leader_id: i64,
        _now_ms: i64,
        dissolving_expiry: i64,
        create_expiry: i64,
    ) -> io::Result<Result<(), &'static str>> {
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        let row: Option<(i64, i64)> = tx
            .query_row(
                "SELECT leaderId, dissolvingExpiryTime FROM clans WHERE id = ?1",
                params![clan_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(sql_err)?;
        let Some((db_leader, existing_expiry)) = row else {
            return Ok(Err("no_clan"));
        };
        if db_leader != leader_id {
            return Ok(Err("not_leader"));
        }
        if existing_expiry > 0 {
            return Ok(Err("already_dissolving"));
        }
        let owns_hall: bool = tx
            .query_row(
                "SELECT 1 FROM clan_halls WHERE ownerClanId = ?1 LIMIT 1",
                params![clan_id],
                |_| Ok(true),
            )
            .optional()
            .map_err(sql_err)?
            .unwrap_or(false);
        let has_bid: bool = tx
            .query_row(
                "SELECT 1 FROM clan_hall_bids WHERE clanId = ?1 LIMIT 1",
                params![clan_id],
                |_| Ok(true),
            )
            .optional()
            .map_err(sql_err)?
            .unwrap_or(false);
        if owns_hall || has_bid {
            return Ok(Err("clan_hall_owned_or_bid"));
        }
        tx.execute(
            "UPDATE clans SET dissolvingExpiryTime = ?2 WHERE id = ?1",
            params![clan_id, dissolving_expiry],
        )
        .map_err(sql_err)?;
        tx.execute(
            "UPDATE characters SET clanCreateExpiryTime = ?2 WHERE id = ?1",
            params![leader_id, create_expiry],
        )
        .map_err(sql_err)?;
        tx.commit().map_err(sql_err)?;
        Ok(Ok(()))
    }

    /// Cancels a pending 7-day clan dissolution before expiry, clearing both
    /// `clans.dissolvingExpiryTime` and the leader's `characters.clanCreateExpiryTime` atomically.
    pub fn cancel_clan_dissolve(
        &mut self,
        clan_id: i64,
        leader_id: i64,
        now_ms: i64,
    ) -> io::Result<Result<(), &'static str>> {
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        let row: Option<(i64, i64)> = tx
            .query_row(
                "SELECT leaderId, dissolvingExpiryTime FROM clans WHERE id = ?1",
                params![clan_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(sql_err)?;
        let Some((db_leader, existing_expiry)) = row else {
            return Ok(Err("no_clan"));
        };
        if db_leader != leader_id {
            return Ok(Err("not_leader"));
        }
        if existing_expiry <= 0 {
            return Ok(Err("not_dissolving"));
        }
        if existing_expiry <= now_ms {
            return Ok(Err("dissolve_expired"));
        }
        tx.execute(
            "UPDATE clans SET dissolvingExpiryTime = 0 WHERE id = ?1",
            params![clan_id],
        )
        .map_err(sql_err)?;
        tx.execute(
            "UPDATE characters SET clanCreateExpiryTime = 0 WHERE id = ?1",
            params![leader_id],
        )
        .map_err(sql_err)?;
        tx.commit().map_err(sql_err)?;
        Ok(Ok(()))
    }

    /// Finalizes every clan whose 7-day pending dissolution expiry has elapsed,
    /// clearing member links while preserving the leader's 10-day `clanCreateExpiryTime`.
    pub fn finalize_expired_dissolving_clans(
        &mut self,
        now_ms: i64,
    ) -> io::Result<Vec<FinalizedClanDissolve>> {
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        let due_ids: Vec<i64> = {
            let mut stmt = tx
                .prepare(
                    "SELECT id FROM clans WHERE dissolvingExpiryTime > 0 AND dissolvingExpiryTime <= ?1 ORDER BY id",
                )
                .map_err(sql_err)?;
            let rows = stmt
                .query_map(params![now_ms], |r| r.get::<_, i64>(0))
                .map_err(sql_err)?;
            rows.filter_map(Result::ok).collect()
        };
        let world_data = self.world_data.clone();
        let mut finalized = Vec::with_capacity(due_ids.len());
        let mut touched_chars = Vec::new();
        for clan_id in due_ids {
            let (members, detached_ally_clans, touched) = tx_finalize_clan_dissolve(
                &tx,
                &self.pending,
                world_data.as_deref(),
                clan_id,
                now_ms,
                false,
            )?;
            touched_chars.extend(touched);
            finalized.push(FinalizedClanDissolve {
                clan_id,
                member_ids: members,
                detached_ally_clan_ids: detached_ally_clans,
            });
        }
        tx.commit().map_err(sql_err)?;
        for char_id in touched_chars {
            self.pending.remove(&char_id);
        }
        Ok(finalized)
    }

    /// Dissolves the clan immediately when `leader_id` leads it; returns the released member ids.
    pub fn dissolve_clan(
        &mut self,
        clan_id: i64,
        leader_id: i64,
    ) -> io::Result<Option<Vec<i64>>> {
        let world_data = self.world_data.clone();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        let leader: Option<i64> = tx
            .query_row(
                "SELECT leaderId FROM clans WHERE id = ?1",
                params![clan_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(sql_err)?;
        if leader != Some(leader_id) {
            return Ok(None);
        }
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        let (member_ids, _detached_ally_clans, touched_chars) = tx_finalize_clan_dissolve(
            &tx,
            &self.pending,
            world_data.as_deref(),
            clan_id,
            now_ms,
            true,
        )?;
        tx.commit().map_err(sql_err)?;
        for char_id in touched_chars {
            self.pending.remove(&char_id);
        }
        Ok(Some(member_ids))
    }

    /// Persists an outgoing clan war declaration. Returns `false` if already active.
    pub fn declare_clan_war(
        &mut self,
        attacker_clan_id: i64,
        defender_clan_id: i64,
        started_at: i64,
    ) -> io::Result<bool> {
        let inserted = self
            .conn
            .execute(
                "INSERT OR IGNORE INTO clan_wars (attackerClanId, defenderClanId, startedAt) \
                 VALUES (?1, ?2, ?3)",
                params![attacker_clan_id, defender_clan_id, started_at],
            )
            .map_err(sql_err)?;
        Ok(inserted > 0)
    }

    /// Removes an outgoing clan war declaration. Returns `false` if not active.
    pub fn stop_clan_war(
        &mut self,
        attacker_clan_id: i64,
        defender_clan_id: i64,
    ) -> io::Result<bool> {
        let deleted = self
            .conn
            .execute(
                "DELETE FROM clan_wars WHERE attackerClanId = ?1 AND defenderClanId = ?2",
                params![attacker_clan_id, defender_clan_id],
            )
            .map_err(sql_err)?;
        Ok(deleted > 0)
    }

    /// Number of active outgoing war declarations for `clan_id`.
    pub fn clan_war_outgoing_count(&self, clan_id: i64) -> io::Result<i64> {
        self.conn
            .query_row(
                "SELECT COUNT(*) FROM clan_wars WHERE attackerClanId = ?1",
                params![clan_id],
                |r| r.get(0),
            )
            .map_err(sql_err)
    }

    /// Whether `attacker_clan_id` currently has an outgoing war declared on `defender_clan_id`.
    pub fn has_clan_war(&self, attacker_clan_id: i64, defender_clan_id: i64) -> io::Result<bool> {
        self.conn
            .query_row(
                "SELECT 1 FROM clan_wars WHERE attackerClanId = ?1 AND defenderClanId = ?2",
                params![attacker_clan_id, defender_clan_id],
                |_| Ok(true),
            )
            .optional()
            .map_err(sql_err)
            .map(|row| row.unwrap_or(false))
    }

    /// All persisted `(attackerClanId, defenderClanId)` clan war pairs.
    pub fn fetch_all_clan_wars(&self) -> io::Result<Vec<(i64, i64)>> {
        let mut stmt = self
            .conn
            .prepare_cached("SELECT attackerClanId, defenderClanId FROM clan_wars")
            .map_err(sql_err)?;
        let rows = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(sql_err)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(sql_err)?);
        }
        Ok(out)
    }

    /// Atomically removes all clan war declarations matching `is_expired(started_at)`.
    /// Returns the removed `(attackerClanId, defenderClanId)` pairs.
    pub fn expire_clan_wars_where<F>(&mut self, mut is_expired: F) -> io::Result<Vec<(i64, i64)>>
    where
        F: FnMut(i64) -> bool,
    {
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        let expired: Vec<(i64, i64)> = {
            let mut stmt = tx
                .prepare_cached("SELECT attackerClanId, defenderClanId, startedAt FROM clan_wars")
                .map_err(sql_err)?;
            let rows = stmt
                .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?)))
                .map_err(sql_err)?;
            let mut pairs = Vec::new();
            for row in rows {
                let (att, def, started_at) = row.map_err(sql_err)?;
                if is_expired(started_at) {
                    pairs.push((att, def));
                }
            }
            pairs
        };
        if !expired.is_empty() {
            let mut del = tx
                .prepare_cached("DELETE FROM clan_wars WHERE attackerClanId = ?1 AND defenderClanId = ?2")
                .map_err(sql_err)?;
            for &(att, def) in &expired {
                del.execute(params![att, def]).map_err(sql_err)?;
            }
        }
        tx.commit().map_err(sql_err)?;
        Ok(expired)
    }

    /// Loads a persisted pet state row keyed by control item `object_id`.
    pub fn load_pet_data(&self, object_id: i64) -> io::Result<Option<PetDataRecord>> {
        tx_load_pet_data(&self.conn, object_id)
    }

    /// Inserts or updates a persistent pet state row keyed by control item `object_id`.
    pub fn save_pet_data(&mut self, record: &PetDataRecord) -> io::Result<()> {
        let t0 = self.sqlite_write_start();
        tx_save_pet_data(&self.conn, record)?;
        self.finish_sqlite_write(t0);
        Ok(())
    }

    /// Returns `true` if `item_id` carries inline `items.petData` or a `pet_data` row.
    pub fn item_has_pet_data(&self, item_id: i64) -> io::Result<bool> {
        let has_inline: bool = self
            .conn
            .query_row(
                "SELECT petData IS NOT NULL FROM items WHERE id = ?1",
                params![item_id],
                |r| r.get::<_, i64>(0),
            )
            .optional()
            .map_err(sql_err)?
            .unwrap_or(0)
            != 0;
        if has_inline {
            return Ok(true);
        }
        let has_row: bool = self
            .conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM pet_data WHERE object_id = ?1)",
                params![item_id],
                |r| r.get::<_, i64>(0),
            )
            .map_err(sql_err)?
            != 0;
        Ok(has_row)
    }

    /// Atomically executes a pet inventory deposit, withdraw, equip toggle, or food
    /// consumption inside ONE `IMMEDIATE` SQLite transaction, enforcing strict
    /// owner verification (`items.characterId == owner_char_id`), capacity/weight
    /// caps, and checked `i32::MAX` stack bounds.
    pub fn transfer_pet_inventory(
        &mut self,
        owner_char_id: i64,
        control_item_id: i64,
        op: PetInventoryTransfer<'_>,
    ) -> io::Result<PetInventoryTransferResult> {
        let world_data = self.world_data.clone();
        let t0 = self.sqlite_write_start();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        flush_pending_chars_in_tx(&tx, &self.pending, &[owner_char_id])?;

        // Foreign-owner guard at the persistence layer: control item must exist and belong to owner.
        let control_owner: Option<i64> = tx
            .query_row(
                "SELECT characterId FROM items WHERE id = ?1 AND amount > 0",
                params![control_item_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(sql_err)?;
        if control_owner != Some(owner_char_id) {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "pet control item not owned by character",
            ));
        }
        let Some(mut pet) = tx_load_pet_data(&tx, control_item_id)? else {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "pet_data row missing for control item",
            ));
        };
        if pet.dead {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "pet inventory unavailable while pet is dead",
            ));
        }

        let moved_self_id;
        let mut equipped_after = false;
        let mut consumed_feed_gain = 0i32;

        match op {
            PetInventoryTransfer::Deposit {
                source_item_id,
                amount,
                stackable,
                item_mass,
                is_restricted,
                max_pet_load,
                max_pet_slots,
            } => {
                if amount <= 0 || amount > i64::from(i32::MAX) {
                    return Err(io::Error::new(io::ErrorKind::InvalidInput, "invalid deposit amount"));
                }
                if is_restricted || source_item_id == control_item_id {
                    return Err(io::Error::new(io::ErrorKind::InvalidInput, "item cannot be deposited into pet"));
                }
                let row: Option<(i64, String, i64, i64, i64, Option<String>)> = tx
                    .query_row(
                        "SELECT selfId, name, amount, enchant, equipped, petData \
                         FROM items WHERE id = ?1 AND characterId = ?2 AND amount > 0",
                        params![source_item_id, owner_char_id],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
                    )
                    .optional()
                    .map_err(sql_err)?;
                let Some((self_id_i64, name, cur_amount, enchant_i64, equipped_i64, pet_data_col)) = row else {
                    return Err(io::Error::new(io::ErrorKind::NotFound, "source item not owned by character"));
                };
                if equipped_i64 != 0 || pet_data_col.is_some() || cur_amount < amount {
                    return Err(io::Error::new(io::ErrorKind::InvalidInput, "source item cannot be transferred"));
                }
                if !stackable && (cur_amount != 1 || amount != 1) {
                    return Err(io::Error::new(io::ErrorKind::InvalidInput, "non-stackable deposit must be 1"));
                }
                let has_pet_row: bool = tx
                    .query_row(
                        "SELECT EXISTS(SELECT 1 FROM pet_data WHERE object_id = ?1)",
                        params![source_item_id],
                        |r| r.get::<_, i64>(0),
                    )
                    .map_err(sql_err)?
                    != 0;
                if has_pet_row {
                    return Err(io::Error::new(io::ErrorKind::InvalidInput, "pet control item cannot be deposited"));
                }
                let cur_pet_load: f64 = pet
                    .inventory
                    .iter()
                    .map(|it| {
                        let m = world_data
                            .as_deref()
                            .and_then(|wd| {
                                wd.item_wire
                                    .get(&it.self_id)
                                    .map(|w| w.mass.max(0.0))
                                    .or_else(|| {
                                        wd.static_world
                                            .get_item(it.self_id)
                                            .map(|t| t.mass.max(0.0))
                                    })
                            })
                            .unwrap_or(0.0);
                        m * (it.amount.max(0) as f64)
                    })
                    .sum();
                let added_load = item_mass.max(0.0) * (amount as f64);
                if max_pet_load.is_finite() && max_pet_load > 0.0 && cur_pet_load + added_load > max_pet_load {
                    return Err(io::Error::new(io::ErrorKind::InvalidInput, "pet weight limit exceeded"));
                }
                let self_id = u32::try_from(self_id_i64)
                    .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid selfId"))?;
                let enchant = if stackable { 0 } else { enchant_i64.clamp(0, i64::from(i16::MAX)) as i16 };
                moved_self_id = self_id;

                if stackable {
                    if let Some(target) = pet.inventory.iter_mut().find(|it| it.self_id == self_id && !it.equipped) {
                        let next_amt = target
                            .amount
                            .checked_add(amount)
                            .filter(|&v| v <= i64::from(i32::MAX))
                            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "pet stack overflow"))?;
                        target.amount = next_amt;
                    } else {
                        if pet.inventory.len() >= max_pet_slots {
                            return Err(io::Error::new(io::ErrorKind::InvalidInput, "pet inventory full"));
                        }
                        tx.execute(
                            "INSERT INTO items (selfId, name, amount, enchant, equipped, slot, characterId) \
                             VALUES (?1, ?2, 0, 0, 0, 0, ?3)",
                            params![self_id_i64, name, owner_char_id],
                        )
                        .map_err(sql_err)?;
                        let reserved_id = tx.last_insert_rowid();
                        tx.execute("DELETE FROM items WHERE id = ?1", params![reserved_id])
                            .map_err(sql_err)?;
                        pet.inventory.push(PetInventoryItemRecord {
                            id: reserved_id,
                            self_id,
                            name,
                            amount,
                            enchant: 0,
                            equipped: false,
                        });
                    }
                } else {
                    if pet.inventory.len() >= max_pet_slots {
                        return Err(io::Error::new(io::ErrorKind::InvalidInput, "pet inventory full"));
                    }
                    tx.execute(
                        "INSERT INTO items (selfId, name, amount, enchant, equipped, slot, characterId) \
                         VALUES (?1, ?2, 0, 0, 0, 0, ?3)",
                        params![self_id_i64, name, owner_char_id],
                    )
                    .map_err(sql_err)?;
                    let reserved_id = tx.last_insert_rowid();
                    tx.execute("DELETE FROM items WHERE id = ?1", params![reserved_id])
                        .map_err(sql_err)?;
                    pet.inventory.push(PetInventoryItemRecord {
                        id: reserved_id,
                        self_id,
                        name,
                        amount: 1,
                        enchant,
                        equipped: false,
                    });
                }

                let _ = tx_consume_item(
                    &tx,
                    world_data.as_deref(),
                    owner_char_id,
                    source_item_id,
                    amount,
                    stackable,
                )?;
            }
            PetInventoryTransfer::Withdraw {
                pet_item_id,
                amount,
                stackable,
                item_mass,
                max_player_load,
            } => {
                if amount <= 0 || amount > i64::from(i32::MAX) {
                    return Err(io::Error::new(io::ErrorKind::InvalidInput, "invalid withdraw amount"));
                }
                let Some(idx) = pet.inventory.iter().position(|it| it.id == pet_item_id) else {
                    return Err(io::Error::new(io::ErrorKind::NotFound, "pet item missing"));
                };
                if pet.inventory[idx].equipped {
                    return Err(io::Error::new(io::ErrorKind::InvalidInput, "unequip pet item first"));
                }
                if pet.inventory[idx].amount < amount {
                    return Err(io::Error::new(io::ErrorKind::InvalidInput, "insufficient pet item amount"));
                }
                if !stackable && amount != 1 {
                    return Err(io::Error::new(io::ErrorKind::InvalidInput, "non-stackable withdraw must be 1"));
                }
                let race: i64 = tx
                    .query_row(
                        "SELECT race FROM characters WHERE id = ?1",
                        params![owner_char_id],
                        |r| r.get(0),
                    )
                    .map_err(sql_err)?;
                let self_id = pet.inventory[idx].self_id;
                let item_name = pet.inventory[idx].name.clone();
                let item_enchant = if stackable { 0 } else { pet.inventory[idx].enchant };
                let max_load = max_player_load.unwrap_or(0.0);
                tx_check_reward_capacity(
                    &tx,
                    world_data.as_deref(),
                    owner_char_id,
                    race as i32,
                    self_id,
                    amount,
                    stackable,
                    item_mass,
                    max_load,
                )?;
                let _ = tx_add_item(
                    &tx,
                    world_data.as_deref(),
                    owner_char_id,
                    AddItemSpec {
                        self_id,
                        name: item_name,
                        amount,
                        enchant: item_enchant,
                        slot: 0,
                        stackable,
                    },
                )?;
                pet.inventory[idx].amount -= amount;
                if pet.inventory[idx].amount <= 0 {
                    pet.inventory.remove(idx);
                }
                moved_self_id = self_id;
            }
            PetInventoryTransfer::ToggleEquip {
                pet_item_id,
                same_slot_self_ids,
            } => {
                let Some(idx) = pet.inventory.iter().position(|it| it.id == pet_item_id) else {
                    return Err(io::Error::new(io::ErrorKind::NotFound, "pet item missing"));
                };
                let next_equipped = !pet.inventory[idx].equipped;
                moved_self_id = pet.inventory[idx].self_id;
                if next_equipped {
                    for it in &mut pet.inventory {
                        if same_slot_self_ids.contains(&it.self_id) {
                            it.equipped = false;
                        }
                    }
                }
                if let Some(target) = pet.inventory.iter_mut().find(|it| it.id == pet_item_id) {
                    target.equipped = next_equipped;
                }
                equipped_after = next_equipped;
            }
            PetInventoryTransfer::ConsumeFood {
                pet_item_id,
                amount,
                feed_gain,
                max_feed,
            } => {
                if amount <= 0 || feed_gain <= 0 {
                    return Err(io::Error::new(io::ErrorKind::InvalidInput, "invalid food consumption"));
                }
                let Some(idx) = pet.inventory.iter().position(|it| it.id == pet_item_id) else {
                    return Err(io::Error::new(io::ErrorKind::NotFound, "pet food missing"));
                };
                if pet.inventory[idx].equipped || pet.inventory[idx].amount < amount {
                    return Err(io::Error::new(io::ErrorKind::InvalidInput, "pet food unavailable"));
                }
                moved_self_id = pet.inventory[idx].self_id;
                pet.inventory[idx].amount -= amount;
                if pet.inventory[idx].amount <= 0 {
                    pet.inventory.remove(idx);
                }
                let next_fed = i64::from(pet.fed.max(0))
                    .saturating_add(i64::from(feed_gain).saturating_mul(amount))
                    .clamp(0, i64::from(max_feed.max(0))) as i32;
                pet.fed = next_fed;
                consumed_feed_gain = feed_gain;
            }
        }

        tx_save_pet_data(&tx, &pet)?;
        tx.commit().map_err(sql_err)?;
        self.pending.remove(&owner_char_id);
        self.finish_sqlite_write(t0);
        Ok(PetInventoryTransferResult {
            pet,
            moved_self_id,
            equipped_after,
            consumed_feed_gain,
        })
    }

    /// Deletes a persistent pet state row keyed by control item `object_id`.
    pub fn delete_pet_data(&mut self, object_id: i64) -> io::Result<()> {
        let t0 = self.sqlite_write_start();
        self.conn
            .execute(
                "DELETE FROM pet_data WHERE object_id = ?1",
                params![object_id],
            )
            .map_err(sql_err)?;
        self.finish_sqlite_write(t0);
        Ok(())
    }

    /// Creates (or reuses) a bot account and character for the native living world.
    #[allow(clippy::too_many_arguments)]
    pub fn create_bot_character(
        &mut self,
        username: &str,
        name: &str,
        race: i32,
        sex: i32,
        class_id: i32,
        level: i32,
        loc: (i32, i32, i32),
        hp: f64,
        max_hp: f64,
        mp: f64,
        max_mp: f64,
    ) -> io::Result<i64> {
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        tx.execute(
            "INSERT OR IGNORE INTO accounts(username, password) VALUES (?1, '')",
            params![username],
        )
        .map_err(sql_err)?;
        tx.execute(
            "INSERT INTO characters(username, name, race, classId, level, hp, maxHp, mp, maxMp, \
             sex, face, hair, hairColor, locX, locY, locZ, newbie) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 0, 0, 0, ?11, ?12, ?13, 0)",
            params![
                username,
                name,
                race,
                class_id,
                level,
                hp,
                max_hp,
                mp,
                max_mp,
                sex,
                loc.0,
                loc.1,
                loc.2
            ],
        )
        .map_err(sql_err)?;
        let id = tx.last_insert_rowid();
        tx.commit().map_err(sql_err)?;
        Ok(id)
    }

    /// Player-only name search (excludes bot accounts in SQL), ordered like JS.
    pub fn search_player_characters(&self, query: &str, limit: usize) -> Vec<(i64, String, i32, i32)> {
        let trimmed = query.trim();
        let escaped = trimmed
            .replace('\\', "\\\\")
            .replace('%', "\\%")
            .replace('_', "\\_");
        let pattern = format!("%{escaped}%");
        let lim = limit.clamp(1, 200) as i64;
        let Ok(mut stmt) = self.conn.prepare_cached(
            "SELECT c.id, c.name, c.level, c.classId FROM characters c \
             WHERE c.username NOT LIKE 'bot\\_%' ESCAPE '\\' \
               AND c.name LIKE ?1 ESCAPE '\\' \
             ORDER BY c.name COLLATE NOCASE, c.id LIMIT ?2",
        ) else {
            return Vec::new();
        };
        let Ok(rows) = stmt.query_map(params![pattern, lim], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        }) else {
            return Vec::new();
        };
        rows.filter_map(Result::ok).collect()
    }

    /// Bot warehouse rows keyed by `characterId` (`warehouse_items`).
    pub fn fetch_character_warehouse_items(&self, character_id: i64) -> io::Result<Vec<ItemRecord>> {
        let mut stmt = self
            .conn
            .prepare_cached(
                "SELECT id, selfId, name, amount, enchant FROM warehouse_items \
                 WHERE characterId = ?1 ORDER BY id",
            )
            .map_err(sql_err)?;
        let rows = stmt
            .query_map(params![character_id], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, i64>(4)?,
                ))
            })
            .map_err(sql_err)?;
        let mut out = Vec::new();
        for row in rows {
            let (id, self_id, name, amount, enchant) = row.map_err(sql_err)?;
            out.push(ItemRecord {
                id,
                self_id: u32::try_from(self_id).unwrap_or(0),
                name,
                amount,
                enchant: enchant as i16,
                equipped: false,
                slot: 0,
                class1: 0,
                class2: 0,
            });
        }
        Ok(out)
    }

    /// `(id, name, classId, race, sex)` for every bot character, ordered by id.
    pub fn bot_character_basics(&self) -> Vec<(i64, String, i32, i32, i32)> {
        let Ok(mut stmt) = self.conn.prepare_cached(
            "SELECT id, name, classId, race, sex FROM characters \
             WHERE username LIKE 'bot\\_%' ESCAPE '\\' ORDER BY id",
        ) else {
            return Vec::new();
        };
        let Ok(rows) = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))) else {
            return Vec::new();
        };
        rows.filter_map(Result::ok).collect()
    }

    /// Returns `true` when a character with `name` exists (case-insensitive).
    pub fn character_name_taken(&self, name: &str) -> bool {
        self.conn
            .query_row(
                "SELECT 1 FROM characters WHERE name = ?1 COLLATE NOCASE",
                params![name],
                |_| Ok(()),
            )
            .is_ok()
    }

    /// Loads all persisted native bot life rows ordered by character id.
    pub fn load_bot_life_states(&self) -> Vec<BotLifeRow> {
        let Ok(mut stmt) = self.conn.prepare_cached(
            "SELECT l.characterId, l.accountName, l.characterName, l.level, l.exp, l.sp, l.adena, \
             l.homeRegion, l.currentRegion, l.spotId, l.activity, l.phase, l.locX, l.locY, l.locZ, \
             l.hp, l.maxHp, l.mp, l.maxMp, l.partyId, l.statsJson, l.updatedAt, \
             COALESCE(c.classId, 0), l.activityStartedAt, l.nextResolveAt, l.lastResolvedAt \
             FROM bot_life_state l \
             LEFT JOIN characters c ON c.id = l.characterId ORDER BY l.characterId",
        ) else {
            return Vec::new();
        };
        let Ok(rows) = stmt.query_map([], |r| {
            Ok(BotLifeRow {
                character_id: r.get(0)?,
                account_name: r.get(1)?,
                character_name: r.get(2)?,
                level: r.get(3)?,
                class_id: r.get(22)?,
                exp: r.get(4)?,
                sp: r.get(5)?,
                adena: r.get(6)?,
                home_region: r.get(7)?,
                current_region: r.get(8)?,
                spot_id: r.get(9)?,
                activity: r.get(10)?,
                phase: r.get(11)?,
                loc_x: r.get(12)?,
                loc_y: r.get(13)?,
                loc_z: r.get(14)?,
                hp: r.get::<_, f64>(15)?,
                max_hp: r.get::<_, f64>(16)?,
                mp: r.get::<_, f64>(17)?,
                max_mp: r.get::<_, f64>(18)?,
                party_id: r.get(19)?,
                stats_json: r.get(20)?,
                activity_started_at: r.get(23)?,
                next_resolve_at: r.get(24)?,
                last_resolved_at: r.get(25)?,
                updated_at: r.get(21)?,
            })
        }) else {
            return Vec::new();
        };
        rows.filter_map(Result::ok).collect()
    }

    /// Upserts a batch of bot life rows in one transaction.
    pub fn upsert_bot_life_states(&mut self, rows: &[BotLifeRow]) -> io::Result<()> {
        if rows.is_empty() {
            return Ok(());
        }
        let t0 = self.sqlite_write_start();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        {
            let mut stmt = tx
                .prepare_cached(
                    "INSERT INTO bot_life_state(characterId, accountName, characterName, level, \
                     exp, sp, adena, homeRegion, currentRegion, spotId, activity, phase, locX, locY, \
                     locZ, hp, maxHp, mp, maxMp, partyId, statsJson, updatedAt, activityStartedAt, \
                     nextResolveAt, lastResolvedAt, simulationRevision) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, \
                     ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24, ?25, 1) \
                     ON CONFLICT(characterId) DO UPDATE SET accountName = excluded.accountName, \
                     characterName = excluded.characterName, level = excluded.level, exp = excluded.exp, \
                     sp = excluded.sp, adena = excluded.adena, homeRegion = excluded.homeRegion, \
                     currentRegion = excluded.currentRegion, spotId = excluded.spotId, \
                     activity = excluded.activity, phase = excluded.phase, locX = excluded.locX, \
                     locY = excluded.locY, locZ = excluded.locZ, hp = excluded.hp, maxHp = excluded.maxHp, \
                     mp = excluded.mp, maxMp = excluded.maxMp, partyId = excluded.partyId, \
                     statsJson = excluded.statsJson, updatedAt = excluded.updatedAt, \
                     activityStartedAt = CASE WHEN bot_life_state.activity = excluded.activity \
                     THEN COALESCE(bot_life_state.activityStartedAt, excluded.activityStartedAt) \
                     ELSE COALESCE(excluded.activityStartedAt, bot_life_state.activityStartedAt) END, \
                     nextResolveAt = COALESCE(excluded.nextResolveAt, bot_life_state.nextResolveAt), \
                     lastResolvedAt = COALESCE(excluded.lastResolvedAt, bot_life_state.lastResolvedAt), \
                     simulationRevision = simulationRevision + 1",
                )
                .map_err(sql_err)?;
            for row in rows {
                stmt.execute(params![
                    row.character_id,
                    row.account_name,
                    row.character_name,
                    row.level,
                    row.exp,
                    row.sp,
                    row.adena,
                    row.home_region,
                    row.current_region,
                    row.spot_id,
                    row.activity,
                    row.phase,
                    row.loc_x,
                    row.loc_y,
                    row.loc_z,
                    row.hp,
                    row.max_hp,
                    row.mp,
                    row.max_mp,
                    row.party_id,
                    row.stats_json,
                    row.updated_at,
                    row.activity_started_at,
                    row.next_resolve_at,
                    row.last_resolved_at,
                ])
                .map_err(sql_err)?;
            }
            // Mirror promoted class ids, live progression, and world coordinates
            // into characters in the same transaction (no bot_life_state schema
            // change). The WHERE guard keeps unchanged rows cheap.
            let mut class_stmt = tx
                .prepare_cached(
                    "UPDATE characters SET classId = ?1, level = ?2, exp = ?3, sp = ?4, \
                     locX = ?5, locY = ?6, locZ = ?7 \
                     WHERE id = ?8 AND (classId <> ?1 OR level <> ?2 OR exp <> ?3 OR sp <> ?4 \
                     OR locX <> ?5 OR locY <> ?6 OR locZ <> ?7)",
                )
                .map_err(sql_err)?;
            for row in rows {
                class_stmt
                    .execute(params![
                        row.class_id,
                        row.level,
                        row.exp,
                        row.sp,
                        row.loc_x,
                        row.loc_y,
                        row.loc_z,
                        row.character_id
                    ])
                    .map_err(sql_err)?;
            }
        }
        tx.commit().map_err(sql_err)?;
        self.finish_sqlite_write(t0);
        Ok(())
    }

    /// Atomically promotes a bot clan from `expected_level` to `next_level` while
    /// updating the leader's `bot_life_state.{sp, adena}` and `characters.sp` in
    /// one `IMMEDIATE` transaction so a crash cannot grant a free clan level-up.
    pub fn level_up_bot_clan_atomic(
        &mut self,
        clan_id: i64,
        expected_level: i32,
        next_level: i32,
        leader_id: i64,
        new_sp: i64,
        new_adena: i64,
    ) -> io::Result<bool> {
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        let updated = tx
            .execute(
                "UPDATE clans SET level = ?1 WHERE id = ?2 AND level = ?3",
                params![next_level, clan_id, expected_level],
            )
            .map_err(sql_err)?;
        if updated == 0 {
            return Ok(false);
        }
        tx.execute(
            "UPDATE bot_life_state SET sp = ?1, adena = ?2 WHERE characterId = ?3",
            params![new_sp, new_adena, leader_id],
        )
        .map_err(sql_err)?;
        tx.execute(
            "UPDATE characters SET sp = ?1 WHERE id = ?2",
            params![new_sp, leader_id],
        )
        .map_err(sql_err)?;
        tx.commit().map_err(sql_err)?;
        Ok(true)
    }

    pub fn create_character(
        &mut self,
        spec: NewCharacterSpec,
    ) -> Result<CharacterRecord, CreateCharError> {
        if !is_valid_character_name(&spec.name) {
            return Err(CreateCharError::InvalidName);
        }
        for v in [
            spec.hp,
            spec.max_hp,
            spec.mp,
            spec.max_mp,
            spec.cp,
            spec.max_cp,
        ] {
            if !v.is_finite() {
                return Err(CreateCharError::Io(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "non-finite character vitals",
                )));
            }
        }
        let policy = self.newbie_policy;
        let t0 = self.sqlite_write_start();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(|e| CreateCharError::Io(sql_err(e)))?;
        let canonical: String = tx
            .query_row(
                "SELECT username FROM accounts WHERE username = ?1 COLLATE NOCASE",
                params![spec.username],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| CreateCharError::Io(sql_err(e)))?
            .ok_or_else(|| {
                CreateCharError::Io(io::Error::new(
                    io::ErrorKind::NotFound,
                    "account does not exist",
                ))
            })?;
        let count: i64 = tx
            .query_row(
                "SELECT COUNT(*) FROM characters WHERE username = ?1 COLLATE NOCASE",
                params![canonical],
                |r| r.get(0),
            )
            .map_err(|e| CreateCharError::Io(sql_err(e)))?;
        if count as usize >= MAX_CHARACTERS_PER_ACCOUNT {
            return Err(CreateCharError::TooManyCharacters);
        }
        let taken: bool = tx
            .query_row(
                "SELECT 1 FROM characters WHERE name = ?1 COLLATE NOCASE",
                params![spec.name],
                |_| Ok(true),
            )
            .optional()
            .map_err(|e| CreateCharError::Io(sql_err(e)))?
            .unwrap_or(false);
        if taken {
            return Err(CreateCharError::NameAlreadyExists);
        }
        let newbie = flag_for_new_character(policy, count);
        let cp_param: Option<f64> = if spec.cp > 0.0 { Some(spec.cp) } else { None };
        tx.execute(
            "INSERT INTO characters(username, name, race, classId, level, hp, maxHp, mp, maxMp, cp, \
             sex, face, hair, hairColor, locX, locY, locZ, newbie) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18)",
            params![
                canonical,
                spec.name,
                spec.race,
                spec.class_id,
                spec.level,
                spec.hp,
                spec.max_hp,
                spec.mp,
                spec.max_mp,
                cp_param,
                spec.sex,
                spec.face,
                spec.hair,
                spec.hair_color,
                spec.loc_x,
                spec.loc_y,
                spec.loc_z,
                newbie
            ],
        )
        .map_err(|e| CreateCharError::Io(sql_err(e)))?;
        let char_id = tx.last_insert_rowid();
        let mut items = Vec::with_capacity(spec.starter_items.len());
        for item in &spec.starter_items {
            tx.execute(
                "INSERT INTO items(selfId, name, amount, enchant, equipped, slot, characterId) \
                 VALUES (?1, ?2, ?3, 0, ?4, ?5, ?6)",
                params![
                    i64::from(item.self_id),
                    item.name,
                    item.amount,
                    i64::from(item.equipped),
                    item.slot,
                    char_id
                ],
            )
            .map_err(|e| CreateCharError::Io(sql_err(e)))?;
            items.push(ItemRecord {
                id: tx.last_insert_rowid(),
                self_id: item.self_id,
                name: item.name.clone(),
                amount: item.amount,
                enchant: 0,
                equipped: item.equipped,
                slot: item.slot,
                class1: item.class1,
                class2: item.class2,
            });
        }
        for skill in &spec.starter_skills {
            tx.execute(
                "INSERT INTO skills (selfId, name, passive, level, characterId) VALUES (?1, ?2, ?3, ?4, ?5) \
                 ON CONFLICT(characterId, selfId) DO UPDATE SET name = excluded.name, passive = excluded.passive, level = excluded.level",
                params![
                    i64::from(skill.self_id),
                    skill.name,
                    i64::from(skill.passive),
                    skill.level,
                    char_id
                ],
            )
            .map_err(|e| CreateCharError::Io(sql_err(e)))?;
        }
        for sc in &spec.starter_shortcuts {
            tx.execute(
                "INSERT INTO shortcuts (id, kind, slot, unknown, characterId) VALUES (?1, ?2, ?3, ?4, ?5) \
                 ON CONFLICT(characterId, slot) DO UPDATE SET id = excluded.id, kind = excluded.kind, unknown = excluded.unknown",
                params![sc.id, sc.kind, sc.slot, sc.unknown, char_id],
            )
            .map_err(|e| CreateCharError::Io(sql_err(e)))?;
        }
        tx.commit().map_err(|e| CreateCharError::Io(sql_err(e)))?;
        self.finish_sqlite_write(t0);
        Ok(CharacterRecord {
            id: char_id,
            username: canonical,
            name: spec.name,
            title: String::new(),
            class_id: spec.class_id,
            race: spec.race,
            sex: spec.sex,
            face: spec.face,
            hair: spec.hair,
            hair_color: spec.hair_color,
            level: spec.level,
            exp: 0,
            sp: 0,
            hp: spec.hp,
            max_hp: spec.max_hp,
            mp: spec.mp,
            max_mp: spec.max_mp,
            cp: spec.cp,
            max_cp: spec.max_cp,
            loc_x: spec.loc_x,
            loc_y: spec.loc_y,
            loc_z: spec.loc_z,
            head: 0,
            pvp: 0,
            pk: 0,
            karma: 0,
            eval_score: 0,
            rec_remain: 0,
            clan_id: 0,
            clan_privileges: 0,
            clan_crest_id: 0,
            clan_large_crest_id: 0,
            clan_ally_id: 0,
            clan_ally_crest_id: 0,
            clan_leader_id: 0,
            clan_join_expiry_time: 0,
            clan_create_expiry_time: 0,
            items,
            passive_skills: spec
                .starter_skills
                .iter()
                .filter(|skill| skill.passive)
                .map(|skill| (skill.self_id, skill.level))
                .collect(),
        })
    }

    /// Deletes the `slot`-th character (by id) of `username` in one transaction.
    ///
    /// Characters that still own rows in the JS trade-meeting tables are refused: the JS
    /// server settles meeting escrow/refunds before deleting, which this store does not
    /// replicate.
    pub fn delete_character(&mut self, username: &str, slot: usize) -> io::Result<bool> {
        let t0 = self.sqlite_write_start();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        let ids: Vec<i64> = {
            let mut stmt = tx
                .prepare_cached(
                    "SELECT id FROM characters WHERE username = ?1 COLLATE NOCASE ORDER BY id",
                )
                .map_err(sql_err)?;
            let rows = stmt
                .query_map(params![username], |r| r.get::<_, i64>(0))
                .map_err(sql_err)?;
            rows.collect::<Result<_, _>>().map_err(sql_err)?
        };
        let Some(&character_id) = ids.get(slot) else {
            return Ok(false);
        };
        let has_board_table: bool = tx
            .query_row(
                "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'board_trade_participants'",
                [],
                |_| Ok(true),
            )
            .optional()
            .map_err(sql_err)?
            .unwrap_or(false);
        if has_board_table {
            let in_board: bool = tx
                .query_row(
                    "SELECT 1 FROM board_trade_participants WHERE characterId = ?1",
                    params![character_id],
                    |_| Ok(true),
                )
                .optional()
                .map_err(sql_err)?
                .unwrap_or(false);
            if in_board {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "character has trade-meeting state that must be settled by the JS server",
                ));
            }
        }
        tx.execute("DELETE FROM characters WHERE id = ?1", params![character_id])
            .map_err(sql_err)?;
        tx.commit().map_err(sql_err)?;
        self.pending.remove(&character_id);
        self.finish_sqlite_write(t0);
        Ok(true)
    }

    fn require_character(&self, character_id: i64) -> io::Result<()> {
        let exists = self.pending.contains_key(&character_id)
            || self
                .conn
                .query_row(
                    "SELECT 1 FROM characters WHERE id = ?1",
                    params![character_id],
                    |_| Ok(()),
                )
                .optional()
                .map_err(sql_err)?
                .is_some();
        if exists {
            Ok(())
        } else {
            Err(io::Error::new(
                io::ErrorKind::NotFound,
                "character not found",
            ))
        }
    }

    /// `wait_durable` flushes immediately (committed to the WAL; `synchronous=NORMAL`
    /// survives a process kill but not a power loss).
    fn after_record(&mut self, wait_durable: bool) -> io::Result<u64> {
        if wait_durable {
            self.flush_hot_wal()
        } else {
            Ok(self.flush_seq)
        }
    }

    pub const MAX_SAVED_LOCATIONS_PER_CHARACTER: i64 = 100;

    /// Atomically updates `characters.classId` and vitals (`hp`, `maxHp`, `mp`, `maxMp`)
    /// inside a single `IMMEDIATE` transaction (`Database.updateCharacterClassId` + vitals).
    pub fn update_class_and_vitals(
        &mut self,
        character_id: i64,
        class_id: i32,
        hp: f64,
        max_hp: f64,
        mp: f64,
        max_mp: f64,
    ) -> io::Result<()> {
        if !hp.is_finite() || !max_hp.is_finite() || !mp.is_finite() || !max_mp.is_finite() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "non-finite vitals value",
            ));
        }
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        flush_pending_chars_in_tx(&tx, &self.pending, &[character_id])?;
        tx_require_character(&tx, character_id)?;
        tx.execute(
            "UPDATE characters SET classId = ?1, hp = ?2, maxHp = ?3, mp = ?4, maxMp = ?5 \
             WHERE id = ?6",
            params![class_id, hp, max_hp, mp, max_mp, character_id],
        )
        .map_err(sql_err)?;
        tx.execute(
            "UPDATE character_subclasses SET classId = ?1, hp = ?2, mp = ?3 \
             WHERE characterId = ?4 AND active != 0",
            params![class_id, hp, mp, character_id],
        )
        .map_err(sql_err)?;
        tx.commit().map_err(sql_err)?;
        self.pending.remove(&character_id);
        Ok(())
    }

    /// Atomically verifies `expected_class_id`, consumes one unequipped copy of
    /// every item in `required_self_ids`, and updates `classId` plus vitals.
    /// Rolls back all item removals if any item is missing or the class changed.
    #[allow(clippy::too_many_arguments)]
    pub fn transfer_class_consuming_items(
        &mut self,
        character_id: i64,
        expected_class_id: i32,
        target_class_id: i32,
        required_self_ids: &[u32],
        hp: f64,
        max_hp: f64,
        mp: f64,
        max_mp: f64,
    ) -> io::Result<Result<(), &'static str>> {
        if !hp.is_finite() || !max_hp.is_finite() || !mp.is_finite() || !max_mp.is_finite() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "non-finite vitals value",
            ));
        }
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        flush_pending_chars_in_tx(&tx, &self.pending, &[character_id])?;
        let db_class: i32 = tx
            .query_row(
                "SELECT classId FROM characters WHERE id = ?1",
                params![character_id],
                |r| r.get(0),
            )
            .map_err(sql_err)?;
        if db_class != expected_class_id {
            return Ok(Err("class_changed"));
        }
        for &self_id in required_self_ids {
            match tx_consume_item_across_stacks(&tx, character_id, self_id, 1) {
                Ok(_) => {}
                Err(e) if e.kind() == io::ErrorKind::InvalidInput => {
                    return Ok(Err("missing_required_item"));
                }
                Err(e) => return Err(e),
            }
        }
        tx.execute(
            "UPDATE characters SET classId = ?1, hp = ?2, maxHp = ?3, mp = ?4, maxMp = ?5 \
             WHERE id = ?6",
            params![target_class_id, hp, max_hp, mp, max_mp, character_id],
        )
        .map_err(sql_err)?;
        tx.execute(
            "UPDATE character_subclasses SET classId = ?1, hp = ?2, mp = ?3 \
             WHERE characterId = ?4 AND active != 0",
            params![target_class_id, hp, mp, character_id],
        )
        .map_err(sql_err)?;
        tx.commit().map_err(sql_err)?;
        self.pending.remove(&character_id);
        Ok(Ok(()))
    }

    pub fn fetch_saved_locations(&self, character_id: i64) -> io::Result<Vec<SavedLocationRecord>> {
        let mut stmt = self
            .conn
            .prepare_cached(
                "SELECT id, characterId, name, locX, locY, locZ, head \
                 FROM character_saved_locations WHERE characterId = ?1 ORDER BY id DESC",
            )
            .map_err(sql_err)?;
        let rows = stmt
            .query_map(params![character_id], |r| {
                Ok(SavedLocationRecord {
                    id: r.get(0)?,
                    character_id: r.get(1)?,
                    name: r.get(2)?,
                    loc_x: r.get(3)?,
                    loc_y: r.get(4)?,
                    loc_z: r.get(5)?,
                    head: r.get(6)?,
                })
            })
            .map_err(sql_err)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(sql_err)?);
        }
        Ok(out)
    }

    pub fn save_location(
        &mut self,
        character_id: i64,
        name: &str,
        loc_x: i32,
        loc_y: i32,
        loc_z: i32,
        head: i32,
    ) -> io::Result<i64> {
        let t0 = self.sqlite_write_start();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        tx_require_character(&tx, character_id)?;
        let count: i64 = tx
            .query_row(
                "SELECT COUNT(*) FROM character_saved_locations WHERE characterId = ?1",
                params![character_id],
                |r| r.get(0),
            )
            .map_err(sql_err)?;
        if count >= Self::MAX_SAVED_LOCATIONS_PER_CHARACTER {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "saved location limit reached (max 100)",
            ));
        }
        tx.execute(
            "INSERT INTO character_saved_locations (characterId, name, locX, locY, locZ, head) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![character_id, name, loc_x, loc_y, loc_z, head],
        )
        .map_err(sql_err)?;
        let row_id = tx.last_insert_rowid();
        tx.commit().map_err(sql_err)?;
        self.finish_sqlite_write(t0);
        Ok(row_id)
    }

    pub fn fetch_saved_location(
        &self,
        character_id: i64,
        id: i64,
    ) -> io::Result<Option<SavedLocationRecord>> {
        self.conn
            .query_row(
                "SELECT id, characterId, name, locX, locY, locZ, head \
                 FROM character_saved_locations WHERE characterId = ?1 AND id = ?2",
                params![character_id, id],
                |r| {
                    Ok(SavedLocationRecord {
                        id: r.get(0)?,
                        character_id: r.get(1)?,
                        name: r.get(2)?,
                        loc_x: r.get(3)?,
                        loc_y: r.get(4)?,
                        loc_z: r.get(5)?,
                        head: r.get(6)?,
                    })
                },
            )
            .optional()
            .map_err(sql_err)
    }

    pub fn delete_saved_location(&mut self, character_id: i64, id: i64) -> io::Result<bool> {
        let t0 = self.sqlite_write_start();
        let affected = self
            .conn
            .execute(
                "DELETE FROM character_saved_locations WHERE characterId = ?1 AND id = ?2",
                params![character_id, id],
            )
            .map_err(sql_err)?;
        self.finish_sqlite_write(t0);
        Ok(affected > 0)
    }

    pub fn record_location(
        &mut self,
        character_id: i64,
        loc_x: i32,
        loc_y: i32,
        loc_z: i32,
        head: i32,
        wait_durable: bool,
    ) -> io::Result<u64> {
        self.require_character(character_id)?;
        self.pending.entry(character_id).or_default().location = Some((loc_x, loc_y, loc_z, head));
        // When `wait_durable` is true, `after_record` calls `flush_hot_wal()`,
        // which records the actual SQLite commit into `sqlite_writes`.
        self.after_record(wait_durable)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn record_vitals(
        &mut self,
        character_id: i64,
        hp: f64,
        max_hp: f64,
        mp: f64,
        max_mp: f64,
        cp: f64,
        wait_durable: bool,
    ) -> io::Result<u64> {
        if !hp.is_finite()
            || !max_hp.is_finite()
            || !mp.is_finite()
            || !max_mp.is_finite()
            || !cp.is_finite()
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "non-finite vitals value",
            ));
        }
        self.require_character(character_id)?;
        self.pending
            .entry(character_id)
            .or_default()
            .vitals = Some((hp, max_hp, mp, max_mp, cp));
        self.after_record(wait_durable)
    }

    pub fn record_experience(
        &mut self,
        character_id: i64,
        level: i32,
        exp: i64,
        sp: i64,
        wait_durable: bool,
    ) -> io::Result<u64> {
        self.require_character(character_id)?;
        self.pending.entry(character_id).or_default().experience = Some((level, exp, sp));
        self.after_record(wait_durable)
    }

    pub fn record_item_amount(
        &mut self,
        character_id: i64,
        item_id: i64,
        amount: i64,
        wait_durable: bool,
    ) -> io::Result<u64> {
        let owned: bool = self
            .conn
            .query_row(
                "SELECT 1 FROM items WHERE id = ?1 AND characterId = ?2",
                params![item_id, character_id],
                |_| Ok(true),
            )
            .optional()
            .map_err(sql_err)?
            .unwrap_or(false);
        if !owned {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "character or item not found",
            ));
        }
        if amount < 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "negative item amount",
            ));
        }
        self.pending
            .entry(character_id)
            .or_default()
            .item_amounts
            .insert(item_id, amount);
        self.after_record(wait_durable)
    }

    fn write_pending_entry(
        tx: &Transaction<'_>,
        id: i64,
        p: &PendingHot,
    ) -> rusqlite::Result<()> {
        if let Some((x, y, z, head)) = p.location {
            tx.execute(
                "UPDATE characters SET locX = ?1, locY = ?2, locZ = ?3, head = ?4 WHERE id = ?5",
                params![x, y, z, head, id],
            )?;
        }
        if let Some((hp, max_hp, mp, max_mp, cp)) = p.vitals {
            tx.execute(
                "UPDATE characters SET hp = ?1, maxHp = ?2, mp = ?3, maxMp = ?4, cp = ?5 WHERE id = ?6",
                params![hp, max_hp, mp, max_mp, cp, id],
            )?;
        }
        if let Some((level, exp, sp)) = p.experience {
            tx.execute(
                "UPDATE characters SET level = ?1, exp = ?2, sp = ?3 WHERE id = ?4",
                params![level, exp, sp, id],
            )?;
        }
        for (item_id, amount) in &p.item_amounts {
            tx.execute(
                "UPDATE items SET amount = ?1 WHERE id = ?2 AND characterId = ?3",
                params![amount, item_id, id],
            )?;
        }
        Ok(())
    }

    fn write_pending(
        tx: &Transaction<'_>,
        pending: &HashMap<i64, PendingHot>,
    ) -> rusqlite::Result<()> {
        for (&id, p) in pending {
            Self::write_pending_entry(tx, id, p)?;
        }
        Ok(())
    }

    /// Writes all coalesced hot updates in one transaction; returns a monotonic flush sequence.
    pub fn flush_hot_wal(&mut self) -> io::Result<u64> {
        if self.pending.is_empty() {
            return Ok(self.flush_seq);
        }
        let t0 = self.sqlite_write_start();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        Self::write_pending(&tx, &self.pending).map_err(sql_err)?;
        tx.commit().map_err(sql_err)?;
        self.pending.clear();
        self.flush_seq += 1;
        self.finish_sqlite_write(t0);
        Ok(self.flush_seq)
    }

    pub fn checkpoint(&mut self) -> io::Result<u64> {
        let seq = self.flush_hot_wal()?;
        let t0 = self.sqlite_write_start();
        self.conn
            .query_row("PRAGMA wal_checkpoint(PASSIVE)", [], |_| Ok(()))
            .map_err(sql_err)?;
        self.finish_sqlite_write(t0);
        Ok(seq)
    }

    pub fn shutdown(&mut self) -> io::Result<()> {
        self.flush_hot_wal()?;
        self.conn
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))
            .map_err(sql_err)?;
        Ok(())
    }

    pub fn account_count(&self) -> usize {
        self.conn
            .query_row("SELECT COUNT(*) FROM accounts", [], |r| r.get::<_, i64>(0))
            .map(|n| n.max(0) as usize)
            .unwrap_or(0)
    }

    pub fn character_count(&self) -> usize {
        self.conn
            .query_row("SELECT COUNT(*) FROM characters", [], |r| {
                r.get::<_, i64>(0)
            })
            .map(|n| n.max(0) as usize)
            .unwrap_or(0)
    }

    pub fn durable_hot_wal_seq(&self) -> u64 {
        self.flush_seq
    }
}

// ---------------------------------------------------------------------------
// ItemOps: transactional item mutations on SQLite `items` with pending sync
// ---------------------------------------------------------------------------

const MAX_NON_STACKABLE_AWARD: i64 = 148;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OlympiadNobleRow {
    pub char_id: i64,
    pub class_id: i64,
    pub char_name: String,
    pub olympiad_points: i64,
    pub competitions_done: i64,
    pub competitions_won: i64,
    pub competitions_lost: i64,
    pub is_noblesse: bool,
    pub hero_cycle: i64,
    pub hero_win_count: i64,
    pub previous_point: i64,
    pub standby_bonus_claimed_cycle: i64,
    pub updated_at: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OlympiadFightRow {
    pub id: i64,
    pub cycle: i64,
    pub fight_type: String,
    pub char_a_id: i64,
    pub char_b_id: i64,
    pub winner_id: Option<i64>,
    pub point_delta: i64,
    pub started_at: i64,
    pub ended_at: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeroRow {
    pub char_id: i64,
    pub class_id: i64,
    pub char_name: String,
    pub cycle: i64,
    pub stand_by: bool,
    pub abilities_active: bool,
    pub weapon_item_id: Option<i64>,
    pub win_count: i64,
    pub updated_at: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OlympiadCycleSettlement {
    pub completed_cycle: i64,
    pub new_cycle: i64,
    pub cleared_hero_ids: Vec<i64>,
    pub impounded_weapon_chars: Vec<i64>,
    pub new_hero_ids: Vec<i64>,
}

fn row_to_olympiad_noble(r: &rusqlite::Row<'_>) -> rusqlite::Result<OlympiadNobleRow> {
    Ok(OlympiadNobleRow {
        char_id: r.get(0)?,
        class_id: r.get(1)?,
        char_name: r.get(2)?,
        olympiad_points: r.get(3)?,
        competitions_done: r.get(4)?,
        competitions_won: r.get(5)?,
        competitions_lost: r.get(6)?,
        is_noblesse: r.get::<_, i64>(7)? != 0,
        hero_cycle: r.get(8)?,
        hero_win_count: r.get(9)?,
        previous_point: r.get(10)?,
        standby_bonus_claimed_cycle: r.get(11)?,
        updated_at: r.get(12)?,
    })
}

fn row_to_olympiad_fight(r: &rusqlite::Row<'_>) -> rusqlite::Result<OlympiadFightRow> {
    Ok(OlympiadFightRow {
        id: r.get(0)?,
        cycle: r.get(1)?,
        fight_type: r.get(2)?,
        char_a_id: r.get(3)?,
        char_b_id: r.get(4)?,
        winner_id: r.get(5)?,
        point_delta: r.get(6)?,
        started_at: r.get(7)?,
        ended_at: r.get(8)?,
    })
}

fn row_to_hero(r: &rusqlite::Row<'_>) -> rusqlite::Result<HeroRow> {
    Ok(HeroRow {
        char_id: r.get(0)?,
        class_id: r.get(1)?,
        char_name: r.get(2)?,
        cycle: r.get(3)?,
        stand_by: r.get::<_, i64>(4)? != 0,
        abilities_active: r.get::<_, i64>(5)? != 0,
        weapon_item_id: r.get(6)?,
        win_count: r.get(7)?,
        updated_at: r.get(8)?,
    })
}

fn tx_character_load(
    tx: &Transaction<'_>,
    world_data: Option<&LoadedWorldData>,
    character_id: i64,
) -> io::Result<f64> {
    let mut stmt = tx
        .prepare("SELECT selfId, amount FROM items WHERE characterId = ?1 AND amount > 0")
        .map_err(sql_err)?;
    let rows = stmt
        .query_map(params![character_id], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))
        })
        .map_err(sql_err)?;
    let mut load = 0.0f64;
    for row in rows {
        let (sid, amount) = row.map_err(sql_err)?;
        if let (Ok(uid), Some(wd)) = (u32::try_from(sid), world_data) {
            if let Some(wire) = wd.item_wire.get(&uid) {
                if wire.mass.is_finite() && wire.mass > 0.0 {
                    load += wire.mass * (amount as f64);
                }
            }
        }
    }
    Ok(load)
}

/// Verifies that crediting `qty` units of stackable `self_id` (splitting at
/// `i32::MAX` per row) fits within `max_slots` (when `max_slots > 0`).
fn tx_check_stackable_slots(
    tx: &Transaction<'_>,
    character_id: i64,
    self_id: u32,
    qty: i64,
    max_slots: usize,
) -> io::Result<()> {
    if max_slots == 0 || qty <= 0 {
        return Ok(());
    }
    let max_stack = i64::from(i32::MAX);
    let mut stmt = tx
        .prepare(
            "SELECT selfId, enchant, petData, amount FROM items \
             WHERE characterId = ?1 AND amount > 0",
        )
        .map_err(sql_err)?;
    let rows = stmt
        .query_map(params![character_id], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, Option<String>>(2)?,
                r.get::<_, i64>(3)?,
            ))
        })
        .map_err(sql_err)?;
    let mut used_slots = 0usize;
    let mut free_cap: i128 = 0;
    for row in rows {
        let (sid, enchant, pet, amount) = row.map_err(sql_err)?;
        used_slots += 1;
        if sid == i64::from(self_id) && enchant == 0 && pet.is_none() {
            free_cap += i128::from((max_stack - amount).max(0));
        }
    }
    let overflow = (i128::from(qty) - free_cap).max(0);
    let extra_slots = if overflow == 0 {
        0usize
    } else {
        let step = i128::from(max_stack);
        usize::try_from((overflow + step - 1) / step).unwrap_or(usize::MAX)
    };
    if used_slots.saturating_add(extra_slots) > max_slots {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "inventory is full",
        ));
    }
    Ok(())
}

/// Credits `total_amount` of a stackable item in `i32::MAX`-safe chunks without
/// overflowing any existing stack row.
fn tx_add_stackable_i32_safe(
    tx: &Transaction<'_>,
    world_data: Option<&LoadedWorldData>,
    character_id: i64,
    self_id: u32,
    name: &str,
    mut total_amount: i64,
) -> io::Result<()> {
    if total_amount <= 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "stackable credit amount must be positive",
        ));
    }
    let max_stack = i64::from(i32::MAX);
    let existing_rows: Vec<(i64, i64)> = {
        let mut stmt = tx
            .prepare(
                "SELECT id, amount FROM items \
                 WHERE characterId = ?1 AND selfId = ?2 AND enchant = 0 AND petData IS NULL AND amount > 0 \
                 ORDER BY id ASC",
            )
            .map_err(sql_err)?;
        let rows = stmt
            .query_map(params![character_id, i64::from(self_id)], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .map_err(sql_err)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(sql_err)?
    };
    for (row_id, row_amount) in existing_rows {
        if total_amount == 0 {
            break;
        }
        let room = (max_stack - row_amount).max(0);
        let add_here = total_amount.min(room);
        if add_here > 0 {
            tx.execute(
                "UPDATE items SET amount = ?1 WHERE id = ?2 AND characterId = ?3",
                params![row_amount + add_here, row_id, character_id],
            )
            .map_err(sql_err)?;
            total_amount -= add_here;
        }
    }
    let item_name = if name.is_empty() {
        world_data
            .and_then(|wd| wd.item_wire.get(&self_id))
            .map(|w| w.name.clone())
            .unwrap_or_default()
    } else {
        name.to_string()
    };
    while total_amount > 0 {
        let chunk = total_amount.min(max_stack);
        tx.execute(
            "INSERT INTO items (selfId, name, amount, enchant, equipped, slot, characterId) \
             VALUES (?1, ?2, ?3, 0, 0, 0, ?4)",
            params![i64::from(self_id), item_name, chunk, character_id],
        )
        .map_err(sql_err)?;
        total_amount -= chunk;
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AddItemSpec {
    pub self_id: u32,
    pub name: String,
    pub amount: i64,
    pub enchant: i16,
    pub slot: i32,
    pub stackable: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConsumeItemOutcome {
    Updated(ItemRecord),
    Deleted {
        id: i64,
        self_id: u32,
        was_equipped: bool,
        slot: i32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EquipStateChange {
    pub item_id: i64,
    pub equipped: bool,
    pub slot: i32,
}

pub const MAX_WAREHOUSE_LINES: usize = 100;
pub const WAREHOUSE_DEPOSIT_FEE_PER_SLOT: i64 =
    l2_economy_verified::WAREHOUSE_DEPOSIT_FEE_PER_SLOT as i64;
/// C4 Iron Gate Guild Freight delivery fee per deposited item slot (1000 Adena).
pub const FREIGHT_DEPOSIT_FEE_PER_SLOT: i64 = 1000;
/// C4 dedicated Freight capacity (`MaximumFreightSlots = 20`).
pub const MAX_FREIGHT_SLOTS: usize = 20;

/// Destination for [`WorldStore::change_item_owner`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ItemOwnerTarget {
    /// Transfer into another character's inventory (`items` table).
    CharacterBag(i64),
    /// Player account warehouse (`account_warehouse_items`, keyed by `accountName`,
    /// stackable merge on `(accountName, selfId, enchant)`).
    AccountWarehouse(String),
    /// Bot private warehouse (`warehouse_items`, keyed by `characterId`).
    CharacterWarehouse(i64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WarehouseLineSpec {
    pub item_id: i64,
    pub self_id: u32,
    pub amount: i64,
    pub stackable: bool,
}

#[derive(Debug)]
pub enum WarehouseError {
    NotEnoughAdena,
    WarehouseFull,
    InventoryFull,
    WeightLimit,
    StackOverflow,
    InvalidTransfer,
    OwnerChanged,
    Io(io::Error),
}

impl PartialEq for WarehouseError {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::NotEnoughAdena, Self::NotEnoughAdena)
            | (Self::WarehouseFull, Self::WarehouseFull)
            | (Self::InventoryFull, Self::InventoryFull)
            | (Self::WeightLimit, Self::WeightLimit)
            | (Self::StackOverflow, Self::StackOverflow)
            | (Self::InvalidTransfer, Self::InvalidTransfer)
            | (Self::OwnerChanged, Self::OwnerChanged) => true,
            (Self::Io(a), Self::Io(b)) => a.kind() == b.kind(),
            _ => false,
        }
    }
}

impl fmt::Display for WarehouseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotEnoughAdena => write!(f, "not enough adena for warehouse deposit fee"),
            Self::WarehouseFull => write!(f, "personal warehouse is full"),
            Self::InventoryFull => write!(f, "warehouse_inventory_full"),
            Self::WeightLimit => write!(f, "warehouse_weight_limit"),
            Self::StackOverflow => write!(f, "warehouse amount overflow"),
            Self::InvalidTransfer => write!(f, "invalid player warehouse transfer"),
            Self::OwnerChanged => write!(f, "player warehouse owner changed"),
            Self::Io(err) => write!(f, "warehouse persistence error: {err}"),
        }
    }
}

impl std::error::Error for WarehouseError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(err) => Some(err),
            _ => None,
        }
    }
}

impl From<io::Error> for WarehouseError {
    fn from(err: io::Error) -> Self {
        Self::Io(err)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChangeOwnerOutcome {
    MovedRow(ItemRecord),
    TransferredStack {
        source_remaining: Option<ItemRecord>,
        dest_item: ItemRecord,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CharacterQuestRecord {
    pub quest_id: i32,
    pub state: String,
    pub variables: BTreeMap<String, String>,
}

/// One row of `character_death_experience` (schema-compatible with the JS
/// server). `pending_restoration` is true while a resurrection/restart has not
/// yet resolved the death entitlement.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeathExperienceRecord {
    pub character_id: i64,
    pub death_sequence: i32,
    pub exp_before_death: i64,
    pub exp_lost: i64,
    pub exp_after_death: i64,
    pub death_context: String,
    pub penalty_applied_at: i64,
    pub pending_restoration: bool,
    pub resolved_at: Option<i64>,
    pub resolution_reason: String,
}

/// Input to `WorldStore::apply_death_experience` (the committed death state).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeathExperienceApplySpec {
    pub character_id: i64,
    pub level: i32,
    pub exp_before_death: i64,
    pub exp_lost: i64,
    pub exp_after_death: i64,
    pub death_context: String,
    pub penalty_applied_at: i64,
    pub sp: Option<i64>,
    pub karma: Option<i32>,
}

/// Result of `WorldStore::apply_death_experience`. `duplicate` is true when an
/// existing pending death already recorded exactly the current EXP (a retried
/// death must not apply the loss twice).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeathExperienceApplyOutcome {
    pub record: DeathExperienceRecord,
    pub duplicate: bool,
}

/// Result of `WorldStore::restore_character_death_experience`.
#[derive(Clone, Debug, PartialEq)]
pub struct DeathExperienceRestoreOutcome {
    pub record: DeathExperienceRecord,
    pub restore_percent: f64,
    pub restored_exp: i64,
    pub total_exp: i64,
    pub level: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuestStepCommitOutcome {
    pub state: String,
    pub variables: BTreeMap<String, String>,
    pub items_changed: bool,
    /// Character level before the step's EXP award (for level-up detection).
    pub level_before: i32,
    pub level: i32,
    pub total_exp: i64,
    pub total_sp: i64,
    pub granted_exp: i64,
    pub granted_sp: i64,
    pub exp_sp_changed: bool,
}

fn parse_quest_vars_json(raw: Option<&str>) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let Some(text) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return out;
    };
    let Ok(crate::json::JsonValue::Object(map)) = crate::json::parse_json(text) else {
        return out;
    };
    for (k, v) in map {
        let s = match v {
            crate::json::JsonValue::String(val) => val,
            crate::json::JsonValue::Number(n) if n.is_finite() => {
                if n.fract() == 0.0 {
                    format!("{}", n as i64)
                } else {
                    n.to_string()
                }
            }
            crate::json::JsonValue::Bool(b) => b.to_string(),
            _ => continue,
        };
        out.insert(k, s);
    }
    out
}

fn encode_quest_vars_json(vars: &BTreeMap<String, String>) -> String {
    let mut out = String::from("{");
    for (idx, (k, v)) in vars.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        write_json_escaped(k, &mut out);
        out.push(':');
        write_json_escaped(v, &mut out);
    }
    out.push('}');
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SellLineSpec {
    pub object_id: i64,
    pub self_id: u32,
    pub amount: i64,
    pub expected_amount: i64,
    pub unit_price: i64,
}

/// Persisted line item belonging to an active `afk_trade_shops` row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AfkTradeLineRow {
    pub id: i64,
    pub shop_id: i64,
    pub source_object_id: Option<i64>,
    pub self_id: u32,
    pub name: String,
    pub count: i64,
    pub initial_count: i64,
    pub price: i64,
    pub enchant: i32,
    pub slot: i32,
    pub stackable: bool,
}

/// Active physical `afk_trade_shops` row joined with its owning account name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AfkTradeShopRow {
    pub id: i64,
    pub owner_id: i64,
    pub owner_account: String,
    pub store_type: u8,
    pub status: String,
    pub title: String,
    pub town: Option<String>,
    pub loc_x: i32,
    pub loc_y: i32,
    pub loc_z: i32,
    pub head: i32,
    pub package_sale: bool,
    pub escrow_adena: i64,
    pub revision: u64,
    pub kind: String,
    pub lines: Vec<AfkTradeLineRow>,
    pub corrupt: bool,
}

/// One line to insert when opening a bot-owned `afk_trade_shops` row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewAfkTradeLineSpec {
    pub self_id: u32,
    pub name: String,
    pub count: i64,
    pub price: i64,
    pub enchant: i32,
    pub slot: i32,
    pub stackable: bool,
}

/// Specification for atomically opening a bot-owned `afk_trade_shops` row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewAfkTradeShopSpec {
    pub owner_id: i64,
    pub store_type: u8,
    pub title: String,
    pub town: String,
    pub loc_x: i32,
    pub loc_y: i32,
    pub loc_z: i32,
    pub head: i32,
    pub package_sale: bool,
    pub escrow_adena: i64,
    /// Optional authoritative in-memory Adena snapshot written into `bot_life_state`
    /// inside the same `IMMEDIATE` transaction before refunding prior escrow / debiting
    /// new escrow so recent unsaved wallet updates are not lost across the persist window.
    pub owner_adena_snapshot: Option<i64>,
    pub lines: Vec<NewAfkTradeLineSpec>,
}

/// Result returned by [`WorldStore::open_bot_afk_trade_shop`].
#[derive(Clone, Debug)]
pub struct OpenedBotAfkShop {
    pub shop: AfkTradeShopRow,
    pub refunded_prior_escrow: i64,
    pub owner_adena: i64,
}

/// Input parameters for [`WorldStore::settle_cold_bot_afk_sell_line`].
#[derive(Clone, Copy, Debug)]
pub struct ColdAfkSellSettlement {
    pub shop_id: i64,
    pub owner_id: i64,
    pub buyer_id: i64,
    pub line_id: i64,
    pub new_count: i64,
    pub adena: i64,
    pub expected_revision: u64,
    pub buyer_adena_snapshot: Option<i64>,
    pub seller_adena_snapshot: Option<i64>,
    pub now_ms: i64,
}

/// One planned relocation for a bot-owned `afk_trade_shops` row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AfkShopPlacement {
    pub id: i64,
    pub owner_id: i64,
    pub expected_revision: u64,
    pub loc_x: i32,
    pub loc_y: i32,
    pub loc_z: i32,
}

/// Persisted castle residence finance fields (castle_sieges.state.residence).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CastleFinanceRow {
    pub castle_id: i64,
    pub tax_percent: i64,
    pub treasury: i64,
}

/// A castle finance update applied atomically with a taxed NPC purchase.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CastleFinanceUpdate {
    pub castle_id: i64,
    pub tax_percent: i64,
    pub treasury: i64,
}

/// One minute-bucketed castle tax income credit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CastleTaxIncomeEntry {
    pub castle_id: i64,
    pub amount: i64,
    pub minute: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ManorProductionRow {
    pub castle_id: i64,
    pub seed_id: i32,
    pub can_produce: i64,
    pub start_produce: i64,
    pub seed_price: i64,
    pub period: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ManorProcureRow {
    pub castle_id: i64,
    pub crop_id: i32,
    pub can_buy: i64,
    pub start_buy: i64,
    pub price: i64,
    pub reward_type: i64,
    pub period: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ManorStateRow {
    pub castle_id: i64,
    pub next_turnover_ms: i64,
    pub last_turnover_ms: i64,
    pub approved: bool,
    pub reserved_budget: i64,
    pub spent_budget: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ManorBuySeedOutcome {
    pub items: Vec<ItemRecord>,
    pub treasury_after: i64,
    pub remaining_qty: i64,
    pub cost: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManorSellCropOutcome {
    pub reward_item_id: u32,
    pub reward_amount: i64,
    pub treasury_after: i64,
    pub commission: i64,
    pub cost: i64,
    pub remaining_qty: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManorTurnoverOutcome {
    pub ran: bool,
    pub treasury_after: i64,
    pub refund: i64,
    pub transferred_crops: Vec<(i32, i64)>,
    pub next_turnover_ms: i64,
}

pub const MANOR_TURNOVER_BOUNDARY_MS: i64 = 72_360_000;

/// Next `20:06 UTC` manor turnover timestamp relative to `now_ms`.
pub fn next_manor_turnover_ms(now_ms: i64) -> i64 {
    let day_ms = l2_siege_core::manor::MANOR_DAY_MS;
    let tod = now_ms.rem_euclid(day_ms);
    let day_start = now_ms.saturating_sub(tod);
    let (_, next_offset) =
        l2_siege_core::manor::evaluate_manor_turnover(now_ms, day_ms, MANOR_TURNOVER_BOUNDARY_MS);
    day_start
        .saturating_add(MANOR_TURNOVER_BOUNDARY_MS)
        .saturating_add(next_offset)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PrivateStoreBuyLineSpec {
    pub object_id: i64,
    pub self_id: u32,
    pub amount: i64,
    pub price: i64,
    pub expected_enchant: i16,
    pub stackable: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrivateStoreSoldLine {
    pub object_id: i64,
    pub self_id: u32,
    pub amount: i64,
    pub total_adena: i64,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrivateStoreBuyOutcome {
    pub total_adena: i64,
    pub lines: Vec<PrivateStoreSoldLine>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EnchantPersistAction {
    SetEnchant(i16),
    BreakToCrystals {
        crystal_self_id: u32,
        crystal_name: String,
        crystal_amount: i64,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EnchantPersistOutcome {
    pub scroll: ConsumeItemOutcome,
    pub target_equipped: bool,
    pub target_enchant: Option<i16>,
    pub crystals: Option<ItemRecord>,
}

fn tx_total_adena(tx: &Connection, character_id: i64) -> io::Result<i64> {
    let mut stmt = tx
        .prepare("SELECT amount FROM items WHERE characterId = ?1 AND selfId = 57 AND amount > 0")
        .map_err(sql_err)?;
    let rows = stmt
        .query_map(params![character_id], |r| r.get::<_, i64>(0))
        .map_err(sql_err)?;
    let mut total: i64 = 0;
    for row in rows {
        total = total.saturating_add(row.map_err(sql_err)?);
    }
    Ok(total)
}

fn tx_credit_adena(
    tx: &Transaction<'_>,
    _world_data: Option<&LoadedWorldData>,
    character_id: i64,
    amount: i64,
) -> io::Result<()> {
    if amount <= 0 {
        return Ok(());
    }
    const MAX_STACK_I64: i64 = i32::MAX as i64;
    let mut remaining = amount;
    // Fill existing unequipped non-pet Adena stacks up to i32::MAX first.
    let existing: Vec<(i64, i64)> = {
        let mut stmt = tx
            .prepare(
                "SELECT id, amount FROM items \
                 WHERE characterId = ?1 AND selfId = 57 AND equipped = 0 AND petData IS NULL \
                 ORDER BY id",
            )
            .map_err(sql_err)?;
        let rows = stmt
            .query_map(params![character_id], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(sql_err)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(sql_err)?);
        }
        out
    };
    for (row_id, row_amount) in existing {
        if remaining <= 0 {
            break;
        }
        let headroom = MAX_STACK_I64.saturating_sub(row_amount.max(0));
        if headroom <= 0 {
            continue;
        }
        let add = remaining.min(headroom);
        let next = row_amount.saturating_add(add);
        tx.execute(
            "UPDATE items SET amount = ?1 WHERE id = ?2 AND characterId = ?3",
            params![next, row_id, character_id],
        )
        .map_err(sql_err)?;
        remaining = remaining.saturating_sub(add);
    }
    // Insert fresh stack row(s) of at most i32::MAX for any remainder.
    while remaining > 0 {
        let chunk = remaining.min(MAX_STACK_I64);
        tx.execute(
            "INSERT INTO items (selfId, name, amount, enchant, equipped, slot, characterId) \
             VALUES (57, 'Adena', ?1, 0, 0, 0, ?2)",
            params![chunk, character_id],
        )
        .map_err(sql_err)?;
        remaining = remaining.saturating_sub(chunk);
    }
    Ok(())
}

fn tx_clan_leader_id(tx: &Connection, clan_id: i64) -> io::Result<Option<i64>> {
    tx.query_row(
        "SELECT leaderId FROM clans WHERE id = ?1",
        params![clan_id],
        |r| r.get(0),
    )
    .optional()
    .map_err(sql_err)
}

fn tx_clan_hall_bids(tx: &Connection, hall_id: i64) -> io::Result<Vec<ClanHallBidRow>> {
    let mut stmt = tx
        .prepare(
            "SELECT hallId, clanId, amount, placedAt FROM clan_hall_bids \
             WHERE hallId = ?1 ORDER BY amount DESC, placedAt ASC, clanId ASC",
        )
        .map_err(sql_err)?;
    let rows = stmt
        .query_map(params![hall_id], |r| {
            Ok(ClanHallBidRow {
                hall_id: r.get(0)?,
                clan_id: r.get(1)?,
                amount: r.get(2)?,
                placed_at: r.get(3)?,
            })
        })
        .map_err(sql_err)?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r.map_err(sql_err)?);
    }
    Ok(out)
}

/// Summary returned by `WorldStore::finalize_expired_dissolving_clans`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FinalizedClanDissolve {
    pub clan_id: i64,
    pub member_ids: Vec<i64>,
    pub detached_ally_clan_ids: Vec<i64>,
}

fn tx_finalize_clan_dissolve(
    tx: &Transaction<'_>,
    pending: &HashMap<i64, PendingHot>,
    world_data: Option<&LoadedWorldData>,
    clan_id: i64,
    now_ms: i64,
    reset_create_expiry: bool,
) -> io::Result<(Vec<i64>, Vec<i64>, Vec<i64>)> {
    let mut touched_chars = Vec::new();
    // Defensively refund and clear any residual clan-hall bids before deleting
    // the clan row so bid Adena can never be destroyed or orphaned.
    let residual_bid_total: i64 = tx
        .query_row(
            "SELECT COALESCE(SUM(amount), 0) FROM clan_hall_bids WHERE clanId = ?1 AND amount > 0",
            params![clan_id],
            |r| r.get(0),
        )
        .map_err(sql_err)?;
    if residual_bid_total > 0 {
        if let Some(leader_id) = tx_clan_leader_id(tx, clan_id)? {
            flush_pending_chars_in_tx(tx, pending, &[leader_id])?;
            tx_credit_adena(tx, world_data, leader_id, residual_bid_total)?;
            touched_chars.push(leader_id);
        }
    }
    tx.execute(
        "DELETE FROM clan_hall_bids WHERE clanId = ?1",
        params![clan_id],
    )
    .map_err(sql_err)?;
    // Defensively release any owned clan halls back to unowned open auction so
    // no hall ever points at a deleted clan ID.
    let auction_end_sec = (now_ms / 1000).saturating_add(7 * 86_400);
    tx.execute(
        "UPDATE clan_halls SET ownerClanId = 0, state = 1, auctionEndAt = ?2, \
         deposit = 0, costFail = 0, hpLevel = 0, mpLevel = 0, expLevel = 0, \
         supportLevel = 0, teleportLevel = 0, itemLevel = 0, nextRentRetryAt = 0 \
         WHERE ownerClanId = ?1",
        params![clan_id, auction_end_sec],
    )
    .map_err(sql_err)?;
    let mut stmt = tx
        .prepare("SELECT id FROM characters WHERE clanId = ?1 ORDER BY id")
        .map_err(sql_err)?;
    let member_ids: Vec<i64> = stmt
        .query_map(params![clan_id], |r| r.get(0))
        .map_err(sql_err)?
        .filter_map(Result::ok)
        .collect();
    drop(stmt);
    if reset_create_expiry {
        tx.execute(
            "UPDATE characters SET clanId = 0, clanPrivileges = 0, title = '', \
             clanJoinExpiryTime = 0, clanCreateExpiryTime = 0 WHERE clanId = ?1",
            params![clan_id],
        )
        .map_err(sql_err)?;
    } else {
        tx.execute(
            "UPDATE characters SET clanId = 0, clanPrivileges = 0, title = '', \
             clanJoinExpiryTime = 0 WHERE clanId = ?1",
            params![clan_id],
        )
        .map_err(sql_err)?;
    }
    tx.execute(
        "DELETE FROM clan_wars WHERE attackerClanId = ?1 OR defenderClanId = ?1",
        params![clan_id],
    )
    .map_err(sql_err)?;
    // If this clan leads an alliance, dissolve the alliance atomically so no
    // member clans remain attached to a deleted leader clan.
    let led_alliances: Vec<i64> = {
        let mut stmt = tx
            .prepare("SELECT id FROM alliances WHERE leaderClanId = ?1")
            .map_err(sql_err)?;
        let rows = stmt
            .query_map(params![clan_id], |r| r.get::<_, i64>(0))
            .map_err(sql_err)?;
        rows.filter_map(Result::ok).collect()
    };
    let mut detached_ally_clan_ids = Vec::new();
    for ally_id in led_alliances {
        let sibling_ids: Vec<i64> = {
            let mut stmt = tx
                .prepare("SELECT id FROM clans WHERE allyId = ?1 AND id != ?2 ORDER BY id")
                .map_err(sql_err)?;
            let rows = stmt
                .query_map(params![ally_id, clan_id], |r| r.get::<_, i64>(0))
                .map_err(sql_err)?;
            rows.filter_map(Result::ok).collect()
        };
        detached_ally_clan_ids.extend(sibling_ids);
        let crest_id: Option<i32> = tx
            .query_row(
                "SELECT crestId FROM alliances WHERE id = ?1",
                params![ally_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(sql_err)?;
        if let Some(cid) = crest_id.filter(|&c| c != 0) {
            tx.execute(
                "DELETE FROM clan_crests WHERE id = ?1 AND kind = 'ally'",
                params![cid],
            )
            .map_err(sql_err)?;
        }
        tx.execute(
            "UPDATE clans SET allyId = 0, allyName = '', allyCrestId = 0 WHERE allyId = ?1",
            params![ally_id],
        )
        .map_err(sql_err)?;
        tx.execute("DELETE FROM alliances WHERE id = ?1", params![ally_id])
            .map_err(sql_err)?;
    }
    if let Some(leader_id) = tx_clan_leader_id(tx, clan_id)? {
        for &skill_id in &[
            l2_siege_core::rules::SEAL,
            l2_siege_core::rules::HEADQUARTERS,
        ] {
            tx.execute(
                "DELETE FROM skills WHERE characterId = ?1 AND selfId = ?2",
                params![leader_id, i64::from(skill_id)],
            )
            .map_err(sql_err)?;
            tx.execute(
                "DELETE FROM character_subclass_skills WHERE characterId = ?1 AND selfId = ?2",
                params![leader_id, i64::from(skill_id)],
            )
            .map_err(sql_err)?;
        }
    }
    tx.execute("DELETE FROM clans WHERE id = ?1", params![clan_id])
        .map_err(sql_err)?;
    Ok((member_ids, detached_ally_clan_ids, touched_chars))
}

fn tx_upsert_clan_hall(conn: &Connection, row: &ClanHallRow) -> io::Result<()> {
    conn.execute(
        "INSERT INTO clan_halls (
            hallId, ownerClanId, state, auctionEndAt, minimumBid, deposit, rentDueAt,
            costFail, autoSellFlag, autoSellAt, lastCancelAt, round, doorOpen,
            hpLevel, mpLevel, expLevel, supportLevel, teleportLevel, itemLevel, serviceDueAt, nextRentRetryAt
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21)
        ON CONFLICT(hallId) DO UPDATE SET
            ownerClanId = excluded.ownerClanId,
            state = excluded.state,
            auctionEndAt = excluded.auctionEndAt,
            minimumBid = excluded.minimumBid,
            deposit = excluded.deposit,
            rentDueAt = excluded.rentDueAt,
            costFail = excluded.costFail,
            autoSellFlag = excluded.autoSellFlag,
            autoSellAt = excluded.autoSellAt,
            lastCancelAt = excluded.lastCancelAt,
            round = excluded.round,
            doorOpen = excluded.doorOpen,
            hpLevel = excluded.hpLevel,
            mpLevel = excluded.mpLevel,
            expLevel = excluded.expLevel,
            supportLevel = excluded.supportLevel,
            teleportLevel = excluded.teleportLevel,
            itemLevel = excluded.itemLevel,
            serviceDueAt = excluded.serviceDueAt,
            nextRentRetryAt = excluded.nextRentRetryAt",
        params![
            row.hall_id,
            row.owner_clan_id,
            row.state,
            row.auction_end_at,
            row.minimum_bid,
            row.deposit,
            row.rent_due_at,
            row.cost_fail,
            i64::from(row.auto_sell_flag),
            row.auto_sell_at,
            row.last_cancel_at,
            row.round,
            i64::from(row.door_open),
            row.hp_level,
            row.mp_level,
            row.exp_level,
            row.support_level,
            row.teleport_level,
            row.item_level,
            row.service_due_at,
            row.next_rent_retry_at,
        ],
    )
    .map_err(sql_err)?;
    Ok(())
}

fn tx_add_item(
    tx: &Transaction<'_>,
    world_data: Option<&LoadedWorldData>,
    character_id: i64,
    spec: AddItemSpec,
) -> io::Result<Vec<ItemRecord>> {
    if spec.amount <= 0 || spec.amount > i64::from(i32::MAX) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "item amount must be in 1..=i32::MAX",
        ));
    }
    if spec.enchant < 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "negative item enchant",
        ));
    }
    if !spec.stackable && spec.amount > MAX_NON_STACKABLE_AWARD {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "non-stackable item award exceeds inventory capacity",
        ));
    }

    let item_name = if spec.name.is_empty() {
        world_data
            .and_then(|wd| wd.item_wire.get(&spec.self_id))
            .map(|w| w.name.clone())
            .unwrap_or_default()
    } else {
        spec.name
    };
    let enchant = if spec.stackable { 0 } else { spec.enchant };

    let mut created = Vec::new();
    if spec.stackable {
        let existing: Option<(i64, String, i64, i64)> = tx
            .query_row(
                "SELECT id, name, amount, slot FROM items \
                 WHERE characterId = ?1 AND selfId = ?2 AND enchant = 0 AND petData IS NULL AND amount > 0 \
                 ORDER BY id LIMIT 1",
                params![character_id, i64::from(spec.self_id)],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()
            .map_err(sql_err)?;

        if let Some((row_id, row_name, row_amount, row_slot)) = existing {
            let total = row_amount
                .checked_add(spec.amount)
                .filter(|&v| v <= i64::from(i32::MAX))
                .ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "item stack exceeds Int32 limit",
                    )
                })?;
            tx.execute(
                "UPDATE items SET amount = ?1 WHERE id = ?2 AND characterId = ?3",
                params![total, row_id, character_id],
            )
            .map_err(sql_err)?;
            created.push(WorldStore::build_item_record_with(
                world_data,
                row_id,
                spec.self_id,
                row_name,
                total,
                0,
                false,
                row_slot,
            ));
        } else {
            tx.execute(
                "INSERT INTO items(selfId, name, amount, enchant, equipped, slot, characterId) \
                 VALUES (?1, ?2, ?3, 0, 0, ?4, ?5)",
                params![
                    i64::from(spec.self_id),
                    item_name,
                    spec.amount,
                    spec.slot,
                    character_id
                ],
            )
            .map_err(sql_err)?;
            let row_id = tx.last_insert_rowid();
            created.push(WorldStore::build_item_record_with(
                world_data,
                row_id,
                spec.self_id,
                item_name,
                spec.amount,
                0,
                false,
                i64::from(spec.slot),
            ));
        }
    } else {
        created.reserve(spec.amount as usize);
        for _ in 0..spec.amount {
            tx.execute(
                "INSERT INTO items(selfId, name, amount, enchant, equipped, slot, characterId) \
                 VALUES (?1, ?2, 1, ?3, 0, ?4, ?5)",
                params![
                    i64::from(spec.self_id),
                    item_name,
                    i64::from(enchant),
                    spec.slot,
                    character_id
                ],
            )
            .map_err(sql_err)?;
            let row_id = tx.last_insert_rowid();
            created.push(WorldStore::build_item_record_with(
                world_data,
                row_id,
                spec.self_id,
                item_name.clone(),
                1,
                i64::from(enchant),
                false,
                i64::from(spec.slot),
            ));
        }
    }
    Ok(created)
}

fn tx_set_item_enchant(
    tx: &Transaction<'_>,
    world_data: Option<&LoadedWorldData>,
    character_id: i64,
    item_id: i64,
    enchant: i16,
) -> io::Result<ItemRecord> {
    if enchant < 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "negative item enchant",
        ));
    }
    let updated = tx
        .execute(
            "UPDATE items SET enchant = ?1 WHERE id = ?2 AND characterId = ?3 AND amount > 0",
            params![i64::from(enchant), item_id, character_id],
        )
        .map_err(sql_err)?;
    if updated == 0 {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "character or item not found",
        ));
    }
    let (self_id_i64, name, amount, equipped_i64, slot_i64): (i64, String, i64, i64, i64) = tx
        .query_row(
            "SELECT selfId, name, amount, equipped, slot FROM items WHERE id = ?1 AND characterId = ?2",
            params![item_id, character_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .map_err(sql_err)?;
    let self_id = u32::try_from(self_id_i64).unwrap_or(0);
    Ok(WorldStore::build_item_record_with(
        world_data,
        item_id,
        self_id,
        name,
        amount,
        i64::from(enchant),
        equipped_i64 != 0,
        slot_i64,
    ))
}

fn tx_load_pet_data(conn: &Connection, object_id: i64) -> io::Result<Option<PetDataRecord>> {
    let raw = conn
        .query_row(
            "SELECT object_id, npc_id, level, exp, sp, hp, mp, fed, dead, lost_exp, name, inventory_json \
             FROM pet_data WHERE object_id = ?1",
            params![object_id],
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, i64>(4)?,
                    r.get::<_, f64>(5)?,
                    r.get::<_, f64>(6)?,
                    r.get::<_, i64>(7)?,
                    r.get::<_, i64>(8)?,
                    r.get::<_, i64>(9)?,
                    r.get::<_, String>(10)?,
                    r.get::<_, String>(11)?,
                ))
            },
        )
        .optional()
        .map_err(sql_err)?;
    let Some((
        object_id,
        npc_id,
        level,
        exp,
        sp,
        hp,
        mp,
        fed,
        dead,
        lost_exp,
        name,
        inv_json,
    )) = raw
    else {
        return Ok(None);
    };
    let inventory: Vec<PetInventoryItemRecord> = if inv_json.trim().is_empty() {
        Vec::new()
    } else {
        serde_json::from_str(&inv_json).map_err(|err| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("corrupt pet_data.inventory_json for object_id {object_id}: {err}"),
            )
        })?
    };
    Ok(Some(PetDataRecord {
        object_id,
        npc_id: npc_id.max(0) as u32,
        level: level.max(1) as i32,
        exp,
        sp,
        hp,
        mp,
        fed: fed as i32,
        dead: dead != 0,
        lost_exp: lost_exp.max(0),
        name,
        inventory,
    }))
}

fn tx_save_pet_data(conn: &Connection, record: &PetDataRecord) -> io::Result<()> {
    let inv_json = serde_json::to_string(&record.inventory).map_err(|err| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("serialize pet_data.inventory_json failed: {err}"),
        )
    })?;
    conn.execute(
        "INSERT INTO pet_data (object_id, npc_id, level, exp, sp, hp, mp, fed, dead, lost_exp, name, inventory_json) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12) \
         ON CONFLICT(object_id) DO UPDATE SET \
             npc_id = excluded.npc_id, \
             level = excluded.level, \
             exp = excluded.exp, \
             sp = excluded.sp, \
             hp = excluded.hp, \
             mp = excluded.mp, \
             fed = excluded.fed, \
             dead = excluded.dead, \
             lost_exp = excluded.lost_exp, \
             name = excluded.name, \
             inventory_json = excluded.inventory_json",
        params![
            record.object_id,
            i64::from(record.npc_id),
            i64::from(record.level.max(1)),
            record.exp.max(0),
            record.sp.max(0),
            record.hp.max(0.0),
            record.mp.max(0.0),
            i64::from(record.fed.max(0)),
            i64::from(record.dead),
            record.lost_exp.max(0),
            record.name,
            inv_json,
        ],
    )
    .map_err(sql_err)?;
    Ok(())
}

#[must_use = "check the returned debit/mutation result; discarding it risks silent C4 economy dupes"]
fn tx_consume_item(
    tx: &Transaction<'_>,
    world_data: Option<&LoadedWorldData>,
    character_id: i64,
    item_id: i64,
    amount: i64,
    stackable: bool,
) -> io::Result<ConsumeItemOutcome> {
    if amount <= 0 || amount > i64::from(i32::MAX) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "consume amount must be in 1..=i32::MAX",
        ));
    }
    if !stackable && amount != 1 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "non-stackable item consume amount must be 1",
        ));
    }

    let row: Option<(i64, String, i64, i64, i64, i64)> = tx
        .query_row(
            "SELECT selfId, name, amount, enchant, equipped, slot FROM items \
             WHERE id = ?1 AND characterId = ?2 AND amount > 0",
            params![item_id, character_id],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                ))
            },
        )
        .optional()
        .map_err(sql_err)?;

    let Some((self_id_i64, name, cur_amount, enchant, equipped_i64, slot_i64)) = row else {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "character or item not found",
        ));
    };
    if amount > cur_amount {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "insufficient item amount",
        ));
    }

    let self_id = u32::try_from(self_id_i64).unwrap_or(0);
    let remaining = cur_amount - amount;
    if remaining > 0 {
        tx.execute(
            "UPDATE items SET amount = ?1 WHERE id = ?2 AND characterId = ?3",
            params![remaining, item_id, character_id],
        )
        .map_err(sql_err)?;
        Ok(ConsumeItemOutcome::Updated(WorldStore::build_item_record_with(
            world_data,
            item_id,
            self_id,
            name,
            remaining,
            enchant,
            equipped_i64 != 0,
            slot_i64,
        )))
    } else {
        tx.execute(
            "DELETE FROM items WHERE id = ?1 AND characterId = ?2",
            params![item_id, character_id],
        )
        .map_err(sql_err)?;
        Ok(ConsumeItemOutcome::Deleted {
            id: item_id,
            self_id,
            was_equipped: equipped_i64 != 0,
            slot: slot_i64.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
        })
    }
}

#[must_use = "check the returned debit/mutation result; discarding it risks silent C4 economy dupes"]
fn tx_debit_adena(tx: &Transaction<'_>, character_id: i64, amount: i64) -> io::Result<()> {
    if amount <= 0 {
        return Ok(());
    }
    let mut stmt = tx
        .prepare(
            "SELECT id, amount FROM items \
             WHERE characterId = ?1 AND selfId = 57 AND equipped = 0 AND amount > 0 \
             ORDER BY id",
        )
        .map_err(sql_err)?;
    let adena_rows: Vec<(i64, i64)> = stmt
        .query_map(params![character_id], |r| Ok((r.get(0)?, r.get(1)?)))
        .map_err(sql_err)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(sql_err)?;
    drop(stmt);

    let total_adena: i64 = adena_rows
        .iter()
        .map(|&(_, amt)| amt)
        .fold(0i64, i64::saturating_add);
    if total_adena < amount {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "insufficient Adena",
        ));
    }
    let mut remaining = amount;
    for (row_id, row_amount) in adena_rows {
        if remaining <= 0 {
            break;
        }
        let Ok(cur_u64) = u64::try_from(row_amount) else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid Adena stack",
            ));
        };
        let take_u64 = u64::try_from(remaining).unwrap_or(u64::MAX).min(cur_u64);
        let split = split_stack(cur_u64, take_u64).ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "insufficient Adena")
        })?;
        remaining -= split.second as i64;
        if split.first > 0 {
            tx.execute(
                "UPDATE items SET amount = ?1 WHERE id = ?2 AND characterId = ?3",
                params![split.first as i64, row_id, character_id],
            )
            .map_err(sql_err)?;
        } else {
            tx.execute(
                "DELETE FROM items WHERE id = ?1 AND characterId = ?2",
                params![row_id, character_id],
            )
            .map_err(sql_err)?;
        }
    }
    if remaining > 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "insufficient Adena",
        ));
    }
    Ok(())
}

#[must_use = "check the returned debit/mutation result; discarding it risks silent C4 economy dupes"]
fn tx_debit_by_self_id(
    tx: &Transaction<'_>,
    character_id: i64,
    self_id: u32,
    amount: i64,
) -> io::Result<()> {
    if amount <= 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "debit amount must be positive",
        ));
    }
    if amount > i64::from(i32::MAX) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "debit amount exceeds Int32 limit",
        ));
    }
    let mut stmt = tx
        .prepare(
            "SELECT id, amount FROM items \
             WHERE characterId = ?1 AND selfId = ?2 AND equipped = 0 AND petData IS NULL AND amount > 0 \
             ORDER BY id",
        )
        .map_err(sql_err)?;
    let rows: Vec<(i64, i64)> = stmt
        .query_map(params![character_id, i64::from(self_id)], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .map_err(sql_err)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(sql_err)?;
    drop(stmt);

    let total: i64 = rows
        .iter()
        .map(|&(_, amt)| amt)
        .fold(0i64, i64::saturating_add);
    if total < amount {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "insufficient item amount",
        ));
    }
    let mut remaining = amount;
    for (row_id, row_amount) in rows {
        if remaining <= 0 {
            break;
        }
        let Ok(cur_u64) = u64::try_from(row_amount) else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid item stack",
            ));
        };
        let take_u64 = u64::try_from(remaining).unwrap_or(u64::MAX).min(cur_u64);
        let split = split_stack(cur_u64, take_u64).ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "insufficient item amount")
        })?;
        remaining -= split.second as i64;
        if split.first > 0 {
            tx.execute(
                "UPDATE items SET amount = ?1 WHERE id = ?2 AND characterId = ?3",
                params![split.first as i64, row_id, character_id],
            )
            .map_err(sql_err)?;
        } else {
            tx.execute(
                "DELETE FROM items WHERE id = ?1 AND characterId = ?2",
                params![row_id, character_id],
            )
            .map_err(sql_err)?;
        }
    }
    if remaining > 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "insufficient item amount",
        ));
    }
    Ok(())
}

/// Updates `castle_sieges.state.residence.tax` / `treasury` for one castle while
/// preserving any other state JSON fields written by the JS server (owner,
/// schedule, functions, ...).
fn validate_castle_function_row(row: &CastleFunctionRow) -> io::Result<()> {
    if row.castle_id <= 0
        || !(1..=5).contains(&row.func_type)
        || !(0..=5).contains(&row.level)
        || row.lease < 0
        || row.lease > l2_siege_core::tax::MAX_ADENA
        || !(0..=1_000).contains(&row.rate)
        || row.end_time < 0
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid castle function row",
        ));
    }
    Ok(())
}

fn tx_upsert_castle_function(tx: &Transaction<'_>, row: &CastleFunctionRow) -> io::Result<()> {
    tx.execute(
        "INSERT INTO castle_functions (castleId, type, level, lease, rate, endTime) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6) \
         ON CONFLICT(castleId, type) DO UPDATE SET \
             level = excluded.level, \
             lease = excluded.lease, \
             rate = excluded.rate, \
             endTime = excluded.endTime",
        params![
            row.castle_id,
            row.func_type,
            row.level,
            row.lease,
            row.rate,
            row.end_time
        ],
    )
    .map_err(sql_err)?;
    Ok(())
}

fn tx_save_castle_finance(tx: &Transaction<'_>, update: &CastleFinanceUpdate) -> io::Result<()> {
    let existing: Option<String> = tx
        .query_row(
            "SELECT state FROM castle_sieges WHERE castleId = ?1",
            params![update.castle_id],
            |r| r.get(0),
        )
        .optional()
        .map_err(sql_err)?;
    let mut root = existing
        .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok())
        .filter(serde_json::Value::is_object)
        .unwrap_or_else(|| serde_json::json!({}));
    let root_obj = root
        .as_object_mut()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "castle state is not an object"))?;
    let residence = root_obj
        .entry("residence".to_string())
        .or_insert_with(|| serde_json::json!({}));
    if !residence.is_object() {
        *residence = serde_json::json!({});
    }
    let residence_obj = residence
        .as_object_mut()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "castle residence is not an object"))?;
    residence_obj.insert("tax".to_string(), serde_json::Value::from(update.tax_percent));
    residence_obj.insert("treasury".to_string(), serde_json::Value::from(update.treasury));
    let state_json = serde_json::to_string(&root)
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
    tx.execute(
        "INSERT INTO castle_sieges (castleId, state) VALUES (?1, ?2) \
         ON CONFLICT(castleId) DO UPDATE SET state = excluded.state",
        params![update.castle_id, state_json],
    )
    .map_err(sql_err)?;
    Ok(())
}

/// Records one minute-bucketed castle tax credit and prunes buckets older than 24h.
fn tx_record_castle_tax_income(tx: &Transaction<'_>, entry: &CastleTaxIncomeEntry) -> io::Result<()> {
    tx.execute(
        "INSERT INTO castle_tax_income (minute, castleId, amount) VALUES (?1, ?2, ?3) \
         ON CONFLICT(minute, castleId) DO UPDATE SET amount = amount + excluded.amount",
        params![entry.minute, entry.castle_id, entry.amount],
    )
    .map_err(sql_err)?;
    tx.execute(
        "DELETE FROM castle_tax_income WHERE minute <= ?1",
        params![entry.minute.saturating_sub(l2_siege_core::tax::TAX_INCOME_DAY_MINUTES)],
    )
    .map_err(sql_err)?;
    Ok(())
}

fn tx_save_manor_state(tx: &Transaction<'_>, row: &ManorStateRow) -> io::Result<()> {
    tx.execute(
        "INSERT INTO castle_manor_state \
         (castleId, nextTurnoverMs, lastTurnoverMs, approved, reservedBudget, spentBudget) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6) \
         ON CONFLICT(castleId) DO UPDATE SET \
           nextTurnoverMs = excluded.nextTurnoverMs, \
           lastTurnoverMs = excluded.lastTurnoverMs, \
           approved = excluded.approved, \
           reservedBudget = excluded.reservedBudget, \
           spentBudget = excluded.spentBudget",
        params![
            row.castle_id,
            row.next_turnover_ms,
            row.last_turnover_ms,
            i64::from(row.approved),
            row.reserved_budget,
            row.spent_budget
        ],
    )
    .map_err(sql_err)?;
    Ok(())
}

fn tx_sum_manor_crop_cost(
    tx: &Transaction<'_>,
    castle_id: i64,
    period: i64,
    exclude_crop_id: Option<i64>,
) -> io::Result<i64> {
    let mut stmt = match exclude_crop_id {
        Some(_) => tx.prepare(
            "SELECT startBuy, price FROM castle_manor_procure \
             WHERE castleId = ?1 AND period = ?2 AND cropId <> ?3",
        ),
        None => tx.prepare(
            "SELECT startBuy, price FROM castle_manor_procure \
             WHERE castleId = ?1 AND period = ?2",
        ),
    }
    .map_err(sql_err)?;
    let rows: Vec<(i64, i64)> = match exclude_crop_id {
        Some(excluded) => stmt
            .query_map(params![castle_id, period, excluded], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .map_err(sql_err)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(sql_err)?,
        None => stmt
            .query_map(params![castle_id, period], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(sql_err)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(sql_err)?,
    };
    let mut total: i64 = 0;
    for (qty, price) in rows {
        if qty < 0 || price < 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "negative manor crop order values",
            ));
        }
        let line = qty.checked_mul(price).ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "manor crop budget overflow")
        })?;
        total = total.checked_add(line).ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "manor crop budget overflow")
        })?;
    }
    Ok(total)
}

fn decode_residence_finance(state: &serde_json::Value) -> (i64, i64) {
    let residence = state.get("residence");
    let tax = residence
        .and_then(|r| r.get("tax"))
        .and_then(serde_json::Value::as_i64)
        .unwrap_or(l2_siege_core::tax::STARTING_TAX_PCT)
        .clamp(0, 100);
    let treasury = residence
        .and_then(|r| r.get("treasury"))
        .and_then(serde_json::Value::as_i64)
        .unwrap_or(0)
        .clamp(0, l2_siege_core::tax::MAX_ADENA);
    (tax, treasury)
}

fn tx_load_castle_tax_treasury(tx: &Transaction<'_>, castle_id: i64) -> io::Result<(i64, i64)> {
    let existing: Option<String> = tx
        .query_row(
            "SELECT state FROM castle_sieges WHERE castleId = ?1",
            params![castle_id],
            |r| r.get(0),
        )
        .optional()
        .map_err(sql_err)?;
    let Some(raw) = existing else {
        return Ok((l2_siege_core::tax::STARTING_TAX_PCT, 0));
    };
    let state = serde_json::from_str::<serde_json::Value>(&raw).map_err(|err| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("malformed castle_sieges.state JSON for castle {castle_id}: {err}"),
        )
    })?;
    if !state.is_object() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("castle_sieges.state for castle {castle_id} is not a JSON object"),
        ));
    }
    Ok(decode_residence_finance(&state))
}

fn tx_require_character_race(tx: &Transaction<'_>, character_id: i64) -> io::Result<i32> {
    tx.query_row(
        "SELECT race FROM characters WHERE id = ?1",
        params![character_id],
        |r| r.get::<_, i32>(0),
    )
    .optional()
    .map_err(sql_err)?
    .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "character not found"))
}

fn item_mass(world_data: Option<&LoadedWorldData>, self_id: u32) -> f64 {
    world_data
        .and_then(|wd| wd.item_wire.get(&self_id))
        .map(|w| w.mass)
        .unwrap_or(0.0)
        .max(0.0)
}

fn tx_count_adena_rows_freed(
    tx: &Transaction<'_>,
    character_id: i64,
    amount: i64,
) -> io::Result<usize> {
    if amount <= 0 {
        return Ok(0);
    }
    let mut stmt = tx
        .prepare(
            "SELECT amount FROM items \
             WHERE characterId = ?1 AND selfId = 57 AND equipped = 0 AND amount > 0 \
             ORDER BY id",
        )
        .map_err(sql_err)?;
    let amounts: Vec<i64> = stmt
        .query_map(params![character_id], |r| r.get(0))
        .map_err(sql_err)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(sql_err)?;
    drop(stmt);
    let mut remaining = amount;
    let mut freed = 0usize;
    for amt in amounts {
        if remaining <= 0 {
            break;
        }
        let take = remaining.min(amt);
        if amt == take {
            freed += 1;
        }
        remaining -= take;
    }
    Ok(freed)
}

#[must_use = "check the returned debit/mutation result; discarding it risks silent C4 economy dupes"]
fn tx_consume_item_across_stacks(
    tx: &Transaction<'_>,
    character_id: i64,
    self_id: u32,
    amount: i64,
) -> io::Result<usize> {
    let mut stmt = tx
        .prepare(
            "SELECT id, amount FROM items \
             WHERE characterId = ?1 AND selfId = ?2 AND equipped = 0 AND petData IS NULL AND amount > 0 \
             ORDER BY id",
        )
        .map_err(sql_err)?;
    let rows: Vec<(i64, i64)> = stmt
        .query_map(params![character_id, i64::from(self_id)], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .map_err(sql_err)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(sql_err)?;
    drop(stmt);
    let total: i64 = rows.iter().map(|&(_, a)| a).fold(0i64, i64::saturating_add);
    if total < amount {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "insufficient item amount",
        ));
    }
    let mut remaining = amount;
    let mut freed_slots = 0usize;
    for (row_id, row_amt) in rows {
        if remaining <= 0 {
            break;
        }
        let take = remaining.min(row_amt);
        let left = row_amt - take;
        if left == 0 {
            tx.execute(
                "DELETE FROM items WHERE id = ?1 AND characterId = ?2",
                params![row_id, character_id],
            )
            .map_err(sql_err)?;
            freed_slots += 1;
        } else {
            tx.execute(
                "UPDATE items SET amount = ?1 WHERE id = ?2 AND characterId = ?3",
                params![left, row_id, character_id],
            )
            .map_err(sql_err)?;
        }
        remaining -= take;
    }
    Ok(freed_slots)
}

#[allow(clippy::too_many_arguments)]
fn tx_credit_stackable_multi(
    tx: &Transaction<'_>,
    world_data: Option<&LoadedWorldData>,
    character_id: i64,
    race: i32,
    expand_inv_level: i32,
    self_id: u32,
    total_amount: i64,
    max_load: f64,
    freed_slots: usize,
    freed_mass: f64,
) -> io::Result<Vec<ItemRecord>> {
    if total_amount <= 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "credit amount must be positive",
        ));
    }
    let max_stack = MAX_STACK as i64;
    let mut inv_stmt = tx
        .prepare(
            "SELECT id, selfId, name, amount, enchant, slot, petData FROM items \
             WHERE characterId = ?1 AND amount > 0 ORDER BY id",
        )
        .map_err(sql_err)?;
    let inv_rows: Vec<(i64, i64, String, i64, i64, i64, Option<String>)> = inv_stmt
        .query_map(params![character_id], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
                r.get(6)?,
            ))
        })
        .map_err(sql_err)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(sql_err)?;
    drop(inv_stmt);

    let mut current_load = 0.0f64;
    let mut current_adena: i64 = 0;
    let mut target_stacks: Vec<(i64, String, i64, i64)> = Vec::new();
    for (id, sid_i64, name, amt, enchant, slot, pet) in &inv_rows {
        let sid = u32::try_from(*sid_i64).unwrap_or(0);
        current_load += item_mass(world_data, sid) * (*amt as f64);
        if *sid_i64 == 57 {
            current_adena = current_adena.saturating_add(*amt);
        }
        if sid == self_id && *enchant == 0 && pet.is_none() {
            target_stacks.push((*id, name.clone(), *amt, *slot));
        }
    }

    if self_id == 57
        && current_adena
            .checked_add(total_amount)
            .is_none_or(|v| v > l2_siege_core::tax::MAX_ADENA)
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "adena_cap_exceeded",
        ));
    }

    let added_mass = item_mass(world_data, self_id) * (total_amount as f64);
    if added_mass > 0.0 && max_load.is_finite() && max_load > 0.0 {
        let next_load = (current_load - freed_mass).max(0.0) + added_mass;
        if !next_load.is_finite() || next_load > max_load {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "load_limit_exceeded",
            ));
        }
    }

    let mut fill_plan: Vec<(i64, String, i64, i64)> = Vec::new();
    let mut remaining = total_amount;
    for (row_id, row_name, row_amt, row_slot) in target_stacks {
        if remaining <= 0 {
            break;
        }
        let room = (max_stack - row_amt).max(0);
        if room > 0 {
            let add = remaining.min(room);
            fill_plan.push((row_id, row_name, row_amt + add, row_slot));
            remaining -= add;
        }
    }
    let new_stacks_needed = if remaining > 0 {
        let count = (remaining / max_stack) + i64::from(remaining % max_stack != 0);
        usize::try_from(count)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "stack count overflow"))?
    } else {
        0
    };
    let capacity = crate::warehouse_limits::inventory_capacity(race, expand_inv_level);
    let projected_slots = inv_rows
        .len()
        .saturating_sub(freed_slots)
        .saturating_add(new_stacks_needed);
    if new_stacks_needed > 0 && projected_slots > capacity {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "inventory_full",
        ));
    }

    let item_name = world_data
        .and_then(|wd| wd.item_wire.get(&self_id))
        .map(|w| w.name.clone())
        .unwrap_or_default();
    let mut result = Vec::with_capacity(fill_plan.len() + new_stacks_needed);
    for (row_id, row_name, new_amt, row_slot) in fill_plan {
        tx.execute(
            "UPDATE items SET amount = ?1 WHERE id = ?2 AND characterId = ?3",
            params![new_amt, row_id, character_id],
        )
        .map_err(sql_err)?;
        result.push(WorldStore::build_item_record_with(
            world_data,
            row_id,
            self_id,
            row_name,
            new_amt,
            0,
            false,
            row_slot,
        ));
    }
    while remaining > 0 {
        let chunk = remaining.min(max_stack);
        tx.execute(
            "INSERT INTO items(selfId, name, amount, enchant, equipped, slot, characterId) \
             VALUES (?1, ?2, ?3, 0, 0, 0, ?4)",
            params![i64::from(self_id), item_name, chunk, character_id],
        )
        .map_err(sql_err)?;
        let row_id = tx.last_insert_rowid();
        result.push(WorldStore::build_item_record_with(
            world_data,
            row_id,
            self_id,
            item_name.clone(),
            chunk,
            0,
            false,
            0,
        ));
        remaining -= chunk;
    }
    Ok(result)
}

fn tx_deposit_clan_warehouse_crop(
    tx: &Transaction<'_>,
    world_data: Option<&LoadedWorldData>,
    clan_id: i64,
    self_id: u32,
    amount: i64,
    now_ms: i64,
) -> io::Result<bool> {
    if amount <= 0 || clan_id <= 0 {
        return Ok(false);
    }
    // Verify clan row exists before inserting to avoid FK failures on stale owner ids.
    let clan_exists: bool = tx
        .query_row("SELECT 1 FROM clans WHERE id = ?1", params![clan_id], |_| {
            Ok(true)
        })
        .optional()
        .map_err(sql_err)?
        .unwrap_or(false);
    if !clan_exists {
        return Ok(false);
    }
    let max_stack = MAX_STACK as i64;
    let mut stmt = tx
        .prepare(
            "SELECT id, amount FROM clan_warehouse_items \
             WHERE clanId = ?1 AND selfId = ?2 AND enchant = 0 AND petData IS NULL \
             ORDER BY id",
        )
        .map_err(sql_err)?;
    let existing: Vec<(i64, i64)> = stmt
        .query_map(params![clan_id, i64::from(self_id)], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .map_err(sql_err)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(sql_err)?;
    drop(stmt);

    let mut remaining = amount;
    for (row_id, cur_amt) in existing {
        if remaining <= 0 {
            break;
        }
        let room = (max_stack - cur_amt).max(0);
        if room > 0 {
            let add = remaining.min(room);
            tx.execute(
                "UPDATE clan_warehouse_items SET amount = ?1, updatedAt = ?2 WHERE id = ?3",
                params![cur_amt + add, now_ms, row_id],
            )
            .map_err(sql_err)?;
            remaining -= add;
        }
    }
    if remaining > 0 {
        let name = world_data
            .and_then(|wd| wd.item_wire.get(&self_id))
            .map(|w| w.name.as_str())
            .unwrap_or("");
        let kind = world_data
            .and_then(|wd| wd.static_world.get_item_meta(self_id))
            .map(|m| m.kind.as_str())
            .unwrap_or("Other.None");
        while remaining > 0 {
            let chunk = remaining.min(max_stack);
            tx.execute(
                "INSERT INTO clan_warehouse_items \
                 (clanId, selfId, name, kind, amount, enchant, petData, reservedAmount, createdAt, updatedAt) \
                 VALUES (?1, ?2, ?3, ?4, ?5, 0, NULL, 0, ?6, ?6)",
                params![clan_id, i64::from(self_id), name, kind, chunk, now_ms],
            )
            .map_err(sql_err)?;
            remaining -= chunk;
        }
    }
    Ok(true)
}

fn tx_resolve_player_wh_owner(
    tx: &Transaction<'_>,
    character_id: i64,
    account_name: &str,
) -> Result<(String, i32), WarehouseError> {
    tx.query_row(
        "SELECT a.username, c.race FROM characters c \
         JOIN accounts a ON a.username = c.username COLLATE NOCASE \
         WHERE c.id = ?1 AND c.username = ?2 COLLATE NOCASE \
           AND substr(lower(c.username), 1, 4) <> 'bot_' \
           AND NOT EXISTS (SELECT 1 FROM bot_life_state life WHERE life.characterId = c.id)",
        params![character_id, account_name],
        |r| Ok((r.get::<_, String>(0)?, r.get::<_, i32>(1)?)),
    )
    .optional()
    .map_err(|e| WarehouseError::Io(sql_err(e)))?
    .ok_or(WarehouseError::OwnerChanged)
}

fn validate_wh_lines(lines: &[WarehouseLineSpec]) -> Result<(), WarehouseError> {
    if lines.len() > MAX_WAREHOUSE_LINES {
        return Err(WarehouseError::InvalidTransfer);
    }
    let mut seen = HashSet::with_capacity(lines.len());
    for line in lines {
        if line.item_id <= 0
            || !seen.insert(line.item_id)
            || line.self_id == 0
            || line.amount <= 0
            || line.amount > i64::from(i32::MAX)
        {
            return Err(WarehouseError::InvalidTransfer);
        }
    }
    Ok(())
}

fn compute_wh_deposit_fee(slot_count: usize, fee_per_slot: i64) -> Result<i64, WarehouseError> {
    if fee_per_slot == 0 || slot_count == 0 {
        return Ok(0);
    }
    if fee_per_slot < 0 {
        return Err(WarehouseError::InvalidTransfer);
    }
    if fee_per_slot == WAREHOUSE_DEPOSIT_FEE_PER_SLOT {
        let fee = warehouse_deposit_fee(slot_count as u64)
            .ok_or(WarehouseError::StackOverflow)?;
        return Ok(fee as i64);
    }
    let fee = l2_trade_core::conservation::checked_warehouse_deposit_fee(slot_count, fee_per_slot)
        .ok_or(WarehouseError::StackOverflow)?;
    Ok(fee)
}

fn tx_fetch_clan_wh_items(
    tx: &Transaction<'_>,
    world_data: Option<&LoadedWorldData>,
    clan_id: i64,
) -> Result<Vec<ItemRecord>, WarehouseError> {
    let mut stmt = tx
        .prepare_cached(
            "SELECT id, selfId, name, MAX(0, amount - reservedAmount), enchant \
             FROM clan_warehouse_items \
             WHERE clanId = ?1 AND (amount - reservedAmount) > 0 ORDER BY id",
        )
        .map_err(|e| WarehouseError::Io(sql_err(e)))?;
    let rows = stmt
        .query_map(params![clan_id], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, i64>(4)?,
            ))
        })
        .map_err(|e| WarehouseError::Io(sql_err(e)))?;
    let mut out = Vec::new();
    for row in rows {
        let (id, self_id_i64, name, amount, enchant) =
            row.map_err(|e| WarehouseError::Io(sql_err(e)))?;
        if amount <= 0 {
            continue;
        }
        let self_id = u32::try_from(self_id_i64).unwrap_or(0);
        out.push(WorldStore::build_item_record_with(
            world_data,
            id,
            self_id,
            name,
            amount,
            enchant,
            false,
            0,
        ));
    }
    Ok(out)
}

fn tx_resolve_clan_wh_actor(
    tx: &Transaction<'_>,
    character_id: i64,
    clan_id: i64,
) -> Result<i32, WarehouseError> {
    if clan_id <= 0 {
        return Err(WarehouseError::OwnerChanged);
    }
    let row: Option<(i32, i64, i32, i64, i64)> = tx
        .query_row(
            "SELECT c.race, c.clanId, c.clanPrivileges, cl.level, cl.leaderId \
             FROM characters c \
             JOIN clans cl ON cl.id = c.clanId \
             WHERE c.id = ?1 AND c.clanId = ?2",
            params![character_id, clan_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .optional()
        .map_err(|e| WarehouseError::Io(sql_err(e)))?;
    let Some((race, db_clan_id, privs, clan_level, leader_id)) = row else {
        return Err(WarehouseError::OwnerChanged);
    };
    if db_clan_id != clan_id
        || !l2_trade_core::conservation::clan_warehouse_access_allowed(
            clan_level as i32,
            leader_id == character_id,
            privs,
            l2_clan_core::lifecycle::CLAN_PRIV_VIEW_WAREHOUSE,
        )
    {
        return Err(WarehouseError::OwnerChanged);
    }
    Ok(race)
}

fn tx_load_post_deposit_adena_rows(
    tx: &Transaction<'_>,
    character_id: i64,
    lines: &[WarehouseLineSpec],
) -> Result<Vec<u64>, WarehouseError> {
    let mut stmt = tx
        .prepare_cached(
            "SELECT id, amount FROM items \
             WHERE characterId = ?1 AND selfId = 57 AND equipped = 0 AND petData IS NULL AND amount > 0 \
             ORDER BY id",
        )
        .map_err(|e| WarehouseError::Io(sql_err(e)))?;
    let rows: Vec<(i64, i64)> = stmt
        .query_map(params![character_id], |r| Ok((r.get(0)?, r.get(1)?)))
        .map_err(|e| WarehouseError::Io(sql_err(e)))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| WarehouseError::Io(sql_err(e)))?;
    drop(stmt);
    let mut remaining = Vec::with_capacity(rows.len());
    for (row_id, row_amount) in rows {
        let deposited: i64 = lines
            .iter()
            .filter(|l| l.self_id == 57 && l.item_id == row_id)
            .map(|l| l.amount)
            .fold(0i64, i64::saturating_add);
        let avail = row_amount.checked_sub(deposited).unwrap_or(0).max(0) as u64;
        remaining.push(avail);
    }
    Ok(remaining)
}

fn verify_wh_deposit_line(
    adena_rows: &mut [u64],
    db_amount: i64,
    existing_wh_amt: u64,
    line_amount: i64,
    fee_per_slot: i64,
) -> Result<i64, WarehouseError> {
    let inv_item = u64::try_from(db_amount).map_err(|_| WarehouseError::InvalidTransfer)?;
    let item_count = u64::try_from(line_amount).map_err(|_| WarehouseError::InvalidTransfer)?;
    let line_fee = if fee_per_slot > 0 {
        u64::try_from(fee_per_slot).map_err(|_| WarehouseError::NotEnoughAdena)?
    } else {
        0
    };
    if let Some(pos) = adena_rows.iter().position(|&bal| bal >= line_fee) {
        let next = l2_economy_verified::warehouse_deposit(
            l2_economy_verified::WarehouseState {
                inv_adena: adena_rows[pos],
                inv_item,
                wh_adena: 0,
                wh_item: existing_wh_amt,
            },
            item_count,
            line_fee,
        )
        .ok_or(WarehouseError::NotEnoughAdena)?;
        adena_rows[pos] = next.inv_adena;
        return Ok(next.wh_item as i64);
    }
    let first_bal = adena_rows.first().copied().unwrap_or(0);
    let first_take = first_bal.min(line_fee);
    let next = l2_economy_verified::warehouse_deposit(
        l2_economy_verified::WarehouseState {
            inv_adena: first_bal,
            inv_item,
            wh_adena: 0,
            wh_item: existing_wh_amt,
        },
        item_count,
        first_take,
    )
    .ok_or(WarehouseError::NotEnoughAdena)?;
    if let Some(first) = adena_rows.first_mut() {
        *first = next.inv_adena;
    }
    let mut rem_fee = line_fee.saturating_sub(first_take);
    for bal in adena_rows.iter_mut().skip(1) {
        if rem_fee == 0 {
            break;
        }
        let take = rem_fee.min(*bal);
        if take == 0 {
            continue;
        }
        let stepped = l2_economy_verified::transfer_adena(*bal, 0, take)
            .ok_or(WarehouseError::NotEnoughAdena)?;
        *bal = stepped.from_adena;
        rem_fee -= take;
    }
    if rem_fee > 0 {
        return Err(WarehouseError::NotEnoughAdena);
    }
    Ok(next.wh_item as i64)
}

fn tx_fetch_freight_items(
    tx: &Transaction<'_>,
    world_data: Option<&LoadedWorldData>,
    account_name: &str,
    owner_char_id: i64,
) -> Result<Vec<ItemRecord>, WarehouseError> {
    let mut stmt = tx
        .prepare_cached(
            "SELECT id, selfId, name, amount, enchant FROM freight_items              WHERE accountName = ?1 COLLATE NOCASE AND ownerCharacterId = ?2 AND amount > 0              ORDER BY id",
        )
        .map_err(|e| WarehouseError::Io(sql_err(e)))?;
    let rows = stmt
        .query_map(params![account_name, owner_char_id], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, i64>(4)?,
            ))
        })
        .map_err(|e| WarehouseError::Io(sql_err(e)))?;
    let mut out = Vec::new();
    for row in rows {
        let (id, self_id_i64, name, amount, enchant) =
            row.map_err(|e| WarehouseError::Io(sql_err(e)))?;
        let self_id = u32::try_from(self_id_i64).unwrap_or(0);
        out.push(WorldStore::build_item_record_with(
            world_data,
            id,
            self_id,
            name,
            amount,
            enchant,
            false,
            0,
        ));
    }
    Ok(out)
}

fn tx_fetch_account_wh_items(
    tx: &Transaction<'_>,
    world_data: Option<&LoadedWorldData>,
    account_name: &str,
) -> Result<Vec<ItemRecord>, WarehouseError> {
    let mut stmt = tx
        .prepare_cached(
            "SELECT id, selfId, name, amount, enchant FROM account_warehouse_items \
             WHERE accountName = ?1 COLLATE NOCASE AND amount > 0 ORDER BY id",
        )
        .map_err(|e| WarehouseError::Io(sql_err(e)))?;
    let rows = stmt
        .query_map(params![account_name], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, i64>(4)?,
            ))
        })
        .map_err(|e| WarehouseError::Io(sql_err(e)))?;
    let mut out = Vec::new();
    for row in rows {
        let (id, self_id_i64, name, amount, enchant) =
            row.map_err(|e| WarehouseError::Io(sql_err(e)))?;
        let self_id = u32::try_from(self_id_i64).unwrap_or(0);
        out.push(WorldStore::build_item_record_with(
            world_data,
            id,
            self_id,
            name,
            amount,
            enchant,
            false,
            0,
        ));
    }
    Ok(out)
}

#[derive(Clone, Copy)]
enum WhOwnerDest<'a> {
    Account(&'a str),
    Character(i64),
}

fn tx_move_item_to_wh_table(
    tx: &Transaction<'_>,
    world_data: Option<&LoadedWorldData>,
    from_character_id: i64,
    item_id: i64,
    dest: WhOwnerDest<'_>,
    amount: i64,
    stackable: bool,
) -> io::Result<ChangeOwnerOutcome> {
    if amount <= 0 || amount > i64::from(i32::MAX) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "transfer amount must be in 1..=i32::MAX",
        ));
    }
    tx_require_character(tx, from_character_id)?;
    let canonical_account: Option<String> = match dest {
        WhOwnerDest::Account(acc) => {
            let found: Option<String> = tx
                .query_row(
                    "SELECT username FROM accounts WHERE username = ?1 COLLATE NOCASE",
                    params![acc],
                    |r| r.get(0),
                )
                .optional()
                .map_err(sql_err)?;
            Some(found.ok_or_else(|| {
                io::Error::new(io::ErrorKind::NotFound, "destination account not found")
            })?)
        }
        WhOwnerDest::Character(cid) => {
            tx_require_character(tx, cid)?;
            None
        }
    };

    let row: Option<(i64, String, i64, i64, i64, i64, Option<String>)> = tx
        .query_row(
            "SELECT selfId, name, amount, enchant, equipped, slot, petData FROM items \
             WHERE id = ?1 AND characterId = ?2 AND amount > 0",
            params![item_id, from_character_id],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                ))
            },
        )
        .optional()
        .map_err(sql_err)?;

    let Some((self_id_i64, name, cur_amount, enchant, equipped_i64, slot_i64, pet_data)) = row
    else {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "character or item not found",
        ));
    };
    if equipped_i64 != 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "cannot change owner of equipped item",
        ));
    }
    if amount > cur_amount {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "insufficient item amount",
        ));
    }

    let self_id = u32::try_from(self_id_i64).unwrap_or(0);
    if stackable && pet_data.is_none() {
        let remaining = cur_amount - amount;
        let source_remaining = if remaining > 0 {
            tx.execute(
                "UPDATE items SET amount = ?1 WHERE id = ?2 AND characterId = ?3",
                params![remaining, item_id, from_character_id],
            )
            .map_err(sql_err)?;
            Some(WorldStore::build_item_record_with(
                world_data,
                item_id,
                self_id,
                name.clone(),
                remaining,
                enchant,
                false,
                slot_i64,
            ))
        } else {
            tx.execute(
                "DELETE FROM items WHERE id = ?1 AND characterId = ?2",
                params![item_id, from_character_id],
            )
            .map_err(sql_err)?;
            None
        };

        let existing_dst: Option<(i64, String, i64)> = match (&canonical_account, dest) {
            (Some(acc), _) => tx
                .query_row(
                    "SELECT id, name, amount FROM account_warehouse_items \
                     WHERE accountName = ?1 COLLATE NOCASE AND selfId = ?2 AND enchant = ?3 AND petData IS NULL AND amount > 0 \
                     ORDER BY id LIMIT 1",
                    params![acc, self_id_i64, enchant],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()
                .map_err(sql_err)?,
            (None, WhOwnerDest::Character(cid)) => tx
                .query_row(
                    "SELECT id, name, amount FROM warehouse_items \
                     WHERE characterId = ?1 AND selfId = ?2 AND enchant = ?3 AND petData IS NULL AND amount > 0 \
                     ORDER BY id LIMIT 1",
                    params![cid, self_id_i64, enchant],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()
                .map_err(sql_err)?,
            _ => None,
        };

        let dest_item = if let Some((dst_id, dst_name, dst_amount)) = existing_dst {
            let merged = merge_stacks(dst_amount.max(0) as u64, amount as u64, MAX_STACK)
                .filter(|m| m.second == 0)
                .ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "destination item stack exceeds Int32 limit",
                    )
                })?;
            let total = merged.first as i64;
            match (&canonical_account, dest) {
                (Some(acc), _) => {
                    tx.execute(
                        "UPDATE account_warehouse_items SET amount = ?1 WHERE id = ?2 AND accountName = ?3 COLLATE NOCASE",
                        params![total, dst_id, acc],
                    )
                    .map_err(sql_err)?;
                }
                (None, WhOwnerDest::Character(cid)) => {
                    tx.execute(
                        "UPDATE warehouse_items SET amount = ?1 WHERE id = ?2 AND characterId = ?3",
                        params![total, dst_id, cid],
                    )
                    .map_err(sql_err)?;
                }
                _ => {}
            }
            WorldStore::build_item_record_with(
                world_data,
                dst_id,
                self_id,
                dst_name,
                total,
                enchant,
                false,
                0,
            )
        } else {
            match (&canonical_account, dest) {
                (Some(acc), _) => {
                    tx.execute(
                        "INSERT INTO account_warehouse_items(accountName, selfId, name, amount, enchant, petData) \
                         VALUES (?1, ?2, ?3, ?4, ?5, NULL)",
                        params![acc, self_id_i64, name, amount, enchant],
                    )
                    .map_err(sql_err)?;
                }
                (None, WhOwnerDest::Character(cid)) => {
                    tx.execute(
                        "INSERT INTO warehouse_items(selfId, name, amount, enchant, petData, characterId) \
                         VALUES (?1, ?2, ?3, ?4, NULL, ?5)",
                        params![self_id_i64, name, amount, enchant, cid],
                    )
                    .map_err(sql_err)?;
                }
                _ => {}
            }
            let dst_id = tx.last_insert_rowid();
            WorldStore::build_item_record_with(
                world_data,
                dst_id,
                self_id,
                name,
                amount,
                enchant,
                false,
                0,
            )
        };

        Ok(ChangeOwnerOutcome::TransferredStack {
            source_remaining,
            dest_item,
        })
    } else {
        if amount != 1 || cur_amount != 1 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "non-stackable item transfer must move full single row",
            ));
        }
        tx.execute(
            "DELETE FROM items WHERE id = ?1 AND characterId = ?2",
            params![item_id, from_character_id],
        )
        .map_err(sql_err)?;
        match (&canonical_account, dest) {
            (Some(acc), _) => {
                tx.execute(
                    "INSERT INTO account_warehouse_items(accountName, selfId, name, amount, enchant, petData) \
                     VALUES (?1, ?2, ?3, 1, ?4, ?5)",
                    params![acc, self_id_i64, name, enchant, pet_data],
                )
                .map_err(sql_err)?;
            }
            (None, WhOwnerDest::Character(cid)) => {
                tx.execute(
                    "INSERT INTO warehouse_items(selfId, name, amount, enchant, petData, characterId) \
                     VALUES (?1, ?2, 1, ?3, ?4, ?5)",
                    params![self_id_i64, name, enchant, pet_data, cid],
                )
                .map_err(sql_err)?;
            }
            _ => {}
        }
        let dst_id = tx.last_insert_rowid();
        Ok(ChangeOwnerOutcome::MovedRow(WorldStore::build_item_record_with(
            world_data,
            dst_id,
            self_id,
            name,
            1,
            enchant,
            false,
            0,
        )))
    }
}

/// Reads one `character_death_experience` row (works on a connection or a
/// transaction through deref).
fn read_character_death_experience(
    conn: &Connection,
    character_id: i64,
) -> io::Result<Option<DeathExperienceRecord>> {
    conn.query_row(
        "SELECT characterId, deathSequence, expBeforeDeath, expLost, expAfterDeath, \
         deathContext, penaltyAppliedAt, pendingRestoration, resolvedAt, resolutionReason \
         FROM character_death_experience WHERE characterId = ?1",
        params![character_id],
        |r| {
            Ok(DeathExperienceRecord {
                character_id: r.get(0)?,
                death_sequence: r.get(1)?,
                exp_before_death: r.get(2)?,
                exp_lost: r.get(3)?,
                exp_after_death: r.get(4)?,
                death_context: r.get(5)?,
                penalty_applied_at: r.get(6)?,
                pending_restoration: r.get::<_, i64>(7)? != 0,
                resolved_at: r.get(8)?,
                resolution_reason: r.get(9)?,
            })
        },
    )
    .optional()
    .map_err(sql_err)
}

fn tx_inventory_slot_limit(tx: &Transaction<'_>, character_id: i64, race: i32) -> io::Result<usize> {
    let expand_inv_level: i32 = tx
        .query_row(
            "SELECT level FROM skills WHERE characterId = ?1 AND selfId = 1372",
            params![character_id],
            |r| r.get(0),
        )
        .optional()
        .map_err(sql_err)?
        .unwrap_or(0);
    Ok(crate::warehouse_limits::inventory_capacity(
        race,
        expand_inv_level,
    ))
}

fn tx_require_character(tx: &Transaction<'_>, character_id: i64) -> io::Result<()> {
    let exists = tx
        .query_row(
            "SELECT 1 FROM characters WHERE id = ?1",
            params![character_id],
            |_| Ok(()),
        )
        .optional()
        .map_err(sql_err)?
        .is_some();
    if exists {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::NotFound,
            "character not found",
        ))
    }
}

fn flush_pending_chars_in_tx(
    tx: &Transaction<'_>,
    pending: &HashMap<i64, PendingHot>,
    char_ids: &[i64],
) -> io::Result<()> {
    for &cid in char_ids {
        if let Some(entry) = pending.get(&cid) {
            WorldStore::write_pending_entry(tx, cid, entry).map_err(sql_err)?;
        }
    }
    Ok(())
}

/// One item offered in a player-to-player trade (`AddTradeItem` line).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayerTradeLineSpec {
    pub object_id: i64,
    pub self_id: u32,
    pub amount: i64,
    pub expected_enchant: i16,
    pub stackable: bool,
}

/// Failure modes of [`WorldStore::settle_player_trade`]. The runtime maps every
/// failure to a cancelled trade (`TradeDone(0)` on both sides, no item moved).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayerTradeFailure {
    InvalidTrade,
    ItemChanged,
    WeightLimit,
    SlotsFull,
    StackOverflow,
    Storage,
}

impl WorldStore {
    fn item_default_name(&self, self_id: u32) -> String {
        self.world_data
            .as_ref()
            .and_then(|wd| wd.item_wire.get(&self_id))
            .map(|w| w.name.clone())
            .unwrap_or_default()
    }

    /// Adds `spec.amount` of `spec.self_id` to `character_id`'s `items` rows inside a single
    /// `IMMEDIATE` transaction. Stackable items merge onto an existing `petData IS NULL` row;
    /// non-stackable items insert one row per copy (preserving `enchant`).
    pub fn add_item(
        &mut self,
        character_id: i64,
        spec: AddItemSpec,
    ) -> io::Result<Vec<ItemRecord>> {
        let world_data = self.world_data.clone();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        flush_pending_chars_in_tx(&tx, &self.pending, &[character_id])?;
        tx_require_character(&tx, character_id)?;

        let created = tx_add_item(&tx, world_data.as_deref(), character_id, spec)?;

        tx.commit().map_err(sql_err)?;
        self.pending.remove(&character_id);
        Ok(created)
    }

    /// Adds an item and optionally saves associated `pet_data` inside ONE `IMMEDIATE` transaction.
    pub fn add_item_with_pet_data(
        &mut self,
        character_id: i64,
        spec: AddItemSpec,
        pet_data: Option<&PetDataRecord>,
    ) -> io::Result<Vec<ItemRecord>> {
        let world_data = self.world_data.clone();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        flush_pending_chars_in_tx(&tx, &self.pending, &[character_id])?;
        tx_require_character(&tx, character_id)?;

        let created = tx_add_item(&tx, world_data.as_deref(), character_id, spec)?;
        if let Some(pet_rec) = pet_data {
            let new_item = created.first().ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::Other,
                    "missing created item row for pet_data attachment",
                )
            })?;
            let mut rebound = pet_rec.clone();
            rebound.object_id = new_item.id;
            tx_save_pet_data(&tx, &rebound)?;
        }

        tx.commit().map_err(sql_err)?;
        self.pending.remove(&character_id);
        Ok(created)
    }

    /// Atomically awards items to multiple characters inside ONE `IMMEDIATE`
    /// transaction. Any error rolls back all writes so economy totals remain
    /// strictly conserved (`TON14/L2Solo#338`).
    pub fn add_items_atomic(&mut self, awards: &[(i64, AddItemSpec)]) -> io::Result<()> {
        if awards.is_empty() {
            return Ok(());
        }
        let world_data = self.world_data.clone();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        let mut char_ids: Vec<i64> = awards.iter().map(|(cid, _)| *cid).collect();
        char_ids.sort_unstable();
        char_ids.dedup();
        flush_pending_chars_in_tx(&tx, &self.pending, &char_ids)?;
        for (character_id, spec) in awards {
            tx_require_character(&tx, *character_id)?;
            let _ = tx_add_item(&tx, world_data.as_deref(), *character_id, spec.clone())?;
        }
        tx.commit().map_err(sql_err)?;
        for character_id in char_ids {
            self.pending.remove(&character_id);
        }
        Ok(())
    }

    /// Atomically consumes an item and, when non-stackable and deleted, takes & deletes
    /// its `pet_data` row inside ONE `IMMEDIATE` transaction.
    #[must_use = "check the returned debit/mutation result; discarding it risks silent C4 economy dupes"]
    pub fn consume_item_taking_pet_data(
        &mut self,
        character_id: i64,
        item_id: i64,
        amount: i64,
        stackable: bool,
    ) -> io::Result<(ConsumeItemOutcome, Option<PetDataRecord>)> {
        let world_data = self.world_data.clone();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        flush_pending_chars_in_tx(&tx, &self.pending, &[character_id])?;
        let saved_pet = if !stackable {
            tx_load_pet_data(&tx, item_id)?
        } else {
            None
        };
        let outcome = tx_consume_item(
            &tx,
            world_data.as_deref(),
            character_id,
            item_id,
            amount,
            stackable,
        )?;
        if saved_pet.is_some() {
            tx.execute(
                "DELETE FROM pet_data WHERE object_id = ?1",
                params![item_id],
            )
            .map_err(sql_err)?;
        }
        tx.commit().map_err(sql_err)?;
        self.pending.remove(&character_id);
        Ok((outcome, saved_pet))
    }

    /// Consumes `amount` from item `item_id` owned by `character_id`, deleting the row when the
    /// remaining count reaches zero (matching `Database.updateItemAmount`).
    /// Atomically consumes `amount` of `self_id` across unequipped non-pet
    /// item stacks in a single SQLite transaction.
    #[must_use = "check the returned debit/mutation result; discarding it risks silent C4 economy dupes"]
    pub fn consume_item_across_stacks(
        &mut self,
        character_id: i64,
        self_id: u32,
        amount: i64,
    ) -> io::Result<usize> {
        if amount <= 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid consume amount",
            ));
        }
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        flush_pending_chars_in_tx(&tx, &self.pending, &[character_id])?;
        let freed = tx_consume_item_across_stacks(&tx, character_id, self_id, amount)?;
        tx.commit().map_err(sql_err)?;
        Ok(freed)
    }

    #[must_use = "check the returned debit/mutation result; discarding it risks silent C4 economy dupes"]
    pub fn consume_item(
        &mut self,
        character_id: i64,
        item_id: i64,
        amount: i64,
        stackable: bool,
    ) -> io::Result<ConsumeItemOutcome> {
        let world_data = self.world_data.clone();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        flush_pending_chars_in_tx(&tx, &self.pending, &[character_id])?;
        let outcome = tx_consume_item(
            &tx,
            world_data.as_deref(),
            character_id,
            item_id,
            amount,
            stackable,
        )?;
        tx.commit().map_err(sql_err)?;
        self.pending.remove(&character_id);
        Ok(outcome)
    }

    /// Lists equipped Henna `(slot, symbol_id)` rows ordered by slot ascending.
    pub fn list_character_hennas(&self, character_id: i64) -> io::Result<Vec<(i32, i32)>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT slot, symbolId FROM character_hennas \
                 WHERE characterId = ?1 ORDER BY slot ASC",
            )
            .map_err(sql_err)?;
        let rows = stmt
            .query_map(params![character_id], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(sql_err)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(sql_err)?);
        }
        Ok(out)
    }

    /// Atomically debits `dye_count` dyes and `adena_cost` adena and inserts `(character_id, slot, symbol_id)`.
    #[must_use = "check the returned mutation result; discarding it risks silent C4 economy dupes"]
    pub fn equip_character_henna(
        &mut self,
        character_id: i64,
        slot: i32,
        symbol_id: i32,
        dye_item_id: u32,
        dye_count: i64,
        adena_cost: i64,
    ) -> io::Result<()> {
        if dye_count <= 0 || adena_cost < 0 || slot < 1 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid henna equip parameters",
            ));
        }
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        flush_pending_chars_in_tx(&tx, &self.pending, &[character_id])?;
        tx_require_character(&tx, character_id)?;
        tx_debit_by_self_id(&tx, character_id, dye_item_id, dye_count)?;
        if adena_cost > 0 {
            tx_debit_by_self_id(&tx, character_id, l2_world_data::ADENA_ITEM_ID, adena_cost)?;
        }
        tx.execute(
            "INSERT INTO character_hennas (characterId, slot, symbolId) VALUES (?1, ?2, ?3)",
            params![character_id, slot, symbol_id],
        )
        .map_err(sql_err)?;
        tx.commit().map_err(sql_err)?;
        self.pending.remove(&character_id);
        Ok(())
    }

    /// Atomically debits `cancel_fee` adena, deletes the first matching `symbol_id` henna row,
    /// and refunds `refund_count` dyes into player inventory.
    #[must_use = "check the returned mutation result; discarding it risks silent C4 economy dupes"]
    pub fn remove_character_henna(
        &mut self,
        character_id: i64,
        symbol_id: i32,
        dye_item_id: u32,
        dye_name: &str,
        refund_count: i64,
        cancel_fee: i64,
    ) -> io::Result<Vec<ItemRecord>> {
        if refund_count < 0 || cancel_fee < 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid henna remove parameters",
            ));
        }
        let world_data = self.world_data.clone();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        flush_pending_chars_in_tx(&tx, &self.pending, &[character_id])?;
        tx_require_character(&tx, character_id)?;
        let slot: Option<i32> = tx
            .query_row(
                "SELECT slot FROM character_hennas \
                 WHERE characterId = ?1 AND symbolId = ?2 ORDER BY slot ASC LIMIT 1",
                params![character_id, symbol_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(sql_err)?;
        let Some(slot) = slot else {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "henna symbol not equipped",
            ));
        };
        if cancel_fee > 0 {
            tx_debit_by_self_id(&tx, character_id, l2_world_data::ADENA_ITEM_ID, cancel_fee)?;
        }
        tx.execute(
            "DELETE FROM character_hennas WHERE characterId = ?1 AND slot = ?2",
            params![character_id, slot],
        )
        .map_err(sql_err)?;
        let refunded = if refund_count > 0 {
            tx_add_item(
                &tx,
                world_data.as_deref(),
                character_id,
                AddItemSpec {
                    self_id: dye_item_id,
                    name: dye_name.to_string(),
                    amount: refund_count,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )?
        } else {
            Vec::new()
        };
        tx.commit().map_err(sql_err)?;
        self.pending.remove(&character_id);
        Ok(refunded)
    }

    /// Atomically debits unequipped `take` `(self_id, amount)` entries and grants
    /// `give` items inside a single `IMMEDIATE` transaction. Rolls back on any
    /// shortfall, overflow, or SQLite error.
    pub fn exchange_items(
        &mut self,
        character_id: i64,
        take: &[(u32, i64)],
        give: &[AddItemSpec],
    ) -> io::Result<Vec<ItemRecord>> {
        let world_data = self.world_data.clone();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        flush_pending_chars_in_tx(&tx, &self.pending, &[character_id])?;
        tx_require_character(&tx, character_id)?;

        for &(self_id, amount) in take {
            tx_debit_by_self_id(&tx, character_id, self_id, amount)?;
        }
        let mut created = Vec::new();
        for spec in give {
            let added = tx_add_item(&tx, world_data.as_deref(), character_id, spec.clone())?;
            created.extend(added);
        }

        tx.commit().map_err(sql_err)?;
        self.pending.remove(&character_id);
        Ok(created)
    }

    /// Returns the number of Dawn's Certificates issued by `castle_id` in `cycle`.
    pub fn ssq_certificates_issued(&self, castle_id: u32, cycle: i32) -> io::Result<i64> {
        let issued: Option<i64> = self
            .conn
            .query_row(
                "SELECT issued FROM seven_signs_certificates WHERE castleId = ?1 AND cycle = ?2",
                params![i64::from(castle_id), i64::from(cycle)],
                |r| r.get(0),
            )
            .optional()
            .map_err(sql_err)?;
        Ok(issued.unwrap_or(0).max(0))
    }

    /// Atomically debits Adena, grants Dawn's Certificates (`cert_spec`), and increments
    /// `seven_signs_certificates` for `(castle_id, cycle)` inside a single `IMMEDIATE` tx.
    /// Enforces `issued + cert_spec.amount <= max_cap` inside the transaction.
    pub fn issue_ssq_certificates(
        &mut self,
        character_id: i64,
        castle_id: u32,
        cycle: i32,
        adena_cost: i64,
        cert_spec: AddItemSpec,
        max_cap: i64,
    ) -> io::Result<(i64, Vec<ItemRecord>)> {
        if cert_spec.amount <= 0 || adena_cost < 0 || max_cap < 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid certificate issuance parameters",
            ));
        }
        let world_data = self.world_data.clone();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        flush_pending_chars_in_tx(&tx, &self.pending, &[character_id])?;
        tx_require_character(&tx, character_id)?;

        let current_issued: i64 = tx
            .query_row(
                "SELECT issued FROM seven_signs_certificates WHERE castleId = ?1 AND cycle = ?2",
                params![i64::from(castle_id), i64::from(cycle)],
                |r| r.get(0),
            )
            .optional()
            .map_err(sql_err)?
            .unwrap_or(0);
        let next_issued = current_issued
            .checked_add(cert_spec.amount)
            .filter(|&v| v >= 0 && v <= max_cap)
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "certificate issuance cap exceeded",
                )
            })?;

        if adena_cost > 0 {
            tx_debit_adena(&tx, character_id, adena_cost)?;
        }
        let added = tx_add_item(&tx, world_data.as_deref(), character_id, cert_spec)?;
        tx.execute(
            "INSERT INTO seven_signs_certificates (castleId, cycle, issued) VALUES (?1, ?2, ?3) \
             ON CONFLICT(castleId, cycle) DO UPDATE SET issued = excluded.issued",
            params![i64::from(castle_id), i64::from(cycle), next_issued],
        )
        .map_err(sql_err)?;

        tx.commit().map_err(sql_err)?;
        self.pending.remove(&character_id);
        Ok((next_issued, added))
    }

    /// Loads persisted festival high scores for `cycle`: `(bracket, side, score, members)`.
    pub fn load_festival_scores(&self, cycle: i32) -> io::Result<Vec<(u8, u8, i64, Vec<i64>)>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT bracket, side, score, membersJson FROM seven_signs_festival_scores \
                 WHERE cycle = ?1 ORDER BY bracket, side",
            )
            .map_err(sql_err)?;
        let rows = stmt
            .query_map(params![i64::from(cycle)], |r| {
                let bracket: i64 = r.get(0)?;
                let side: i64 = r.get(1)?;
                let score: i64 = r.get(2)?;
                let members_json: String = r.get(3)?;
                Ok((bracket, side, score, members_json))
            })
            .map_err(sql_err)?;
        let mut out = Vec::new();
        for row in rows {
            let (bracket, side, score, members_json) = row.map_err(sql_err)?;
            let members: Vec<i64> = serde_json::from_str(&members_json).unwrap_or_default();
            if let (Ok(b), Ok(s)) = (u8::try_from(bracket), u8::try_from(side)) {
                out.push((b, s, score.max(0), members));
            }
        }
        Ok(out)
    }

    /// Records a festival high score for `(cycle, bracket, side)` inside an `IMMEDIATE` tx.
    /// Replaces the existing record only if `score` is strictly higher. Returns `true` if updated.
    pub fn record_festival_score(
        &mut self,
        cycle: i32,
        bracket: u8,
        side: u8,
        score: i64,
        members: &[i64],
        updated_at: i64,
    ) -> io::Result<bool> {
        if score <= 0 {
            return Ok(false);
        }
        let members_json = serde_json::to_string(members).map_err(|e| {
            io::Error::new(io::ErrorKind::InvalidInput, format!("serialize members: {e}"))
        })?;
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        let existing: Option<i64> = tx
            .query_row(
                "SELECT score FROM seven_signs_festival_scores \
                 WHERE cycle = ?1 AND bracket = ?2 AND side = ?3",
                params![i64::from(cycle), i64::from(bracket), i64::from(side)],
                |r| r.get(0),
            )
            .optional()
            .map_err(sql_err)?;
        if existing.is_some_and(|prev| prev >= score) {
            return Ok(false);
        }
        tx.execute(
            "INSERT INTO seven_signs_festival_scores (cycle, bracket, side, score, membersJson, updatedAt) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6) \
             ON CONFLICT(cycle, bracket, side) DO UPDATE SET \
                score = excluded.score, \
                membersJson = excluded.membersJson, \
                updatedAt = excluded.updatedAt",
            params![
                i64::from(cycle),
                i64::from(bracket),
                i64::from(side),
                score,
                members_json,
                updated_at
            ],
        )
        .map_err(sql_err)?;
        tx.commit().map_err(sql_err)?;
        Ok(true)
    }

    /// Loads persisted festival prize pots for `cycle`: `(bracket, pot)`.
    pub fn load_festival_pots(&self, cycle: i32) -> io::Result<Vec<(u8, i64)>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT bracket, pot FROM seven_signs_festival_pots \
                 WHERE cycle = ?1 ORDER BY bracket",
            )
            .map_err(sql_err)?;
        let rows = stmt
            .query_map(params![i64::from(cycle)], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))
            })
            .map_err(sql_err)?;
        let mut out = Vec::new();
        for row in rows {
            let (bracket, pot) = row.map_err(sql_err)?;
            if let Ok(b) = u8::try_from(bracket) {
                out.push((b, pot.max(0)));
            }
        }
        Ok(out)
    }

    /// Atomically debits festival entry seal stones and credits `seven_signs_festival_pots`
    /// inside a single `IMMEDIATE` transaction. Returns the updated pot total.
    pub fn register_festival_fee_and_pot(
        &mut self,
        character_id: i64,
        cycle: i32,
        bracket: u8,
        stones_taken: &[(u32, i64)],
        pot_delta: i64,
    ) -> io::Result<i64> {
        if pot_delta < 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "negative festival pot delta",
            ));
        }
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        flush_pending_chars_in_tx(&tx, &self.pending, &[character_id])?;
        tx_require_character(&tx, character_id)?;

        for &(self_id, amount) in stones_taken {
            tx_debit_by_self_id(&tx, character_id, self_id, amount)?;
        }
        let prev_pot: i64 = tx
            .query_row(
                "SELECT pot FROM seven_signs_festival_pots WHERE cycle = ?1 AND bracket = ?2",
                params![i64::from(cycle), i64::from(bracket)],
                |r| r.get(0),
            )
            .optional()
            .map_err(sql_err)?
            .unwrap_or(0);
        let next_pot = prev_pot.saturating_add(pot_delta);
        tx.execute(
            "INSERT INTO seven_signs_festival_pots (cycle, bracket, pot) VALUES (?1, ?2, ?3) \
             ON CONFLICT(cycle, bracket) DO UPDATE SET pot = excluded.pot",
            params![i64::from(cycle), i64::from(bracket), next_pot],
        )
        .map_err(sql_err)?;

        tx.commit().map_err(sql_err)?;
        self.pending.remove(&character_id);
        Ok(next_pot)
    }

    /// Atomically debits Blood Offerings and updates `seven_signs_festival_scores` (only if
    /// `next_round_score` strictly exceeds the existing high score) inside one `IMMEDIATE` tx.
    /// Returns `true` when the cycle high score was updated.
    #[allow(clippy::too_many_arguments)]
    pub fn submit_festival_offerings(
        &mut self,
        character_id: i64,
        cycle: i32,
        bracket: u8,
        side: u8,
        offering_item_id: u32,
        delta: i64,
        next_round_score: i64,
        members: &[i64],
        updated_at: i64,
    ) -> io::Result<bool> {
        if delta <= 0 || next_round_score <= 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid festival offering submission",
            ));
        }
        let members_json = serde_json::to_string(members).map_err(|e| {
            io::Error::new(io::ErrorKind::InvalidInput, format!("serialize members: {e}"))
        })?;
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        flush_pending_chars_in_tx(&tx, &self.pending, &[character_id])?;
        tx_require_character(&tx, character_id)?;

        tx_debit_by_self_id(&tx, character_id, offering_item_id, delta)?;

        let existing: Option<i64> = tx
            .query_row(
                "SELECT score FROM seven_signs_festival_scores \
                 WHERE cycle = ?1 AND bracket = ?2 AND side = ?3",
                params![i64::from(cycle), i64::from(bracket), i64::from(side)],
                |r| r.get(0),
            )
            .optional()
            .map_err(sql_err)?;
        let updated = if existing.is_some_and(|prev| prev >= next_round_score) {
            false
        } else {
            tx.execute(
                "INSERT INTO seven_signs_festival_scores (cycle, bracket, side, score, membersJson, updatedAt) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6) \
                 ON CONFLICT(cycle, bracket, side) DO UPDATE SET \
                    score = excluded.score, \
                    membersJson = excluded.membersJson, \
                    updatedAt = excluded.updatedAt",
                params![
                    i64::from(cycle),
                    i64::from(bracket),
                    i64::from(side),
                    next_round_score,
                    members_json,
                    updated_at
                ],
            )
            .map_err(sql_err)?;
            true
        };
        tx.commit().map_err(sql_err)?;
        self.pending.remove(&character_id);
        Ok(updated)
    }

    /// Persists winning-side festival prize shares and updates the residual pot atomically.
    pub fn upsert_festival_prizes(
        &mut self,
        cycle: i32,
        bracket: u8,
        shares: &[(i64, i64)],
        residual_pot: Option<i64>,
    ) -> io::Result<()> {
        if shares.is_empty() && residual_pot.is_none() {
            return Ok(());
        }
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        for &(char_id, amount) in shares {
            if amount <= 0 {
                continue;
            }
            tx.execute(
                "INSERT INTO seven_signs_festival_prizes (cycle, bracket, characterId, amount, claimed) \
                 VALUES (?1, ?2, ?3, ?4, 0) \
                 ON CONFLICT(cycle, bracket, characterId) DO NOTHING",
                params![i64::from(cycle), i64::from(bracket), char_id, amount],
            )
            .map_err(sql_err)?;
        }
        if let Some(pot) = residual_pot {
            tx.execute(
                "INSERT INTO seven_signs_festival_pots (cycle, bracket, pot) VALUES (?1, ?2, ?3) \
                 ON CONFLICT(cycle, bracket) DO UPDATE SET pot = excluded.pot",
                params![i64::from(cycle), i64::from(bracket), pot.max(0)],
            )
            .map_err(sql_err)?;
        }
        tx.commit().map_err(sql_err)?;
        Ok(())
    }

    /// Atomically persists a full cross-bracket festival pool payout batch
    /// (winning bracket prize shares and all updated/zeroed bracket pots) in a
    /// single `IMMEDIATE` transaction.
    pub fn upsert_festival_prizes_batch_atomic(
        &mut self,
        cycle: i32,
        payouts: &[(u8, Vec<(i64, i64)>)],
        residual_pots: &[(u8, i64)],
    ) -> io::Result<()> {
        if payouts.is_empty() && residual_pots.is_empty() {
            return Ok(());
        }
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        for (bracket, shares) in payouts {
            for &(char_id, amount) in shares {
                if amount <= 0 {
                    continue;
                }
                tx.execute(
                    "INSERT INTO seven_signs_festival_prizes (cycle, bracket, characterId, amount, claimed) \
                     VALUES (?1, ?2, ?3, ?4, 0) \
                     ON CONFLICT(cycle, bracket, characterId) DO NOTHING",
                    params![i64::from(cycle), i64::from(*bracket), char_id, amount],
                )
                .map_err(sql_err)?;
            }
        }
        for &(bracket, pot) in residual_pots {
            tx.execute(
                "INSERT INTO seven_signs_festival_pots (cycle, bracket, pot) VALUES (?1, ?2, ?3) \
                 ON CONFLICT(cycle, bracket) DO UPDATE SET pot = excluded.pot",
                params![i64::from(cycle), i64::from(bracket), pot.max(0)],
            )
            .map_err(sql_err)?;
        }
        tx.commit().map_err(sql_err)?;
        Ok(())
    }

    /// Returns total unclaimed festival prize Ancient Adena across all cycles for `character_id`.
    pub fn pending_festival_prize_total(&self, character_id: i64) -> io::Result<i64> {
        let total: Option<i64> = self
            .conn
            .query_row(
                "SELECT COALESCE(SUM(amount), 0) FROM seven_signs_festival_prizes \
                 WHERE characterId = ?1 AND claimed = 0",
                params![character_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(sql_err)?;
        Ok(total.unwrap_or(0).max(0))
    }

    /// Atomically marks all unclaimed festival prizes for `character_id` (across all cycles)
    /// claimed and credits Ancient Adena (`aa_spec.self_id`) in `i32::MAX`-safe chunks inside
    /// a single `IMMEDIATE` transaction.
    pub fn claim_festival_prizes(
        &mut self,
        character_id: i64,
        aa_spec: AddItemSpec,
    ) -> io::Result<i64> {
        let world_data = self.world_data.clone();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        flush_pending_chars_in_tx(&tx, &self.pending, &[character_id])?;
        tx_require_character(&tx, character_id)?;

        let total: i64 = tx
            .query_row(
                "SELECT COALESCE(SUM(amount), 0) FROM seven_signs_festival_prizes \
                 WHERE characterId = ?1 AND claimed = 0",
                params![character_id],
                |r| r.get(0),
            )
            .map_err(sql_err)?;
        if total <= 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "no claimable festival prize",
            ));
        }
        let changed = tx
            .execute(
                "UPDATE seven_signs_festival_prizes SET claimed = 1 \
                 WHERE characterId = ?1 AND claimed = 0",
                params![character_id],
            )
            .map_err(sql_err)?;
        if changed == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "no claimable festival prize",
            ));
        }
        let max_stack = i64::from(i32::MAX);
        let mut remaining = total;
        while remaining > 0 {
            let chunk = remaining.min(max_stack);
            let mut spec = aa_spec.clone();
            spec.amount = chunk;
            if spec.stackable && remaining < total {
                // Insert overflow stack row directly when exceeding single i32::MAX stack.
                tx.execute(
                    "INSERT INTO items (characterId, selfId, name, amount, enchant, equipped, slot) \
                     VALUES (?1, ?2, ?3, ?4, 0, 0, 0)",
                    params![character_id, i64::from(spec.self_id), spec.name, chunk],
                )
                .map_err(sql_err)?;
            } else {
                tx_add_item(&tx, world_data.as_deref(), character_id, spec)?;
            }
            remaining -= chunk;
        }
        tx.commit().map_err(sql_err)?;
        self.pending.remove(&character_id);
        Ok(total)
    }

    /// Reads or initializes persisted Olympiad calendar bounds and weekly bonus step.
    /// Returns `(cycle_start_ms, cycle_end_ms, weekly_bonus_step)`.
    pub fn ensure_olympiad_cycle_window_ms(
        &mut self,
        default_start_ms: i64,
        default_end_ms: i64,
    ) -> io::Result<(i64, i64, i64)> {
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        let read_meta = |key: &str| -> io::Result<Option<i64>> {
            tx.query_row(
                "SELECT value FROM olympiad_meta WHERE key = ?1",
                params![key],
                |r| r.get(0),
            )
            .optional()
            .map_err(sql_err)
        };
        let start_ms = match read_meta("cycle_start_ms")? {
            Some(v) => v,
            None => {
                tx.execute(
                    "INSERT INTO olympiad_meta (key, value) VALUES ('cycle_start_ms', ?1) \
                     ON CONFLICT(key) DO NOTHING",
                    params![default_start_ms],
                )
                .map_err(sql_err)?;
                default_start_ms
            }
        };
        let end_ms = match read_meta("cycle_end_ms")? {
            Some(v) => v,
            None => {
                tx.execute(
                    "INSERT INTO olympiad_meta (key, value) VALUES ('cycle_end_ms', ?1) \
                     ON CONFLICT(key) DO NOTHING",
                    params![default_end_ms],
                )
                .map_err(sql_err)?;
                default_end_ms
            }
        };
        let bonus_step = match read_meta("weekly_bonus_step")? {
            Some(v) => v.max(0),
            None => {
                tx.execute(
                    "INSERT INTO olympiad_meta (key, value) VALUES ('weekly_bonus_step', 0) \
                     ON CONFLICT(key) DO NOTHING",
                    [],
                )
                .map_err(sql_err)?;
                0
            }
        };
        tx.commit().map_err(sql_err)?;
        Ok((start_ms, end_ms, bonus_step))
    }

    /// Atomically applies overdue weekly Olympiad bonus points (`+3` per week up to 4)
    /// to every Noblesse character, advancing `olympiad_meta(weekly_bonus_step)` in the
    /// same `IMMEDIATE` transaction so restarts never double-award.
    pub fn apply_olympiad_weekly_bonus_atomic(
        &mut self,
        target_step: i64,
        bonus_per_step: i64,
        now_ms: i64,
    ) -> io::Result<i64> {
        if target_step <= 0 || bonus_per_step <= 0 {
            return Ok(0);
        }
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        let current_step: i64 = tx
            .query_row(
                "SELECT value FROM olympiad_meta WHERE key = 'weekly_bonus_step'",
                [],
                |r| r.get(0),
            )
            .optional()
            .map_err(sql_err)?
            .unwrap_or(0)
            .max(0);
        let capped_target = target_step.min(4);
        if capped_target <= current_step {
            tx.commit().map_err(sql_err)?;
            return Ok(current_step);
        }
        let steps = capped_target - current_step;
        let delta = steps.saturating_mul(bonus_per_step);
        tx.execute(
            "UPDATE olympiad_nobles \
             SET olympiad_points = MIN(?1, olympiad_points + ?2), updated_at = ?3 \
             WHERE is_noblesse = 1",
            params![i64::from(i32::MAX), delta, now_ms],
        )
        .map_err(sql_err)?;
        tx.execute(
            "INSERT INTO olympiad_meta (key, value) VALUES ('weekly_bonus_step', ?1) \
             ON CONFLICT(key) DO UPDATE SET value = ?1",
            params![capped_target],
        )
        .map_err(sql_err)?;
        tx.commit().map_err(sql_err)?;
        Ok(capped_target)
    }

    /// Unequips any currently equipped C4 Hero weapons (`6611..=6621`) for `char_id`
    /// inside an `IMMEDIATE` transaction without deleting them. Returns `true` if changed.
    pub fn unequip_hero_weapons_atomic(&mut self, char_id: i64) -> io::Result<bool> {
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        flush_pending_chars_in_tx(&tx, &self.pending, &[char_id])?;
        let changed = tx
            .execute(
                "UPDATE items SET equipped = 0 \
                 WHERE characterId = ?1 AND equipped != 0 AND selfId BETWEEN ?2 AND ?3",
                params![
                    char_id,
                    l2_siege_core::olympiad::HERO_WEAPON_ID_MIN,
                    l2_siege_core::olympiad::HERO_WEAPON_ID_MAX,
                ],
            )
            .map_err(sql_err)?;
        tx.commit().map_err(sql_err)?;
        if changed > 0 {
            self.pending.remove(&char_id);
        }
        Ok(changed > 0)
    }

    /// Reads or initializes the persisted monthly Olympiad cycle end epoch (ms).
    pub fn ensure_olympiad_cycle_end_ms(&mut self, default_end_ms: i64) -> io::Result<i64> {
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        let val: Option<i64> = tx
            .query_row(
                "SELECT value FROM olympiad_meta WHERE key = 'cycle_end_ms'",
                [],
                |r| r.get(0),
            )
            .optional()
            .map_err(sql_err)?;
        let resolved = match val {
            Some(ms) => ms,
            None => {
                tx.execute(
                    "INSERT INTO olympiad_meta (key, value) VALUES ('cycle_end_ms', ?1) \
                     ON CONFLICT(key) DO NOTHING",
                    params![default_end_ms],
                )
                .map_err(sql_err)?;
                default_end_ms
            }
        };
        tx.commit().map_err(sql_err)?;
        Ok(resolved)
    }

    /// Reads the persisted Olympiad cycle counter (defaults to `1`).
    pub fn olympiad_current_cycle(&self) -> io::Result<i64> {
        let val: Option<i64> = self
            .conn
            .query_row(
                "SELECT value FROM olympiad_meta WHERE key = 'current_cycle'",
                [],
                |r| r.get(0),
            )
            .optional()
            .map_err(sql_err)?;
        Ok(val.unwrap_or(1).max(1))
    }

    /// Fetches one `olympiad_nobles` row by character ID.
    pub fn olympiad_noble(&self, char_id: i64) -> io::Result<Option<OlympiadNobleRow>> {
        self.conn
            .query_row(
                "SELECT char_id, class_id, char_name, olympiad_points, competitions_done, \
                 competitions_won, competitions_lost, is_noblesse, hero_cycle, hero_win_count, \
                 previous_point, standby_bonus_claimed_cycle, updated_at \
                 FROM olympiad_nobles WHERE char_id = ?1",
                params![char_id],
                row_to_olympiad_noble,
            )
            .optional()
            .map_err(sql_err)
    }

    /// Lists all `olympiad_nobles` rows ordered by points descending.
    pub fn list_olympiad_nobles(&self) -> io::Result<Vec<OlympiadNobleRow>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT char_id, class_id, char_name, olympiad_points, competitions_done, \
                 competitions_won, competitions_lost, is_noblesse, hero_cycle, hero_win_count, \
                 previous_point, standby_bonus_claimed_cycle, updated_at \
                 FROM olympiad_nobles ORDER BY olympiad_points DESC, competitions_done DESC, char_id ASC",
            )
            .map_err(sql_err)?;
        let rows = stmt
            .query_map([], row_to_olympiad_noble)
            .map_err(sql_err)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(sql_err)
    }

    /// Fetches one `heroes` row by character ID.
    pub fn hero_by_char(&self, char_id: i64) -> io::Result<Option<HeroRow>> {
        self.conn
            .query_row(
                "SELECT char_id, class_id, char_name, cycle, stand_by, abilities_active, \
                 weapon_item_id, win_count, updated_at \
                 FROM heroes WHERE char_id = ?1",
                params![char_id],
                row_to_hero,
            )
            .optional()
            .map_err(sql_err)
    }

    /// Lists all current `heroes` rows ordered by class ID.
    pub fn list_heroes(&self) -> io::Result<Vec<HeroRow>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT char_id, class_id, char_name, cycle, stand_by, abilities_active, \
                 weapon_item_id, win_count, updated_at \
                 FROM heroes ORDER BY class_id ASC, char_id ASC",
            )
            .map_err(sql_err)?;
        let rows = stmt.query_map([], row_to_hero).map_err(sql_err)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(sql_err)
    }

    /// Lists recorded `olympiad_fights`, optionally filtered by `cycle`.
    pub fn list_olympiad_fights(&self, cycle: Option<i64>) -> io::Result<Vec<OlympiadFightRow>> {
        let sql = if cycle.is_some() {
            "SELECT id, cycle, fight_type, char_a_id, char_b_id, winner_id, point_delta, \
             started_at, ended_at FROM olympiad_fights WHERE cycle = ?1 ORDER BY id ASC"
        } else {
            "SELECT id, cycle, fight_type, char_a_id, char_b_id, winner_id, point_delta, \
             started_at, ended_at FROM olympiad_fights ORDER BY id ASC"
        };
        let mut stmt = self.conn.prepare(sql).map_err(sql_err)?;
        let mapped = if let Some(c) = cycle {
            stmt.query_map(params![c], row_to_olympiad_fight)
        } else {
            stmt.query_map([], row_to_olympiad_fight)
        }
        .map_err(sql_err)?;
        mapped.collect::<Result<Vec<_>, _>>().map_err(sql_err)
    }

    /// Atomically evaluates and persists a Noblesse grant via
    /// `l2_siege_core::olympiad::evaluate_noblesse_grant`, initializing `olympiad_nobles`
    /// with `OLYMPIAD_INITIAL_POINTS` and granting missing Noblesse skills in one
    /// `IMMEDIATE` transaction. Returns `(eligible, granted_status, row)`.
    #[allow(clippy::too_many_arguments)]
    pub fn grant_noblesse_atomic(
        &mut self,
        params: &l2_siege_core::olympiad::NoblesseParams,
        char_id: i64,
        class_id: i32,
        char_name: &str,
        subclass_level: i64,
        third_class: bool,
        path_quest_done: bool,
        skills_to_grant: &[NewSkillSpec],
        now_ms: i64,
    ) -> io::Result<(bool, bool, OlympiadNobleRow)> {
        let world_data = self.world_data.clone();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        flush_pending_chars_in_tx(&tx, &self.pending, &[char_id])?;
        tx_require_character(&tx, char_id)?;

        let existing: Option<OlympiadNobleRow> = tx
            .query_row(
                "SELECT char_id, class_id, char_name, olympiad_points, competitions_done, \
                 competitions_won, competitions_lost, is_noblesse, hero_cycle, hero_win_count, \
                 previous_point, standby_bonus_claimed_cycle, updated_at \
                 FROM olympiad_nobles WHERE char_id = ?1",
                params![char_id],
                row_to_olympiad_noble,
            )
            .optional()
            .map_err(sql_err)?;
        let existing_status = existing.as_ref().is_some_and(|r| r.is_noblesse);
        let (eligible, granted) = l2_siege_core::olympiad::evaluate_noblesse_grant(
            params,
            subclass_level,
            third_class,
            path_quest_done,
            existing_status,
        );

        let row = if granted {
            if let Some(mut cur) = existing {
                if !cur.is_noblesse {
                    tx.execute(
                        "UPDATE olympiad_nobles SET is_noblesse = 1, class_id = ?1, \
                         char_name = ?2, updated_at = ?3 WHERE char_id = ?4",
                        params![i64::from(class_id), char_name, now_ms, char_id],
                    )
                    .map_err(sql_err)?;
                    cur.is_noblesse = true;
                    cur.class_id = i64::from(class_id);
                    cur.char_name = char_name.to_string();
                    cur.updated_at = now_ms;
                }
                cur
            } else {
                let init_pts = l2_siege_core::olympiad::OLYMPIAD_INITIAL_POINTS;
                tx.execute(
                    "INSERT INTO olympiad_nobles \
                     (char_id, class_id, char_name, olympiad_points, competitions_done, \
                      competitions_won, competitions_lost, is_noblesse, hero_cycle, \
                      hero_win_count, previous_point, standby_bonus_claimed_cycle, updated_at) \
                     VALUES (?1, ?2, ?3, ?4, 0, 0, 0, 1, 0, 0, 0, 0, ?5)",
                    params![char_id, i64::from(class_id), char_name, init_pts, now_ms],
                )
                .map_err(sql_err)?;
                OlympiadNobleRow {
                    char_id,
                    class_id: i64::from(class_id),
                    char_name: char_name.to_string(),
                    olympiad_points: init_pts,
                    competitions_done: 0,
                    competitions_won: 0,
                    competitions_lost: 0,
                    is_noblesse: true,
                    hero_cycle: 0,
                    hero_win_count: 0,
                    previous_point: 0,
                    standby_bonus_claimed_cycle: 0,
                    updated_at: now_ms,
                }
            }
        } else if let Some(cur) = existing {
            cur
        } else {
            OlympiadNobleRow {
                char_id,
                class_id: i64::from(class_id),
                char_name: char_name.to_string(),
                olympiad_points: 0,
                competitions_done: 0,
                competitions_won: 0,
                competitions_lost: 0,
                is_noblesse: false,
                hero_cycle: 0,
                hero_win_count: 0,
                previous_point: 0,
                standby_bonus_claimed_cycle: 0,
                updated_at: now_ms,
            }
        };

        if granted && !existing_status {
            for sk in skills_to_grant {
                tx.execute(
                    "INSERT INTO skills (characterId, selfId, name, passive, level) \
                     VALUES (?1, ?2, ?3, ?4, ?5) \
                     ON CONFLICT(characterId, selfId) DO NOTHING",
                    params![
                        char_id,
                        i64::from(sk.self_id),
                        sk.name,
                        i64::from(sk.passive),
                        i64::from(sk.level),
                    ],
                )
                .map_err(sql_err)?;
            }
            let has_tiara: i64 = tx
                .query_row(
                    "SELECT COUNT(*) FROM items WHERE characterId = ?1 AND selfId = ?2 AND amount > 0",
                    params![char_id, l2_siege_core::olympiad::NOBLESSE_TIARA_ITEM_ID],
                    |r| r.get(0),
                )
                .map_err(sql_err)?;
            if has_tiara == 0 {
                tx_add_item(
                    &tx,
                    world_data.as_deref(),
                    char_id,
                    AddItemSpec {
                        self_id: u32::try_from(l2_siege_core::olympiad::NOBLESSE_TIARA_ITEM_ID).map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid Noblesse Tiara id"))?,
                        name: "Noblesse Tiara".to_string(),
                        amount: 1,
                        enchant: 0,
                        slot: 0,
                        stackable: false,
                    },
                )?;
            }
        }

        tx.commit().map_err(sql_err)?;
        self.pending.remove(&char_id);
        Ok((eligible, granted, row))
    }

    /// Ensures an `olympiad_nobles` row exists for an existing character (initializes with
    /// `OLYMPIAD_INITIAL_POINTS` on insert) inside a single `IMMEDIATE` transaction.
    pub fn ensure_olympiad_noble_atomic(
        &mut self,
        char_id: i64,
        class_id: i32,
        char_name: &str,
        is_noblesse: bool,
        now_ms: i64,
    ) -> io::Result<OlympiadNobleRow> {
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        tx_require_character(&tx, char_id)?;
        let existing: Option<OlympiadNobleRow> = tx
            .query_row(
                "SELECT char_id, class_id, char_name, olympiad_points, competitions_done, \
                 competitions_won, competitions_lost, is_noblesse, hero_cycle, hero_win_count, \
                 previous_point, standby_bonus_claimed_cycle, updated_at \
                 FROM olympiad_nobles WHERE char_id = ?1",
                params![char_id],
                row_to_olympiad_noble,
            )
            .optional()
            .map_err(sql_err)?;
        let row = if let Some(mut cur) = existing {
            if is_noblesse && !cur.is_noblesse {
                tx.execute(
                    "UPDATE olympiad_nobles SET is_noblesse = 1, class_id = ?1, \
                     char_name = ?2, updated_at = ?3 WHERE char_id = ?4",
                    params![i64::from(class_id), char_name, now_ms, char_id],
                )
                .map_err(sql_err)?;
                cur.is_noblesse = true;
                cur.class_id = i64::from(class_id);
                cur.char_name = char_name.to_string();
                cur.updated_at = now_ms;
            }
            cur
        } else {
            let init_pts = l2_siege_core::olympiad::OLYMPIAD_INITIAL_POINTS;
            tx.execute(
                "INSERT INTO olympiad_nobles \
                 (char_id, class_id, char_name, olympiad_points, competitions_done, \
                  competitions_won, competitions_lost, is_noblesse, hero_cycle, \
                  hero_win_count, previous_point, standby_bonus_claimed_cycle, updated_at) \
                 VALUES (?1, ?2, ?3, ?4, 0, 0, 0, ?5, 0, 0, 0, 0, ?6)",
                params![
                    char_id,
                    i64::from(class_id),
                    char_name,
                    init_pts,
                    i64::from(is_noblesse),
                    now_ms,
                ],
            )
            .map_err(sql_err)?;
            OlympiadNobleRow {
                char_id,
                class_id: i64::from(class_id),
                char_name: char_name.to_string(),
                olympiad_points: init_pts,
                competitions_done: 0,
                competitions_won: 0,
                competitions_lost: 0,
                is_noblesse,
                hero_cycle: 0,
                hero_win_count: 0,
                previous_point: 0,
                standby_bonus_claimed_cycle: 0,
                updated_at: now_ms,
            }
        };
        tx.commit().map_err(sql_err)?;
        Ok(row)
    }

    /// Atomically settles one Olympiad match via `l2_siege_core::olympiad::olympiad_point_transfer`,
    /// updating both participants' `olympiad_nobles` rows and inserting the `olympiad_fights` record
    /// inside a single `IMMEDIATE` transaction. Returns `(delta, winner_or_a_after, loser_or_b_after)`.
    /// Returns `true` when SQLite table `table` exists in this store.
    pub fn has_table(&self, table: &str) -> bool {
        self.conn
            .query_row(
                "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1",
                params![table],
                |_| Ok(()),
            )
            .optional()
            .ok()
            .flatten()
            .is_some()
    }

    #[allow(clippy::too_many_arguments)]
    pub fn settle_olympiad_match_atomic(
        &mut self,
        cycle: i64,
        fight_type: &str,
        char_a_id: i64,
        char_b_id: i64,
        winner_id: Option<i64>,
        divisor: i64,
        started_at: i64,
        ended_at: i64,
    ) -> io::Result<(i64, i64, i64)> {
        self.settle_olympiad_match_with_reward_atomic(
            cycle,
            fight_type,
            char_a_id,
            char_b_id,
            winner_id,
            divisor,
            started_at,
            ended_at,
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn settle_olympiad_match_with_reward_atomic(
        &mut self,
        cycle: i64,
        fight_type: &str,
        char_a_id: i64,
        char_b_id: i64,
        winner_id: Option<i64>,
        divisor: i64,
        started_at: i64,
        ended_at: i64,
        gate_pass_reward: Option<(u32, &str, i64)>,
    ) -> io::Result<(i64, i64, i64)> {
        if char_a_id == char_b_id {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "olympiad match participants must be distinct",
            ));
        }
        let world_data = self.world_data.clone();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        let load_pts = |cid: i64| -> io::Result<i64> {
            tx.query_row(
                "SELECT olympiad_points FROM olympiad_nobles WHERE char_id = ?1",
                params![cid],
                |r| r.get(0),
            )
            .optional()
            .map_err(sql_err)?
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::NotFound,
                    format!("olympiad noble row missing for char_id={cid}"),
                )
            })
        };
        let pts_a = load_pts(char_a_id)?;
        let pts_b = load_pts(char_b_id)?;

        let mut rewarded_winner = None;
        let (delta, after_w_or_a, after_l_or_b) = match winner_id {
            Some(wid) if wid == char_a_id || wid == char_b_id => {
                let (lid, w_pts, l_pts) = if wid == char_a_id {
                    (char_b_id, pts_a, pts_b)
                } else {
                    (char_a_id, pts_b, pts_a)
                };
                let (delta, w_after, l_after) =
                    l2_siege_core::olympiad::olympiad_point_transfer(w_pts, l_pts, divisor);
                tx.execute(
                    "UPDATE olympiad_nobles SET olympiad_points = ?1, \
                     competitions_done = competitions_done + 1, \
                     competitions_won = competitions_won + 1, \
                     updated_at = ?2 WHERE char_id = ?3",
                    params![w_after, ended_at, wid],
                )
                .map_err(sql_err)?;
                tx.execute(
                    "UPDATE olympiad_nobles SET olympiad_points = ?1, \
                     competitions_done = competitions_done + 1, \
                     competitions_lost = competitions_lost + 1, \
                     updated_at = ?2 WHERE char_id = ?3",
                    params![l_after, ended_at, lid],
                )
                .map_err(sql_err)?;
                tx.execute(
                    "INSERT INTO olympiad_fights \
                     (cycle, fight_type, char_a_id, char_b_id, winner_id, point_delta, started_at, ended_at) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                    params![cycle, fight_type, char_a_id, char_b_id, wid, delta, started_at, ended_at],
                )
                .map_err(sql_err)?;
                if let Some((item_id, item_name, amount)) = gate_pass_reward.filter(|&(_, _, n)| n > 0) {
                    flush_pending_chars_in_tx(&tx, &self.pending, &[wid])?;
                    tx_add_item(
                        &tx,
                        world_data.as_deref(),
                        wid,
                        AddItemSpec {
                            self_id: item_id,
                            name: item_name.to_string(),
                            amount,
                            enchant: 0,
                            slot: 0,
                            stackable: true,
                        },
                    )?;
                    rewarded_winner = Some(wid);
                }
                (delta, w_after, l_after)
            }
            None => {
                tx.execute(
                    "UPDATE olympiad_nobles SET competitions_done = competitions_done + 1, \
                     updated_at = ?1 WHERE char_id IN (?2, ?3)",
                    params![ended_at, char_a_id, char_b_id],
                )
                .map_err(sql_err)?;
                tx.execute(
                    "INSERT INTO olympiad_fights \
                     (cycle, fight_type, char_a_id, char_b_id, winner_id, point_delta, started_at, ended_at) \
                     VALUES (?1, ?2, ?3, ?4, NULL, 0, ?5, ?6)",
                    params![cycle, fight_type, char_a_id, char_b_id, started_at, ended_at],
                )
                .map_err(sql_err)?;
                (0, pts_a, pts_b)
            }
            Some(_) => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "olympiad winner must be a match participant",
                ));
            }
        };

        tx.commit().map_err(sql_err)?;
        if let Some(wid) = rewarded_winner {
            self.pending.remove(&wid);
        }
        Ok((delta, after_w_or_a, after_l_or_b))
    }

    /// Atomically exchanges Olympiad points for Noblesse Gate Passes (`6651`) via
    /// `l2_siege_core::olympiad::olympiad_point_exchange` inside a single `IMMEDIATE`
    /// transaction. Rejects `points <= OLYMPIAD_EXCHANGE_THRESHOLD` (`40`), full bag,
    /// or weight overflow, rolling back all changes on error.
    pub fn exchange_olympiad_points_atomic(
        &mut self,
        char_id: i64,
        gate_pass_item_id: u32,
        gate_pass_name: &str,
        max_slots: usize,
        max_load: f64,
        unit_weight: f64,
        now_ms: i64,
    ) -> io::Result<(i64, i64)> {
        let world_data = self.world_data.clone();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        flush_pending_chars_in_tx(&tx, &self.pending, &[char_id])?;
        tx_require_character(&tx, char_id)?;

        let points: i64 = tx
            .query_row(
                "SELECT olympiad_points FROM olympiad_nobles WHERE char_id = ?1",
                params![char_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(sql_err)?
            .ok_or_else(|| {
                io::Error::new(io::ErrorKind::NotFound, "character is not an olympiad noble")
            })?;
        let (can_exchange, exchangeable_points, gate_passes) =
            l2_siege_core::olympiad::olympiad_point_exchange(points);
        if !can_exchange || exchangeable_points <= 0 || gate_passes <= 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "olympiad points must exceed 40 to exchange for Noblesse Gate Passes",
            ));
        }

        // Check exact slot availability including i32::MAX overflow stack splitting.
        tx_check_stackable_slots(&tx, char_id, gate_pass_item_id, gate_passes, max_slots)?;
        if unit_weight > 0.0 && max_load > 0.0 {
            let cur_load = tx_character_load(&tx, world_data.as_deref(), char_id)?;
            if cur_load + unit_weight * (gate_passes as f64) > max_load {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "weight limit exceeded",
                ));
            }
        }

        let new_points = points - exchangeable_points;
        let updated = tx
            .execute(
                "UPDATE olympiad_nobles SET olympiad_points = ?1, updated_at = ?2 \
                 WHERE char_id = ?3 AND olympiad_points = ?4",
                params![new_points, now_ms, char_id, points],
            )
            .map_err(sql_err)?;
        if updated != 1 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "olympiad points changed concurrently",
            ));
        }
        tx_add_stackable_i32_safe(
            &tx,
            world_data.as_deref(),
            char_id,
            gate_pass_item_id,
            gate_pass_name,
            gate_passes,
        )?;
        tx.commit().map_err(sql_err)?;
        self.pending.remove(&char_id);
        Ok((exchangeable_points, gate_passes))
    }

    /// Atomically claims the Hero / standby Gate Pass bonus via
    /// `l2_siege_core::olympiad::olympiad_hero_standby_bonus` inside a single
    /// `IMMEDIATE` transaction (at most once per hero cycle).
    pub fn claim_hero_standby_bonus_atomic(
        &mut self,
        char_id: i64,
        promotion_enabled: bool,
        gate_pass_item_id: u32,
        gate_pass_name: &str,
        max_slots: usize,
        now_ms: i64,
    ) -> io::Result<i64> {
        let world_data = self.world_data.clone();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        flush_pending_chars_in_tx(&tx, &self.pending, &[char_id])?;
        tx_require_character(&tx, char_id)?;

        let hero = tx
            .query_row(
                "SELECT char_id, class_id, char_name, cycle, stand_by, abilities_active, \
                 weapon_item_id, win_count, updated_at FROM heroes WHERE char_id = ?1",
                params![char_id],
                row_to_hero,
            )
            .optional()
            .map_err(sql_err)?;
        let Some(hero_row) = hero else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "character is not a hero",
            ));
        };
        let (eligible, active, passes) = l2_siege_core::olympiad::olympiad_hero_standby_bonus(
            promotion_enabled,
            true,
            hero_row.stand_by,
        );
        if !eligible || !active || passes <= 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "hero standby bonus is not active",
            ));
        }

        let claimed_cycle: i64 = tx
            .query_row(
                "SELECT standby_bonus_claimed_cycle FROM olympiad_nobles WHERE char_id = ?1",
                params![char_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(sql_err)?
            .unwrap_or(0);
        if claimed_cycle >= hero_row.cycle {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "hero standby bonus already claimed for this cycle",
            ));
        }

        tx_check_stackable_slots(&tx, char_id, gate_pass_item_id, passes, max_slots)?;

        tx.execute(
            "INSERT INTO olympiad_nobles \
             (char_id, class_id, char_name, olympiad_points, competitions_done, \
              competitions_won, competitions_lost, is_noblesse, hero_cycle, \
              hero_win_count, previous_point, standby_bonus_claimed_cycle, updated_at) \
             VALUES (?1, ?2, ?3, 0, 0, 0, 0, 1, ?4, ?5, 0, ?4, ?6) \
             ON CONFLICT(char_id) DO UPDATE SET standby_bonus_claimed_cycle = ?4, updated_at = ?6",
            params![
                char_id,
                hero_row.class_id,
                hero_row.char_name,
                hero_row.cycle,
                hero_row.win_count,
                now_ms,
            ],
        )
        .map_err(sql_err)?;
        tx_add_stackable_i32_safe(
            &tx,
            world_data.as_deref(),
            char_id,
            gate_pass_item_id,
            gate_pass_name,
            passes,
        )?;
        tx.commit().map_err(sql_err)?;
        self.pending.remove(&char_id);
        Ok(passes)
    }

    /// Atomically runs the monthly Olympiad cycle settlement:
    /// 1. Clears previous cycle heroes via `hero_status_at_cycle_boundary` and impounds
    ///    all Hero weapons (`6611..=6621`) from their inventories.
    /// 2. Selects new Heroes per class via `select_hero_for_class` (exact ties yield no hero).
    /// 3. Resets every noble row via `reset_olympiad_season_row`.
    /// 4. Inserts newly selected Heroes in standby via `award_hero_standby`.
    /// 5. Advances `olympiad_meta('current_cycle')` to `completed_cycle + 1`.
    pub fn settle_olympiad_cycle_atomic(
        &mut self,
        params: &l2_siege_core::olympiad::OlympiadParams,
        now_ms: i64,
    ) -> io::Result<OlympiadCycleSettlement> {
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;

        let completed_cycle: i64 = tx
            .query_row(
                "SELECT value FROM olympiad_meta WHERE key = 'current_cycle'",
                [],
                |r| r.get(0),
            )
            .optional()
            .map_err(sql_err)?
            .unwrap_or(1)
            .max(1);
        let new_cycle = completed_cycle.saturating_add(1);

        // Flush pending hot state for any old hero before deleting weapons.
        let old_heroes: Vec<HeroRow> = {
            let mut stmt = tx
                .prepare(
                    "SELECT char_id, class_id, char_name, cycle, stand_by, abilities_active, \
                     weapon_item_id, win_count, updated_at FROM heroes",
                )
                .map_err(sql_err)?;
            let rows = stmt.query_map([], row_to_hero).map_err(sql_err)?;
            rows.collect::<Result<Vec<_>, _>>().map_err(sql_err)?
        };
        let old_hero_ids: Vec<i64> = old_heroes.iter().map(|h| h.char_id).collect();
        if !old_hero_ids.is_empty() {
            flush_pending_chars_in_tx(&tx, &self.pending, &old_hero_ids)?;
        }

        let mut cleared_hero_ids = Vec::new();
        let mut impounded_weapon_chars = Vec::new();
        for old in &old_heroes {
            let status = l2_siege_core::olympiad::HeroStatus {
                is_hero: true,
                hero_class_id: old.class_id,
                hero_cycle: old.cycle,
                hero_weapon_granted: old.weapon_item_id.is_some(),
                stand_by: old.stand_by,
                abilities_active: old.abilities_active,
            };
            let next = l2_siege_core::olympiad::hero_status_at_cycle_boundary(
                status,
                completed_cycle.min(old.cycle),
            );
            if !next.is_hero {
                let deleted_items = tx
                    .execute(
                        "DELETE FROM items WHERE characterId = ?1 AND selfId BETWEEN ?2 AND ?3",
                        params![
                            old.char_id,
                            l2_siege_core::olympiad::HERO_WEAPON_ID_MIN,
                            l2_siege_core::olympiad::HERO_WEAPON_ID_MAX,
                        ],
                    )
                    .map_err(sql_err)?;
                if deleted_items > 0 {
                    impounded_weapon_chars.push(old.char_id);
                }
                for &sid in l2_siege_core::olympiad::HERO_SKILL_IDS {
                    tx.execute(
                        "DELETE FROM skills WHERE characterId = ?1 AND selfId = ?2",
                        params![old.char_id, i64::from(sid)],
                    )
                    .map_err(sql_err)?;
                    tx.execute(
                        "DELETE FROM character_subclass_skills WHERE characterId = ?1 AND selfId = ?2",
                        params![old.char_id, i64::from(sid)],
                    )
                    .map_err(sql_err)?;
                }
                tx.execute("DELETE FROM heroes WHERE char_id = ?1", params![old.char_id])
                    .map_err(sql_err)?;
                cleared_hero_ids.push(old.char_id);
            }
        }

        // Load all noble rows, flush pending hot state (buffered level-ups), and join inactive base-class snapshot (`active = 0`) falling back to authoritative `characters`.
        let nobles: Vec<OlympiadNobleRow> = {
            let mut stmt = tx
                .prepare(
                    "SELECT char_id, class_id, char_name, olympiad_points, competitions_done, \
                     competitions_won, competitions_lost, is_noblesse, hero_cycle, hero_win_count, \
                     previous_point, standby_bonus_claimed_cycle, updated_at \
                     FROM olympiad_nobles ORDER BY char_id ASC",
                )
                .map_err(sql_err)?;
            let rows = stmt
                .query_map([], row_to_olympiad_noble)
                .map_err(sql_err)?;
            rows.collect::<Result<Vec<_>, _>>().map_err(sql_err)?
        };
        let noble_ids: Vec<i64> = nobles
            .iter()
            .map(|n| n.char_id)
            .filter(|id| !old_hero_ids.contains(id))
            .collect();
        if !noble_ids.is_empty() {
            flush_pending_chars_in_tx(&tx, &self.pending, &noble_ids)?;
        }

        let mut entries: Vec<l2_siege_core::olympiad::OlympiadEntry> =
            Vec::with_capacity(nobles.len());
        let mut class_ids: std::collections::BTreeSet<i64> = std::collections::BTreeSet::new();
        for noble in &nobles {
            let base_info: Option<(i64, i64)> = tx
                .query_row(
                    "SELECT level, classId FROM character_subclasses WHERE characterId = ?1 AND classIndex = 0 AND active = 0",
                    params![noble.char_id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()
                .map_err(sql_err)?;
            let char_info: Option<(i64, i64)> = match base_info {
                Some(info) => Some(info),
                None => tx
                    .query_row(
                        "SELECT level, classId FROM characters WHERE id = ?1",
                        params![noble.char_id],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .optional()
                    .map_err(sql_err)?,
            };
            let (level, char_class_id) = char_info.unwrap_or((0, noble.class_id));
            let third_class =
                i32::try_from(char_class_id).is_ok_and(|cid| {
                    l2_quest_core::third_profession::by_third_class(cid).is_some()
                });
            let main_class = char_class_id == noble.class_id;
            class_ids.insert(noble.class_id);
            entries.push(l2_siege_core::olympiad::OlympiadEntry {
                id: noble.char_id.to_string(),
                noblesse: noble.is_noblesse,
                third_class,
                main_class,
                level,
                class_id: noble.class_id,
                points: noble.olympiad_points,
                match_count: noble.competitions_done,
                wins: noble.competitions_won,
            });
        }

        let mut winner_ids: std::collections::HashSet<i64> = std::collections::HashSet::new();
        for class_id in class_ids {
            for winner_str in
                l2_siege_core::olympiad::select_hero_for_class(params, class_id, &entries)
            {
                if let Ok(cid) = winner_str.parse::<i64>() {
                    winner_ids.insert(cid);
                }
            }
        }

        let mut new_hero_ids = Vec::new();
        for noble in &nobles {
            let is_winner = winner_ids.contains(&noble.char_id);
            let outcome = l2_siege_core::olympiad::reset_olympiad_season_row(
                is_winner,
                noble.hero_win_count,
                noble.olympiad_points,
            );
            tx.execute(
                "UPDATE olympiad_nobles SET olympiad_points = ?1, competitions_done = ?2, \
                 competitions_won = ?3, competitions_lost = ?4, previous_point = ?5, \
                 hero_win_count = ?6, hero_cycle = ?7, updated_at = ?8 WHERE char_id = ?9",
                params![
                    outcome.olympiad_point,
                    outcome.match_count,
                    outcome.olympiad_win_count,
                    outcome.olympiad_lose_count,
                    outcome.previous_point,
                    outcome.hero_win_count,
                    if is_winner { new_cycle } else { 0 },
                    now_ms,
                    noble.char_id,
                ],
            )
            .map_err(sql_err)?;
            if is_winner {
                let awarded = l2_siege_core::olympiad::award_hero_standby(new_cycle, noble.class_id);
                tx.execute(
                    "INSERT INTO heroes \
                     (char_id, class_id, char_name, cycle, stand_by, abilities_active, \
                      weapon_item_id, win_count, updated_at) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, NULL, ?7, ?8) \
                     ON CONFLICT(char_id) DO UPDATE SET class_id = ?2, char_name = ?3, \
                      cycle = ?4, stand_by = ?5, abilities_active = ?6, weapon_item_id = NULL, \
                      win_count = ?7, updated_at = ?8",
                    params![
                        noble.char_id,
                        awarded.hero_class_id,
                        noble.char_name,
                        awarded.hero_cycle,
                        i64::from(awarded.stand_by),
                        i64::from(awarded.abilities_active),
                        outcome.hero_win_count.max(1),
                        now_ms,
                    ],
                )
                .map_err(sql_err)?;
                new_hero_ids.push(noble.char_id);
            }
        }

        tx.execute(
            "INSERT INTO olympiad_meta (key, value) VALUES ('current_cycle', ?1) \
             ON CONFLICT(key) DO UPDATE SET value = ?1",
            params![new_cycle],
        )
        .map_err(sql_err)?;
        let (month_start_ms, next_end_ms) =
            l2_siege_core::olympiad::olympiad_month_bounds_utc(now_ms);
        // Anchor a newly settled cycle at `now_ms` when settling mid-month so
        // `tick_olympiad` never grants retroactive weekly +3 bonuses into a reset season.
        let next_start_ms = now_ms.max(month_start_ms);
        tx.execute(
            "INSERT INTO olympiad_meta (key, value) VALUES ('cycle_start_ms', ?1) \
             ON CONFLICT(key) DO UPDATE SET value = ?1",
            params![next_start_ms],
        )
        .map_err(sql_err)?;
        tx.execute(
            "INSERT INTO olympiad_meta (key, value) VALUES ('cycle_end_ms', ?1) \
             ON CONFLICT(key) DO UPDATE SET value = ?1",
            params![next_end_ms],
        )
        .map_err(sql_err)?;
        tx.execute(
            "INSERT INTO olympiad_meta (key, value) VALUES ('weekly_bonus_step', 0) \
             ON CONFLICT(key) DO UPDATE SET value = 0",
            [],
        )
        .map_err(sql_err)?;

        tx.commit().map_err(sql_err)?;
        for cid in old_hero_ids.into_iter().chain(noble_ids) {
            self.pending.remove(&cid);
        }
        Ok(OlympiadCycleSettlement {
            completed_cycle,
            new_cycle,
            cleared_hero_ids,
            impounded_weapon_chars,
            new_hero_ids,
        })
    }

    /// Atomically activates a standby Hero at the Monument of Heroes via
    /// `l2_siege_core::olympiad::activate_hero_at_monument`.
    pub fn activate_hero_at_monument_atomic(
        &mut self,
        char_id: i64,
        hero_skills: &[NewSkillSpec],
        now_ms: i64,
    ) -> io::Result<HeroRow> {
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        let mut row = tx
            .query_row(
                "SELECT char_id, class_id, char_name, cycle, stand_by, abilities_active, \
                 weapon_item_id, win_count, updated_at FROM heroes WHERE char_id = ?1",
                params![char_id],
                row_to_hero,
            )
            .optional()
            .map_err(sql_err)?
            .ok_or_else(|| {
                io::Error::new(io::ErrorKind::NotFound, "character is not a hero")
            })?;
        let status = l2_siege_core::olympiad::HeroStatus {
            is_hero: true,
            hero_class_id: row.class_id,
            hero_cycle: row.cycle,
            hero_weapon_granted: row.weapon_item_id.is_some(),
            stand_by: row.stand_by,
            abilities_active: row.abilities_active,
        };
        let next = l2_siege_core::olympiad::activate_hero_at_monument(status);
        tx.execute(
            "UPDATE heroes SET stand_by = ?1, abilities_active = ?2, updated_at = ?3 \
             WHERE char_id = ?4",
            params![
                i64::from(next.stand_by),
                i64::from(next.abilities_active),
                now_ms,
                char_id,
            ],
        )
        .map_err(sql_err)?;
        if next.abilities_active {
            for sk in hero_skills {
                tx.execute(
                    "INSERT INTO skills (characterId, selfId, name, passive, level) \
                     VALUES (?1, ?2, ?3, ?4, ?5) \
                     ON CONFLICT(characterId, selfId) DO NOTHING",
                    params![
                        char_id,
                        i64::from(sk.self_id),
                        sk.name,
                        i64::from(sk.passive),
                        i64::from(sk.level),
                    ],
                )
                .map_err(sql_err)?;
            }
        }
        row.stand_by = next.stand_by;
        row.abilities_active = next.abilities_active;
        row.updated_at = now_ms;
        tx.commit().map_err(sql_err)?;
        Ok(row)
    }

    /// Atomically grants a Hero weapon (`6611..=6621`) at the Monument of Heroes.
    /// Rejects non-heroes, invalid item IDs, duplicate grants, and full inventories.
    pub fn grant_hero_weapon_atomic(
        &mut self,
        char_id: i64,
        item_id: i64,
        item_name: &str,
        max_slots: usize,
        now_ms: i64,
    ) -> io::Result<ItemRecord> {
        if !l2_siege_core::olympiad::is_hero_weapon_id(item_id) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "item id is not a C4 Hero weapon",
            ));
        }
        let world_data = self.world_data.clone();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        flush_pending_chars_in_tx(&tx, &self.pending, &[char_id])?;
        tx_require_character(&tx, char_id)?;

        let row = tx
            .query_row(
                "SELECT char_id, class_id, char_name, cycle, stand_by, abilities_active, \
                 weapon_item_id, win_count, updated_at FROM heroes WHERE char_id = ?1",
                params![char_id],
                row_to_hero,
            )
            .optional()
            .map_err(sql_err)?
            .ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidInput, "character is not a hero")
            })?;
        if row.weapon_item_id.is_some() {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "hero weapon already granted",
            ));
        }
        let existing_hero_weapon: i64 = tx
            .query_row(
                "SELECT COUNT(*) FROM items \
                 WHERE characterId = ?1 AND selfId BETWEEN ?2 AND ?3 AND amount > 0",
                params![
                    char_id,
                    l2_siege_core::olympiad::HERO_WEAPON_ID_MIN,
                    l2_siege_core::olympiad::HERO_WEAPON_ID_MAX,
                ],
                |r| r.get(0),
            )
            .map_err(sql_err)?;
        if existing_hero_weapon > 0 {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "character already possesses a hero weapon",
            ));
        }
        let used_slots: usize = tx
            .query_row(
                "SELECT COUNT(*) FROM items WHERE characterId = ?1 AND amount > 0",
                params![char_id],
                |r| r.get::<_, i64>(0),
            )
            .map_err(sql_err)?
            .max(0) as usize;
        if max_slots > 0 && used_slots >= max_slots {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "inventory is full",
            ));
        }

        let created = tx_add_item(
            &tx,
            world_data.as_deref(),
            char_id,
            AddItemSpec {
                self_id: item_id as u32,
                name: item_name.to_string(),
                amount: 1,
                enchant: 0,
                slot: 0,
                stackable: false,
            },
        )?;
        let item = created.into_iter().next().ok_or_else(|| {
            io::Error::new(io::ErrorKind::Other, "hero weapon insert returned no row")
        })?;
        tx.execute(
            "UPDATE heroes SET weapon_item_id = ?1, updated_at = ?2 WHERE char_id = ?3",
            params![item_id, now_ms, char_id],
        )
        .map_err(sql_err)?;
        tx.commit().map_err(sql_err)?;
        self.pending.remove(&char_id);
        Ok(item)
    }

    /// Atomically returns/impounds a character's granted Hero weapon (`6611..=6621`)
    /// via `l2_siege_core::olympiad::impound_hero_weapon`, returning them to standby
    /// with abilities deactivated.
    pub fn return_hero_weapon_atomic(
        &mut self,
        char_id: i64,
        now_ms: i64,
    ) -> io::Result<HeroRow> {
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        flush_pending_chars_in_tx(&tx, &self.pending, &[char_id])?;
        tx_require_character(&tx, char_id)?;

        let mut row = tx
            .query_row(
                "SELECT char_id, class_id, char_name, cycle, stand_by, abilities_active, \
                 weapon_item_id, win_count, updated_at FROM heroes WHERE char_id = ?1",
                params![char_id],
                row_to_hero,
            )
            .optional()
            .map_err(sql_err)?
            .ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidInput, "character is not a hero")
            })?;
        if row.weapon_item_id.is_none() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "no hero weapon is currently granted",
            ));
        }
        let status = l2_siege_core::olympiad::HeroStatus {
            is_hero: true,
            hero_class_id: row.class_id,
            hero_cycle: row.cycle,
            hero_weapon_granted: true,
            stand_by: row.stand_by,
            abilities_active: row.abilities_active,
        };
        let next = l2_siege_core::olympiad::impound_hero_weapon(status);
        tx.execute(
            "DELETE FROM items WHERE characterId = ?1 AND selfId BETWEEN ?2 AND ?3",
            params![
                char_id,
                l2_siege_core::olympiad::HERO_WEAPON_ID_MIN,
                l2_siege_core::olympiad::HERO_WEAPON_ID_MAX,
            ],
        )
        .map_err(sql_err)?;
        for &sid in l2_siege_core::olympiad::HERO_SKILL_IDS {
            tx.execute(
                "DELETE FROM skills WHERE characterId = ?1 AND selfId = ?2",
                params![char_id, i64::from(sid)],
            )
            .map_err(sql_err)?;
            tx.execute(
                "DELETE FROM character_subclass_skills WHERE characterId = ?1 AND selfId = ?2",
                params![char_id, i64::from(sid)],
            )
            .map_err(sql_err)?;
        }
        tx.execute(
            "UPDATE heroes SET weapon_item_id = NULL, stand_by = ?1, abilities_active = ?2, \
             updated_at = ?3 WHERE char_id = ?4",
            params![
                i64::from(next.stand_by),
                i64::from(next.abilities_active),
                now_ms,
                char_id,
            ],
        )
        .map_err(sql_err)?;
        row.weapon_item_id = None;
        row.stand_by = next.stand_by;
        row.abilities_active = next.abilities_active;
        row.updated_at = now_ms;
        tx.commit().map_err(sql_err)?;
        self.pending.remove(&char_id);
        Ok(row)
    }

    /// Atomically unseals or upgrades an unequipped item at the Blacksmith of Mammon inside
    /// a single `IMMEDIATE` transaction. Preserves the source item's `enchant` level when
    /// `preserve_enchant` is true; requires `enchant == 0` when `preserve_enchant` is false.
    pub fn mammon_forge_item(
        &mut self,
        character_id: i64,
        source_item_db_id: i64,
        expected_source_self_id: u32,
        costs: &[(u32, i64)],
        mut result_spec: AddItemSpec,
        preserve_enchant: bool,
    ) -> io::Result<ItemRecord> {
        let world_data = self.world_data.clone();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        flush_pending_chars_in_tx(&tx, &self.pending, &[character_id])?;
        tx_require_character(&tx, character_id)?;

        let row: Option<(i64, i64, i64, i64)> = tx
            .query_row(
                "SELECT selfId, amount, enchant, equipped FROM items \
                 WHERE id = ?1 AND characterId = ?2 AND amount > 0",
                params![source_item_db_id, character_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()
            .map_err(sql_err)?;
        let Some((src_self_id_i64, src_amount, src_enchant, src_equipped)) = row else {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "source item not found",
            ));
        };
        if src_equipped != 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "source item is equipped",
            ));
        }
        if src_self_id_i64 != i64::from(expected_source_self_id) || src_amount < 1 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "source item mismatch",
            ));
        }
        if preserve_enchant {
            result_spec.enchant = i16::try_from(src_enchant).map_err(|_| {
                io::Error::new(io::ErrorKind::InvalidInput, "item enchant out of range")
            })?;
        } else if src_enchant != 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "upgraded item must be unenchanted",
            ));
        } else {
            result_spec.enchant = 0;
        }

        for &(cost_self_id, cost_amount) in costs {
            if cost_amount > 0 {
                tx_debit_by_self_id(&tx, character_id, cost_self_id, cost_amount)?;
            }
        }
        tx_consume_item(
            &tx,
            world_data.as_deref(),
            character_id,
            source_item_db_id,
            1,
            false,
        )?;
        let mut added = tx_add_item(&tx, world_data.as_deref(), character_id, result_spec)?;
        let forged = added.pop().ok_or_else(|| {
            io::Error::new(io::ErrorKind::Other, "forged item was not created")
        })?;
        tx.commit().map_err(sql_err)?;
        self.pending.remove(&character_id);
        Ok(forged)
    }

    /// Atomically consumes 1 unit of `item_id` and grants every rolled product in
    /// `give` inside a single `IMMEDIATE` transaction.
    pub fn open_extractable_item(
        &mut self,
        character_id: i64,
        item_id: i64,
        stackable: bool,
        give: &[AddItemSpec],
    ) -> io::Result<Vec<ItemRecord>> {
        let world_data = self.world_data.clone();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        flush_pending_chars_in_tx(&tx, &self.pending, &[character_id])?;
        tx_require_character(&tx, character_id)?;

        tx_consume_item(
            &tx,
            world_data.as_deref(),
            character_id,
            item_id,
            1,
            stackable,
        )?;
        let mut created = Vec::new();
        for spec in give {
            let added = tx_add_item(&tx, world_data.as_deref(), character_id, spec.clone())?;
            created.extend(added);
        }

        tx.commit().map_err(sql_err)?;
        self.pending.remove(&character_id);
        Ok(created)
    }

    /// Atomically updates `(equipped, slot)` for one or more items of `character_id`.
    /// When `equipped == false`, stores `slot = 0` in SQLite (matching `Database.updateItemEquipState`).
    pub fn apply_equip_changes(
        &mut self,
        character_id: i64,
        changes: &[EquipStateChange],
    ) -> io::Result<()> {
        if changes.is_empty() {
            return Ok(());
        }
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        flush_pending_chars_in_tx(&tx, &self.pending, &[character_id])?;
        tx_require_character(&tx, character_id)?;

        for ch in changes {
            let db_slot = if ch.equipped { ch.slot } else { 0 };
            let updated = tx
                .execute(
                    "UPDATE items SET equipped = ?1, slot = ?2 \
                     WHERE id = ?3 AND characterId = ?4 AND amount > 0",
                    params![i64::from(ch.equipped), db_slot, ch.item_id, character_id],
                )
                .map_err(sql_err)?;
            if updated == 0 {
                return Err(io::Error::new(
                    io::ErrorKind::NotFound,
                    "character or item not found",
                ));
            }
        }

        tx.commit().map_err(sql_err)?;
        self.pending.remove(&character_id);
        Ok(())
    }

    /// Sets `(equipped, slot)` for a single item of `character_id` and returns the updated row.
    pub fn set_item_equip_state(
        &mut self,
        character_id: i64,
        item_id: i64,
        equipped: bool,
        slot: i32,
    ) -> io::Result<ItemRecord> {
        self.apply_equip_changes(
            character_id,
            &[EquipStateChange {
                item_id,
                equipped,
                slot,
            }],
        )?;
        let items = self.load_items(character_id)?;
        items
            .into_iter()
            .find(|it| it.id == item_id)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "item not found"))
    }

    /// Sets `enchant` for `item_id` owned by `character_id` inside an `IMMEDIATE` transaction.
    pub fn set_item_enchant(
        &mut self,
        character_id: i64,
        item_id: i64,
        enchant: i16,
    ) -> io::Result<ItemRecord> {
        if enchant < 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "negative item enchant",
            ));
        }

        let world_data = self.world_data.clone();
        let t0 = self.sqlite_write_start();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        flush_pending_chars_in_tx(&tx, &self.pending, &[character_id])?;
        let record = tx_set_item_enchant(&tx, world_data.as_deref(), character_id, item_id, enchant)?;
        tx.commit().map_err(sql_err)?;
        self.pending.remove(&character_id);
        self.finish_sqlite_write(t0);
        Ok(record)
    }

    /// Atomically consumes one enchant scroll and updates `target_id` enchant level
    /// (or destroys `target_id` into crystals on break) in a single `IMMEDIATE` transaction,
    /// mirroring `Database.enchantInventoryItem`.
    pub fn enchant_inventory_item(
        &mut self,
        character_id: i64,
        scroll_item_id: i64,
        scroll_self_id: u32,
        target_item_id: i64,
        target_self_id: u32,
        expected_enchant: i16,
        action: EnchantPersistAction,
    ) -> io::Result<EnchantPersistOutcome> {
        if scroll_item_id == target_item_id {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "enchant scroll and target item cannot be the same",
            ));
        }
        let world_data = self.world_data.clone();
        let default_crystal_name = match &action {
            EnchantPersistAction::BreakToCrystals {
                crystal_self_id,
                crystal_name,
                ..
            } if crystal_name.is_empty() => self.item_default_name(*crystal_self_id),
            EnchantPersistAction::BreakToCrystals { crystal_name, .. } => crystal_name.clone(),
            EnchantPersistAction::SetEnchant(_) => String::new(),
        };

        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        flush_pending_chars_in_tx(&tx, &self.pending, &[character_id])?;

        let target_row: Option<(i64, i64, i64, i64)> = tx
            .query_row(
                "SELECT selfId, amount, enchant, equipped FROM items WHERE id = ?1 AND characterId = ?2",
                params![target_item_id, character_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()
            .map_err(sql_err)?;
        let Some((t_self_id, t_amount, t_enchant, t_equipped)) = target_row else {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "enchant target not found",
            ));
        };
        if u32::try_from(t_self_id).ok() != Some(target_self_id)
            || t_amount != 1
            || t_enchant != i64::from(expected_enchant)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "enchant target changed",
            ));
        }

        let scroll_check: Option<i64> = tx
            .query_row(
                "SELECT selfId FROM items WHERE id = ?1 AND characterId = ?2 AND amount > 0",
                params![scroll_item_id, character_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(sql_err)?;
        if scroll_check.and_then(|v| u32::try_from(v).ok()) != Some(scroll_self_id) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "enchant scroll changed",
            ));
        }

        let scroll = tx_consume_item(
            &tx,
            world_data.as_deref(),
            character_id,
            scroll_item_id,
            1,
            true,
        )?;

        let (target_enchant, crystals) = match action {
            EnchantPersistAction::SetEnchant(next_enchant) => {
                let updated = tx_set_item_enchant(
                    &tx,
                    world_data.as_deref(),
                    character_id,
                    target_item_id,
                    next_enchant,
                )?;
                (Some(updated.enchant), None)
            }
            EnchantPersistAction::BreakToCrystals {
                crystal_self_id,
                crystal_amount,
                ..
            } => {
                if crystal_amount <= 0 || crystal_amount > i64::from(i32::MAX) {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "invalid crystal yield",
                    ));
                }
                tx.execute(
                    "DELETE FROM items WHERE id = ?1 AND characterId = ?2",
                    params![target_item_id, character_id],
                )
                .map_err(sql_err)?;
                let crystal_record = tx_add_item(
                    &tx,
                    world_data.as_deref(),
                    character_id,
                    AddItemSpec {
                        self_id: crystal_self_id,
                        name: if default_crystal_name.is_empty() {
                            format!("Crystal {crystal_self_id}")
                        } else {
                            default_crystal_name
                        },
                        amount: crystal_amount,
                        enchant: 0,
                        slot: 0,
                        stackable: true,
                    },
                )?
                .into_iter()
                .next();
                (None, crystal_record)
            }
        };

        tx.commit().map_err(sql_err)?;
        self.pending.remove(&character_id);
        Ok(EnchantPersistOutcome {
            scroll,
            target_equipped: t_equipped != 0,
            target_enchant,
            crystals,
        })
    }

    /// Atomically crystallizes a single unequipped inventory item row into `crystal_amount`
    /// stackable crystals inside one `IMMEDIATE` transaction. Rolls back on any identity,
    /// enchant, lock, ownership, or `i32::MAX` stack-overflow error.
    #[allow(clippy::too_many_arguments)]
    pub fn crystallize_inventory_item(
        &mut self,
        character_id: i64,
        source_id: i64,
        source_self_id: u32,
        expected_enchant: i32,
        crystal_id: u32,
        crystal_name: &str,
        crystal_amount: i64,
    ) -> io::Result<Vec<ItemRecord>> {
        if crystal_amount <= 0 || crystal_amount > i64::from(i32::MAX) || expected_enchant < 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid crystallize parameters",
            ));
        }
        let world_data = self.world_data.clone();
        let resolved_name = if crystal_name.is_empty() {
            self.item_default_name(crystal_id)
        } else {
            crystal_name.to_string()
        };
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        flush_pending_chars_in_tx(&tx, &self.pending, &[character_id])?;
        tx_require_character(&tx, character_id)?;

        let row: Option<(i64, i64, i64, i64, Option<String>)> = tx
            .query_row(
                "SELECT selfId, amount, equipped, enchant, petData \
                 FROM items WHERE id = ?1 AND characterId = ?2",
                params![source_id, character_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .optional()
            .map_err(sql_err)?;
        let Some((db_self_id, db_amount, db_equipped, db_enchant, pet_data)) = row else {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "crystallize source missing",
            ));
        };
        if u32::try_from(db_self_id).ok() != Some(source_self_id)
            || db_amount != 1
            || db_equipped != 0
            || db_enchant != i64::from(expected_enchant)
            || pet_data.is_some()
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "crystallize source changed",
            ));
        }
        let deleted = tx
            .execute(
                "DELETE FROM items WHERE id = ?1 AND characterId = ?2",
                params![source_id, character_id],
            )
            .map_err(sql_err)?;
        if deleted != 1 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "crystallize source delete failed",
            ));
        }
        let created = tx_add_item(
            &tx,
            world_data.as_deref(),
            character_id,
            AddItemSpec {
                self_id: crystal_id,
                name: resolved_name,
                amount: crystal_amount,
                enchant: 0,
                slot: 0,
                stackable: true,
            },
        )?;
        tx.commit().map_err(sql_err)?;
        self.pending.remove(&character_id);
        Ok(created)
    }

    /// Atomically consumes one recipe scroll item and inserts `(character_id, recipe_id, recipe_type)`
    /// into `character_recipes`.
    pub fn register_recipe_from_item(
        &mut self,
        character_id: i64,
        item_id: i64,
        recipe_id: i32,
        recipe_type: &str,
    ) -> io::Result<ConsumeItemOutcome> {
        if recipe_type != "dwarven" && recipe_type != "common" {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid recipe type",
            ));
        }
        let world_data = self.world_data.clone();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        flush_pending_chars_in_tx(&tx, &self.pending, &[character_id])?;
        let consumed = tx_consume_item(&tx, world_data.as_deref(), character_id, item_id, 1, true)?;
        tx.execute(
            "INSERT INTO character_recipes (characterId, recipeId, type) VALUES (?1, ?2, ?3) \
             ON CONFLICT(characterId, recipeId, type) DO NOTHING",
            params![character_id, recipe_id, recipe_type],
        )
        .map_err(sql_err)?;
        tx.commit().map_err(sql_err)?;
        self.pending.remove(&character_id);
        Ok(consumed)
    }

    /// Atomically consumes craft materials, awards optional craft product, and updates `characters.mp`.
    pub fn craft_items(
        &mut self,
        character_id: i64,
        consumed: &[(i64, u32, i64)],
        product: Option<&AddItemSpec>,
        next_mp: f64,
        inv_limit: i32,
    ) -> io::Result<()> {
        if !next_mp.is_finite() || next_mp < 0.0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid post-craft MP",
            ));
        }
        if let Some(prod) = product {
            if prod.amount <= 0 || prod.amount > i64::from(i32::MAX) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "invalid craft product amount",
                ));
            }
            if !prod.stackable && prod.amount > MAX_NON_STACKABLE_AWARD {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "craft product exceeds inventory capacity",
                ));
            }
        }

        let world_data = self.world_data.clone();
        let default_prod_name = product
            .map(|p| {
                if p.name.is_empty() {
                    self.item_default_name(p.self_id)
                } else {
                    p.name.clone()
                }
            })
            .unwrap_or_default();

        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        flush_pending_chars_in_tx(&tx, &self.pending, &[character_id])?;
        tx_require_character(&tx, character_id)?;

        // Aggregate required amounts per item row ID to guard against duplicate IDs.
        let mut by_row: Vec<(i64, u32, i64)> = Vec::with_capacity(consumed.len());
        for &(row_id, self_id, amt) in consumed {
            if amt <= 0 {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "craft material amount must be positive",
                ));
            }
            if let Some(existing) = by_row.iter_mut().find(|entry| entry.0 == row_id) {
                if existing.1 != self_id {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "craft material identity mismatch",
                    ));
                }
                existing.2 = existing.2.checked_add(amt).ok_or_else(|| {
                    io::Error::new(io::ErrorKind::InvalidInput, "craft material overflow")
                })?;
            } else {
                by_row.push((row_id, self_id, amt));
            }
        }

        let mut remaining_updates: Vec<(i64, i64)> = Vec::with_capacity(by_row.len());
        let mut freed_slots: i64 = 0;
        for &(row_id, expected_self_id, req_amt) in &by_row {
            let row: Option<(i64, i64, i64)> = tx
                .query_row(
                    "SELECT selfId, amount, equipped FROM items WHERE id = ?1 AND characterId = ?2 AND amount > 0",
                    params![row_id, character_id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()
                .map_err(sql_err)?;
            let Some((db_self_id, cur_amt, equipped)) = row else {
                return Err(io::Error::new(
                    io::ErrorKind::NotFound,
                    "craft material missing",
                ));
            };
            if equipped != 0
                || u32::try_from(db_self_id).ok() != Some(expected_self_id)
                || cur_amt < req_amt
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "craft material changed",
                ));
            }
            let rem = cur_amt - req_amt;
            if rem == 0 {
                freed_slots += 1;
            }
            remaining_updates.push((row_id, rem));
        }

        if let Some(prod) = product {
            let has_existing_stack = if prod.stackable {
                tx.query_row(
                    "SELECT 1 FROM items \
                     WHERE characterId = ?1 AND selfId = ?2 AND enchant = 0 AND petData IS NULL AND amount > 0 \
                     ORDER BY id LIMIT 1",
                    params![character_id, i64::from(prod.self_id)],
                    |_| Ok(()),
                )
                .optional()
                .map_err(sql_err)?
                .is_some()
            } else {
                false
            };
            if !has_existing_stack {
                let needed_slots = if prod.stackable { 1 } else { prod.amount };
                let net_added = needed_slots - freed_slots;
                if net_added > 0 {
                    let current_slots: i64 = tx
                        .query_row(
                            "SELECT COUNT(*) FROM items WHERE characterId = ?1 AND amount > 0",
                            params![character_id],
                            |r| r.get(0),
                        )
                        .map_err(sql_err)?;
                    if current_slots + net_added > i64::from(inv_limit) {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidInput,
                            "craft inventory full",
                        ));
                    }
                }
            }
        }

        for (row_id, rem) in remaining_updates {
            if rem <= 0 {
                tx.execute(
                    "DELETE FROM items WHERE id = ?1 AND characterId = ?2",
                    params![row_id, character_id],
                )
                .map_err(sql_err)?;
            } else {
                tx.execute(
                    "UPDATE items SET amount = ?1 WHERE id = ?2 AND characterId = ?3",
                    params![rem, row_id, character_id],
                )
                .map_err(sql_err)?;
            }
        }

        if let Some(prod) = product {
            let mut prod_spec = prod.clone();
            if prod_spec.name.is_empty() {
                prod_spec.name = default_prod_name;
            }
            prod_spec.enchant = 0;
            let _ = tx_add_item(&tx, world_data.as_deref(), character_id, prod_spec)?;
        }

        tx.execute(
            "UPDATE characters SET mp = ?1 WHERE id = ?2",
            params![next_mp, character_id],
        )
        .map_err(sql_err)?;

        tx.commit().map_err(sql_err)?;
        self.pending.remove(&character_id);
        Ok(())
    }

    /// Atomically settles a player manufacture-shop craft (`RequestRecipeShopMakeItem`):
    /// verifies and transfers `fee` Adena from `buyer_id` to `crafter_id` (charged on both
    /// success and failure), deducts `consumed` materials from `buyer_id`, grants optional
    /// `product` to `buyer_id` within `buyer_inv_limit`, and updates `crafter_id`'s `mp`.
    #[allow(clippy::too_many_arguments)]
    pub fn craft_from_manufacture_shop_atomic(
        &mut self,
        buyer_id: i64,
        crafter_id: i64,
        fee: i64,
        consumed: &[(i64, u32, i64)],
        product: Option<&AddItemSpec>,
        crafter_next_mp: f64,
        buyer_inv_limit: i32,
    ) -> io::Result<()> {
        if buyer_id < 1 || crafter_id < 1 || buyer_id == crafter_id {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid manufacture participants",
            ));
        }
        if !(0..=i64::from(i32::MAX)).contains(&fee) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid manufacture fee",
            ));
        }
        if !crafter_next_mp.is_finite() || crafter_next_mp < 0.0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid post-craft MP",
            ));
        }
        if let Some(prod) = product {
            if prod.amount <= 0 || prod.amount > i64::from(i32::MAX) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "invalid craft product amount",
                ));
            }
            if !prod.stackable && prod.amount > MAX_NON_STACKABLE_AWARD {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "craft product exceeds inventory capacity",
                ));
            }
        }

        let world_data = self.world_data.clone();
        let default_prod_name = product
            .map(|p| {
                if p.name.is_empty() {
                    self.item_default_name(p.self_id)
                } else {
                    p.name.clone()
                }
            })
            .unwrap_or_default();

        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        flush_pending_chars_in_tx(&tx, &self.pending, &[buyer_id, crafter_id])?;
        tx_require_character(&tx, buyer_id)?;
        tx_require_character(&tx, crafter_id)?;

        // Aggregate required amounts per item row ID to guard against duplicate IDs.
        let mut by_row: Vec<(i64, u32, i64)> = Vec::with_capacity(consumed.len());
        for &(row_id, self_id, amt) in consumed {
            if amt <= 0 || self_id == 57 {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "invalid manufacture material",
                ));
            }
            if let Some(existing) = by_row.iter_mut().find(|entry| entry.0 == row_id) {
                if existing.1 != self_id {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "craft material identity mismatch",
                    ));
                }
                existing.2 = existing.2.checked_add(amt).ok_or_else(|| {
                    io::Error::new(io::ErrorKind::InvalidInput, "craft material overflow")
                })?;
            } else {
                by_row.push((row_id, self_id, amt));
            }
        }

        let mut remaining_updates: Vec<(i64, i64)> = Vec::with_capacity(by_row.len());
        let mut freed_slots: i64 = 0;
        for &(row_id, expected_self_id, req_amt) in &by_row {
            let row: Option<(i64, i64, i64)> = tx
                .query_row(
                    "SELECT selfId, amount, equipped FROM items WHERE id = ?1 AND characterId = ?2 AND amount > 0",
                    params![row_id, buyer_id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()
                .map_err(sql_err)?;
            let Some((db_self_id, cur_amt, equipped)) = row else {
                return Err(io::Error::new(
                    io::ErrorKind::NotFound,
                    "craft material missing",
                ));
            };
            if equipped != 0
                || u32::try_from(db_self_id).ok() != Some(expected_self_id)
                || cur_amt < req_amt
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "craft material changed",
                ));
            }
            let rem = cur_amt - req_amt;
            if rem == 0 {
                freed_slots += 1;
            }
            remaining_updates.push((row_id, rem));
        }

        if let Some(prod) = product {
            let has_existing_stack = if prod.stackable {
                tx.query_row(
                    "SELECT 1 FROM items \
                     WHERE characterId = ?1 AND selfId = ?2 AND enchant = 0 AND petData IS NULL AND amount > 0 \
                     ORDER BY id LIMIT 1",
                    params![buyer_id, i64::from(prod.self_id)],
                    |_| Ok(()),
                )
                .optional()
                .map_err(sql_err)?
                .is_some()
            } else {
                false
            };
            if !has_existing_stack {
                let needed_slots = if prod.stackable { 1 } else { prod.amount };
                let net_added = needed_slots - freed_slots;
                if net_added > 0 {
                    let current_slots: i64 = tx
                        .query_row(
                            "SELECT COUNT(*) FROM items WHERE characterId = ?1 AND amount > 0",
                            params![buyer_id],
                            |r| r.get(0),
                        )
                        .map_err(sql_err)?;
                    if current_slots + net_added > i64::from(buyer_inv_limit) {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidInput,
                            "craft inventory full",
                        ));
                    }
                }
            }
        }

        if fee > 0 {
            let crafter_adena: i64 = tx
                .query_row(
                    "SELECT COALESCE(SUM(amount), 0) FROM items \
                     WHERE characterId = ?1 AND selfId = 57 AND equipped = 0 AND petData IS NULL AND amount > 0",
                    params![crafter_id],
                    |r| r.get(0),
                )
                .map_err(sql_err)?;
            if crafter_adena
                .checked_add(fee)
                .is_none_or(|v| v > l2_economy_verified::MAX_ADENA as i64)
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "crafter_adena_cap_exceeded",
                ));
            }
            tx_verify_adena_transfer(&tx, buyer_id, crafter_id, fee)?;
            tx_debit_adena(&tx, buyer_id, fee)?;
            tx_credit_adena(&tx, world_data.as_deref(), crafter_id, fee)?;
        }

        for (row_id, rem) in remaining_updates {
            if rem <= 0 {
                tx.execute(
                    "DELETE FROM items WHERE id = ?1 AND characterId = ?2",
                    params![row_id, buyer_id],
                )
                .map_err(sql_err)?;
            } else {
                tx.execute(
                    "UPDATE items SET amount = ?1 WHERE id = ?2 AND characterId = ?3",
                    params![rem, row_id, buyer_id],
                )
                .map_err(sql_err)?;
            }
        }

        if let Some(prod) = product {
            let mut prod_spec = prod.clone();
            if prod_spec.name.is_empty() {
                prod_spec.name = default_prod_name;
            }
            prod_spec.enchant = 0;
            let _ = tx_add_item(&tx, world_data.as_deref(), buyer_id, prod_spec)?;
        }

        tx.execute(
            "UPDATE characters SET mp = ?1 WHERE id = ?2",
            params![crafter_next_mp, crafter_id],
        )
        .map_err(sql_err)?;

        tx.commit().map_err(sql_err)?;
        self.pending.remove(&buyer_id);
        self.pending.remove(&crafter_id);
        Ok(())
    }

    /// Transfers ownership of `amount` of `item_id` from `from_character_id` to `target` in one
    /// `IMMEDIATE` transaction (`CharacterBag`, `AccountWarehouse`, or `CharacterWarehouse`).
    pub fn change_item_owner(
        &mut self,
        from_character_id: i64,
        item_id: i64,
        target: ItemOwnerTarget,
        amount: i64,
        stackable: bool,
    ) -> io::Result<ChangeOwnerOutcome> {
        let to_character_id = match target {
            ItemOwnerTarget::CharacterBag(cid) => cid,
            ItemOwnerTarget::AccountWarehouse(acc) => {
                let world_data = self.world_data.clone();
                let tx = self
                    .conn
                    .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                    .map_err(sql_err)?;
                flush_pending_chars_in_tx(&tx, &self.pending, &[from_character_id])?;
                let outcome = tx_move_item_to_wh_table(
                    &tx,
                    world_data.as_deref(),
                    from_character_id,
                    item_id,
                    WhOwnerDest::Account(&acc),
                    amount,
                    stackable,
                )?;
                tx.commit().map_err(sql_err)?;
                self.pending.remove(&from_character_id);
                return Ok(outcome);
            }
            ItemOwnerTarget::CharacterWarehouse(cid) => {
                let world_data = self.world_data.clone();
                let tx = self
                    .conn
                    .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                    .map_err(sql_err)?;
                flush_pending_chars_in_tx(&tx, &self.pending, &[from_character_id, cid])?;
                let outcome = tx_move_item_to_wh_table(
                    &tx,
                    world_data.as_deref(),
                    from_character_id,
                    item_id,
                    WhOwnerDest::Character(cid),
                    amount,
                    stackable,
                )?;
                tx.commit().map_err(sql_err)?;
                self.pending.remove(&from_character_id);
                self.pending.remove(&cid);
                return Ok(outcome);
            }
        };

        if amount <= 0 || amount > i64::from(i32::MAX) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "transfer amount must be in 1..=i32::MAX",
            ));
        }
        if from_character_id == to_character_id {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "source and destination character must differ",
            ));
        }

        let world_data = self.world_data.clone();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        flush_pending_chars_in_tx(&tx, &self.pending, &[from_character_id, to_character_id])?;
        tx_require_character(&tx, from_character_id)?;
        tx_require_character(&tx, to_character_id)?;

        let row: Option<(i64, String, i64, i64, i64, i64, Option<String>)> = tx
            .query_row(
                "SELECT selfId, name, amount, enchant, equipped, slot, petData FROM items \
                 WHERE id = ?1 AND characterId = ?2 AND amount > 0",
                params![item_id, from_character_id],
                |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                        r.get(6)?,
                    ))
                },
            )
            .optional()
            .map_err(sql_err)?;

        let Some((self_id_i64, name, cur_amount, enchant, equipped_i64, slot_i64, pet_data)) = row
        else {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "character or item not found",
            ));
        };
        if equipped_i64 != 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "cannot change owner of equipped item",
            ));
        }
        if amount > cur_amount {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "insufficient item amount",
            ));
        }

        let self_id = u32::try_from(self_id_i64).unwrap_or(0);
        let outcome = if stackable && pet_data.is_none() {
            let remaining = cur_amount - amount;
            let source_remaining = if remaining > 0 {
                tx.execute(
                    "UPDATE items SET amount = ?1 WHERE id = ?2 AND characterId = ?3",
                    params![remaining, item_id, from_character_id],
                )
                .map_err(sql_err)?;
                Some(Self::build_item_record_with(
                    world_data.as_deref(),
                    item_id,
                    self_id,
                    name.clone(),
                    remaining,
                    enchant,
                    false,
                    slot_i64,
                ))
            } else {
                tx.execute(
                    "DELETE FROM items WHERE id = ?1 AND characterId = ?2",
                    params![item_id, from_character_id],
                )
                .map_err(sql_err)?;
                None
            };

            let existing_dst: Option<(i64, String, i64, i64)> = tx
                .query_row(
                    "SELECT id, name, amount, slot FROM items \
                     WHERE characterId = ?1 AND selfId = ?2 AND enchant = 0 AND petData IS NULL AND amount > 0 \
                     ORDER BY id LIMIT 1",
                    params![to_character_id, self_id_i64],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                )
                .optional()
                .map_err(sql_err)?;

            let dest_item = if let Some((dst_id, dst_name, dst_amount, dst_slot)) = existing_dst {
                let total = dst_amount
                    .checked_add(amount)
                    .filter(|&v| v <= i64::from(i32::MAX))
                    .ok_or_else(|| {
                        io::Error::new(
                            io::ErrorKind::InvalidInput,
                            "destination item stack exceeds Int32 limit",
                        )
                    })?;
                tx.execute(
                    "UPDATE items SET amount = ?1 WHERE id = ?2 AND characterId = ?3",
                    params![total, dst_id, to_character_id],
                )
                .map_err(sql_err)?;
                Self::build_item_record_with(
                    world_data.as_deref(),
                    dst_id,
                    self_id,
                    dst_name,
                    total,
                    0,
                    false,
                    dst_slot,
                )
            } else {
                tx.execute(
                    "INSERT INTO items(selfId, name, amount, enchant, equipped, slot, characterId) \
                     VALUES (?1, ?2, ?3, 0, 0, 0, ?4)",
                    params![self_id_i64, name, amount, to_character_id],
                )
                .map_err(sql_err)?;
                let dst_id = tx.last_insert_rowid();
                Self::build_item_record_with(
                    world_data.as_deref(),
                    dst_id,
                    self_id,
                    name,
                    amount,
                    0,
                    false,
                    0,
                )
            };

            ChangeOwnerOutcome::TransferredStack {
                source_remaining,
                dest_item,
            }
        } else {
            if amount != 1 || cur_amount != 1 {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "non-stackable item transfer must move full single row",
                ));
            }
            tx.execute(
                "UPDATE items SET characterId = ?1, equipped = 0, slot = 0 \
                 WHERE id = ?2 AND characterId = ?3",
                params![to_character_id, item_id, from_character_id],
            )
            .map_err(sql_err)?;
            ChangeOwnerOutcome::MovedRow(Self::build_item_record_with(
                world_data.as_deref(),
                item_id,
                self_id,
                name,
                1,
                enchant,
                false,
                0,
            ))
        };

        tx.commit().map_err(sql_err)?;
        self.pending.remove(&from_character_id);
        self.pending.remove(&to_character_id);
        Ok(outcome)
    }

    /// Atomically deducts `total_cost` Adena (57) and awards `items` inside one
    /// `IMMEDIATE` transaction (so any delivery failure rolls back the Adena charge).
    pub fn purchase_from_npc(
        &mut self,
        character_id: i64,
        total_cost: i64,
        items: &[AddItemSpec],
    ) -> io::Result<Vec<ItemRecord>> {
        self.purchase_from_npc_with_castle_finance(character_id, total_cost, items, &[], &[])
    }

    /// Atomically deducts `total_cost`, awards `items`, and persists castle
    /// treasury updates plus minute-bucketed tax income in the same `IMMEDIATE`
    /// transaction (`CastleServices.purchaseTaxedShop` -> `castleServiceTransaction`).
    /// Any failure rolls back the Adena charge, item delivery, treasury credit and
    /// tax-income rows together.
    pub fn purchase_from_npc_with_castle_finance(
        &mut self,
        character_id: i64,
        total_cost: i64,
        items: &[AddItemSpec],
        castle_finances: &[CastleFinanceUpdate],
        tax_income: &[CastleTaxIncomeEntry],
    ) -> io::Result<Vec<ItemRecord>> {
        if total_cost < 0 || total_cost > i64::from(i32::MAX) || items.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid NPC purchase parameters",
            ));
        }
        for update in castle_finances {
            if update.castle_id <= 0
                || !(0..=100).contains(&update.tax_percent)
                || !(0..=l2_siege_core::tax::MAX_ADENA).contains(&update.treasury)
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "invalid castle finance update",
                ));
            }
        }
        for entry in tax_income {
            if entry.castle_id <= 0
                || entry.amount <= 0
                || entry.amount > l2_siege_core::tax::MAX_ADENA
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "invalid castle tax income entry",
                ));
            }
        }
        let world_data = self.world_data.clone();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        flush_pending_chars_in_tx(&tx, &self.pending, &[character_id])?;
        tx_require_character(&tx, character_id)?;

        if total_cost > 0 {
            tx_debit_adena(&tx, character_id, total_cost)?;
        }

        let mut created = Vec::new();
        for spec in items {
            created.extend(tx_add_item(
                &tx,
                world_data.as_deref(),
                character_id,
                spec.clone(),
            )?);
        }
        for update in castle_finances {
            tx_save_castle_finance(&tx, update)?;
        }
        for entry in tax_income {
            tx_record_castle_tax_income(&tx, entry)?;
        }

        tx.commit().map_err(sql_err)?;
        self.pending.remove(&character_id);
        Ok(created)
    }

    /// Reads persisted castle residence tax/treasury values from `castle_sieges`.
    /// Missing/malformed `residence.tax` defaults to `STARTING_TAX_PCT` (15%) and
    /// missing `residence.treasury` decodes as 0; values are clamped to
    /// the C4 tax/treasury bounds so loaded runtime state is always valid.
    pub fn load_castle_finance(&self) -> io::Result<Vec<CastleFinanceRow>> {
        let mut stmt = self
            .conn
            .prepare("SELECT castleId, state FROM castle_sieges ORDER BY castleId")
            .map_err(sql_err)?;
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))
            .map_err(sql_err)?;
        let mut out = Vec::new();
        for row in rows {
            let (castle_id, raw) = row.map_err(sql_err)?;
            let Ok(state) = serde_json::from_str::<serde_json::Value>(&raw) else {
                continue;
            };
            let (tax_percent, treasury) = decode_residence_finance(&state);
            out.push(CastleFinanceRow {
                castle_id,
                tax_percent,
                treasury,
            });
        }
        Ok(out)
    }

    /// Persists castle residence finance updates without a purchase (used by
    /// runtime setup and future castle-service handlers).
    pub fn save_castle_finance(&mut self, updates: &[CastleFinanceUpdate]) -> io::Result<()> {
        for update in updates {
            if update.castle_id <= 0
                || !(0..=100).contains(&update.tax_percent)
                || !(0..=l2_siege_core::tax::MAX_ADENA).contains(&update.treasury)
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "invalid castle finance update",
                ));
            }
        }
        let t0 = self.sqlite_write_start();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        for update in updates {
            tx_save_castle_finance(&tx, update)?;
        }
        tx.commit().map_err(sql_err)?;
        self.finish_sqlite_write(t0);
        Ok(())
    }

    /// Returns `true` when `world_meta` already contains `key`.
    pub fn has_world_meta(&self, key: &str) -> io::Result<bool> {
        let mut stmt = self
            .conn
            .prepare("SELECT 1 FROM world_meta WHERE key = ?1 LIMIT 1")
            .map_err(sql_err)?;
        let mut rows = stmt.query(params![key]).map_err(sql_err)?;
        Ok(rows.next().map_err(sql_err)?.is_some())
    }

    /// Loads active physical `afk_trade_shops` (`kind = 'shop'`, `storeType IN (1, 3)`)
    /// joined with `characters.username` and all remaining lines (`count > 0`).
    pub fn load_active_afk_trade_shops(&self) -> io::Result<Vec<AfkTradeShopRow>> {
        let mut shop_stmt = self
            .conn
            .prepare(
                "SELECT s.id, s.ownerId, c.username, s.storeType, s.status, s.title, s.town,
                        s.locX, s.locY, s.locZ, s.head, s.packageSale, s.escrowAdena, s.revision, s.kind
                 FROM afk_trade_shops s
                 JOIN characters c ON c.id = s.ownerId
                 WHERE s.status = 'active' AND s.kind = 'shop' AND s.storeType IN (1, 3)
                 ORDER BY s.id",
            )
            .map_err(sql_err)?;
        let shop_iter = shop_stmt
            .query_map([], |r| {
                let store_type_i64: i64 = r.get(3)?;
                let rev_i64: i64 = r.get(13)?;
                let package_i64: i64 = r.get(11)?;
                let escrow_i64: i64 = r.get(12)?;
                Ok(AfkTradeShopRow {
                    id: r.get(0)?,
                    owner_id: r.get(1)?,
                    owner_account: r.get(2)?,
                    store_type: store_type_i64.clamp(0, i64::from(u8::MAX)) as u8,
                    status: r.get(4)?,
                    title: r.get(5)?,
                    town: r.get(6)?,
                    loc_x: r.get(7)?,
                    loc_y: r.get(8)?,
                    loc_z: r.get(9)?,
                    head: r.get(10)?,
                    package_sale: package_i64 != 0,
                    escrow_adena: escrow_i64.max(0),
                    revision: rev_i64.max(1) as u64,
                    kind: r.get(14)?,
                    lines: Vec::new(),
                    corrupt: rev_i64 <= 0 || escrow_i64 < 0,
                })
            })
            .map_err(sql_err)?;
        let mut shops = Vec::new();
        for row in shop_iter {
            shops.push(row.map_err(sql_err)?);
        }
        drop(shop_stmt);

        let mut line_stmt = self
            .conn
            .prepare(
                "SELECT id, shopId, sourceObjectId, selfId, name, count, initialCount, price, enchant, slot, stackable, petData IS NOT NULL
                 FROM afk_trade_lines
                 WHERE shopId = ?1 AND count > 0
                 ORDER BY id",
            )
            .map_err(sql_err)?;
        for shop in &mut shops {
            if shop.corrupt {
                eprintln!(
                    "[afk-trade] quarantining shop {} due to invalid revision/escrow",
                    shop.id
                );
                continue;
            }
            let line_iter = line_stmt
                .query_map(params![shop.id], |r| {
                    let has_pet_data: i64 = r.get(11)?;
                    if has_pet_data != 0 {
                        return Err(rusqlite::Error::InvalidColumnType(
                            11,
                            "petData".to_string(),
                            rusqlite::types::Type::Blob,
                        ));
                    }
                    let line_id: i64 = r.get(0)?;
                    if !(1..=i64::from(i32::MAX)).contains(&line_id) {
                        return Err(rusqlite::Error::IntegralValueOutOfRange(0, line_id));
                    }
                    let self_id_i64: i64 = r.get(3)?;
                    let self_id = u32::try_from(self_id_i64)
                        .ok()
                        .filter(|&id| id > 0 && id != l2_world_data::ADENA_ITEM_ID)
                        .ok_or_else(|| {
                            rusqlite::Error::IntegralValueOutOfRange(3, self_id_i64)
                        })?;
                    let count_i64: i64 = r.get(5)?;
                    if !(0..=i64::from(i32::MAX)).contains(&count_i64) {
                        return Err(rusqlite::Error::IntegralValueOutOfRange(5, count_i64));
                    }
                    let price_i64: i64 = r.get(7)?;
                    if !(1..=i64::from(i32::MAX)).contains(&price_i64) {
                        return Err(rusqlite::Error::IntegralValueOutOfRange(7, price_i64));
                    }
                    let enchant_i64: i64 = r.get(8)?;
                    let enchant = i32::try_from(enchant_i64)
                        .ok()
                        .filter(|&e| (0..=i32::from(i16::MAX)).contains(&e))
                        .ok_or_else(|| {
                            rusqlite::Error::IntegralValueOutOfRange(8, enchant_i64)
                        })?;
                    let slot_i64: i64 = r.get(9)?;
                    let slot = i32::try_from(slot_i64).map_err(|_| {
                        rusqlite::Error::IntegralValueOutOfRange(9, slot_i64)
                    })?;
                    let stackable_i64: i64 = r.get(10)?;
                    Ok(AfkTradeLineRow {
                        id: line_id,
                        shop_id: r.get(1)?,
                        source_object_id: r.get(2)?,
                        self_id,
                        name: r.get(4)?,
                        count: count_i64,
                        initial_count: r.get::<_, i64>(6)?.max(1),
                        price: price_i64,
                        enchant,
                        slot,
                        stackable: stackable_i64 != 0,
                    })
                })
                .map_err(sql_err)?;
            for line in line_iter {
                match line {
                    Ok(row) => shop.lines.push(row),
                    Err(err) => {
                        shop.corrupt = true;
                        shop.lines.clear();
                        eprintln!(
                            "[afk-trade] quarantining shop {} due to invalid line: {err}",
                            shop.id
                        );
                        break;
                    }
                }
            }
        }
        Ok(shops)
    }

    /// Atomically opens a bot-owned physical `afk_trade_shops` row (`kind = 'shop'`,
    /// `status = 'active'`, `revision = 1`) along with its `afk_trade_lines`,
    /// closing any prior active `'shop'` row for the same owner (refunding leftover
    /// `escrowAdena`) and updating `bot_life_state` and `characters` coordinates in
    /// one `IMMEDIATE` transaction.
    pub fn open_bot_afk_trade_shop(
        &mut self,
        spec: &NewAfkTradeShopSpec,
        now_ms: i64,
    ) -> io::Result<OpenedBotAfkShop> {
        use rusqlite::OptionalExtension;
        const MAX_AFK_SHOP_LINES: usize = 20;
        if spec.store_type != 1 && spec.store_type != 3 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid AFK shop store_type (expected 1 or 3)",
            ));
        }
        if spec.lines.is_empty() || spec.lines.len() > MAX_AFK_SHOP_LINES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "AFK shop line count must be in 1..=20",
            ));
        }
        let town = spec.town.trim();
        if town.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "AFK shop requires a non-empty town",
            ));
        }
        if spec.escrow_adena < 0 || spec.escrow_adena > i64::from(i32::MAX) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "AFK shop escrow_adena out of range",
            ));
        }
        if let Some(snap) = spec.owner_adena_snapshot {
            if !(0..=i64::from(i32::MAX)).contains(&snap) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "AFK shop owner_adena_snapshot out of range",
                ));
            }
        }
        let mut seen_items = std::collections::HashSet::with_capacity(spec.lines.len());
        let mut expected_total: i64 = 0;
        for line in &spec.lines {
            if line.self_id == 0 || line.self_id == l2_world_data::ADENA_ITEM_ID {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "invalid AFK shop line self_id",
                ));
            }
            if !seen_items.insert(line.self_id) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "duplicate AFK shop line self_id",
                ));
            }
            if !(1..=i64::from(i32::MAX)).contains(&line.count) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "invalid AFK shop line count",
                ));
            }
            if !(1..=i64::from(i32::MAX)).contains(&line.price) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "invalid AFK shop line price",
                ));
            }
            if !(0..=i32::from(i16::MAX)).contains(&line.enchant) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "invalid AFK shop line enchant",
                ));
            }
            if spec.store_type == 3 {
                let line_total = line.count.checked_mul(line.price).ok_or_else(|| {
                    io::Error::new(io::ErrorKind::InvalidInput, "AFK buy line total overflow")
                })?;
                expected_total = expected_total.checked_add(line_total).ok_or_else(|| {
                    io::Error::new(io::ErrorKind::InvalidInput, "AFK buy escrow overflow")
                })?;
            }
        }
        if spec.store_type == 1 && spec.escrow_adena != 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "AFK sell shop must have escrow_adena == 0",
            ));
        }
        if spec.store_type == 3
            && (spec.escrow_adena <= 0
                || expected_total > i64::from(i32::MAX)
                || spec.escrow_adena != expected_total)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "AFK buy shop escrow_adena must match sum(count * price)",
            ));
        }
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        flush_pending_chars_in_tx(&tx, &self.pending, &[spec.owner_id])?;
        let owner_account: Option<String> = tx
            .query_row(
                "SELECT c.username
                 FROM characters c
                 INNER JOIN bot_life_state b ON b.characterId = c.id
                 WHERE c.id = ?1
                 LIMIT 1",
                params![spec.owner_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(sql_err)?;
        let Some(owner_account) = owner_account else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "AFK shop owner missing from characters or bot_life_state",
            ));
        };
        let active_non_shop: Option<String> = tx
            .query_row(
                "SELECT kind FROM afk_trade_shops
                 WHERE ownerId = ?1 AND status = 'active' AND kind <> 'shop'
                 LIMIT 1",
                params![spec.owner_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(sql_err)?;
        if let Some(kind) = active_non_shop {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("owner already has an active non-shop AFK trade row (kind={kind})"),
            ));
        }
        if let Some(live_adena) = spec.owner_adena_snapshot {
            tx.execute(
                "UPDATE bot_life_state SET adena = ?1, updatedAt = ?2 WHERE characterId = ?3",
                params![live_adena, now_ms, spec.owner_id],
            )
            .map_err(sql_err)?;
        }
        let prior_escrow: i64 = tx
            .query_row(
                "SELECT COALESCE(SUM(escrowAdena), 0)
                 FROM afk_trade_shops
                 WHERE ownerId = ?1 AND status = 'active' AND kind = 'shop'",
                params![spec.owner_id],
                |r| r.get(0),
            )
            .map_err(sql_err)?;
        tx.execute(
            "UPDATE afk_trade_shops
             SET status = 'closed', closedAt = ?1, escrowAdena = 0,
                 revision = revision + 1, updatedAt = ?1
             WHERE ownerId = ?2 AND status = 'active' AND kind = 'shop'",
            params![now_ms, spec.owner_id],
        )
        .map_err(sql_err)?;
        if prior_escrow > 0 {
            tx.execute(
                "UPDATE bot_life_state SET adena = adena + ?1, updatedAt = ?2 WHERE characterId = ?3",
                params![prior_escrow, now_ms, spec.owner_id],
            )
            .map_err(sql_err)?;
        }
        if spec.store_type == 3 && spec.escrow_adena > 0 {
            let debited = tx
                .execute(
                    "UPDATE bot_life_state
                     SET adena = adena - ?1, updatedAt = ?2
                     WHERE characterId = ?3 AND adena >= ?1",
                    params![spec.escrow_adena, now_ms, spec.owner_id],
                )
                .map_err(sql_err)?;
            if debited != 1 {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "AFK buy shop owner lacks sufficient Adena for escrow",
                ));
            }
        }
        let package_i64 = i64::from(spec.package_sale);
        tx.execute(
            "INSERT INTO afk_trade_shops (
                 ownerId, storeType, status, title, town,
                 locX, locY, locZ, head, appearanceJson,
                 packageSale, escrowAdena, revision,
                 createdAt, updatedAt, kind, expiresAt
             ) VALUES (
                 ?1, ?2, 'active', ?3, ?4,
                 ?5, ?6, ?7, ?8, '{}',
                 ?9, ?10, 1,
                 ?11, ?11, 'shop', 0
             )",
            params![
                spec.owner_id,
                i64::from(spec.store_type),
                spec.title,
                town,
                spec.loc_x,
                spec.loc_y,
                spec.loc_z,
                spec.head,
                package_i64,
                spec.escrow_adena,
                now_ms,
            ],
        )
        .map_err(sql_err)?;
        let shop_id = tx.last_insert_rowid();
        let mut lines = Vec::with_capacity(spec.lines.len());
        for line in &spec.lines {
            let stackable_i64 = i64::from(line.stackable);
            tx.execute(
                "INSERT INTO afk_trade_lines (
                     shopId, sourceObjectId, selfId, name, count, initialCount,
                     price, enchant, slot, stackable, createdAt, updatedAt
                 ) VALUES (
                     ?1, NULL, ?2, ?3, ?4, ?4,
                     ?5, ?6, ?7, ?8, ?9, ?9
                 )",
                params![
                    shop_id,
                    i64::from(line.self_id),
                    line.name,
                    line.count,
                    line.price,
                    line.enchant,
                    line.slot,
                    stackable_i64,
                    now_ms,
                ],
            )
            .map_err(sql_err)?;
            let line_id = tx.last_insert_rowid();
            lines.push(AfkTradeLineRow {
                id: line_id,
                shop_id,
                source_object_id: None,
                self_id: line.self_id,
                name: line.name.clone(),
                count: line.count,
                initial_count: line.count,
                price: line.price,
                enchant: line.enchant,
                slot: line.slot,
                stackable: line.stackable,
            });
        }
        tx.execute(
            "UPDATE bot_life_state
             SET activity = 'merchant', currentRegion = ?1,
                 locX = ?2, locY = ?3, locZ = ?4, updatedAt = ?5
             WHERE characterId = ?6",
            params![
                town,
                spec.loc_x,
                spec.loc_y,
                spec.loc_z,
                now_ms,
                spec.owner_id,
            ],
        )
        .map_err(sql_err)?;
        tx.execute(
            "UPDATE characters SET locX = ?1, locY = ?2, locZ = ?3 WHERE id = ?4",
            params![spec.loc_x, spec.loc_y, spec.loc_z, spec.owner_id],
        )
        .map_err(sql_err)?;
        let owner_adena: i64 = tx
            .query_row(
                "SELECT adena FROM bot_life_state WHERE characterId = ?1",
                params![spec.owner_id],
                |r| r.get(0),
            )
            .map_err(sql_err)?;
        tx.commit().map_err(sql_err)?;
        self.pending.remove(&spec.owner_id);
        Ok(OpenedBotAfkShop {
            shop: AfkTradeShopRow {
                id: shop_id,
                owner_id: spec.owner_id,
                owner_account,
                store_type: spec.store_type,
                status: "active".to_string(),
                title: spec.title.clone(),
                town: Some(town.to_string()),
                loc_x: spec.loc_x,
                loc_y: spec.loc_y,
                loc_z: spec.loc_z,
                head: spec.head,
                package_sale: spec.package_sale,
                escrow_adena: spec.escrow_adena,
                revision: 1,
                kind: "shop".to_string(),
                lines,
                corrupt: false,
            },
            refunded_prior_escrow: prior_escrow,
            owner_adena,
        })
    }

    /// Atomically settles one cold bot-to-bot purchase against a bot-owned
    /// type-1 `afk_trade_shops` row (`kind = 'shop'`) inside one `IMMEDIATE`
    /// transaction: optionally syncs buyer/seller Adena snapshots, checks revision,
    /// requires monotonic line decrement (`count > new_count`), marks `'filled'`
    /// when exhausted, debits `buyer_id`, credits `owner_id`, and transitions
    /// seller `activity = 'hunting'` on fill so memory and SQLite stay aligned.
    pub fn settle_cold_bot_afk_sell_line(
        &mut self,
        s: &ColdAfkSellSettlement,
    ) -> io::Result<Option<(u64, bool)>> {
        use rusqlite::OptionalExtension;
        if !(0..=i64::from(i32::MAX)).contains(&s.new_count)
            || !(1..=i64::from(i32::MAX)).contains(&s.adena)
            || s.owner_id == s.buyer_id
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid cold bot AFK sell settlement",
            ));
        }
        if let Some(snap) = s.buyer_adena_snapshot {
            if !(0..=i64::from(i32::MAX)).contains(&snap) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "buyer_adena_snapshot out of range",
                ));
            }
        }
        if let Some(snap) = s.seller_adena_snapshot {
            if !(0..=i64::from(i32::MAX)).contains(&snap) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "seller_adena_snapshot out of range",
                ));
            }
        }
        let expected_rev = i64::try_from(s.expected_revision).map_err(|_| {
            io::Error::new(io::ErrorKind::InvalidInput, "revision exceeds i64::MAX")
        })?;
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        let active = tx
            .query_row(
                "SELECT 1 FROM afk_trade_shops
                 WHERE id = ?1 AND ownerId = ?2 AND status = 'active'
                   AND kind = 'shop' AND storeType = 1 AND revision = ?3
                 LIMIT 1",
                params![s.shop_id, s.owner_id, expected_rev],
                |_| Ok(()),
            )
            .optional()
            .map_err(sql_err)?
            .is_some();
        if !active {
            return Ok(None);
        }
        if let Some(b_adena) = s.buyer_adena_snapshot {
            let synced = tx
                .execute(
                    "UPDATE bot_life_state SET adena = ?1, updatedAt = ?2 WHERE characterId = ?3",
                    params![b_adena, s.now_ms, s.buyer_id],
                )
                .map_err(sql_err)?;
            if synced != 1 {
                return Ok(None);
            }
        }
        if let Some(s_adena) = s.seller_adena_snapshot {
            let synced = tx
                .execute(
                    "UPDATE bot_life_state SET adena = ?1, updatedAt = ?2 WHERE characterId = ?3",
                    params![s_adena, s.now_ms, s.owner_id],
                )
                .map_err(sql_err)?;
            if synced != 1 {
                return Ok(None);
            }
        }
        let buyer_debited = tx
            .execute(
                "UPDATE bot_life_state
                 SET adena = adena - ?1, updatedAt = ?2
                 WHERE characterId = ?3 AND adena >= ?1",
                params![s.adena, s.now_ms, s.buyer_id],
            )
            .map_err(sql_err)?;
        if buyer_debited != 1 {
            return Ok(None);
        }
        let line_updated = tx
            .execute(
                "UPDATE afk_trade_lines
                 SET count = ?1, updatedAt = ?2
                 WHERE id = ?3 AND shopId = ?4 AND count > ?1",
                params![s.new_count, s.now_ms, s.line_id, s.shop_id],
            )
            .map_err(sql_err)?;
        if line_updated != 1 {
            return Ok(None);
        }
        let remaining: i64 = tx
            .query_row(
                "SELECT COUNT(*) FROM afk_trade_lines WHERE shopId = ?1 AND count > 0",
                params![s.shop_id],
                |r| r.get(0),
            )
            .map_err(sql_err)?;
        let filled = remaining == 0;
        let status = if filled { "filled" } else { "active" };
        let closed_at: Option<i64> = filled.then_some(s.now_ms);
        let shop_updated = tx
            .execute(
                "UPDATE afk_trade_shops
                 SET status = ?1, closedAt = COALESCE(?2, closedAt),
                     revision = revision + 1, updatedAt = ?3
                 WHERE id = ?4 AND ownerId = ?5 AND status = 'active'
                   AND kind = 'shop' AND revision = ?6",
                params![
                    status,
                    closed_at,
                    s.now_ms,
                    s.shop_id,
                    s.owner_id,
                    expected_rev
                ],
            )
            .map_err(sql_err)?;
        if shop_updated != 1 {
            return Ok(None);
        }
        let seller_credited = if filled {
            tx.execute(
                "UPDATE bot_life_state
                 SET adena = adena + ?1,
                     activity = CASE WHEN activity = 'merchant' THEN 'hunting' ELSE activity END,
                     updatedAt = ?2
                 WHERE characterId = ?3",
                params![s.adena, s.now_ms, s.owner_id],
            )
            .map_err(sql_err)?
        } else {
            tx.execute(
                "UPDATE bot_life_state SET adena = adena + ?1, updatedAt = ?2 WHERE characterId = ?3",
                params![s.adena, s.now_ms, s.owner_id],
            )
            .map_err(sql_err)?
        };
        if seller_credited != 1 {
            return Ok(None);
        }
        tx.commit().map_err(sql_err)?;
        Ok(Some((s.expected_revision.saturating_add(1), filled)))
    }

    /// Atomically relocates bot-owned `afk_trade_shops` for `town` and records
    /// `marker_key` in `world_meta`. Returns `(skipped, moved_count)`.
    ///
    /// Skips cleanly (leaving coordinates untouched) when `marker_key` already
    /// exists or when any target shop changed revision/ownership/status.
    pub fn relocate_bot_afk_trade_shops(
        &mut self,
        town: &str,
        placements: &[AfkShopPlacement],
        marker_key: &str,
        now_ms: i64,
    ) -> io::Result<(bool, usize)> {
        use rusqlite::OptionalExtension;
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        let already_marked = tx
            .query_row(
                "SELECT 1 FROM world_meta WHERE key = ?1 LIMIT 1",
                params![marker_key],
                |_| Ok(()),
            )
            .optional()
            .map_err(sql_err)?
            .is_some();
        if already_marked {
            return Ok((true, 0));
        }

        let mut moved = 0usize;
        for p in placements {
            let expected_rev = i64::try_from(p.expected_revision).map_err(|_| {
                io::Error::new(io::ErrorKind::InvalidInput, "revision exceeds i64::MAX")
            })?;
            let valid = tx
                .query_row(
                    "SELECT 1 FROM afk_trade_shops s
                     JOIN characters c ON c.id = s.ownerId
                     WHERE s.id = ?1 AND s.ownerId = ?2
                       AND (s.town = ?3 OR (?3 = 'Giran' AND (s.town IS NULL OR s.town = '')))
                       AND s.status = 'active' AND s.kind = 'shop'
                       AND s.revision = ?4
                       AND c.username GLOB 'bot_*'
                     LIMIT 1",
                    params![p.id, p.owner_id, town, expected_rev],
                    |_| Ok(()),
                )
                .optional()
                .map_err(sql_err)?
                .is_some();
            if !valid {
                // Roll back cleanly by dropping the uncommitted transaction.
                return Ok((true, 0));
            }
            let updated = tx
                .execute(
                    "UPDATE afk_trade_shops
                     SET locX = ?1, locY = ?2, locZ = ?3, revision = revision + 1, updatedAt = ?4
                     WHERE id = ?5 AND revision = ?6",
                    params![p.loc_x, p.loc_y, p.loc_z, now_ms, p.id, expected_rev],
                )
                .map_err(sql_err)?;
            if updated != 1 {
                return Ok((true, 0));
            }
            tx.execute(
                "UPDATE bot_life_state SET locX = ?1, locY = ?2, locZ = ?3, updatedAt = ?4
                 WHERE characterId = ?5",
                params![p.loc_x, p.loc_y, p.loc_z, now_ms, p.owner_id],
            )
            .map_err(sql_err)?;
            tx.execute(
                "UPDATE characters SET locX = ?1, locY = ?2, locZ = ?3 WHERE id = ?4",
                params![p.loc_x, p.loc_y, p.loc_z, p.owner_id],
            )
            .map_err(sql_err)?;
            moved += 1;
        }
        tx.execute(
            "INSERT INTO world_meta (key, value) VALUES (?1, ?2)",
            params![marker_key, now_ms.to_string()],
        )
        .map_err(sql_err)?;
        tx.commit().map_err(sql_err)?;
        Ok((false, moved))
    }

    /// Atomically settles a player purchase from a bot's active type-1 `afk_trade_shops`
    /// sell store in one `IMMEDIATE` transaction: debits buyer Adena, grants items,
    /// decrements all matched `afk_trade_lines`, and bumps `revision` exactly once.
    #[allow(clippy::too_many_arguments)]
    pub fn settle_bot_afk_sell_store(
        &mut self,
        buyer_id: i64,
        bot_owner_id: i64,
        shop_id: i64,
        expected_revision: u64,
        total_adena: i64,
        line_debits: &[(i64, i64)],
        grants: &[AddItemSpec],
        close_shop: bool,
        now_ms: i64,
    ) -> io::Result<u64> {
        use rusqlite::OptionalExtension;
        if total_adena <= 0 || total_adena > i64::from(i32::MAX) || line_debits.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid AFK sell store settlement",
            ));
        }
        for spec in grants {
            if spec.self_id == 0
                || spec.self_id == l2_world_data::ADENA_ITEM_ID
                || spec.enchant < 0
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "invalid AFK sell store item",
                ));
            }
        }
        let expected_rev = i64::try_from(expected_revision).map_err(|_| {
            io::Error::new(io::ErrorKind::InvalidInput, "revision exceeds i64::MAX")
        })?;
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        flush_pending_chars_in_tx(&tx, &self.pending, &[buyer_id, bot_owner_id])?;
        let active = tx
            .query_row(
                "SELECT 1 FROM afk_trade_shops
                 WHERE id = ?1 AND ownerId = ?2 AND status = 'active' AND kind = 'shop'
                   AND storeType = 1 AND revision = ?3
                 LIMIT 1",
                params![shop_id, bot_owner_id, expected_rev],
                |_| Ok(()),
            )
            .optional()
            .map_err(sql_err)?
            .is_some();
        if !active {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "AFK sell store is stale or inactive",
            ));
        }
        let buyer_race: i32 = tx
            .query_row(
                "SELECT race FROM characters WHERE id = ?1",
                params![buyer_id],
                |r| r.get(0),
            )
            .map_err(sql_err)?;
        let slot_limit = tx_inventory_slot_limit(&tx, buyer_id, buyer_race)?;
        tx_consume_item_across_stacks(&tx, buyer_id, l2_world_data::ADENA_ITEM_ID, total_adena)?;
        let world_data = self.world_data.as_deref();
        for spec in grants {
            tx_add_item(&tx, world_data, buyer_id, spec.clone())?;
        }
        let used_slots: i64 = tx
            .query_row(
                "SELECT COUNT(*) FROM items WHERE characterId = ?1",
                params![buyer_id],
                |r| r.get(0),
            )
            .map_err(sql_err)?;
        if used_slots.max(0) as usize > slot_limit {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "buyer inventory is full",
            ));
        }
        for &(line_id, debit) in line_debits {
            if debit <= 0 {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "invalid AFK line debit",
                ));
            }
            let updated = tx
                .execute(
                    "UPDATE afk_trade_lines
                     SET count = count - ?1, updatedAt = ?2
                     WHERE id = ?3 AND shopId = ?4 AND count >= ?1",
                    params![debit, now_ms, line_id, shop_id],
                )
                .map_err(sql_err)?;
            if updated != 1 {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "AFK sell line stock changed concurrently",
                ));
            }
        }
        let status = if close_shop { "filled" } else { "active" };
        let closed_at: Option<i64> = close_shop.then_some(now_ms);
        let shop_updated = tx
            .execute(
                "UPDATE afk_trade_shops
                 SET status = ?1, closedAt = COALESCE(?2, closedAt),
                     revision = revision + 1, updatedAt = ?3
                 WHERE id = ?4 AND ownerId = ?5 AND status = 'active' AND revision = ?6",
                params![status, closed_at, now_ms, shop_id, bot_owner_id, expected_rev],
            )
            .map_err(sql_err)?;
        if shop_updated != 1 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "AFK sell store revision changed concurrently",
            ));
        }
        // Keep persisted bot Adena (and closed activity state) consistent on restart.
        if close_shop {
            tx.execute(
                "UPDATE bot_life_state
                 SET adena = adena + ?1,
                     activity = CASE WHEN activity = 'merchant' THEN 'resting' ELSE activity END,
                     updatedAt = ?2
                 WHERE characterId = ?3",
                params![total_adena, now_ms, bot_owner_id],
            )
            .map_err(sql_err)?;
        } else {
            tx.execute(
                "UPDATE bot_life_state SET adena = adena + ?1, updatedAt = ?2 WHERE characterId = ?3",
                params![total_adena, now_ms, bot_owner_id],
            )
            .map_err(sql_err)?;
        }
        tx.commit().map_err(sql_err)?;
        self.pending.remove(&buyer_id);
        self.pending.remove(&bot_owner_id);
        Ok(expected_revision.saturating_add(1))
    }

    /// Atomically settles a player sale into a bot's active type-3 `afk_trade_shops`
    /// buy store in one `IMMEDIATE` transaction: verifies `selfId`, `enchant`,
    /// `equipped = 0`, `petData IS NULL`, and escrow/wallet bounds inside SQL.
    #[allow(clippy::too_many_arguments)]
    pub fn settle_bot_afk_buy_store(
        &mut self,
        seller_id: i64,
        bot_owner_id: i64,
        shop_id: i64,
        expected_revision: u64,
        total_adena: i64,
        escrow_debit: i64,
        wallet_debit: i64,
        line_debits: &[(i64, i64)],
        consumes: &[(i64, u32, i16, i64, bool)],
        close_shop: bool,
        now_ms: i64,
    ) -> io::Result<u64> {
        use rusqlite::OptionalExtension;
        if total_adena <= 0
            || total_adena > i64::from(i32::MAX)
            || escrow_debit < 0
            || wallet_debit < 0
            || escrow_debit.checked_add(wallet_debit) != Some(total_adena)
            || line_debits.is_empty()
            || consumes.is_empty()
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid AFK buy store settlement",
            ));
        }
        let expected_rev = i64::try_from(expected_revision).map_err(|_| {
            io::Error::new(io::ErrorKind::InvalidInput, "revision exceeds i64::MAX")
        })?;
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        flush_pending_chars_in_tx(&tx, &self.pending, &[seller_id, bot_owner_id])?;
        let active = tx
            .query_row(
                "SELECT 1 FROM afk_trade_shops
                 WHERE id = ?1 AND ownerId = ?2 AND status = 'active' AND kind = 'shop'
                   AND storeType = 3 AND revision = ?3 AND escrowAdena >= ?4
                 LIMIT 1",
                params![shop_id, bot_owner_id, expected_rev, escrow_debit],
                |_| Ok(()),
            )
            .optional()
            .map_err(sql_err)?
            .is_some();
        if !active {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "AFK buy store is stale, inactive, or lacks escrow",
            ));
        }
        if wallet_debit > 0 {
            let debited = tx
                .execute(
                    "UPDATE bot_life_state
                     SET adena = adena - ?1, updatedAt = ?2
                     WHERE characterId = ?3 AND adena >= ?1",
                    params![wallet_debit, now_ms, bot_owner_id],
                )
                .map_err(sql_err)?;
            if debited != 1 {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "bot wallet lacks Adena for AFK buy store",
                ));
            }
        }
        let world_data = self.world_data.as_deref();
        for &(item_id, self_id, enchant, amount, stackable) in consumes {
            if self_id == l2_world_data::ADENA_ITEM_ID || enchant < 0 {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "invalid seller item for AFK buy store",
                ));
            }
            let row_meta: Option<(String, i32)> = tx
                .query_row(
                    "SELECT name, slot FROM items
                     WHERE id = ?1 AND characterId = ?2 AND selfId = ?3
                       AND enchant = ?4 AND equipped = 0 AND petData IS NULL
                     LIMIT 1",
                    params![item_id, seller_id, i64::from(self_id), i64::from(enchant)],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()
                .map_err(sql_err)?;
            let Some((item_name, item_slot)) = row_meta else {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "seller item unavailable, mismatched, or locked",
                ));
            };
            tx_consume_item(&tx, world_data, seller_id, item_id, amount, stackable)?;
            // Credit the purchased item directly into the buying bot's inventory
            // inside the same atomic transaction so player-sold goods are never lost.
            tx_add_item(
                &tx,
                world_data,
                bot_owner_id,
                AddItemSpec {
                    self_id,
                    name: item_name,
                    amount,
                    enchant,
                    slot: item_slot,
                    stackable,
                },
            )?;
        }
        tx_add_item(
            &tx,
            world_data,
            seller_id,
            AddItemSpec {
                self_id: l2_world_data::ADENA_ITEM_ID,
                name: "Adena".to_string(),
                amount: total_adena,
                enchant: 0,
                slot: 0,
                stackable: true,
            },
        )?;
        for &(line_id, debit) in line_debits {
            if debit <= 0 {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "invalid AFK line debit",
                ));
            }
            let updated = tx
                .execute(
                    "UPDATE afk_trade_lines
                     SET count = count - ?1, updatedAt = ?2
                     WHERE id = ?3 AND shopId = ?4 AND count >= ?1",
                    params![debit, now_ms, line_id, shop_id],
                )
                .map_err(sql_err)?;
            if updated != 1 {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "AFK buy line quota changed concurrently",
                ));
            }
        }
        let status = if close_shop { "filled" } else { "active" };
        let closed_at: Option<i64> = close_shop.then_some(now_ms);
        let shop_updated = tx
            .execute(
                "UPDATE afk_trade_shops
                 SET escrowAdena = escrowAdena - ?1, status = ?2, closedAt = COALESCE(?3, closedAt),
                     revision = revision + 1, updatedAt = ?4
                 WHERE id = ?5 AND ownerId = ?6 AND status = 'active' AND revision = ?7 AND escrowAdena >= ?1",
                params![escrow_debit, status, closed_at, now_ms, shop_id, bot_owner_id, expected_rev],
            )
            .map_err(sql_err)?;
        if shop_updated != 1 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "AFK buy store revision or escrow changed concurrently",
            ));
        }
        if close_shop {
            tx.execute(
                "UPDATE bot_life_state
                 SET activity = CASE WHEN activity = 'merchant' THEN 'resting' ELSE activity END,
                     updatedAt = ?1
                 WHERE characterId = ?2",
                params![now_ms, bot_owner_id],
            )
            .map_err(sql_err)?;
        }
        tx.commit().map_err(sql_err)?;
        self.pending.remove(&seller_id);
        self.pending.remove(&bot_owner_id);
        Ok(expected_revision.saturating_add(1))
    }

    pub fn load_manor_production(
        &self,
        castle_id: i64,
        period: i64,
    ) -> io::Result<Vec<ManorProductionRow>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT castleId, seedId, canProduce, startProduce, seedPrice, period \
                 FROM castle_manor_production \
                 WHERE castleId = ?1 AND period = ?2 ORDER BY seedId",
            )
            .map_err(sql_err)?;
        let rows = stmt
            .query_map(params![castle_id, period], |r| {
                Ok(ManorProductionRow {
                    castle_id: r.get(0)?,
                    seed_id: r.get(1)?,
                    can_produce: r.get(2)?,
                    start_produce: r.get(3)?,
                    seed_price: r.get(4)?,
                    period: r.get(5)?,
                })
            })
            .map_err(sql_err)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(sql_err)
    }

    pub fn load_manor_procure(
        &self,
        castle_id: i64,
        period: i64,
    ) -> io::Result<Vec<ManorProcureRow>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT castleId, cropId, canBuy, startBuy, price, rewardType, period \
                 FROM castle_manor_procure \
                 WHERE castleId = ?1 AND period = ?2 ORDER BY cropId",
            )
            .map_err(sql_err)?;
        let rows = stmt
            .query_map(params![castle_id, period], |r| {
                Ok(ManorProcureRow {
                    castle_id: r.get(0)?,
                    crop_id: r.get(1)?,
                    can_buy: r.get(2)?,
                    start_buy: r.get(3)?,
                    price: r.get(4)?,
                    reward_type: r.get(5)?,
                    period: r.get(6)?,
                })
            })
            .map_err(sql_err)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(sql_err)
    }

    pub fn load_manor_state(&self, castle_id: i64) -> io::Result<Option<ManorStateRow>> {
        self.conn
            .query_row(
                "SELECT castleId, nextTurnoverMs, lastTurnoverMs, approved, reservedBudget, spentBudget \
                 FROM castle_manor_state WHERE castleId = ?1",
                params![castle_id],
                |r| {
                    Ok(ManorStateRow {
                        castle_id: r.get(0)?,
                        next_turnover_ms: r.get(1)?,
                        last_turnover_ms: r.get(2)?,
                        approved: r.get::<_, i64>(3)? != 0,
                        reserved_budget: r.get(4)?,
                        spent_budget: r.get(5)?,
                    })
                },
            )
            .optional()
            .map_err(sql_err)
    }

    pub fn save_manor_state(&mut self, row: &ManorStateRow) -> io::Result<()> {
        let t0 = self.sqlite_write_start();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        tx_save_manor_state(&tx, row)?;
        tx.commit().map_err(sql_err)?;
        self.finish_sqlite_write(t0);
        Ok(())
    }

    pub fn upsert_manor_production(&mut self, row: &ManorProductionRow) -> io::Result<()> {
        if row.castle_id <= 0
            || row.seed_id <= 0
            || row.can_produce < 0
            || row.start_produce < 0
            || row.seed_price <= 0
            || !matches!(row.period, 0 | 1)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid manor production row",
            ));
        }
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        tx.execute(
            "INSERT INTO castle_manor_production \
             (castleId, seedId, canProduce, startProduce, seedPrice, period) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6) \
             ON CONFLICT(castleId, seedId, period) DO UPDATE SET \
               canProduce = excluded.canProduce, \
               startProduce = excluded.startProduce, \
               seedPrice = excluded.seedPrice",
            params![
                row.castle_id,
                row.seed_id,
                row.can_produce,
                row.start_produce,
                row.seed_price,
                row.period
            ],
        )
        .map_err(sql_err)?;
        tx.commit().map_err(sql_err)?;
        Ok(())
    }

    pub fn upsert_manor_procure(&mut self, row: &ManorProcureRow) -> io::Result<()> {
        if row.castle_id <= 0
            || row.crop_id <= 0
            || row.can_buy < 0
            || row.start_buy < 0
            || row.price <= 0
            || !matches!(row.reward_type, 1 | 2)
            || !matches!(row.period, 0 | 1)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid manor procure row",
            ));
        }
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        tx.execute(
            "INSERT INTO castle_manor_procure \
             (castleId, cropId, canBuy, startBuy, price, rewardType, period) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) \
             ON CONFLICT(castleId, cropId, period) DO UPDATE SET \
               canBuy = excluded.canBuy, \
               startBuy = excluded.startBuy, \
               price = excluded.price, \
               rewardType = excluded.rewardType",
            params![
                row.castle_id,
                row.crop_id,
                row.can_buy,
                row.start_buy,
                row.price,
                row.reward_type,
                row.period
            ],
        )
        .map_err(sql_err)?;
        tx.commit().map_err(sql_err)?;
        Ok(())
    }

    /// Credits a manor harvest crop into the player's inventory with `i32::MAX`-safe
    /// multi-stack splitting and capacity/weight validation.
    pub fn manor_award_crop(
        &mut self,
        character_id: i64,
        crop_id: u32,
        amount: i64,
        expand_inv_level: i32,
        max_load: f64,
    ) -> io::Result<Vec<ItemRecord>> {
        if amount <= 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "crop award amount must be positive",
            ));
        }
        let world_data = self.world_data.clone();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        flush_pending_chars_in_tx(&tx, &self.pending, &[character_id])?;
        let race = tx_require_character_race(&tx, character_id)?;
        let created = tx_credit_stackable_multi(
            &tx,
            world_data.as_deref(),
            character_id,
            race,
            expand_inv_level,
            crop_id,
            amount,
            max_load,
            0,
            0.0,
        )?;
        tx.commit().map_err(sql_err)?;
        self.pending.remove(&character_id);
        Ok(created)
    }

    /// Atomically purchases seeds from a castle's active manor production list (period 0).
    /// Credits the castle treasury via `l2_siege_core::manor::evaluate_manor_trade`.
    pub fn manor_buy_seed(
        &mut self,
        character_id: i64,
        castle_id: i64,
        seed_id: i32,
        amount: i64,
        expand_inv_level: i32,
        max_load: f64,
    ) -> io::Result<ManorBuySeedOutcome> {
        if castle_id <= 0 || seed_id <= 0 || amount <= 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid manor buy parameters",
            ));
        }
        let world_data = self.world_data.clone();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        flush_pending_chars_in_tx(&tx, &self.pending, &[character_id])?;
        let race = tx_require_character_race(&tx, character_id)?;

        let prod: Option<(i64, i64)> = tx
            .query_row(
                "SELECT canProduce, seedPrice FROM castle_manor_production \
                 WHERE castleId = ?1 AND seedId = ?2 AND period = 0",
                params![castle_id, i64::from(seed_id)],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(sql_err)?;
        let Some((can_produce, seed_price)) = prod else {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "seed not offered by this castle",
            ));
        };
        let (tax_percent, treasury) = tx_load_castle_tax_treasury(&tx, castle_id)?;
        let trade = l2_siege_core::manor::evaluate_manor_trade(
            &l2_siege_core::manor::ManorTradeInput {
                is_crop: false,
                amount,
                quantity: can_produce,
                price: seed_price,
                reward_type: 0,
                max_adena: l2_siege_core::tax::MAX_ADENA,
                treasury,
                cross_territory: false,
                reward_item_price: 0,
            },
        );
        if !trade.ok || trade.treasury_after > l2_siege_core::tax::MAX_ADENA {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "manor seed trade rejected",
            ));
        }

        let adena_freed_slots = tx_count_adena_rows_freed(&tx, character_id, trade.cost)?;
        tx_debit_adena(&tx, character_id, trade.cost)?;
        let items = tx_credit_stackable_multi(
            &tx,
            world_data.as_deref(),
            character_id,
            race,
            expand_inv_level,
            seed_id as u32,
            amount,
            max_load,
            adena_freed_slots,
            0.0,
        )?;
        let remaining_qty = can_produce - amount;
        tx.execute(
            "UPDATE castle_manor_production SET canProduce = ?1 \
             WHERE castleId = ?2 AND seedId = ?3 AND period = 0",
            params![remaining_qty, castle_id, i64::from(seed_id)],
        )
        .map_err(sql_err)?;
        tx_save_castle_finance(
            &tx,
            &CastleFinanceUpdate {
                castle_id,
                tax_percent,
                treasury: trade.treasury_after,
            },
        )?;
        tx.commit().map_err(sql_err)?;
        self.pending.remove(&character_id);
        Ok(ManorBuySeedOutcome {
            items,
            treasury_after: trade.treasury_after,
            remaining_qty,
            cost: trade.cost,
        })
    }

    /// Atomically buys one non-stackable Harvester (item 5125) from a Manor Manager,
    /// debiting `price` Adena from the buyer and crediting the castle treasury.
    #[allow(clippy::too_many_arguments)]
    pub fn manor_buy_harvester(
        &mut self,
        character_id: i64,
        castle_id: i64,
        harvester_id: u32,
        price: i64,
        expand_inv_level: i32,
        max_load: f64,
    ) -> io::Result<(Vec<ItemRecord>, i64)> {
        if castle_id <= 0 || harvester_id == 0 || price <= 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid harvester purchase parameters",
            ));
        }
        let world_data = self.world_data.clone();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        flush_pending_chars_in_tx(&tx, &self.pending, &[character_id])?;
        let race = tx_require_character_race(&tx, character_id)?;
        let (tax_percent, treasury) = tx_load_castle_tax_treasury(&tx, castle_id)?;
        let treasury_after = treasury.checked_add(price).ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "castle treasury overflow")
        })?;
        if treasury_after > l2_siege_core::tax::MAX_ADENA {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "castle treasury at MAX_ADENA",
            ));
        }
        let freed_slots = tx_count_adena_rows_freed(&tx, character_id, price)?;
        let mut inv_stmt = tx
            .prepare("SELECT selfId, amount FROM items WHERE characterId = ?1 AND amount > 0")
            .map_err(sql_err)?;
        let existing_rows: Vec<(i64, i64)> = inv_stmt
            .query_map(params![character_id], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(sql_err)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(sql_err)?;
        drop(inv_stmt);
        let used_slots = existing_rows.len().saturating_sub(freed_slots);
        let max_slots = crate::warehouse_limits::inventory_capacity(race, expand_inv_level);
        if used_slots.saturating_add(1) > max_slots {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "inventory full",
            ));
        }
        let cur_mass: f64 = existing_rows
            .iter()
            .map(|(sid, amt)| item_mass(world_data.as_deref(), (*sid).max(0) as u32) * (*amt as f64))
            .sum();
        let add_mass = item_mass(world_data.as_deref(), harvester_id);
        if max_load > 0.0 && cur_mass + add_mass > max_load {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "inventory overweight",
            ));
        }
        tx_debit_adena(&tx, character_id, price)?;
        let _created = tx_add_item(
            &tx,
            world_data.as_deref(),
            character_id,
            AddItemSpec {
                self_id: harvester_id,
                name: "Harvester".to_string(),
                amount: 1,
                enchant: 0,
                slot: 0,
                stackable: false,
            },
        )?;
        tx_save_castle_finance(
            &tx,
            &CastleFinanceUpdate {
                castle_id,
                tax_percent,
                treasury: treasury_after,
            },
        )?;
        tx.commit().map_err(sql_err)?;
        self.pending.remove(&character_id);
        let items = self.load_items(character_id)?;
        Ok((items, treasury_after))
    }

    /// Atomically sells crops to a castle's active manor procure list (period 0).
    /// Resolves `reward_type` -> `(reward_item_id, reward_item_price)` inside the
    /// `IMMEDIATE` transaction, draws first from `reservedBudget - spentBudget`
    /// (debiting `castle_sieges.treasury` only for any unreserved excess so total
    /// castle Adena outflow matches `cost + commission` exactly once), and credits
    /// the reward item with `i32::MAX`-safe multi-stack splitting and capacity/weight checks.
    #[allow(clippy::too_many_arguments)]
    pub fn manor_sell_crop(
        &mut self,
        character_id: i64,
        castle_id: i64,
        crop_id: i32,
        amount: i64,
        reward1_id: u32,
        reward1_price: i64,
        reward2_id: u32,
        reward2_price: i64,
        cross_territory: bool,
        expand_inv_level: i32,
        max_load: f64,
        now_ms: i64,
    ) -> io::Result<ManorSellCropOutcome> {
        if castle_id <= 0 || crop_id <= 0 || amount <= 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid manor sell parameters",
            ));
        }
        let world_data = self.world_data.clone();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        flush_pending_chars_in_tx(&tx, &self.pending, &[character_id])?;
        let race = tx_require_character_race(&tx, character_id)?;

        let proc_row: Option<(i64, i64, i64)> = tx
            .query_row(
                "SELECT canBuy, price, rewardType FROM castle_manor_procure \
                 WHERE castleId = ?1 AND cropId = ?2 AND period = 0",
                params![castle_id, i64::from(crop_id)],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .map_err(sql_err)?;
        let Some((can_buy, price, reward_type)) = proc_row else {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "crop not procured by this castle",
            ));
        };
        let (reward_item_id, reward_item_price) = match reward_type {
            1 => (reward1_id, reward1_price),
            2 => (reward2_id, reward2_price),
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "invalid manor rewardType",
                ));
            }
        };
        if reward_item_id == 0 || reward_item_price <= 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid manor reward item",
            ));
        }
        let (tax_percent, treasury) = tx_load_castle_tax_treasury(&tx, castle_id)?;
        let (reserved_budget, spent_budget): (i64, i64) = tx
            .query_row(
                "SELECT reservedBudget, spentBudget FROM castle_manor_state WHERE castleId = ?1",
                params![castle_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(sql_err)?
            .unwrap_or((0, 0));
        let avail_reserve = reserved_budget.saturating_sub(spent_budget).max(0);
        let available_funds = treasury.saturating_add(avail_reserve);
        let trade = l2_siege_core::manor::evaluate_manor_trade(
            &l2_siege_core::manor::ManorTradeInput {
                is_crop: true,
                amount,
                quantity: can_buy,
                price,
                reward_type,
                max_adena: l2_siege_core::tax::MAX_ADENA,
                treasury: available_funds,
                cross_territory,
                reward_item_price,
            },
        );
        let reward_amount = trade.reward_count.unwrap_or(0);
        if !trade.ok || reward_amount <= 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "manor crop trade rejected",
            ));
        }

        let crop_mass = item_mass(world_data.as_deref(), crop_id as u32);
        let freed_slots = tx_consume_item_across_stacks(&tx, character_id, crop_id as u32, amount)?;
        let freed_mass = crop_mass * (amount as f64);

        let _items = tx_credit_stackable_multi(
            &tx,
            world_data.as_deref(),
            character_id,
            race,
            expand_inv_level,
            reward_item_id,
            reward_amount,
            max_load,
            freed_slots,
            freed_mass,
        )?;
        let remaining_qty = can_buy - amount;
        tx.execute(
            "UPDATE castle_manor_procure SET canBuy = ?1 \
             WHERE castleId = ?2 AND cropId = ?3 AND period = 0",
            params![remaining_qty, castle_id, i64::from(crop_id)],
        )
        .map_err(sql_err)?;
        let total_debit = -trade.treasury_delta;
        let from_reserve = total_debit.min(avail_reserve);
        let from_treasury = total_debit - from_reserve;
        let treasury_after = treasury.saturating_sub(from_treasury);
        tx_save_castle_finance(
            &tx,
            &CastleFinanceUpdate {
                castle_id,
                tax_percent,
                treasury: treasury_after,
            },
        )?;
        let next_turnover = next_manor_turnover_ms(now_ms);
        tx.execute(
            "INSERT INTO castle_manor_state (castleId, nextTurnoverMs, lastTurnoverMs, approved, reservedBudget, spentBudget) \
             VALUES (?1, ?2, 0, 0, 0, ?3) \
             ON CONFLICT(castleId) DO UPDATE SET spentBudget = spentBudget + excluded.spentBudget",
            params![castle_id, next_turnover, total_debit],
        )
        .map_err(sql_err)?;
        tx.commit().map_err(sql_err)?;
        self.pending.remove(&character_id);
        Ok(ManorSellCropOutcome {
            reward_item_id,
            reward_amount,
            treasury_after,
            commission: trade.commission,
            cost: trade.cost,
            remaining_qty,
        })
    }

    /// Configures a next-period (period 1) seed production order gated by
    /// `manor_configure_allowed_at` (which keeps 20:00 open to match canonical
    /// `manor.order_and_trade` vectors). The NPC bypass layer (`manor.rs`)
    /// additionally enforces the live 6-min lockout and `0.6x..10x` `base_price`
    /// bounds from `item_wire`. Seeds are paid for by players in Adena.
    pub fn manor_configure_seed(
        &mut self,
        castle_id: i64,
        seed_id: i32,
        quantity: i64,
        price: i64,
        seed_limit: i64,
        now_ms: i64,
    ) -> io::Result<()> {
        if castle_id <= 0
            || !l2_siege_core::manor::manor_configure_allowed_at(
                now_ms, false, quantity, price, 0, seed_limit,
            )
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "manor seed configuration rejected",
            ));
        }
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        tx.execute(
            "INSERT INTO castle_manor_production \
             (castleId, seedId, canProduce, startProduce, seedPrice, period) \
             VALUES (?1, ?2, ?3, ?3, ?4, 1) \
             ON CONFLICT(castleId, seedId, period) DO UPDATE SET \
               canProduce = excluded.canProduce, \
               startProduce = excluded.startProduce, \
               seedPrice = excluded.seedPrice",
            params![castle_id, i64::from(seed_id), quantity, price],
        )
        .map_err(sql_err)?;
        tx.commit().map_err(sql_err)?;
        Ok(())
    }

    /// Configures a next-period (period 1) crop procurement order gated by
    /// `manor_configure_allowed_at` and `evaluate_manor_reserve` (crop budget only).
    /// The NPC bypass layer (`manor.rs`) additionally enforces the live 6-min
    /// lockout and `0.6x..10x` `base_price` bounds from `item_wire`.
    pub fn manor_configure_crop(
        &mut self,
        castle_id: i64,
        crop_id: i32,
        quantity: i64,
        price: i64,
        reward_type: i64,
        crop_limit: i64,
        now_ms: i64,
    ) -> io::Result<()> {
        if castle_id <= 0
            || !l2_siege_core::manor::manor_configure_allowed_at(
                now_ms,
                true,
                quantity,
                price,
                reward_type,
                crop_limit,
            )
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "manor crop configuration rejected",
            ));
        }
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        let (_, treasury) = tx_load_castle_tax_treasury(&tx, castle_id)?;
        let other_crop_cost = tx_sum_manor_crop_cost(&tx, castle_id, 1, Some(i64::from(crop_id)))?;
        let this_cost = quantity.checked_mul(price).ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "manor crop budget overflow")
        })?;
        let crop_cost = other_crop_cost.checked_add(this_cost).ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "manor crop budget overflow")
        })?;
        let (ok, _, _) = l2_siege_core::manor::evaluate_manor_reserve(treasury, 0, crop_cost);
        if !ok {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "insufficient castle treasury for manor reserve",
            ));
        }
        tx.execute(
            "INSERT INTO castle_manor_procure \
             (castleId, cropId, canBuy, startBuy, price, rewardType, period) \
             VALUES (?1, ?2, ?3, ?3, ?4, ?5, 1) \
             ON CONFLICT(castleId, cropId, period) DO UPDATE SET \
               canBuy = excluded.canBuy, \
               startBuy = excluded.startBuy, \
               price = excluded.price, \
               rewardType = excluded.rewardType",
            params![castle_id, i64::from(crop_id), quantity, price, reward_type],
        )
        .map_err(sql_err)?;
        tx.commit().map_err(sql_err)?;
        Ok(())
    }

    /// Approves the castle's next-period manor orders during the open 20:00..06:00 window.
    pub fn manor_approve_next_period(&mut self, castle_id: i64, now_ms: i64) -> io::Result<()> {
        if castle_id <= 0 || !l2_siege_core::manor::is_manor_config_window_open(now_ms) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "manor config window is closed",
            ));
        }
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        let (_, treasury) = tx_load_castle_tax_treasury(&tx, castle_id)?;
        let crop_cost = tx_sum_manor_crop_cost(&tx, castle_id, 1, None)?;
        let (ok, _, _) = l2_siege_core::manor::evaluate_manor_reserve(treasury, 0, crop_cost);
        if !ok {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "insufficient castle treasury for manor reserve",
            ));
        }
        let next_turnover = next_manor_turnover_ms(now_ms);
        tx.execute(
            "INSERT INTO castle_manor_state (castleId, nextTurnoverMs, lastTurnoverMs, approved, reservedBudget, spentBudget) \
             VALUES (?1, ?2, 0, 1, 0, 0) \
             ON CONFLICT(castleId) DO UPDATE SET approved = 1",
            params![castle_id, next_turnover],
        )
        .map_err(sql_err)?;
        tx.commit().map_err(sql_err)?;
        Ok(())
    }

    /// Reserves remaining projected crop procurement budget from castle treasury
    /// once the daily configuration window closes (`06:00`). Seeds are paid by
    /// players in Adena, so only crop cost is reserved. Subtracts already-spent
    /// `spentBudget` so late reservations never double-reserve.
    pub fn manor_reserve_budget(&mut self, castle_id: i64, now_ms: i64) -> io::Result<Option<i64>> {
        if l2_siege_core::manor::is_manor_config_window_open(now_ms) {
            return Ok(None);
        }
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        let (reserved_existing, spent_existing): (i64, i64) = tx
            .query_row(
                "SELECT reservedBudget, spentBudget FROM castle_manor_state WHERE castleId = ?1",
                params![castle_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(sql_err)?
            .unwrap_or((0, 0));
        if reserved_existing > 0 {
            return Ok(None);
        }
        let crop_cost = tx_sum_manor_crop_cost(&tx, castle_id, 0, None)?;
        let remaining_to_reserve = crop_cost.saturating_sub(spent_existing).max(0);
        if remaining_to_reserve == 0 {
            return Ok(None);
        }
        let (tax_percent, treasury) = tx_load_castle_tax_treasury(&tx, castle_id)?;
        let (ok, treasury_after, reserved) =
            l2_siege_core::manor::evaluate_manor_reserve(treasury, 0, remaining_to_reserve);
        let (Some(after), Some(res_amt)) = (treasury_after, reserved) else {
            return Ok(None);
        };
        if !ok {
            return Ok(None);
        }
        tx_save_castle_finance(
            &tx,
            &CastleFinanceUpdate {
                castle_id,
                tax_percent,
                treasury: after,
            },
        )?;
        let total_reserved = spent_existing.checked_add(res_amt).ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "manor reserved budget overflow")
        })?;
        let next_turnover = next_manor_turnover_ms(now_ms);
        tx.execute(
            "INSERT INTO castle_manor_state (castleId, nextTurnoverMs, lastTurnoverMs, approved, reservedBudget, spentBudget) \
             VALUES (?1, ?2, 0, 0, ?3, ?4) \
             ON CONFLICT(castleId) DO UPDATE SET reservedBudget = excluded.reservedBudget",
            params![castle_id, next_turnover, total_reserved, spent_existing],
        )
        .map_err(sql_err)?;
        tx.commit().map_err(sql_err)?;
        Ok(Some(after))
    }

    /// Executes daily manor turnover settlement inside an atomic `IMMEDIATE` transaction:
    /// - Enforces `now_ms >= nextTurnoverMs` inside the transaction for idempotency.
    /// - Transfers 90% of mature harvest per procured crop to `clan_warehouse_items`
    ///   (only when the table exists, `owner_clan_id` exists in `clans`, and deposit succeeds).
    /// - Refunds unspent reserved budget (`max(0, reserved - spent)`) to castle treasury.
    /// - Rolls period 1 -> period 0 (if approved), resets counters, advances `nextTurnoverMs`.
    pub fn manor_run_turnover(
        &mut self,
        castle_id: i64,
        owner_clan_id: Option<i64>,
        now_ms: i64,
        next_turnover_ms: i64,
        mature_map: &HashMap<i32, i32>,
    ) -> io::Result<ManorTurnoverOutcome> {
        let world_data = self.world_data.clone();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        let state: Option<(i64, bool, i64, i64)> = tx
            .query_row(
                "SELECT nextTurnoverMs, approved, reservedBudget, spentBudget FROM castle_manor_state WHERE castleId = ?1",
                params![castle_id],
                |r| {
                    Ok((
                        r.get(0)?,
                        r.get::<_, i64>(1)? != 0,
                        r.get(2)?,
                        r.get(3)?,
                    ))
                },
            )
            .optional()
            .map_err(sql_err)?;
        let (scheduled_next, approved, reserved, spent) =
            state.unwrap_or((next_manor_turnover_ms(now_ms), false, 0, 0));
        let (tax_percent, treasury) = tx_load_castle_tax_treasury(&tx, castle_id)?;
        if now_ms < scheduled_next {
            return Ok(ManorTurnoverOutcome {
                ran: false,
                treasury_after: treasury,
                refund: 0,
                transferred_crops: Vec::new(),
                next_turnover_ms: scheduled_next,
            });
        }

        let mut stmt = tx
            .prepare(
                "SELECT cropId, startBuy, canBuy FROM castle_manor_procure \
                 WHERE castleId = ?1 AND period = 0",
            )
            .map_err(sql_err)?;
        let crop_rows: Vec<(i32, i64, i64)> = stmt
            .query_map(params![castle_id], |r| {
                Ok((r.get::<_, i64>(0)? as i32, r.get(1)?, r.get(2)?))
            })
            .map_err(sql_err)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(sql_err)?;
        drop(stmt);

        let has_clan_wh: bool = tx
            .query_row(
                "SELECT 1 FROM sqlite_master WHERE type='table' AND name='clan_warehouse_items'",
                [],
                |_| Ok(true),
            )
            .optional()
            .map_err(sql_err)?
            .unwrap_or(false);

        let mut total_harvest: i64 = 0;
        let mut transferred_crops = Vec::new();
        for (crop_id, start_buy, can_buy) in crop_rows {
            let sold = (start_buy - can_buy).max(0);
            if sold <= 0 {
                continue;
            }
            total_harvest = total_harvest.saturating_add(sold);
            let (_, transferred, _, _, _) =
                l2_siege_core::manor::evaluate_manor_settlement(0, 0, 0, sold);
            if transferred > 0 && has_clan_wh {
                if let Some(clan_id) = owner_clan_id.filter(|&id| id > 0) {
                    let mature_id = mature_map.get(&crop_id).copied().unwrap_or(crop_id);
                    if tx_deposit_clan_warehouse_crop(
                        &tx,
                        world_data.as_deref(),
                        clan_id,
                        mature_id as u32,
                        transferred,
                        now_ms,
                    )? {
                        transferred_crops.push((mature_id, transferred));
                    }
                }
            }
        }

        let (treasury_after, _, _, refund, _) =
            l2_siege_core::manor::evaluate_manor_settlement(treasury, reserved, spent, total_harvest);
        let clamped_treasury = treasury_after.clamp(0, l2_siege_core::tax::MAX_ADENA);
        tx_save_castle_finance(
            &tx,
            &CastleFinanceUpdate {
                castle_id,
                tax_percent,
                treasury: clamped_treasury,
            },
        )?;

        tx.execute(
            "DELETE FROM castle_manor_production WHERE castleId = ?1 AND period = 0",
            params![castle_id],
        )
        .map_err(sql_err)?;
        tx.execute(
            "DELETE FROM castle_manor_procure WHERE castleId = ?1 AND period = 0",
            params![castle_id],
        )
        .map_err(sql_err)?;
        if approved {
            tx.execute(
                "UPDATE castle_manor_production SET period = 0 WHERE castleId = ?1 AND period = 1",
                params![castle_id],
            )
            .map_err(sql_err)?;
            tx.execute(
                "UPDATE castle_manor_procure SET period = 0 WHERE castleId = ?1 AND period = 1",
                params![castle_id],
            )
            .map_err(sql_err)?;
        }
        tx_save_manor_state(
            &tx,
            &ManorStateRow {
                castle_id,
                next_turnover_ms,
                last_turnover_ms: now_ms,
                approved: false,
                reserved_budget: 0,
                spent_budget: 0,
            },
        )?;
        tx.commit().map_err(sql_err)?;
        Ok(ManorTurnoverOutcome {
            ran: true,
            treasury_after: clamped_treasury,
            refund,
            transferred_crops,
            next_turnover_ms,
        })
    }

    /// Reads all active `castle_functions` rows for `castle_id`.
    pub fn fetch_castle_functions(&self, castle_id: i64) -> io::Result<Vec<CastleFunctionRow>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT castleId, type, level, lease, rate, endTime \
                 FROM castle_functions WHERE castleId = ?1 ORDER BY type",
            )
            .map_err(sql_err)?;
        let rows = stmt
            .query_map(params![castle_id], |r| {
                Ok(CastleFunctionRow {
                    castle_id: r.get(0)?,
                    func_type: r.get(1)?,
                    level: r.get(2)?,
                    lease: r.get(3)?,
                    rate: r.get(4)?,
                    end_time: r.get(5)?,
                })
            })
            .map_err(sql_err)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(sql_err)?);
        }
        Ok(out)
    }

    /// Reads a single `castle_functions` row by `(castle_id, func_type)`.
    pub fn castle_function(
        &self,
        castle_id: i64,
        func_type: i32,
    ) -> io::Result<Option<CastleFunctionRow>> {
        self.conn
            .query_row(
                "SELECT castleId, type, level, lease, rate, endTime \
                 FROM castle_functions WHERE castleId = ?1 AND type = ?2",
                params![castle_id, func_type],
                |r| {
                    Ok(CastleFunctionRow {
                        castle_id: r.get(0)?,
                        func_type: r.get(1)?,
                        level: r.get(2)?,
                        lease: r.get(3)?,
                        rate: r.get(4)?,
                        end_time: r.get(5)?,
                    })
                },
            )
            .optional()
            .map_err(sql_err)
    }

    /// Upserts a `castle_functions` row inside an `IMMEDIATE` transaction.
    pub fn upsert_castle_function(&mut self, row: &CastleFunctionRow) -> io::Result<()> {
        validate_castle_function_row(row)?;
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        tx_upsert_castle_function(&tx, row)?;
        tx.commit().map_err(sql_err)?;
        Ok(())
    }

    /// Atomically debits `cost` Adena from `character_id` (splitting stacks safely,
    /// `i32::MAX`-bounded) and upserts `row` into `castle_functions`.
    pub fn purchase_castle_function_atomic(
        &mut self,
        character_id: i64,
        cost: i64,
        row: &CastleFunctionRow,
    ) -> io::Result<()> {
        validate_castle_function_row(row)?;
        if cost < 0 || cost > l2_siege_core::tax::MAX_ADENA {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid castle function cost",
            ));
        }
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        flush_pending_chars_in_tx(&tx, &self.pending, &[character_id])?;
        tx_require_character(&tx, character_id)?;
        if cost > 0 {
            tx_debit_adena(&tx, character_id, cost)?;
        }
        tx_upsert_castle_function(&tx, row)?;
        tx.commit().map_err(sql_err)?;
        self.pending.remove(&character_id);
        Ok(())
    }

    /// Removes a `castle_functions` row (e.g. on expiration or ownership transfer).
    pub fn delete_castle_function(&mut self, castle_id: i64, func_type: i32) -> io::Result<()> {
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        tx.execute(
            "DELETE FROM castle_functions WHERE castleId = ?1 AND type = ?2",
            params![castle_id, func_type],
        )
        .map_err(sql_err)?;
        tx.commit().map_err(sql_err)?;
        Ok(())
    }

    /// Atomically debits `total_cost` Adena and credits `qty` of stackable `item_id`
    /// while enforcing C4 inventory slot and weight limits inside ONE `IMMEDIATE`
    /// transaction. Any error rolls back the Adena debit and item writes together.
    #[allow(clippy::too_many_arguments)]
    pub fn purchase_clan_hall_item_atomic(
        &mut self,
        character_id: i64,
        item_id: u32,
        qty: i64,
        total_cost: i64,
        max_load: f64,
        expand_inv_level: i32,
    ) -> io::Result<Vec<ItemRecord>> {
        if qty <= 0
            || qty > i64::from(i32::MAX)
            || total_cost < 0
            || total_cost > i64::from(i32::MAX)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid_quantity",
            ));
        }
        let world_data = self.world_data.clone();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        flush_pending_chars_in_tx(&tx, &self.pending, &[character_id])?;
        let race = tx_require_character_race(&tx, character_id)?;
        if total_cost > 0 {
            tx_debit_adena(&tx, character_id, total_cost)?;
        }
        let created = tx_credit_stackable_multi(
            &tx,
            world_data.as_deref(),
            character_id,
            race,
            expand_inv_level,
            item_id,
            qty,
            max_load,
            0,
            0.0,
        )?;
        tx.commit().map_err(sql_err)?;
        self.pending.remove(&character_id);
        Ok(created)
    }

    /// Atomically debits `amount` Adena from `character_id` (split-stack safe, `MAX_ADENA`-bounded).
    #[must_use = "check the returned debit/mutation result; discarding it risks silent C4 economy dupes"]
    pub fn debit_character_adena_atomic(
        &mut self,
        character_id: i64,
        amount: i64,
    ) -> io::Result<()> {
        if amount < 0 || amount > l2_siege_core::tax::MAX_ADENA {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid Adena debit amount",
            ));
        }
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        flush_pending_chars_in_tx(&tx, &self.pending, &[character_id])?;
        tx_require_character(&tx, character_id)?;
        if amount > 0 {
            tx_debit_adena(&tx, character_id, amount)?;
        }
        tx.commit().map_err(sql_err)?;
        self.pending.remove(&character_id);
        Ok(())
    }

    /// Atomically credits `amount` Adena to `character_id` (used for refunding failed teleports).
    pub fn credit_character_adena_atomic(
        &mut self,
        character_id: i64,
        amount: i64,
    ) -> io::Result<()> {
        if amount < 0 || amount > l2_siege_core::tax::MAX_ADENA {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid Adena credit amount",
            ));
        }
        let world_data = self.world_data.clone();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        flush_pending_chars_in_tx(&tx, &self.pending, &[character_id])?;
        tx_require_character(&tx, character_id)?;
        if amount > 0 {
            tx_credit_adena(&tx, world_data.as_deref(), character_id, amount)?;
        }
        tx.commit().map_err(sql_err)?;
        self.pending.remove(&character_id);
        Ok(())
    }

    /// Reads persisted castle siege registrations from `castle_sieges.state.registrations`.
    pub fn load_castle_siege_registrations(&self) -> io::Result<HashMap<u32, Vec<(i64, String)>>> {
        let mut stmt = self
            .conn
            .prepare("SELECT castleId, state FROM castle_sieges ORDER BY castleId")
            .map_err(sql_err)?;
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))
            .map_err(sql_err)?;
        let mut out = HashMap::new();
        for row in rows {
            let (castle_id, raw) = row.map_err(sql_err)?;
            let Ok(castle_u32) = u32::try_from(castle_id) else {
                continue;
            };
            let Ok(state) = serde_json::from_str::<serde_json::Value>(&raw) else {
                continue;
            };
            let Some(arr) = state.get("registrations").and_then(serde_json::Value::as_array) else {
                continue;
            };
            let mut regs = Vec::new();
            for entry in arr {
                let Some(clan_id) = entry.get("clanId").and_then(serde_json::Value::as_i64) else {
                    continue;
                };
                let Some(side) = entry.get("side").and_then(serde_json::Value::as_str) else {
                    continue;
                };
                if clan_id > 0
                    && matches!(side, "attacker" | "defender" | "defender_pending")
                {
                    regs.push((clan_id, side.to_string()));
                }
            }
            if !regs.is_empty() {
                out.insert(castle_u32, regs);
            }
        }
        Ok(out)
    }

    /// Atomically persists castle siege `registrations` inside `castle_sieges.state`
    /// while preserving existing `ownerClanId`, `formerOwners`, and `residence` fields.
    pub fn save_castle_siege_registrations(
        &mut self,
        castle_id: i64,
        registrations: &[(i64, String)],
    ) -> io::Result<()> {
        if castle_id <= 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid castle_id for siege registrations",
            ));
        }
        let t0 = self.sqlite_write_start();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        let existing: Option<String> = tx
            .query_row(
                "SELECT state FROM castle_sieges WHERE castleId = ?1",
                params![castle_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(sql_err)?;
        let mut root = match existing.as_deref().map(str::trim) {
            None | Some("") => serde_json::json!({}),
            Some(raw) => {
                let parsed: serde_json::Value = serde_json::from_str(raw).map_err(|err| {
                    io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!("corrupt castle_sieges state for castle {castle_id}: {err}"),
                    )
                })?;
                if !parsed.is_object() {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!("castle_sieges state for castle {castle_id} is not a JSON object"),
                    ));
                }
                parsed
            }
        };
        let root_obj = root.as_object_mut().ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidData, "castle state is not an object")
        })?;
        let serialized_regs: Vec<serde_json::Value> = registrations
            .iter()
            .filter(|(clan_id, side)| {
                *clan_id > 0 && matches!(side.as_str(), "attacker" | "defender" | "defender_pending")
            })
            .map(|(clan_id, side)| {
                serde_json::json!({
                    "clanId": clan_id,
                    "side": side,
                })
            })
            .collect();
        root_obj.insert(
            "registrations".to_string(),
            serde_json::Value::Array(serialized_regs),
        );
        let state_json = serde_json::to_string(&root)
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
        tx.execute(
            "INSERT INTO castle_sieges (castleId, state) VALUES (?1, ?2) \
             ON CONFLICT(castleId) DO UPDATE SET state = excluded.state",
            params![castle_id, state_json],
        )
        .map_err(sql_err)?;
        tx.commit().map_err(sql_err)?;
        self.finish_sqlite_write(t0);
        Ok(())
    }

    /// Atomically persists castle `ownerClanId`, `formerOwners`, optional battle-scoped
    /// `originalOwner` / `battleEndsAt`, and optional registration removal for the new owner
    /// inside `castle_sieges.state` (preserving `residence` tax/treasury fields) and
    /// optionally clears `castle_functions`.
    pub fn save_castle_ownership_atomic(
        &mut self,
        castle_id: i64,
        owner_clan_id: i64,
        former_owners: &[i64],
        original_owner: Option<i64>,
        battle_ends_at: Option<i64>,
        clear_functions: bool,
    ) -> io::Result<()> {
        self.save_castle_ownership_with_reg_atomic(
            castle_id,
            owner_clan_id,
            former_owners,
            original_owner,
            battle_ends_at,
            clear_functions,
            None,
        )
    }

    /// Same as [`Self::save_castle_ownership_atomic`] and also removes `remove_reg_clan_id`
    /// from `registrations` inside the same `IMMEDIATE` transaction.
    #[allow(clippy::too_many_arguments)]
    pub fn save_castle_ownership_with_reg_atomic(
        &mut self,
        castle_id: i64,
        owner_clan_id: i64,
        former_owners: &[i64],
        original_owner: Option<i64>,
        battle_ends_at: Option<i64>,
        clear_functions: bool,
        remove_reg_clan_id: Option<i64>,
    ) -> io::Result<()> {
        if castle_id <= 0 || owner_clan_id < 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid castle ownership update",
            ));
        }
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        let existing: Option<String> = tx
            .query_row(
                "SELECT state FROM castle_sieges WHERE castleId = ?1",
                params![castle_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(sql_err)?;
        let mut root = match existing.as_deref().map(str::trim) {
            None | Some("") => serde_json::json!({}),
            Some(raw) => {
                let parsed: serde_json::Value = serde_json::from_str(raw).map_err(|err| {
                    io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!("corrupt castle_sieges state for castle {castle_id}: {err}"),
                    )
                })?;
                if !parsed.is_object() {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!("castle_sieges state for castle {castle_id} is not a JSON object"),
                    ));
                }
                parsed
            }
        };
        let root_obj = root.as_object_mut().ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidData, "castle state is not an object")
        })?;
        root_obj.insert(
            "ownerClanId".to_string(),
            serde_json::Value::from(owner_clan_id),
        );
        root_obj.insert(
            "formerOwners".to_string(),
            serde_json::Value::Array(
                former_owners
                    .iter()
                    .copied()
                    .map(serde_json::Value::from)
                    .collect(),
            ),
        );
        if let Some(orig) = original_owner.filter(|&id| id > 0) {
            root_obj.insert(
                "originalOwner".to_string(),
                serde_json::Value::from(orig),
            );
        } else {
            root_obj.remove("originalOwner");
        }
        if let Some(ends_at) = battle_ends_at.filter(|&ts| ts > 0) {
            root_obj.insert(
                "battleEndsAt".to_string(),
                serde_json::Value::from(ends_at),
            );
        } else {
            root_obj.remove("battleEndsAt");
        }
        if let Some(drop_clan) = remove_reg_clan_id {
            if let Some(regs) = root_obj
                .get_mut("registrations")
                .and_then(serde_json::Value::as_array_mut)
            {
                regs.retain(|entry| {
                    entry.get("clanId").and_then(serde_json::Value::as_i64) != Some(drop_clan)
                });
            }
        }
        let state_json = serde_json::to_string(&root)
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
        tx.execute(
            "INSERT INTO castle_sieges (castleId, state) VALUES (?1, ?2) \
             ON CONFLICT(castleId) DO UPDATE SET state = excluded.state",
            params![castle_id, state_json],
        )
        .map_err(sql_err)?;
        if clear_functions {
            tx.execute(
                "DELETE FROM castle_functions WHERE castleId = ?1",
                params![castle_id],
            )
            .map_err(sql_err)?;
        }
        tx.commit().map_err(sql_err)?;
        Ok(())
    }

    /// Atomically persists castle ownership and residence finance (`tax` / `treasury`)
    /// inside one `IMMEDIATE` SQLite transaction while preserving unrelated siege JSON fields.
    pub fn set_castle_owner_and_finance_atomic(
        &mut self,
        castle_id: i64,
        owner_clan_id: i64,
        former_owners: &[i64],
        tax_percent: i64,
        treasury: i64,
    ) -> io::Result<()> {
        if castle_id <= 0
            || owner_clan_id < 0
            || !(0..=100).contains(&tax_percent)
            || !(0..=l2_siege_core::tax::MAX_ADENA).contains(&treasury)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid castle owner/finance update",
            ));
        }
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        let existing: Option<String> = tx
            .query_row(
                "SELECT state FROM castle_sieges WHERE castleId = ?1",
                params![castle_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(sql_err)?;
        let mut root = match existing.as_deref().map(str::trim) {
            None | Some("") => serde_json::json!({}),
            Some(raw) => {
                let parsed: serde_json::Value = serde_json::from_str(raw).map_err(|err| {
                    io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!("corrupt castle_sieges state for castle {castle_id}: {err}"),
                    )
                })?;
                if !parsed.is_object() {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!("castle_sieges state for castle {castle_id} is not a JSON object"),
                    ));
                }
                parsed
            }
        };
        let root_obj = root.as_object_mut().ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidData, "castle state is not an object")
        })?;
        root_obj.insert("ownerClanId".to_string(), serde_json::Value::from(owner_clan_id));
        root_obj.insert(
            "formerOwners".to_string(),
            serde_json::Value::Array(
                former_owners
                    .iter()
                    .copied()
                    .map(serde_json::Value::from)
                    .collect(),
            ),
        );
        let residence = root_obj
            .entry("residence".to_string())
            .or_insert_with(|| serde_json::json!({}));
        if !residence.is_object() {
            *residence = serde_json::json!({});
        }
        let residence_obj = residence.as_object_mut().ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidData, "castle residence is not an object")
        })?;
        residence_obj.insert("tax".to_string(), serde_json::Value::from(tax_percent));
        residence_obj.insert("treasury".to_string(), serde_json::Value::from(treasury));
        let state_json = serde_json::to_string(&root)
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
        tx.execute(
            "INSERT INTO castle_sieges (castleId, state) VALUES (?1, ?2)              ON CONFLICT(castleId) DO UPDATE SET state = excluded.state",
            params![castle_id, state_json],
        )
        .map_err(sql_err)?;
        tx.commit().map_err(sql_err)?;
        Ok(())
    }

    /// Clears battle-scoped `formerOwners`, `originalOwner`, and `battleEndsAt` from
    /// `castle_sieges.state` when a siege ends or boots stale/peacetime, preserving
    /// `ownerClanId`, `residence`, and `registrations`.
    pub fn clear_castle_battle_owners(&mut self, castle_id: i64) -> io::Result<()> {
        if castle_id <= 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid castle id for battle owner cleanup",
            ));
        }
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        let existing: Option<String> = tx
            .query_row(
                "SELECT state FROM castle_sieges WHERE castleId = ?1",
                params![castle_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(sql_err)?;
        let Some(raw) = existing.as_deref().map(str::trim).filter(|s| !s.is_empty()) else {
            return Ok(());
        };
        let mut root: serde_json::Value = serde_json::from_str(raw).map_err(|err| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("corrupt castle_sieges state for castle {castle_id}: {err}"),
            )
        })?;
        let root_obj = root.as_object_mut().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("castle_sieges state for castle {castle_id} is not a JSON object"),
            )
        })?;
        let had_former = root_obj
            .get("formerOwners")
            .and_then(serde_json::Value::as_array)
            .is_some_and(|a| !a.is_empty());
        let had_orig = root_obj.contains_key("originalOwner");
        let had_battle_ends = root_obj.contains_key("battleEndsAt");
        if !had_former && !had_orig && !had_battle_ends {
            return Ok(());
        }
        root_obj.insert("formerOwners".to_string(), serde_json::Value::Array(Vec::new()));
        root_obj.remove("originalOwner");
        root_obj.remove("battleEndsAt");
        let state_json = serde_json::to_string(&root)
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
        tx.execute(
            "UPDATE castle_sieges SET state = ?2 WHERE castleId = ?1",
            params![castle_id, state_json],
        )
        .map_err(sql_err)?;
        tx.commit().map_err(sql_err)?;
        Ok(())
    }

    /// Loads persisted castle ownership snapshots from `castle_sieges.state`.
    pub fn load_castle_ownership(&self) -> io::Result<Vec<CastleOwnershipRow>> {
        let mut stmt = self
            .conn
            .prepare("SELECT castleId, state FROM castle_sieges ORDER BY castleId")
            .map_err(sql_err)?;
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))
            .map_err(sql_err)?;
        let mut out = Vec::new();
        for row in rows {
            let (castle_id, raw) = row.map_err(sql_err)?;
            let Ok(root) = serde_json::from_str::<serde_json::Value>(&raw) else {
                continue;
            };
            let Some(owner_clan_id) = root.get("ownerClanId").and_then(serde_json::Value::as_i64)
            else {
                continue;
            };
            let former_owners = root
                .get("formerOwners")
                .and_then(serde_json::Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(serde_json::Value::as_i64)
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            let original_owner = root
                .get("originalOwner")
                .and_then(serde_json::Value::as_i64)
                .filter(|&id| id > 0);
            let battle_ends_at = root
                .get("battleEndsAt")
                .and_then(serde_json::Value::as_i64)
                .filter(|&ts| ts > 0);
            out.push(CastleOwnershipRow {
                castle_id,
                owner_clan_id,
                former_owners,
                original_owner,
                battle_ends_at,
            });
        }
        Ok(out)
    }

    /// Sums `castle_tax_income` for the 24h window ending at `now_ms`, mirroring
    /// `Repository.castleTaxIncome24h`: buckets strictly after `minute - 1440` and
    /// at or before `minute`.
    pub fn castle_tax_income_24h(&self, now_ms: i64) -> io::Result<HashMap<u32, i64>> {
        let minute = l2_siege_core::tax::tax_income_minute(now_ms);
        let mut stmt = self
            .conn
            .prepare(
                "SELECT castleId, SUM(amount) FROM castle_tax_income \
                 WHERE minute > ?1 AND minute <= ?2 GROUP BY castleId",
            )
            .map_err(sql_err)?;
        let rows = stmt
            .query_map(
                params![minute.saturating_sub(l2_siege_core::tax::TAX_INCOME_DAY_MINUTES), minute],
                |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)),
            )
            .map_err(sql_err)?;
        let mut out = HashMap::new();
        for row in rows {
            let (castle_id, amount) = row.map_err(sql_err)?;
            if let Ok(castle_id) = u32::try_from(castle_id) {
                out.insert(castle_id, amount);
            }
        }
        Ok(out)
    }

    /// Atomically consumes `lines` from `character_id`'s inventory and credits total
    /// sale Adena inside one `IMMEDIATE` transaction (`Database.sellItemsToNpc`).
    pub fn sell_to_npc(
        &mut self,
        character_id: i64,
        lines: &[SellLineSpec],
    ) -> io::Result<i64> {
        if lines.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "sell requires at least one line",
            ));
        }
        let mut seen = std::collections::HashSet::with_capacity(lines.len());
        for line in lines {
            if line.object_id < 1
                || !seen.insert(line.object_id)
                || line.amount < 1
                || line.amount > i64::from(i32::MAX)
                || line.unit_price < 0
                || line.self_id == 57
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "invalid NPC sale line",
                ));
            }
        }

        let world_data = self.world_data.clone();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        flush_pending_chars_in_tx(&tx, &self.pending, &[character_id])?;
        tx_require_character(&tx, character_id)?;

        let mut payout: i64 = 0;
        let mut updates: Vec<(i64, i64)> = Vec::with_capacity(lines.len());
        for line in lines {
            let row: Option<(i64, i64, i64, Option<String>)> = tx
                .query_row(
                    "SELECT selfId, amount, equipped, petData FROM items \
                     WHERE id = ?1 AND characterId = ?2",
                    params![line.object_id, character_id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                )
                .optional()
                .map_err(sql_err)?;
            let Some((db_self_id, db_amount, db_equipped, pet_data)) = row else {
                return Err(io::Error::new(
                    io::ErrorKind::NotFound,
                    "NPC sale item missing",
                ));
            };
            if db_self_id != i64::from(line.self_id)
                || db_equipped != 0
                || pet_data.is_some()
                || db_self_id == 57
                || db_amount < line.amount
                || db_amount != line.expected_amount
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "NPC sale item changed",
                ));
            }
            let line_payout = line
                .unit_price
                .checked_mul(line.amount)
                .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "payout overflow"))?;
            payout = payout
                .checked_add(line_payout)
                .filter(|&v| v <= i64::from(i32::MAX))
                .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "payout overflow"))?;
            updates.push((line.object_id, db_amount - line.amount));
        }

        let existing_adena: i64 = tx
            .query_row(
                "SELECT COALESCE(SUM(amount), 0) FROM items \
                 WHERE characterId = ?1 AND selfId = 57 AND equipped = 0 AND amount > 0",
                params![character_id],
                |r| r.get(0),
            )
            .map_err(sql_err)?;
        let new_adena = existing_adena
            .checked_add(payout)
            .filter(|&v| v <= i64::from(i32::MAX))
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Adena Int32 overflow"))?;

        for (object_id, remaining) in updates {
            if remaining > 0 {
                tx.execute(
                    "UPDATE items SET amount = ?1 WHERE id = ?2 AND characterId = ?3",
                    params![remaining, object_id, character_id],
                )
                .map_err(sql_err)?;
            } else {
                tx.execute(
                    "DELETE FROM items WHERE id = ?1 AND characterId = ?2",
                    params![object_id, character_id],
                )
                .map_err(sql_err)?;
            }
        }

        if payout > 0 {
            tx_add_item(
                &tx,
                world_data.as_deref(),
                character_id,
                AddItemSpec {
                    self_id: 57,
                    name: "Adena".to_string(),
                    amount: payout,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )?;
        }

        tx.commit().map_err(sql_err)?;
        self.pending.remove(&character_id);
        Ok(new_adena)
    }

    /// Lists all items in the player's account warehouse (`account_warehouse_items`),
    /// ordered by `id` (`DatabasePlayerWarehouse.js::fetchPlayerWarehouseItems`).
    ///
    /// # Safety / Transaction Invariant
    /// Uses `unchecked_transaction()` without `IMMEDIATE` because both helpers called
    /// inside (`tx_resolve_player_wh_owner` and `tx_fetch_account_wh_items`) execute
    /// strictly read-only `SELECT` statements and never mutate SQLite state.
    pub fn fetch_account_warehouse_items(
        &self,
        character_id: i64,
        account_name: &str,
    ) -> Result<Vec<ItemRecord>, WarehouseError> {
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|e| WarehouseError::Io(sql_err(e)))?;
        let (canonical_account, _) = tx_resolve_player_wh_owner(&tx, character_id, account_name)?;
        tx_fetch_account_wh_items(&tx, self.world_data.as_deref(), &canonical_account)
    }

    /// Atomically deposits `lines` from `character_id`'s `items` into `account_warehouse_items`,
    /// enforcing `player_wh_capacity` (the caller passes the C4 effective personal
    /// warehouse capacity from `crate::warehouse_limits`, or a legacy explicit
    /// override) and deducting `fee_per_slot * lines.len()` Adena
    /// (`DatabasePlayerWarehouse.js::transferPlayerWarehouseBatch` mode=`deposit`).
    pub fn warehouse_deposit_batch(
        &mut self,
        character_id: i64,
        account_name: &str,
        lines: &[WarehouseLineSpec],
        player_wh_capacity: usize,
        fee_per_slot: i64,
    ) -> Result<Vec<ItemRecord>, WarehouseError> {
        validate_wh_lines(lines)?;
        let total_fee = compute_wh_deposit_fee(lines.len(), fee_per_slot)?;
        let world_data = self.world_data.clone();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(|e| WarehouseError::Io(sql_err(e)))?;
        flush_pending_chars_in_tx(&tx, &self.pending, &[character_id])?;
        let (canonical_account, _) = tx_resolve_player_wh_owner(&tx, character_id, account_name)?;

        if lines.is_empty() {
            let items = tx_fetch_account_wh_items(&tx, world_data.as_deref(), &canonical_account)?;
            tx.commit().map_err(|e| WarehouseError::Io(sql_err(e)))?;
            self.pending.remove(&character_id);
            return Ok(items);
        }

        let mut adena_rows = tx_load_post_deposit_adena_rows(&tx, character_id, lines)?;

        for line in lines {
            let row: Option<(i64, String, i64, i64, i64, Option<String>)> = tx
                .query_row(
                    "SELECT selfId, name, amount, enchant, equipped, petData FROM items \
                     WHERE id = ?1 AND characterId = ?2",
                    params![line.item_id, character_id],
                    |r| {
                        Ok((
                            r.get(0)?,
                            r.get(1)?,
                            r.get(2)?,
                            r.get(3)?,
                            r.get(4)?,
                            r.get(5)?,
                        ))
                    },
                )
                .optional()
                .map_err(|e| WarehouseError::Io(sql_err(e)))?;
            let Some((db_self_id, db_name, db_amount, db_enchant, db_equipped, pet_data)) = row
            else {
                return Err(WarehouseError::InvalidTransfer);
            };
            if db_equipped != 0
                || db_self_id != i64::from(line.self_id)
                || db_amount < line.amount
            {
                return Err(WarehouseError::InvalidTransfer);
            }
            let enchant = db_enchant.max(0);
            let is_stackable = line.stackable && pet_data.is_none();
            if !is_stackable && line.amount != 1 {
                return Err(WarehouseError::InvalidTransfer);
            }

            let target: Option<(i64, i64)> = if is_stackable {
                tx.query_row(
                    "SELECT id, amount FROM account_warehouse_items \
                     WHERE accountName = ?1 COLLATE NOCASE AND selfId = ?2 AND enchant = ?3 \
                       AND petData IS NULL AND amount > 0 \
                     ORDER BY id LIMIT 1",
                    params![canonical_account, db_self_id, enchant],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()
                .map_err(|e| WarehouseError::Io(sql_err(e)))?
            } else {
                None
            };

            let slots: i64 = tx
                .query_row(
                    "SELECT COUNT(*) FROM account_warehouse_items \
                     WHERE accountName = ?1 COLLATE NOCASE AND amount > 0",
                    params![canonical_account],
                    |r| r.get(0),
                )
                .map_err(|e| WarehouseError::Io(sql_err(e)))?;
            let new_slots = usize::from(target.is_none());
            if !crate::warehouse_limits::warehouse_deposit_fits(
                player_wh_capacity,
                slots.max(0) as usize,
                new_slots,
            ) {
                return Err(WarehouseError::WarehouseFull);
            }

            let existing_amt = target.map_or(0, |(_, a)| a.max(0)) as u64;
            let merged = merge_stacks(existing_amt, line.amount as u64, MAX_STACK)
                .filter(|m| m.second == 0)
                .ok_or(WarehouseError::StackOverflow)?;
            let new_wh_amount = verify_wh_deposit_line(
                &mut adena_rows,
                db_amount,
                existing_amt,
                line.amount,
                fee_per_slot,
            )?;
            debug_assert_eq!(new_wh_amount, merged.first as i64);

            if let Some((wh_id, _)) = target {
                tx.execute(
                    "UPDATE account_warehouse_items SET amount = ?1 WHERE id = ?2",
                    params![new_wh_amount, wh_id],
                )
                .map_err(|e| WarehouseError::Io(sql_err(e)))?;
            } else {
                tx.execute(
                    "INSERT INTO account_warehouse_items \
                     (accountName, selfId, name, amount, enchant, petData) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![
                        canonical_account,
                        db_self_id,
                        db_name,
                        line.amount,
                        enchant,
                        pet_data
                    ],
                )
                .map_err(|e| WarehouseError::Io(sql_err(e)))?;
            }

            let inv_rem = db_amount - line.amount;
            if inv_rem > 0 {
                tx.execute(
                    "UPDATE items SET amount = ?1 WHERE id = ?2 AND characterId = ?3",
                    params![inv_rem, line.item_id, character_id],
                )
                .map_err(|e| WarehouseError::Io(sql_err(e)))?;
            } else {
                tx.execute(
                    "DELETE FROM items WHERE id = ?1 AND characterId = ?2",
                    params![line.item_id, character_id],
                )
                .map_err(|e| WarehouseError::Io(sql_err(e)))?;
            }
        }

        if total_fee > 0 {
            tx_debit_adena(&tx, character_id, total_fee)
                .map_err(|_| WarehouseError::NotEnoughAdena)?;
        }

        let remaining_wh =
            tx_fetch_account_wh_items(&tx, world_data.as_deref(), &canonical_account)?;
        tx.commit().map_err(|e| WarehouseError::Io(sql_err(e)))?;
        self.pending.remove(&character_id);
        Ok(remaining_wh)
    }

    /// Atomically withdraws `lines` from `account_warehouse_items` into `character_id`'s `items`,
    /// enforcing C4 inventory slot and weight limits (`WarehouseWithdrawLimits.assertDatabaseCapacity`).
    pub fn warehouse_withdraw_batch(
        &mut self,
        character_id: i64,
        account_name: &str,
        lines: &[WarehouseLineSpec],
        max_load: f64,
    ) -> Result<Vec<ItemRecord>, WarehouseError> {
        validate_wh_lines(lines)?;
        let world_data = self.world_data.clone();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(|e| WarehouseError::Io(sql_err(e)))?;
        flush_pending_chars_in_tx(&tx, &self.pending, &[character_id])?;
        let (canonical_account, race) =
            tx_resolve_player_wh_owner(&tx, character_id, account_name)?;

        if lines.is_empty() {
            let items = tx_fetch_account_wh_items(&tx, world_data.as_deref(), &canonical_account)?;
            tx.commit().map_err(|e| WarehouseError::Io(sql_err(e)))?;
            self.pending.remove(&character_id);
            return Ok(items);
        }

        struct PreparedWithdraw {
            source_id: i64,
            self_id: u32,
            name: String,
            source_amount: i64,
            amount: i64,
            enchant: i64,
            stackable: bool,
            pet_data: Option<String>,
            mass: f64,
        }

        let mut prepared = Vec::with_capacity(lines.len());
        for line in lines {
            let row: Option<(i64, String, i64, i64, Option<String>)> = tx
                .query_row(
                    "SELECT selfId, name, amount, enchant, petData FROM account_warehouse_items \
                     WHERE id = ?1 AND accountName = ?2 COLLATE NOCASE AND amount > 0",
                    params![line.item_id, canonical_account],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
                )
                .optional()
                .map_err(|e| WarehouseError::Io(sql_err(e)))?;
            let Some((db_self_id, db_name, db_amount, db_enchant, pet_data)) = row else {
                return Err(WarehouseError::InvalidTransfer);
            };
            if db_self_id != i64::from(line.self_id) || db_amount < line.amount || line.amount <= 0 {
                return Err(WarehouseError::InvalidTransfer);
            }
            let inv_item_amt: i64 = if line.stackable && pet_data.is_none() {
                tx.query_row(
                    "SELECT COALESCE((SELECT amount FROM items \
                     WHERE characterId = ?1 AND selfId = ?2 AND enchant = ?3 AND equipped = 0 AND petData IS NULL AND amount > 0 \
                     ORDER BY id LIMIT 1), 0)",
                    params![character_id, db_self_id, db_enchant.max(0)],
                    |r| r.get(0),
                )
                .map_err(|e| WarehouseError::Io(sql_err(e)))?
            } else {
                0
            };
            let withdraw_ok = u64::try_from(db_amount)
                .ok()
                .zip(u64::try_from(inv_item_amt).ok())
                .zip(u64::try_from(line.amount).ok())
                .is_some_and(|((wh_item, inv_item), take)| {
                    l2_economy_verified::warehouse_withdraw(
                        l2_economy_verified::WarehouseState {
                            inv_adena: 0,
                            inv_item,
                            wh_adena: 0,
                            wh_item,
                        },
                        take,
                    )
                    .is_some()
                });
            if !withdraw_ok {
                return Err(WarehouseError::StackOverflow);
            }
            let is_stackable = line.stackable && pet_data.is_none();
            if !is_stackable && line.amount != 1 {
                return Err(WarehouseError::InvalidTransfer);
            }
            let self_id = u32::try_from(db_self_id).unwrap_or(0);
            let mass = world_data
                .as_deref()
                .and_then(|wd| wd.item_wire.get(&self_id))
                .map(|w| w.mass)
                .filter(|m| m.is_finite() && *m > 0.0)
                .unwrap_or(0.0);
            prepared.push(PreparedWithdraw {
                source_id: line.item_id,
                self_id,
                name: db_name,
                source_amount: db_amount,
                amount: line.amount,
                enchant: db_enchant.max(0),
                stackable: is_stackable,
                pet_data,
                mass,
            });
        }

        let slot_limit =
            tx_inventory_slot_limit(&tx, character_id, race).map_err(WarehouseError::Io)?;

        let mut bag_stmt = tx
            .prepare(
                "SELECT selfId, amount, enchant, equipped, petData FROM items \
                 WHERE characterId = ?1 AND amount > 0 ORDER BY id",
            )
            .map_err(|e| WarehouseError::Io(sql_err(e)))?;
        let bag_rows: Vec<(i64, i64, i64, i64, Option<String>)> = bag_stmt
            .query_map(params![character_id], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })
            .map_err(|e| WarehouseError::Io(sql_err(e)))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| WarehouseError::Io(sql_err(e)))?;
        drop(bag_stmt);

        let mut current_slots: usize = 0;
        let mut current_load = 0.0f64;
        let mut stacks: HashMap<(u32, i64), i64> = HashMap::new();
        for (row_self_id_i64, row_amount, row_enchant, row_equipped, row_pet) in bag_rows {
            if row_amount <= 0 {
                continue;
            }
            let row_self_id = u32::try_from(row_self_id_i64).unwrap_or(0);
            let wire = world_data
                .as_deref()
                .and_then(|wd| wd.item_wire.get(&row_self_id));
            let row_stackable = wire.is_some_and(|w| w.stackable)
                || prepared
                    .iter()
                    .any(|p| p.stackable && p.self_id == row_self_id);
            let row_mass = wire
                .map(|w| w.mass)
                .filter(|m| m.is_finite() && *m > 0.0)
                .unwrap_or(0.0);
            if row_stackable {
                current_slots = current_slots.saturating_add(1);
                if row_equipped == 0 && row_pet.is_none() {
                    stacks
                        .entry((row_self_id, row_enchant.max(0)))
                        .or_insert(row_amount);
                }
            } else {
                current_slots = current_slots.saturating_add(row_amount as usize);
            }
            current_load += row_mass * (row_amount as f64);
        }

        let mut added_slots: usize = 0;
        let mut added_load = 0.0f64;
        let mut stack_overflow = false;
        for entry in &prepared {
            if entry.stackable {
                let key = (entry.self_id, entry.enchant);
                if let Some(prev) = stacks.get_mut(&key) {
                    match prev.checked_add(entry.amount) {
                        Some(next) if next <= i64::from(i32::MAX) => *prev = next,
                        _ => stack_overflow = true,
                    }
                } else {
                    added_slots = added_slots.saturating_add(1);
                    stacks.insert(key, entry.amount);
                }
            } else {
                added_slots = added_slots.saturating_add(entry.amount as usize);
            }
            added_load += entry.mass * (entry.amount as f64);
        }

        if !crate::warehouse_limits::inventory_withdraw_fits(
            slot_limit,
            current_slots,
            added_slots,
        ) {
            return Err(WarehouseError::InventoryFull);
        }
        if added_load > 0.0 && max_load.is_finite() && max_load > 0.0 {
            let next_load = current_load + added_load;
            if !next_load.is_finite() || next_load > max_load {
                return Err(WarehouseError::WeightLimit);
            }
        }
        if stack_overflow {
            return Err(WarehouseError::StackOverflow);
        }

        for entry in &prepared {
            let target: Option<(i64, i64)> = if entry.stackable {
                tx.query_row(
                    "SELECT id, amount FROM items \
                     WHERE characterId = ?1 AND selfId = ?2 AND enchant = ?3 AND equipped = 0 AND petData IS NULL AND amount > 0 \
                     ORDER BY id LIMIT 1",
                    params![character_id, i64::from(entry.self_id), entry.enchant],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()
                .map_err(|e| WarehouseError::Io(sql_err(e)))?
            } else {
                None
            };

            let existing_amt = target.map_or(0, |(_, a)| a.max(0)) as u64;
            let merged = merge_stacks(existing_amt, entry.amount as u64, MAX_STACK)
                .filter(|m| m.second == 0)
                .ok_or(WarehouseError::StackOverflow)?;
            let inv_amount = merged.first as i64;

            if let Some((inv_id, _)) = target {
                tx.execute(
                    "UPDATE items SET amount = ?1 WHERE id = ?2 AND characterId = ?3",
                    params![inv_amount, inv_id, character_id],
                )
                .map_err(|e| WarehouseError::Io(sql_err(e)))?;
            } else {
                tx.execute(
                    "INSERT INTO items(selfId, name, amount, enchant, petData, equipped, slot, characterId) \
                     VALUES (?1, ?2, ?3, ?4, ?5, 0, 0, ?6)",
                    params![
                        i64::from(entry.self_id),
                        entry.name,
                        entry.amount,
                        entry.enchant,
                        entry.pet_data,
                        character_id
                    ],
                )
                .map_err(|e| WarehouseError::Io(sql_err(e)))?;
            }

            let wh_rem = entry.source_amount - entry.amount;
            if wh_rem > 0 {
                tx.execute(
                    "UPDATE account_warehouse_items SET amount = ?1 WHERE id = ?2",
                    params![wh_rem, entry.source_id],
                )
                .map_err(|e| WarehouseError::Io(sql_err(e)))?;
            } else {
                tx.execute(
                    "DELETE FROM account_warehouse_items WHERE id = ?1",
                    params![entry.source_id],
                )
                .map_err(|e| WarehouseError::Io(sql_err(e)))?;
            }
        }

        let remaining_wh =
            tx_fetch_account_wh_items(&tx, world_data.as_deref(), &canonical_account)?;
        tx.commit().map_err(|e| WarehouseError::Io(sql_err(e)))?;
        self.pending.remove(&character_id);
        Ok(remaining_wh)
    }

    /// Lists same-account non-bot characters (excluding `sender_char_id`) eligible for C4 freight.
    pub fn fetch_account_freight_recipients(
        &self,
        sender_char_id: i64,
        account_name: &str,
    ) -> Result<Vec<(i64, String)>, WarehouseError> {
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|e| WarehouseError::Io(sql_err(e)))?;
        let (canonical_account, _) =
            tx_resolve_player_wh_owner(&tx, sender_char_id, account_name)?;
        let mut stmt = tx
            .prepare_cached(
                "SELECT c.id, c.name FROM characters c                  WHERE c.username = ?1 COLLATE NOCASE AND c.id <> ?2                    AND NOT EXISTS (SELECT 1 FROM bot_life_state life WHERE life.characterId = c.id)                  ORDER BY c.id",
            )
            .map_err(|e| WarehouseError::Io(sql_err(e)))?;
        let rows = stmt
            .query_map(params![canonical_account, sender_char_id], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
            })
            .map_err(|e| WarehouseError::Io(sql_err(e)))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| WarehouseError::Io(sql_err(e)))?;
        Ok(rows)
    }

    /// Lists freight items awaiting pickup by `character_id` on `account_name`.
    pub fn fetch_freight_items(
        &self,
        character_id: i64,
        account_name: &str,
    ) -> Result<Vec<ItemRecord>, WarehouseError> {
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|e| WarehouseError::Io(sql_err(e)))?;
        let (canonical_account, _) = tx_resolve_player_wh_owner(&tx, character_id, account_name)?;
        tx_fetch_freight_items(&tx, self.world_data.as_deref(), &canonical_account, character_id)
    }

    /// Atomically sends `lines` from `sender_char_id` to same-account `recipient_char_id`'s
    /// `freight_items`, enforcing C4's 20-slot Freight cap, tradability guards,
    /// `pet_data` migration (no orphan rows or lost pet state), `fee_per_slot * lines.len()`
    /// Adena fee, and `i32::MAX` stack overflow bounds inside one `IMMEDIATE` transaction.
    pub fn freight_deposit_batch(
        &mut self,
        sender_char_id: i64,
        recipient_char_id: i64,
        account_name: &str,
        lines: &[WarehouseLineSpec],
        fee_per_slot: i64,
        now_ms: i64,
    ) -> Result<(), WarehouseError> {
        if sender_char_id <= 0
            || recipient_char_id <= 0
            || sender_char_id == recipient_char_id
        {
            return Err(WarehouseError::InvalidTransfer);
        }
        validate_wh_lines(lines)?;
        let total_fee = compute_wh_deposit_fee(lines.len(), fee_per_slot)?;
        let world_data = self.world_data.clone();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(|e| WarehouseError::Io(sql_err(e)))?;
        flush_pending_chars_in_tx(&tx, &self.pending, &[sender_char_id, recipient_char_id])?;
        let (canonical_account, _) =
            tx_resolve_player_wh_owner(&tx, sender_char_id, account_name)?;
        let (recipient_account, _) =
            tx_resolve_player_wh_owner(&tx, recipient_char_id, &canonical_account)?;
        if !recipient_account.eq_ignore_ascii_case(&canonical_account) {
            return Err(WarehouseError::OwnerChanged);
        }
        if lines.is_empty() {
            return Err(WarehouseError::InvalidTransfer);
        }
        let mut adena_rows = tx_load_post_deposit_adena_rows(&tx, sender_char_id, lines)?;
        for line in lines {
            if l2_items_core::paperdoll::is_drop_restricted(line.self_id)
                || l2_siege_core::olympiad::is_hero_weapon_id(i64::from(line.self_id))
            {
                return Err(WarehouseError::InvalidTransfer);
            }
            let row: Option<(i64, String, i64, i64, i64, Option<String>)> = tx
                .query_row(
                    "SELECT selfId, name, amount, enchant, equipped, petData FROM items                      WHERE id = ?1 AND characterId = ?2",
                    params![line.item_id, sender_char_id],
                    |r| {
                        Ok((
                            r.get(0)?,
                            r.get(1)?,
                            r.get(2)?,
                            r.get(3)?,
                            r.get(4)?,
                            r.get(5)?,
                        ))
                    },
                )
                .optional()
                .map_err(|e| WarehouseError::Io(sql_err(e)))?;
            let Some((db_self_id, db_name, db_amount, db_enchant, db_equipped, pet_data)) = row
            else {
                return Err(WarehouseError::InvalidTransfer);
            };
            if db_equipped != 0
                || db_self_id != i64::from(line.self_id)
                || db_amount < line.amount
            {
                return Err(WarehouseError::InvalidTransfer);
            }
            let pet_row = tx_load_pet_data(&tx, line.item_id).map_err(WarehouseError::Io)?;
            let enchant = db_enchant.max(0);
            let is_stackable = line.stackable && pet_data.is_none() && pet_row.is_none();
            if !is_stackable && line.amount != 1 {
                return Err(WarehouseError::InvalidTransfer);
            }
            let stored_pet_data: Option<String> = if let Some(ref rec) = pet_row {
                Some(
                    serde_json::to_string(rec)
                        .map_err(|e| WarehouseError::Io(io::Error::new(io::ErrorKind::InvalidData, e)))?,
                )
            } else {
                pet_data
            };
            let target: Option<(i64, i64)> = if is_stackable {
                tx.query_row(
                    "SELECT id, amount FROM freight_items                      WHERE accountName = ?1 COLLATE NOCASE AND ownerCharacterId = ?2                        AND selfId = ?3 AND enchant = ?4 AND petData IS NULL AND amount > 0                      ORDER BY id LIMIT 1",
                    params![canonical_account, recipient_char_id, db_self_id, enchant],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()
                .map_err(|e| WarehouseError::Io(sql_err(e)))?
            } else {
                None
            };
            let slots: i64 = tx
                .query_row(
                    "SELECT COUNT(*) FROM freight_items                      WHERE accountName = ?1 COLLATE NOCASE AND ownerCharacterId = ?2 AND amount > 0",
                    params![canonical_account, recipient_char_id],
                    |r| r.get(0),
                )
                .map_err(|e| WarehouseError::Io(sql_err(e)))?;
            let new_slots = usize::from(target.is_none());
            if !crate::warehouse_limits::warehouse_deposit_fits(
                MAX_FREIGHT_SLOTS,
                slots.max(0) as usize,
                new_slots,
            ) {
                return Err(WarehouseError::WarehouseFull);
            }
            let existing_amt = target.map_or(0, |(_, a)| a.max(0)) as u64;
            let merged = merge_stacks(existing_amt, line.amount as u64, MAX_STACK)
                .filter(|m| m.second == 0)
                .ok_or(WarehouseError::StackOverflow)?;
            let new_freight_amount = verify_wh_deposit_line(
                &mut adena_rows,
                db_amount,
                existing_amt,
                line.amount,
                fee_per_slot,
            )?;
            debug_assert_eq!(new_freight_amount, merged.first as i64);
            let kind = world_data
                .as_deref()
                .and_then(|wd| wd.static_world.get_item_meta(line.self_id))
                .map(|m| m.kind.as_str())
                .unwrap_or("");
            if let Some((freight_id, _)) = target {
                tx.execute(
                    "UPDATE freight_items SET amount = ?1, updatedAt = ?2 WHERE id = ?3",
                    params![new_freight_amount, now_ms, freight_id],
                )
                .map_err(|e| WarehouseError::Io(sql_err(e)))?;
            } else {
                tx.execute(
                    "INSERT INTO freight_items                      (accountName, ownerCharacterId, senderCharacterId, selfId, name, kind, amount, enchant, petData, createdAt, updatedAt)                      VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?10)",
                    params![
                        canonical_account,
                        recipient_char_id,
                        sender_char_id,
                        db_self_id,
                        db_name,
                        kind,
                        line.amount,
                        enchant,
                        stored_pet_data,
                        now_ms,
                    ],
                )
                .map_err(|e| WarehouseError::Io(sql_err(e)))?;
            }
            let inv_rem = db_amount - line.amount;
            if inv_rem > 0 {
                tx.execute(
                    "UPDATE items SET amount = ?1 WHERE id = ?2 AND characterId = ?3",
                    params![inv_rem, line.item_id, sender_char_id],
                )
                .map_err(|e| WarehouseError::Io(sql_err(e)))?;
            } else {
                tx.execute(
                    "DELETE FROM items WHERE id = ?1 AND characterId = ?2",
                    params![line.item_id, sender_char_id],
                )
                .map_err(|e| WarehouseError::Io(sql_err(e)))?;
                if pet_row.is_some() {
                    tx.execute(
                        "DELETE FROM pet_data WHERE object_id = ?1",
                        params![line.item_id],
                    )
                    .map_err(|e| WarehouseError::Io(sql_err(e)))?;
                }
            }
        }
        if total_fee > 0 {
            tx_debit_adena(&tx, sender_char_id, total_fee)
                .map_err(|_| WarehouseError::NotEnoughAdena)?;
        }
        tx.commit().map_err(|e| WarehouseError::Io(sql_err(e)))?;
        self.pending.remove(&sender_char_id);
        Ok(())
    }

    /// Atomically withdraws `lines` from `freight_items` belonging to `character_id` on
    /// `account_name` into `character_id`'s `items`, enforcing C4 inventory slot, weight,
    /// and `i32::MAX` stack limits.
    pub fn freight_withdraw_batch(
        &mut self,
        character_id: i64,
        account_name: &str,
        lines: &[WarehouseLineSpec],
        max_load: f64,
    ) -> Result<Vec<ItemRecord>, WarehouseError> {
        validate_wh_lines(lines)?;
        let world_data = self.world_data.clone();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(|e| WarehouseError::Io(sql_err(e)))?;
        flush_pending_chars_in_tx(&tx, &self.pending, &[character_id])?;
        let (canonical_account, race) =
            tx_resolve_player_wh_owner(&tx, character_id, account_name)?;
        if lines.is_empty() {
            let items = tx_fetch_freight_items(
                &tx,
                world_data.as_deref(),
                &canonical_account,
                character_id,
            )?;
            tx.commit().map_err(|e| WarehouseError::Io(sql_err(e)))?;
            self.pending.remove(&character_id);
            return Ok(items);
        }

        struct PreparedFreightWithdraw {
            source_id: i64,
            self_id: u32,
            name: String,
            source_amount: i64,
            amount: i64,
            enchant: i64,
            stackable: bool,
            pet_data: Option<String>,
            mass: f64,
        }

        let mut prepared = Vec::with_capacity(lines.len());
        for line in lines {
            let row: Option<(i64, String, i64, i64, Option<String>)> = tx
                .query_row(
                    "SELECT selfId, name, amount, enchant, petData FROM freight_items                      WHERE id = ?1 AND ownerCharacterId = ?2 AND accountName = ?3 COLLATE NOCASE AND amount > 0",
                    params![line.item_id, character_id, canonical_account],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
                )
                .optional()
                .map_err(|e| WarehouseError::Io(sql_err(e)))?;
            let Some((db_self_id, db_name, db_amount, db_enchant, pet_data)) = row else {
                return Err(WarehouseError::InvalidTransfer);
            };
            if db_self_id != i64::from(line.self_id) || db_amount < line.amount || line.amount <= 0 {
                return Err(WarehouseError::InvalidTransfer);
            }
            let is_stackable = line.stackable && pet_data.is_none();
            if !is_stackable && line.amount != 1 {
                return Err(WarehouseError::InvalidTransfer);
            }
            let inv_item_amt: i64 = if is_stackable {
                tx.query_row(
                    "SELECT COALESCE((SELECT amount FROM items                      WHERE characterId = ?1 AND selfId = ?2 AND enchant = ?3 AND equipped = 0 AND petData IS NULL AND amount > 0                      ORDER BY id LIMIT 1), 0)",
                    params![character_id, db_self_id, db_enchant.max(0)],
                    |r| r.get(0),
                )
                .map_err(|e| WarehouseError::Io(sql_err(e)))?
            } else {
                0
            };
            let withdraw_ok = u64::try_from(db_amount)
                .ok()
                .zip(u64::try_from(inv_item_amt).ok())
                .zip(u64::try_from(line.amount).ok())
                .is_some_and(|((wh_item, inv_item), take)| {
                    l2_economy_verified::warehouse_withdraw(
                        l2_economy_verified::WarehouseState {
                            inv_adena: 0,
                            inv_item,
                            wh_adena: 0,
                            wh_item,
                        },
                        take,
                    )
                    .is_some()
                });
            if !withdraw_ok {
                return Err(WarehouseError::StackOverflow);
            }
            let self_id = u32::try_from(db_self_id).unwrap_or(0);
            let mass = world_data
                .as_deref()
                .and_then(|wd| wd.item_wire.get(&self_id))
                .map(|w| w.mass)
                .filter(|m| m.is_finite() && *m > 0.0)
                .unwrap_or(0.0);
            prepared.push(PreparedFreightWithdraw {
                source_id: line.item_id,
                self_id,
                name: db_name,
                source_amount: db_amount,
                amount: line.amount,
                enchant: db_enchant.max(0),
                stackable: is_stackable,
                pet_data,
                mass,
            });
        }

        let slot_limit =
            tx_inventory_slot_limit(&tx, character_id, race).map_err(WarehouseError::Io)?;
        let mut bag_stmt = tx
            .prepare(
                "SELECT selfId, amount, enchant, equipped, petData FROM items                  WHERE characterId = ?1 AND amount > 0 ORDER BY id",
            )
            .map_err(|e| WarehouseError::Io(sql_err(e)))?;
        let bag_rows: Vec<(i64, i64, i64, i64, Option<String>)> = bag_stmt
            .query_map(params![character_id], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })
            .map_err(|e| WarehouseError::Io(sql_err(e)))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| WarehouseError::Io(sql_err(e)))?;
        drop(bag_stmt);

        let mut current_slots: usize = 0;
        let mut current_load = 0.0f64;
        let mut stacks: HashMap<(u32, i64), i64> = HashMap::new();
        for (row_self_id_i64, row_amount, row_enchant, row_equipped, row_pet) in bag_rows {
            if row_amount <= 0 {
                continue;
            }
            let row_self_id = u32::try_from(row_self_id_i64).unwrap_or(0);
            let wire = world_data
                .as_deref()
                .and_then(|wd| wd.item_wire.get(&row_self_id));
            let row_stackable = wire.is_some_and(|w| w.stackable)
                || prepared
                    .iter()
                    .any(|p| p.stackable && p.self_id == row_self_id);
            let row_mass = wire
                .map(|w| w.mass)
                .filter(|m| m.is_finite() && *m > 0.0)
                .unwrap_or(0.0);
            if row_stackable {
                current_slots = current_slots.saturating_add(1);
                if row_equipped == 0 && row_pet.is_none() {
                    stacks
                        .entry((row_self_id, row_enchant.max(0)))
                        .or_insert(row_amount);
                }
            } else {
                current_slots = current_slots.saturating_add(row_amount as usize);
            }
            current_load += row_mass * (row_amount as f64);
        }

        let mut added_slots: usize = 0;
        let mut added_load = 0.0f64;
        let mut stack_overflow = false;
        for entry in &prepared {
            if entry.stackable {
                let key = (entry.self_id, entry.enchant);
                if let Some(prev) = stacks.get_mut(&key) {
                    match prev.checked_add(entry.amount) {
                        Some(next) if next <= i64::from(i32::MAX) => *prev = next,
                        _ => stack_overflow = true,
                    }
                } else {
                    added_slots = added_slots.saturating_add(1);
                    stacks.insert(key, entry.amount);
                }
            } else {
                added_slots = added_slots.saturating_add(entry.amount as usize);
            }
            added_load += entry.mass * (entry.amount as f64);
        }
        if !crate::warehouse_limits::inventory_withdraw_fits(
            slot_limit,
            current_slots,
            added_slots,
        ) {
            return Err(WarehouseError::InventoryFull);
        }
        if added_load > 0.0 && max_load.is_finite() && max_load > 0.0 {
            let next_load = current_load + added_load;
            if !next_load.is_finite() || next_load > max_load {
                return Err(WarehouseError::WeightLimit);
            }
        }
        if stack_overflow {
            return Err(WarehouseError::StackOverflow);
        }

        for entry in &prepared {
            let target: Option<(i64, i64)> = if entry.stackable {
                tx.query_row(
                    "SELECT id, amount FROM items                      WHERE characterId = ?1 AND selfId = ?2 AND enchant = ?3 AND equipped = 0 AND petData IS NULL AND amount > 0                      ORDER BY id LIMIT 1",
                    params![character_id, i64::from(entry.self_id), entry.enchant],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()
                .map_err(|e| WarehouseError::Io(sql_err(e)))?
            } else {
                None
            };
            let existing_amt = target.map_or(0, |(_, a)| a.max(0)) as u64;
            let merged = merge_stacks(existing_amt, entry.amount as u64, MAX_STACK)
                .filter(|m| m.second == 0)
                .ok_or(WarehouseError::StackOverflow)?;
            let inv_amount = merged.first as i64;
            if let Some((inv_id, _)) = target {
                tx.execute(
                    "UPDATE items SET amount = ?1 WHERE id = ?2 AND characterId = ?3",
                    params![inv_amount, inv_id, character_id],
                )
                .map_err(|e| WarehouseError::Io(sql_err(e)))?;
            } else {
                let parsed_pet = entry
                    .pet_data
                    .as_deref()
                    .and_then(|raw| serde_json::from_str::<PetDataRecord>(raw).ok());
                let inline_pet = if parsed_pet.is_some() {
                    None
                } else {
                    entry.pet_data.as_deref()
                };
                tx.execute(
                    "INSERT INTO items(selfId, name, amount, enchant, petData, equipped, slot, characterId)                      VALUES (?1, ?2, ?3, ?4, ?5, 0, 0, ?6)",
                    params![
                        i64::from(entry.self_id),
                        entry.name,
                        entry.amount,
                        entry.enchant,
                        inline_pet,
                        character_id
                    ],
                )
                .map_err(|e| WarehouseError::Io(sql_err(e)))?;
                if let Some(mut pet_rec) = parsed_pet {
                    pet_rec.object_id = tx.last_insert_rowid();
                    tx_save_pet_data(&tx, &pet_rec).map_err(WarehouseError::Io)?;
                }
            }
            let rem = entry.source_amount - entry.amount;
            if rem > 0 {
                tx.execute(
                    "UPDATE freight_items SET amount = ?1 WHERE id = ?2",
                    params![rem, entry.source_id],
                )
                .map_err(|e| WarehouseError::Io(sql_err(e)))?;
            } else {
                tx.execute(
                    "DELETE FROM freight_items WHERE id = ?1",
                    params![entry.source_id],
                )
                .map_err(|e| WarehouseError::Io(sql_err(e)))?;
            }
        }
        let remaining = tx_fetch_freight_items(
            &tx,
            world_data.as_deref(),
            &canonical_account,
            character_id,
        )?;
        tx.commit().map_err(|e| WarehouseError::Io(sql_err(e)))?;
        self.pending.remove(&character_id);
        Ok(remaining)
    }

    /// Reads visible (`amount - reservedAmount > 0`) items in `clan_id`'s clan warehouse.
    pub fn fetch_clan_warehouse_items(
        &self,
        character_id: i64,
        clan_id: i64,
    ) -> Result<Vec<ItemRecord>, WarehouseError> {
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|e| WarehouseError::Io(sql_err(e)))?;
        let _race = tx_resolve_clan_wh_actor(&tx, character_id, clan_id)?;
        tx_fetch_clan_wh_items(&tx, self.world_data.as_deref(), clan_id)
    }

    /// Atomically deposits `lines` from `character_id` into `clan_warehouse_items`
    /// for `clan_id` (requires clan level >= 1 and `CLAN_PRIV_VIEW_WAREHOUSE`),
    /// enforcing `clan_wh_capacity` and charging `fee_per_slot * lines.len()` Adena.
    pub fn clan_warehouse_deposit_batch(
        &mut self,
        character_id: i64,
        clan_id: i64,
        lines: &[WarehouseLineSpec],
        clan_wh_capacity: usize,
        fee_per_slot: i64,
        now_ms: i64,
    ) -> Result<Vec<ItemRecord>, WarehouseError> {
        validate_wh_lines(lines)?;
        let total_fee = compute_wh_deposit_fee(lines.len(), fee_per_slot)?;
        let world_data = self.world_data.clone();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(|e| WarehouseError::Io(sql_err(e)))?;
        flush_pending_chars_in_tx(&tx, &self.pending, &[character_id])?;
        let _race = tx_resolve_clan_wh_actor(&tx, character_id, clan_id)?;

        if lines.is_empty() {
            let items = tx_fetch_clan_wh_items(&tx, world_data.as_deref(), clan_id)?;
            tx.commit().map_err(|e| WarehouseError::Io(sql_err(e)))?;
            self.pending.remove(&character_id);
            return Ok(items);
        }

        let mut adena_rows = tx_load_post_deposit_adena_rows(&tx, character_id, lines)?;

        for line in lines {
            let row: Option<(i64, String, i64, i64, i64, Option<String>)> = tx
                .query_row(
                    "SELECT selfId, name, amount, enchant, equipped, petData FROM items \
                     WHERE id = ?1 AND characterId = ?2",
                    params![line.item_id, character_id],
                    |r| {
                        Ok((
                            r.get(0)?,
                            r.get(1)?,
                            r.get(2)?,
                            r.get(3)?,
                            r.get(4)?,
                            r.get(5)?,
                        ))
                    },
                )
                .optional()
                .map_err(|e| WarehouseError::Io(sql_err(e)))?;
            let Some((db_self_id, db_name, db_amount, db_enchant, db_equipped, pet_data)) = row
            else {
                return Err(WarehouseError::InvalidTransfer);
            };
            if db_equipped != 0
                || db_self_id != i64::from(line.self_id)
                || db_amount < line.amount
            {
                return Err(WarehouseError::InvalidTransfer);
            }
            let enchant = db_enchant.max(0);
            let is_stackable = line.stackable && pet_data.is_none();
            if !is_stackable && line.amount != 1 {
                return Err(WarehouseError::InvalidTransfer);
            }

            let target: Option<(i64, i64)> = if is_stackable {
                tx.query_row(
                    "SELECT id, amount FROM clan_warehouse_items \
                     WHERE clanId = ?1 AND selfId = ?2 AND enchant = ?3 \
                       AND petData IS NULL AND amount > 0 \
                     ORDER BY id LIMIT 1",
                    params![clan_id, db_self_id, enchant],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()
                .map_err(|e| WarehouseError::Io(sql_err(e)))?
            } else {
                None
            };

            let slots: i64 = tx
                .query_row(
                    "SELECT COUNT(*) FROM clan_warehouse_items \
                     WHERE clanId = ?1 AND amount > 0",
                    params![clan_id],
                    |r| r.get(0),
                )
                .map_err(|e| WarehouseError::Io(sql_err(e)))?;
            let new_slots = usize::from(target.is_none());
            if !crate::warehouse_limits::warehouse_deposit_fits(
                clan_wh_capacity,
                slots.max(0) as usize,
                new_slots,
            ) {
                return Err(WarehouseError::WarehouseFull);
            }

            let existing_amt = target.map_or(0, |(_, a)| a.max(0)) as u64;
            let merged = merge_stacks(existing_amt, line.amount as u64, MAX_STACK)
                .filter(|m| m.second == 0)
                .ok_or(WarehouseError::StackOverflow)?;
            let new_wh_amount = verify_wh_deposit_line(
                &mut adena_rows,
                db_amount,
                existing_amt,
                line.amount,
                fee_per_slot,
            )?;
            debug_assert_eq!(new_wh_amount, merged.first as i64);

            if let Some((wh_id, _)) = target {
                tx.execute(
                    "UPDATE clan_warehouse_items SET amount = ?1, updatedAt = ?2 WHERE id = ?3",
                    params![new_wh_amount, now_ms, wh_id],
                )
                .map_err(|e| WarehouseError::Io(sql_err(e)))?;
            } else {
                let kind = world_data
                    .as_deref()
                    .and_then(|wd| wd.static_world.get_item_meta(line.self_id))
                    .map(|m| m.kind.as_str())
                    .unwrap_or("Other.None");
                tx.execute(
                    "INSERT INTO clan_warehouse_items \
                     (clanId, selfId, name, kind, amount, enchant, petData, reservedAmount, createdAt, updatedAt) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 0, ?8, ?8)",
                    params![
                        clan_id,
                        db_self_id,
                        db_name,
                        kind,
                        line.amount,
                        enchant,
                        pet_data,
                        now_ms
                    ],
                )
                .map_err(|e| WarehouseError::Io(sql_err(e)))?;
            }

            let inv_rem = db_amount - line.amount;
            if inv_rem > 0 {
                tx.execute(
                    "UPDATE items SET amount = ?1 WHERE id = ?2 AND characterId = ?3",
                    params![inv_rem, line.item_id, character_id],
                )
                .map_err(|e| WarehouseError::Io(sql_err(e)))?;
            } else {
                tx.execute(
                    "DELETE FROM items WHERE id = ?1 AND characterId = ?2",
                    params![line.item_id, character_id],
                )
                .map_err(|e| WarehouseError::Io(sql_err(e)))?;
            }
        }

        if total_fee > 0 {
            tx_debit_adena(&tx, character_id, total_fee)
                .map_err(|_| WarehouseError::NotEnoughAdena)?;
        }

        let remaining_wh = tx_fetch_clan_wh_items(&tx, world_data.as_deref(), clan_id)?;
        tx.commit().map_err(|e| WarehouseError::Io(sql_err(e)))?;
        self.pending.remove(&character_id);
        Ok(remaining_wh)
    }

    /// Atomically withdraws `lines` from `clan_warehouse_items` into `character_id`'s
    /// inventory (clan leader with `CLAN_PRIV_VIEW_WAREHOUSE` only; protects
    /// `reservedAmount` and enforces player slot/weight capacity).
    pub fn clan_warehouse_withdraw_batch(
        &mut self,
        character_id: i64,
        clan_id: i64,
        lines: &[WarehouseLineSpec],
        max_load: f64,
        now_ms: i64,
    ) -> Result<Vec<ItemRecord>, WarehouseError> {
        validate_wh_lines(lines)?;
        let world_data = self.world_data.clone();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(|e| WarehouseError::Io(sql_err(e)))?;
        flush_pending_chars_in_tx(&tx, &self.pending, &[character_id])?;
        let race = tx_resolve_clan_wh_actor(&tx, character_id, clan_id)?;

        if lines.is_empty() {
            let items = tx_fetch_clan_wh_items(&tx, world_data.as_deref(), clan_id)?;
            tx.commit().map_err(|e| WarehouseError::Io(sql_err(e)))?;
            self.pending.remove(&character_id);
            return Ok(items);
        }

        struct PreparedClanWithdraw {
            source_id: i64,
            self_id: u32,
            name: String,
            source_amount: i64,
            reserved_amount: i64,
            amount: i64,
            enchant: i64,
            stackable: bool,
            pet_data: Option<String>,
            mass: f64,
        }

        let mut prepared = Vec::with_capacity(lines.len());
        for line in lines {
            let row: Option<(i64, String, i64, i64, i64, Option<String>)> = tx
                .query_row(
                    "SELECT selfId, name, amount, reservedAmount, enchant, petData \
                     FROM clan_warehouse_items \
                     WHERE id = ?1 AND clanId = ?2 AND amount > 0",
                    params![line.item_id, clan_id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
                )
                .optional()
                .map_err(|e| WarehouseError::Io(sql_err(e)))?;
            let Some((db_self_id, db_name, db_amount, db_reserved, db_enchant, pet_data)) = row
            else {
                return Err(WarehouseError::InvalidTransfer);
            };
            let available = db_amount.saturating_sub(db_reserved.max(0));
            if db_self_id != i64::from(line.self_id) || available < line.amount || line.amount <= 0 {
                return Err(WarehouseError::InvalidTransfer);
            }
            let inv_item_amt: i64 = if line.stackable && pet_data.is_none() {
                tx.query_row(
                    "SELECT COALESCE((SELECT amount FROM items \
                     WHERE characterId = ?1 AND selfId = ?2 AND enchant = ?3 AND equipped = 0 AND petData IS NULL AND amount > 0 \
                     ORDER BY id LIMIT 1), 0)",
                    params![character_id, db_self_id, db_enchant.max(0)],
                    |r| r.get(0),
                )
                .map_err(|e| WarehouseError::Io(sql_err(e)))?
            } else {
                0
            };
            let withdraw_ok = u64::try_from(available)
                .ok()
                .zip(u64::try_from(inv_item_amt).ok())
                .zip(u64::try_from(line.amount).ok())
                .is_some_and(|((wh_item, inv_item), take)| {
                    l2_economy_verified::warehouse_withdraw(
                        l2_economy_verified::WarehouseState {
                            inv_adena: 0,
                            inv_item,
                            wh_adena: 0,
                            wh_item,
                        },
                        take,
                    )
                    .is_some()
                });
            if !withdraw_ok {
                return Err(WarehouseError::StackOverflow);
            }
            let is_stackable = line.stackable && pet_data.is_none();
            if !is_stackable && line.amount != 1 {
                return Err(WarehouseError::InvalidTransfer);
            }
            let self_id = u32::try_from(db_self_id).unwrap_or(0);
            let mass = world_data
                .as_deref()
                .and_then(|wd| wd.item_wire.get(&self_id))
                .map(|w| w.mass)
                .filter(|m| m.is_finite() && *m > 0.0)
                .unwrap_or(0.0);
            prepared.push(PreparedClanWithdraw {
                source_id: line.item_id,
                self_id,
                name: db_name,
                source_amount: db_amount,
                reserved_amount: db_reserved.max(0),
                amount: line.amount,
                enchant: db_enchant.max(0),
                stackable: is_stackable,
                pet_data,
                mass,
            });
        }

        let slot_limit =
            tx_inventory_slot_limit(&tx, character_id, race).map_err(WarehouseError::Io)?;
        let mut bag_stmt = tx
            .prepare(
                "SELECT selfId, amount, enchant, equipped, petData FROM items \
                 WHERE characterId = ?1 AND amount > 0 ORDER BY id",
            )
            .map_err(|e| WarehouseError::Io(sql_err(e)))?;
        let bag_rows: Vec<(i64, i64, i64, i64, Option<String>)> = bag_stmt
            .query_map(params![character_id], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })
            .map_err(|e| WarehouseError::Io(sql_err(e)))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| WarehouseError::Io(sql_err(e)))?;
        drop(bag_stmt);

        let mut current_slots: usize = 0;
        let mut current_load = 0.0f64;
        let mut stacks: HashMap<(u32, i64), i64> = HashMap::new();
        for (row_self_id_i64, row_amount, row_enchant, row_equipped, row_pet) in bag_rows {
            if row_amount <= 0 {
                continue;
            }
            let row_self_id = u32::try_from(row_self_id_i64).unwrap_or(0);
            let wire = world_data
                .as_deref()
                .and_then(|wd| wd.item_wire.get(&row_self_id));
            let row_stackable = wire.is_some_and(|w| w.stackable)
                || prepared
                    .iter()
                    .any(|p| p.stackable && p.self_id == row_self_id);
            let row_mass = wire
                .map(|w| w.mass)
                .filter(|m| m.is_finite() && *m > 0.0)
                .unwrap_or(0.0);
            if row_stackable {
                current_slots = current_slots.saturating_add(1);
                if row_equipped == 0 && row_pet.is_none() {
                    stacks
                        .entry((row_self_id, row_enchant.max(0)))
                        .or_insert(row_amount);
                }
            } else {
                current_slots = current_slots.saturating_add(row_amount as usize);
            }
            current_load += row_mass * (row_amount as f64);
        }

        let mut added_slots: usize = 0;
        let mut added_load = 0.0f64;
        let mut stack_overflow = false;
        for entry in &prepared {
            if entry.stackable {
                let key = (entry.self_id, entry.enchant);
                if let Some(prev) = stacks.get_mut(&key) {
                    match prev.checked_add(entry.amount) {
                        Some(next) if next <= i64::from(i32::MAX) => *prev = next,
                        _ => stack_overflow = true,
                    }
                } else {
                    added_slots = added_slots.saturating_add(1);
                    stacks.insert(key, entry.amount);
                }
            } else {
                added_slots = added_slots.saturating_add(entry.amount as usize);
            }
            added_load += entry.mass * (entry.amount as f64);
        }

        if !crate::warehouse_limits::inventory_withdraw_fits(
            slot_limit,
            current_slots,
            added_slots,
        ) {
            return Err(WarehouseError::InventoryFull);
        }
        if added_load > 0.0 && max_load.is_finite() && max_load > 0.0 {
            let next_load = current_load + added_load;
            if !next_load.is_finite() || next_load > max_load {
                return Err(WarehouseError::WeightLimit);
            }
        }
        if stack_overflow {
            return Err(WarehouseError::StackOverflow);
        }

        for entry in &prepared {
            let target: Option<(i64, i64)> = if entry.stackable {
                tx.query_row(
                    "SELECT id, amount FROM items \
                     WHERE characterId = ?1 AND selfId = ?2 AND enchant = ?3 AND equipped = 0 AND petData IS NULL AND amount > 0 \
                     ORDER BY id LIMIT 1",
                    params![character_id, i64::from(entry.self_id), entry.enchant],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()
                .map_err(|e| WarehouseError::Io(sql_err(e)))?
            } else {
                None
            };

            let existing_amt = target.map_or(0, |(_, a)| a.max(0)) as u64;
            let merged = merge_stacks(existing_amt, entry.amount as u64, MAX_STACK)
                .filter(|m| m.second == 0)
                .ok_or(WarehouseError::StackOverflow)?;
            let inv_amount = merged.first as i64;

            if let Some((inv_id, _)) = target {
                tx.execute(
                    "UPDATE items SET amount = ?1 WHERE id = ?2 AND characterId = ?3",
                    params![inv_amount, inv_id, character_id],
                )
                .map_err(|e| WarehouseError::Io(sql_err(e)))?;
            } else {
                tx.execute(
                    "INSERT INTO items(selfId, name, amount, enchant, petData, equipped, slot, characterId) \
                     VALUES (?1, ?2, ?3, ?4, ?5, 0, 0, ?6)",
                    params![
                        i64::from(entry.self_id),
                        entry.name,
                        entry.amount,
                        entry.enchant,
                        entry.pet_data,
                        character_id
                    ],
                )
                .map_err(|e| WarehouseError::Io(sql_err(e)))?;
            }

            let wh_rem = entry.source_amount - entry.amount;
            if wh_rem < entry.reserved_amount {
                return Err(WarehouseError::InvalidTransfer);
            }
            if wh_rem > 0 {
                tx.execute(
                    "UPDATE clan_warehouse_items SET amount = ?1, updatedAt = ?2 WHERE id = ?3",
                    params![wh_rem, now_ms, entry.source_id],
                )
                .map_err(|e| WarehouseError::Io(sql_err(e)))?;
            } else {
                tx.execute(
                    "DELETE FROM clan_warehouse_items WHERE id = ?1",
                    params![entry.source_id],
                )
                .map_err(|e| WarehouseError::Io(sql_err(e)))?;
            }
        }

        let remaining_wh = tx_fetch_clan_wh_items(&tx, world_data.as_deref(), clan_id)?;
        tx.commit().map_err(|e| WarehouseError::Io(sql_err(e)))?;
        self.pending.remove(&character_id);
        Ok(remaining_wh)
    }

    #[cfg(test)]
    pub(crate) fn set_clan_wh_reserved_for_test(&self, row_id: i64, reserved: i64) {
        self.conn
            .execute(
                "UPDATE clan_warehouse_items SET reservedAmount = ?1 WHERE id = ?2",
                params![reserved, row_id],
            )
            .unwrap();
    }

    /// Atomically exchanges `required` `(self_id, total_amount)` ingredients for
    /// `product_self_id * product_amount` inside one `IMMEDIATE` transaction.
    /// Rejects equipped items, pet-locked items, enchanted ingredients (when
    /// `require_zero_enchant` is set for dual-sword forging), slot overflow, and
    /// weight overflow.
    #[allow(clippy::too_many_arguments)]
    pub fn exchange_multisell_atomic(
        &mut self,
        character_id: i64,
        required: &[(u32, i64)],
        product_self_id: u32,
        product_amount: i64,
        max_load: f64,
        require_zero_enchant: bool,
        locked_item_ids: &HashSet<i64>,
    ) -> Result<(), WarehouseError> {
        self.exchange_multisell_atomic_with_options(
            character_id,
            required,
            product_self_id,
            product_amount,
            max_load,
            require_zero_enchant,
            None,
            locked_item_ids,
            &[],
            &[],
        )
    }

    /// Extended atomic multi-sell exchange supporting `keep_enchanted` (`Some(enchant)`)
    /// and castle residence tax settlement (`castle_finances` / `castle_tax_income`)
    /// inside the same `IMMEDIATE` transaction.
    #[allow(clippy::too_many_arguments)]
    pub fn exchange_multisell_atomic_with_options(
        &mut self,
        character_id: i64,
        required: &[(u32, i64)],
        product_self_id: u32,
        product_amount: i64,
        max_load: f64,
        require_zero_enchant: bool,
        keep_enchant: Option<i16>,
        locked_item_ids: &HashSet<i64>,
        castle_finances: &[CastleFinanceUpdate],
        castle_tax_income: &[CastleTaxIncomeEntry],
    ) -> Result<(), WarehouseError> {
        if required.is_empty() || product_self_id == 0 || product_amount <= 0 {
            return Err(WarehouseError::InvalidTransfer);
        }
        if let Some(e) = keep_enchant {
            if e < 0 {
                return Err(WarehouseError::InvalidTransfer);
            }
        }
        for update in castle_finances {
            if update.treasury < 0 || update.treasury > l2_siege_core::tax::MAX_ADENA {
                return Err(WarehouseError::InvalidTransfer);
            }
        }
        let world_data = self.world_data.clone();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(|e| WarehouseError::Io(sql_err(e)))?;
        flush_pending_chars_in_tx(&tx, &self.pending, &[character_id])?;

        let race: i32 = tx
            .query_row(
                "SELECT race FROM characters WHERE id = ?1",
                params![character_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| WarehouseError::Io(sql_err(e)))?
            .ok_or(WarehouseError::OwnerChanged)?;
        let slot_limit =
            tx_inventory_slot_limit(&tx, character_id, race).map_err(WarehouseError::Io)?;

        // Load player inventory rows (id, selfId, amount, enchant, equipped, petData).
        let mut stmt = tx
            .prepare(
                "SELECT id, selfId, amount, enchant, equipped, petData FROM items \
                 WHERE characterId = ?1 AND amount > 0 ORDER BY id",
            )
            .map_err(|e| WarehouseError::Io(sql_err(e)))?;
        let inv: Vec<(i64, u32, i64, i64, i64, Option<String>)> = stmt
            .query_map(params![character_id], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    u32::try_from(r.get::<_, i64>(1)?).unwrap_or(0),
                    r.get::<_, i64>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, i64>(4)?,
                    r.get::<_, Option<String>>(5)?,
                ))
            })
            .map_err(|e| WarehouseError::Io(sql_err(e)))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| WarehouseError::Io(sql_err(e)))?;
        drop(stmt);

        // Plan ingredient consumptions deterministically.
        let mut consumed: HashMap<i64, i64> = HashMap::new();
        let mut removed_load = 0.0f64;
        for &(req_sid, req_amt) in required {
            if req_sid == 0 || req_amt <= 0 {
                return Err(WarehouseError::InvalidTransfer);
            }
            let req_wire = world_data.as_deref().and_then(|wd| wd.item_wire.get(&req_sid));
            let req_stackable = req_wire.is_some_and(|w| w.stackable);
            if keep_enchant.is_some() && !req_stackable && (req_amt != 1 || product_amount != 1) {
                return Err(WarehouseError::InvalidTransfer);
            }
            let mut need = req_amt;
            let mass = req_wire
                .map(|w| w.mass)
                .filter(|m| m.is_finite() && *m > 0.0)
                .unwrap_or(0.0);
            for &(row_id, sid, amt, enchant, equipped, ref pet_data) in &inv {
                if need <= 0 {
                    break;
                }
                let enchant_mismatch = if let Some(target_enchant) = keep_enchant {
                    !req_stackable && enchant != i64::from(target_enchant)
                } else {
                    require_zero_enchant && enchant != 0
                };
                if sid != req_sid
                    || equipped != 0
                    || pet_data.is_some()
                    || locked_item_ids.contains(&row_id)
                    || enchant_mismatch
                {
                    continue;
                }
                let already = consumed.get(&row_id).copied().unwrap_or(0);
                let avail = amt - already;
                if avail <= 0 {
                    continue;
                }
                let take = avail.min(need);
                *consumed.entry(row_id).or_insert(0) += take;
                removed_load += mass * (take as f64);
                need -= take;
            }
            if need > 0 {
                return Err(WarehouseError::InvalidTransfer);
            }
        }

        let prod_wire = world_data
            .as_deref()
            .and_then(|wd| wd.item_wire.get(&product_self_id));
        let prod_stackable = prod_wire.is_some_and(|w| w.stackable);
        let prod_name = prod_wire
            .map(|w| w.name.as_str())
            .unwrap_or("");
        let prod_mass = prod_wire
            .map(|w| w.mass)
            .filter(|m| m.is_finite() && *m > 0.0)
            .unwrap_or(0.0);
        let prod_enchant = keep_enchant.map_or(0i64, i64::from);
        if !prod_stackable && product_amount > i64::from(i32::MAX) {
            return Err(WarehouseError::StackOverflow);
        }

        let mut cur_slots = 0usize;
        let mut cur_load = 0.0f64;
        let mut freed_slots = 0usize;
        let mut existing_prod: Option<(i64, i64)> = None;
        for &(row_id, sid, amt, enchant, _eq, ref pet_data) in &inv {
            let wire = world_data.as_deref().and_then(|wd| wd.item_wire.get(&sid));
            let row_stackable = wire.is_some_and(|w| w.stackable);
            let row_mass = wire
                .map(|w| w.mass)
                .filter(|m| m.is_finite() && *m > 0.0)
                .unwrap_or(0.0);
            cur_load += row_mass * (amt as f64);
            let slot_cost = if row_stackable { 1usize } else { amt as usize };
            cur_slots = cur_slots.saturating_add(slot_cost);
            let take = consumed.get(&row_id).copied().unwrap_or(0);
            let rem = amt - take;
            if rem <= 0 {
                freed_slots = freed_slots.saturating_add(slot_cost);
            } else {
                if !row_stackable {
                    freed_slots = freed_slots.saturating_add(take as usize);
                }
                if prod_stackable
                    && sid == product_self_id
                    && enchant == prod_enchant
                    && pet_data.is_none()
                    && existing_prod.is_none()
                {
                    existing_prod = Some((row_id, rem));
                }
            }
        }

        let added_slots = if prod_stackable {
            usize::from(existing_prod.is_none())
        } else {
            product_amount as usize
        };
        if cur_slots.saturating_sub(freed_slots).saturating_add(added_slots) > slot_limit {
            return Err(WarehouseError::InventoryFull);
        }
        let added_load = prod_mass * (product_amount as f64);
        if max_load.is_finite() && max_load > 0.0 {
            let next_load = (cur_load - removed_load).max(0.0) + added_load;
            if !next_load.is_finite() || next_load > max_load {
                return Err(WarehouseError::WeightLimit);
            }
        }

        if prod_stackable {
            let existing_amt = existing_prod.map_or(0, |(_, a)| a.max(0)) as u64;
            let merged = merge_stacks(existing_amt, product_amount as u64, MAX_STACK)
                .filter(|m| m.second == 0)
                .ok_or(WarehouseError::StackOverflow)?;
            let new_amt = merged.first as i64;
            for (&row_id, &take) in &consumed {
                let row_amt = inv.iter().find(|r| r.0 == row_id).map(|r| r.2).unwrap_or(0);
                let rem = row_amt - take;
                if rem > 0 {
                    tx.execute(
                        "UPDATE items SET amount = ?1 WHERE id = ?2 AND characterId = ?3",
                        params![rem, row_id, character_id],
                    )
                    .map_err(|e| WarehouseError::Io(sql_err(e)))?;
                } else {
                    tx.execute(
                        "DELETE FROM items WHERE id = ?1 AND characterId = ?2",
                        params![row_id, character_id],
                    )
                    .map_err(|e| WarehouseError::Io(sql_err(e)))?;
                }
            }
            if let Some((pid, _)) = existing_prod {
                tx.execute(
                    "UPDATE items SET amount = ?1 WHERE id = ?2 AND characterId = ?3",
                    params![new_amt, pid, character_id],
                )
                .map_err(|e| WarehouseError::Io(sql_err(e)))?;
            } else {
                tx.execute(
                    "INSERT INTO items(selfId, name, amount, enchant, petData, equipped, slot, characterId) \
                     VALUES (?1, ?2, ?3, ?4, NULL, 0, 0, ?5)",
                    params![
                        i64::from(product_self_id),
                        prod_name,
                        product_amount,
                        prod_enchant,
                        character_id
                    ],
                )
                .map_err(|e| WarehouseError::Io(sql_err(e)))?;
            }
        } else {
            for (&row_id, &take) in &consumed {
                let row_amt = inv.iter().find(|r| r.0 == row_id).map(|r| r.2).unwrap_or(0);
                let rem = row_amt - take;
                if rem > 0 {
                    tx.execute(
                        "UPDATE items SET amount = ?1 WHERE id = ?2 AND characterId = ?3",
                        params![rem, row_id, character_id],
                    )
                    .map_err(|e| WarehouseError::Io(sql_err(e)))?;
                } else {
                    tx.execute(
                        "DELETE FROM items WHERE id = ?1 AND characterId = ?2",
                        params![row_id, character_id],
                    )
                    .map_err(|e| WarehouseError::Io(sql_err(e)))?;
                }
            }
            for _ in 0..product_amount {
                tx.execute(
                    "INSERT INTO items(selfId, name, amount, enchant, petData, equipped, slot, characterId) \
                     VALUES (?1, ?2, 1, ?3, NULL, 0, 0, ?4)",
                    params![i64::from(product_self_id), prod_name, prod_enchant, character_id],
                )
                .map_err(|e| WarehouseError::Io(sql_err(e)))?;
            }
        }

        for update in castle_finances {
            tx_save_castle_finance(&tx, update).map_err(WarehouseError::Io)?;
        }
        for entry in castle_tax_income {
            tx_record_castle_tax_income(&tx, entry).map_err(WarehouseError::Io)?;
        }

        tx.commit().map_err(|e| WarehouseError::Io(sql_err(e)))?;
        self.pending.remove(&character_id);
        Ok(())
    }

    /// Atomically settles a multi-row purchase from a live player private sell store
    /// (`Database.buyItemsFromLivePrivateStore`): debits Adena from `buyer_id`, transfers
    /// items from `seller_id` to `buyer_id` (merging stackables on `(selfId, enchant)`),
    /// and credits Adena to `seller_id` inside one `IMMEDIATE` transaction.
    pub fn buy_items_from_live_private_store(
        &mut self,
        buyer_id: i64,
        seller_id: i64,
        rows: &[PrivateStoreBuyLineSpec],
        max_load: f64,
    ) -> io::Result<PrivateStoreBuyOutcome> {
        self.buy_items_from_live_private_store_with_cap(buyer_id, seller_id, rows, max_load, 12)
    }

    /// Mode-aware variant: sell stores cap at 12 rows (`store.settlement_conservation`),
    /// while buy stores cap at `max_private_buy_limit()` (13 for Dwarf + Expand Trade 8).
    pub fn buy_items_from_live_private_store_with_cap(
        &mut self,
        buyer_id: i64,
        seller_id: i64,
        rows: &[PrivateStoreBuyLineSpec],
        max_load: f64,
        max_rows: usize,
    ) -> io::Result<PrivateStoreBuyOutcome> {
        if buyer_id < 1
            || seller_id < 1
            || buyer_id == seller_id
            || rows.is_empty()
            || rows.len() > max_rows
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid_private_store_purchase",
            ));
        }

        let mut seen = HashSet::with_capacity(rows.len());
        let mut grand_total: i64 = 0;
        for row in rows {
            if row.object_id < 1
                || !seen.insert(row.object_id)
                || row.self_id == 0
                || row.self_id == 57
                || row.amount < 1
                || row.amount > i64::from(i32::MAX)
                || row.price < 0
                || row.price > i64::from(i32::MAX)
                || row.expected_enchant < 0
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "invalid_private_store_purchase",
                ));
            }
            let line_total = l2_trade_core::conservation::checked_line_total(row.amount, row.price)
                .ok_or_else(|| {
                    io::Error::new(io::ErrorKind::InvalidInput, "invalid_private_store_purchase")
                })?;
            grand_total = l2_trade_core::conservation::checked_adena_sum(grand_total, line_total)
                .ok_or_else(|| {
                    io::Error::new(io::ErrorKind::InvalidInput, "invalid_private_store_purchase")
                })?;
        }

        let world_data = self.world_data.clone();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        flush_pending_chars_in_tx(&tx, &self.pending, &[buyer_id, seller_id])?;
        tx_require_character(&tx, seller_id)?;
        let buyer_race: i32 = tx
            .query_row(
                "SELECT race FROM characters WHERE id = ?1",
                params![buyer_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(sql_err)?
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "buyer not found"))?;

        struct ResolvedLine {
            object_id: i64,
            self_id: u32,
            name: String,
            source_amount: i64,
            amount: i64,
            line_total: i64,
            enchant: i64,
            stackable: bool,
            pet_data: Option<String>,
            mass: f64,
        }

        let mut resolved = Vec::with_capacity(rows.len());
        for row in rows {
            let db_row: Option<(i64, String, i64, i64, i64, Option<String>)> = tx
                .query_row(
                    "SELECT selfId, name, amount, enchant, equipped, petData FROM items \
                     WHERE id = ?1 AND characterId = ?2",
                    params![row.object_id, seller_id],
                    |r| {
                        Ok((
                            r.get(0)?,
                            r.get(1)?,
                            r.get(2)?,
                            r.get(3)?,
                            r.get(4)?,
                            r.get(5)?,
                        ))
                    },
                )
                .optional()
                .map_err(sql_err)?;
            let Some((db_self_id, db_name, db_amount, db_enchant, db_equipped, pet_data)) = db_row
            else {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "private_store_stock_changed",
                ));
            };
            if db_self_id != i64::from(row.self_id)
                || db_amount < row.amount
                || db_equipped != 0
                || db_enchant.max(0) != i64::from(row.expected_enchant)
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "private_store_stock_changed",
                ));
            }
            let class2 = world_data
                .as_deref()
                .and_then(|wd| wd.item_wire.get(&row.self_id))
                .map_or(0, |w| i32::from(w.class2));
            let kind = world_data
                .as_deref()
                .and_then(|wd| wd.static_world.get_item_meta(row.self_id))
                .map(|m| m.kind.as_str());
            if l2_items_core::store_craft::is_restricted_store_item_with_pet(
                row.self_id,
                db_amount,
                db_equipped != 0,
                class2,
                kind,
                false,
            ) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "private_store_item_restricted",
                ));
            }
            let stackable = row.stackable && pet_data.is_none();
            if !stackable && row.amount != 1 {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "invalid_private_store_purchase",
                ));
            }
            let mass = world_data
                .as_deref()
                .and_then(|wd| wd.item_wire.get(&row.self_id))
                .map(|w| w.mass)
                .filter(|m| m.is_finite() && *m > 0.0)
                .unwrap_or(0.0);
            resolved.push(ResolvedLine {
                object_id: row.object_id,
                self_id: row.self_id,
                name: db_name,
                source_amount: db_amount,
                amount: row.amount,
                line_total: row.amount * row.price,
                enchant: db_enchant.max(0),
                stackable,
                pet_data,
                mass,
            });
        }

        let seller_adena: i64 = tx
            .query_row(
                "SELECT COALESCE(SUM(amount), 0) FROM items \
                 WHERE characterId = ?1 AND selfId = 57 AND equipped = 0 AND amount > 0",
                params![seller_id],
                |r| r.get(0),
            )
            .map_err(sql_err)?;
        if grand_total > 0
            && seller_adena
                .checked_add(grand_total)
                .is_none_or(|v| (v as u64) > MAX_ADENA)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "private_store_adena_overflow",
            ));
        }

        let mut buyer_stmt = tx
            .prepare(
                "SELECT selfId, amount, enchant, equipped, petData FROM items \
                 WHERE characterId = ?1 AND amount > 0 ORDER BY id",
            )
            .map_err(sql_err)?;
        let buyer_rows: Vec<(i64, i64, i64, i64, Option<String>)> = buyer_stmt
            .query_map(params![buyer_id], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })
            .map_err(sql_err)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(sql_err)?;
        drop(buyer_stmt);

        let mut remaining_to_debit = grand_total;
        let mut freed_slots: usize = 0;
        let mut current_load = 0.0f64;
        let mut buyer_stacks: HashMap<(u32, i64), i64> = HashMap::new();
        let existing_row_count = buyer_rows.len();

        for (row_self_id_i64, row_amount, row_enchant, row_equipped, row_pet) in buyer_rows {
            if remaining_to_debit > 0 && row_self_id_i64 == 57 && row_equipped == 0 && row_amount > 0 {
                let used = remaining_to_debit.min(row_amount);
                if row_amount - used == 0 {
                    freed_slots = freed_slots.saturating_add(1);
                }
                remaining_to_debit -= used;
            }
            let row_self_id = u32::try_from(row_self_id_i64).unwrap_or(0);
            let wire = world_data
                .as_deref()
                .and_then(|wd| wd.item_wire.get(&row_self_id));
            let row_stackable = (wire.is_some_and(|w| w.stackable)
                || resolved
                    .iter()
                    .any(|r| r.stackable && r.self_id == row_self_id))
                && row_equipped == 0
                && row_pet.is_none();
            let row_mass = wire
                .map(|w| w.mass)
                .filter(|m| m.is_finite() && *m > 0.0)
                .unwrap_or(0.0);
            current_load += row_mass * (row_amount as f64);
            if row_stackable {
                buyer_stacks
                    .entry((row_self_id, row_enchant.max(0)))
                    .or_insert(row_amount);
            }
        }
        if remaining_to_debit > 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "not_enough_adena",
            ));
        }

        let buyer_capacity = tx_inventory_slot_limit(&tx, buyer_id, buyer_race)?;
        let mut added_slots: usize = 0;
        let mut added_mass = 0.0f64;
        for entry in &resolved {
            if entry.stackable {
                let key = (entry.self_id, entry.enchant);
                if let Some(prev) = buyer_stacks.get_mut(&key) {
                    let next = prev
                        .checked_add(entry.amount)
                        .filter(|&v| v <= i64::from(i32::MAX))
                        .ok_or_else(|| {
                            io::Error::new(io::ErrorKind::InvalidInput, "private_store_stack_full")
                        })?;
                    *prev = next;
                } else {
                    added_slots = added_slots.saturating_add(1);
                    buyer_stacks.insert(key, entry.amount);
                }
            } else {
                added_slots = added_slots.saturating_add(entry.amount as usize);
            }
            added_mass += entry.mass * (entry.amount as f64);
        }

        if existing_row_count
            .saturating_sub(freed_slots)
            .saturating_add(added_slots)
            > buyer_capacity
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "private_store_inventory_full",
            ));
        }
        if added_mass > 0.0 && max_load.is_finite() && max_load > 0.0 {
            let next_load = current_load + added_mass;
            if !next_load.is_finite() || next_load > max_load {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "private_store_overweight",
                ));
            }
        }

        if grand_total > 0 {
            tx_verify_adena_transfer(&tx, buyer_id, seller_id, grand_total)?;
            tx_debit_adena(&tx, buyer_id, grand_total)?;
        }

        let mut sold_lines = Vec::with_capacity(resolved.len());
        for entry in resolved {
            let seller_rem = entry.source_amount - entry.amount;
            if seller_rem > 0 {
                tx.execute(
                    "UPDATE items SET amount = ?1 WHERE id = ?2 AND characterId = ?3",
                    params![seller_rem, entry.object_id, seller_id],
                )
                .map_err(sql_err)?;
            } else {
                tx.execute(
                    "DELETE FROM items WHERE id = ?1 AND characterId = ?2",
                    params![entry.object_id, seller_id],
                )
                .map_err(sql_err)?;
            }

            let target: Option<(i64, i64)> = if entry.stackable {
                tx.query_row(
                    "SELECT id, amount FROM items \
                     WHERE characterId = ?1 AND selfId = ?2 AND enchant = ?3 AND equipped = 0 \
                       AND petData IS NULL AND amount > 0 \
                     ORDER BY id LIMIT 1",
                    params![buyer_id, i64::from(entry.self_id), entry.enchant],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()
                .map_err(sql_err)?
            } else {
                None
            };

            if let Some((dst_id, dst_amt)) = target {
                let (_, total) = l2_trade_core::conservation::checked_stack_delta(
                    entry.source_amount,
                    entry.amount,
                    dst_amt,
                )
                .ok_or_else(|| {
                    io::Error::new(io::ErrorKind::InvalidInput, "private_store_stack_full")
                })?;
                tx.execute(
                    "UPDATE items SET amount = ?1 WHERE id = ?2 AND characterId = ?3",
                    params![total, dst_id, buyer_id],
                )
                .map_err(sql_err)?;
            } else {
                tx.execute(
                    "INSERT INTO items(selfId, name, amount, enchant, petData, equipped, slot, characterId) \
                     VALUES (?1, ?2, ?3, ?4, ?5, 0, 0, ?6)",
                    params![
                        i64::from(entry.self_id),
                        entry.name,
                        entry.amount,
                        entry.enchant,
                        entry.pet_data,
                        buyer_id
                    ],
                )
                .map_err(sql_err)?;
            }

            sold_lines.push(PrivateStoreSoldLine {
                object_id: entry.object_id,
                self_id: entry.self_id,
                amount: entry.amount,
                total_adena: entry.line_total,
                name: entry.name,
            });
        }

        if grand_total > 0 {
            let seller_adena_row: Option<(i64, i64)> = tx
                .query_row(
                    "SELECT id, amount FROM items \
                     WHERE characterId = ?1 AND selfId = 57 AND equipped = 0 \
                     ORDER BY id LIMIT 1",
                    params![seller_id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()
                .map_err(sql_err)?;
            if let Some((adena_id, cur_amt)) = seller_adena_row {
                let total = cur_amt
                    .checked_add(grand_total)
                    .filter(|&v| v <= i64::from(i32::MAX))
                    .ok_or_else(|| {
                        io::Error::new(io::ErrorKind::InvalidInput, "private_store_adena_overflow")
                    })?;
                tx.execute(
                    "UPDATE items SET amount = ?1 WHERE id = ?2 AND characterId = ?3",
                    params![total, adena_id, seller_id],
                )
                .map_err(sql_err)?;
            } else {
                tx.execute(
                    "INSERT INTO items(selfId, name, amount, enchant, equipped, slot, characterId) \
                     VALUES (57, 'Adena', ?1, 0, 0, 0, ?2)",
                    params![grand_total, seller_id],
                )
                .map_err(sql_err)?;
            }
        }

        tx.commit().map_err(sql_err)?;
        self.pending.remove(&buyer_id);
        self.pending.remove(&seller_id);
        Ok(PrivateStoreBuyOutcome {
            total_adena: grand_total,
            lines: sold_lines,
        })
    }

    /// Atomically settles a two-sided player trade (`TradeDone` confirmed by
    /// both parties): re-validates every offered line against the current
    /// inventory, checks both receiving characters' capacity after their own
    /// outgoing offers are released, then removes both offers and delivers each
    /// side's items in one `IMMEDIATE` transaction.
    ///
    /// The receiver capacity policy matches pre-cutover JS
    /// `BotTradeService.inventoryCapacity`: projected raw rows must not exceed
    /// `max(slot_limit, current_rows)` and projected load must not exceed
    /// `max(max_load, current_load)`, so an already over-capacity/overweight
    /// character may still give items away without worsening its state.
    /// Incoming stackable lines merge into the lowest-id remaining delivery
    /// target `(selfId, enchant, equipped = 0, petData IS NULL)` and must stay
    /// within `MAX_STACK`. Failure priority across both receivers is slots,
    /// then weight, then stack overflow.
    ///
    /// On any error nothing is committed and the caller cancels the trade; a
    /// crash before commit also leaves both inventories untouched.
    pub fn settle_player_trade(
        &mut self,
        a_char_id: i64,
        b_char_id: i64,
        a_items: &[PlayerTradeLineSpec],
        b_items: &[PlayerTradeLineSpec],
        a_max_load: f64,
        b_max_load: f64,
    ) -> Result<(), PlayerTradeFailure> {
        const MAX_TRADE_LINES: usize = 64;
        if a_char_id < 1
            || b_char_id < 1
            || a_char_id == b_char_id
            || a_items.len() > MAX_TRADE_LINES
            || b_items.len() > MAX_TRADE_LINES
        {
            return Err(PlayerTradeFailure::InvalidTrade);
        }
        for items in [a_items, b_items] {
            let mut seen = HashSet::with_capacity(items.len());
            for line in items {
                if line.object_id < 1
                    || line.self_id == 0
                    || line.amount < 1
                    || line.amount > i64::from(i32::MAX)
                    || line.expected_enchant < 0
                    || !seen.insert(line.object_id)
                {
                    return Err(PlayerTradeFailure::InvalidTrade);
                }
            }
        }

        struct ResolvedLine {
            object_id: i64,
            self_id: u32,
            name: String,
            source_amount: i64,
            amount: i64,
            enchant: i64,
            stackable: bool,
            pet_data: Option<String>,
            mass: f64,
        }
        struct BagRow {
            id: i64,
            self_id: u32,
            amount: i64,
            enchant: i64,
            equipped: bool,
            pet_data: Option<String>,
        }

        let world_data = self.world_data.clone();
        let t0 = self.sqlite_write_start();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(|_| PlayerTradeFailure::Storage)?;
        flush_pending_chars_in_tx(&tx, &self.pending, &[a_char_id, b_char_id])
            .map_err(|_| PlayerTradeFailure::Storage)?;
        tx_require_character(&tx, a_char_id).map_err(|_| PlayerTradeFailure::Storage)?;
        tx_require_character(&tx, b_char_id).map_err(|_| PlayerTradeFailure::Storage)?;
        let a_race: i32 = tx
            .query_row(
                "SELECT race FROM characters WHERE id = ?1",
                params![a_char_id],
                |r| r.get(0),
            )
            .map_err(|_| PlayerTradeFailure::Storage)?;
        let b_race: i32 = tx
            .query_row(
                "SELECT race FROM characters WHERE id = ?1",
                params![b_char_id],
                |r| r.get(0),
            )
            .map_err(|_| PlayerTradeFailure::Storage)?;

        let resolve = |char_id: i64,
                       items: &[PlayerTradeLineSpec]|
         -> Result<Vec<ResolvedLine>, PlayerTradeFailure> {
            let mut out = Vec::with_capacity(items.len());
            for line in items {
                let row: Option<(i64, String, i64, i64, i64, Option<String>)> = tx
                    .query_row(
                        "SELECT selfId, name, amount, enchant, equipped, petData FROM items \
                         WHERE id = ?1 AND characterId = ?2",
                        params![line.object_id, char_id],
                        |r| {
                            Ok((
                                r.get(0)?,
                                r.get(1)?,
                                r.get(2)?,
                                r.get(3)?,
                                r.get(4)?,
                                r.get(5)?,
                            ))
                        },
                    )
                    .optional()
                    .map_err(|_| PlayerTradeFailure::Storage)?;
                let Some((db_self_id, db_name, db_amount, db_enchant, db_equipped, pet_data)) =
                    row
                else {
                    return Err(PlayerTradeFailure::ItemChanged);
                };
                if db_self_id != i64::from(line.self_id)
                    || db_amount < line.amount
                    || db_equipped != 0
                    || db_enchant.max(0) != i64::from(line.expected_enchant)
                {
                    return Err(PlayerTradeFailure::ItemChanged);
                }
                let stackable = line.stackable && pet_data.is_none();
                if !stackable && line.amount != 1 {
                    return Err(PlayerTradeFailure::InvalidTrade);
                }
                let self_id = u32::try_from(db_self_id).unwrap_or(0);
                let mass = world_data
                    .as_deref()
                    .and_then(|wd| wd.item_wire.get(&self_id))
                    .map(|w| w.mass)
                    .filter(|m| m.is_finite() && *m > 0.0)
                    .unwrap_or(0.0);
                out.push(ResolvedLine {
                    object_id: line.object_id,
                    self_id,
                    name: db_name,
                    source_amount: db_amount,
                    amount: line.amount,
                    enchant: db_enchant.max(0),
                    stackable,
                    pet_data,
                    mass,
                });
            }
            Ok(out)
        };

        let a_out = resolve(a_char_id, a_items)?;
        let b_out = resolve(b_char_id, b_items)?;

        let load_bag = |char_id: i64| -> Result<Vec<BagRow>, PlayerTradeFailure> {
            let mut stmt = tx
                .prepare(
                    "SELECT id, selfId, amount, enchant, equipped, petData FROM items \
                     WHERE characterId = ?1 AND amount > 0 ORDER BY id",
                )
                .map_err(|_| PlayerTradeFailure::Storage)?;
            let rows = stmt
                .query_map(params![char_id], |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, i64>(1)?,
                        r.get::<_, i64>(2)?,
                        r.get::<_, i64>(3)?,
                        r.get::<_, i64>(4)?,
                        r.get::<_, Option<String>>(5)?,
                    ))
                })
                .map_err(|_| PlayerTradeFailure::Storage)?;
            let mut out = Vec::new();
            for row in rows {
                let (id, self_id_raw, amount, enchant, equipped, pet_data) =
                    row.map_err(|_| PlayerTradeFailure::Storage)?;
                let self_id = u32::try_from(self_id_raw).unwrap_or(0);
                out.push(BagRow {
                    id,
                    self_id,
                    amount,
                    // Keep the raw DB enchant so the projection matches the
                    // delivery SQL target query (`enchant = line.enchant`).
                    enchant,
                    equipped: equipped != 0,
                    pet_data,
                });
            }
            Ok(out)
        };

        let a_bag = load_bag(a_char_id)?;
        let b_bag = load_bag(b_char_id)?;

        let project_receiver = |char_id: i64,
                                race: i32,
                                bag: &[BagRow],
                                outgoing: &[ResolvedLine],
                                incoming: &[ResolvedLine],
                                max_load: f64|
         -> Result<TradeReceiverProjection, PlayerTradeFailure> {
            let slot_limit = tx_inventory_slot_limit(&tx, char_id, race)
                .map_err(|_| PlayerTradeFailure::Storage)?;
            let rows: Vec<TradeBagRow> = bag
                .iter()
                .map(|row| {
                    let wire = world_data
                        .as_deref()
                        .and_then(|wd| wd.item_wire.get(&row.self_id));
                    TradeBagRow {
                        id: row.id,
                        self_id: row.self_id,
                        amount: row.amount,
                        enchant: row.enchant,
                        equipped: row.equipped,
                        pet_data: row.pet_data.is_some(),
                        mass: wire
                            .map(|w| w.mass)
                            .filter(|m| m.is_finite() && *m > 0.0)
                            .unwrap_or(0.0),
                    }
                })
                .collect();
            let outgoing_lines: Vec<TradeOutgoingLine> = outgoing
                .iter()
                .map(|line| TradeOutgoingLine {
                    object_id: line.object_id,
                    amount: line.amount,
                    mass: line.mass,
                })
                .collect();
            let incoming_lines: Vec<TradeIncomingLine> = incoming
                .iter()
                .map(|line| TradeIncomingLine {
                    self_id: line.self_id,
                    amount: line.amount,
                    enchant: line.enchant,
                    stackable: line.stackable,
                    mass: line.mass,
                })
                .collect();
            Ok(project_trade_receiver_capacity(
                &rows,
                &outgoing_lines,
                &incoming_lines,
                slot_limit,
                max_load,
                MAX_STACK,
            ))
        };

        // The receiving side is A for B's offer and B for A's offer. Compute
        // both projections before choosing a failure so the JS error priority
        // (capacity for either side, then weight, then stack) is preserved.
        let a_projection =
            project_receiver(a_char_id, a_race, &a_bag, &a_out, &b_out, a_max_load)?;
        let b_projection =
            project_receiver(b_char_id, b_race, &b_bag, &b_out, &a_out, b_max_load)?;
        if let Some(failure) = combine_trade_capacity_failures(&a_projection, &b_projection) {
            return Err(match failure {
                TradeCapacityFailure::Slots => PlayerTradeFailure::SlotsFull,
                TradeCapacityFailure::Weight => PlayerTradeFailure::WeightLimit,
                TradeCapacityFailure::Stack => PlayerTradeFailure::StackOverflow,
            });
        }

        let remove_outgoing = |char_id: i64, lines: &[ResolvedLine]| -> Result<(), PlayerTradeFailure> {
            for line in lines {
                let remaining = line.source_amount - line.amount;
                if remaining > 0 {
                    tx.execute(
                        "UPDATE items SET amount = ?1 WHERE id = ?2 AND characterId = ?3",
                        params![remaining, line.object_id, char_id],
                    )
                    .map_err(|_| PlayerTradeFailure::Storage)?;
                } else {
                    tx.execute(
                        "DELETE FROM items WHERE id = ?1 AND characterId = ?2",
                        params![line.object_id, char_id],
                    )
                    .map_err(|_| PlayerTradeFailure::Storage)?;
                }
            }
            Ok(())
        };

        let deliver_incoming = |char_id: i64, lines: &[ResolvedLine]| -> Result<(), PlayerTradeFailure> {
            for line in lines {
                if line.stackable {
                    let target: Option<(i64, i64)> = tx
                        .query_row(
                            "SELECT id, amount FROM items \
                             WHERE characterId = ?1 AND selfId = ?2 AND enchant = ?3 \
                               AND equipped = 0 AND petData IS NULL AND amount > 0 \
                             ORDER BY id LIMIT 1",
                            params![char_id, i64::from(line.self_id), line.enchant],
                            |r| Ok((r.get(0)?, r.get(1)?)),
                        )
                        .optional()
                        .map_err(|_| PlayerTradeFailure::Storage)?;
                    if let Some((dst_id, dst_amt)) = target {
                        let (_, new_dst) = l2_trade_core::conservation::checked_stack_delta(
                            line.source_amount,
                            line.amount,
                            dst_amt,
                        )
                        .ok_or(PlayerTradeFailure::StackOverflow)?;
                        let merged = merge_stacks(dst_amt.max(0) as u64, line.amount as u64, MAX_STACK)
                            .filter(|m| m.second == 0)
                            .ok_or(PlayerTradeFailure::StackOverflow)?;
                        debug_assert_eq!(new_dst, merged.first as i64);
                        tx.execute(
                            "UPDATE items SET amount = ?1 WHERE id = ?2 AND characterId = ?3",
                            params![new_dst, dst_id, char_id],
                        )
                        .map_err(|_| PlayerTradeFailure::Storage)?;
                    } else {
                        tx.execute(
                            "INSERT INTO items(selfId, name, amount, enchant, petData, equipped, slot, characterId) \
                             VALUES (?1, ?2, ?3, ?4, NULL, 0, 0, ?5)",
                            params![
                                i64::from(line.self_id),
                                line.name,
                                line.amount,
                                line.enchant,
                                char_id
                            ],
                        )
                        .map_err(|_| PlayerTradeFailure::Storage)?;
                    }
                } else {
                    for _ in 0..line.amount {
                        tx.execute(
                            "INSERT INTO items(selfId, name, amount, enchant, petData, equipped, slot, characterId) \
                             VALUES (?1, ?2, 1, ?3, ?4, 0, 0, ?5)",
                            params![
                                i64::from(line.self_id),
                                line.name,
                                line.enchant,
                                line.pet_data,
                                char_id
                            ],
                        )
                        .map_err(|_| PlayerTradeFailure::Storage)?;
                    }
                }
            }
            Ok(())
        };

        // Release both offers first so two-sided Adena/item swaps net out
        // cleanly before verifying destination single-stack Adena caps.
        remove_outgoing(a_char_id, &a_out)?;
        remove_outgoing(b_char_id, &b_out)?;
        let verify_post_outgoing_adena = |receiver_id: i64, incoming: &[ResolvedLine]| -> Result<(), PlayerTradeFailure> {
            let amt: i64 = incoming
                .iter()
                .filter(|l| l.self_id == 57)
                .map(|l| l.amount)
                .fold(0i64, i64::saturating_add);
            if amt <= 0 {
                return Ok(());
            }
            let dest_row: i64 = tx
                .query_row(
                    "SELECT COALESCE((SELECT amount FROM items \
                     WHERE characterId = ?1 AND selfId = 57 AND equipped = 0 AND petData IS NULL AND amount > 0 \
                     ORDER BY id LIMIT 1), 0)",
                    params![receiver_id],
                    |r| r.get(0),
                )
                .map_err(|_| PlayerTradeFailure::Storage)?;
            let amt_u64 = u64::try_from(amt).map_err(|_| PlayerTradeFailure::InvalidTrade)?;
            let dest_u64 = u64::try_from(dest_row).map_err(|_| PlayerTradeFailure::InvalidTrade)?;
            l2_economy_verified::transfer_adena(amt_u64, dest_u64, amt_u64)
                .ok_or(PlayerTradeFailure::StackOverflow)?;
            Ok(())
        };
        verify_post_outgoing_adena(b_char_id, &a_out)?;
        verify_post_outgoing_adena(a_char_id, &b_out)?;
        deliver_incoming(a_char_id, &b_out)?;
        deliver_incoming(b_char_id, &a_out)?;

        tx.commit().map_err(|_| PlayerTradeFailure::Storage)?;
        self.pending.remove(&a_char_id);
        self.pending.remove(&b_char_id);
        self.finish_sqlite_write(t0);
        Ok(())
    }

    /// Reads all persisted rows in `character_quests` for `character_id`.
    pub fn quests_for_character(
        &self,
        character_id: i64,
    ) -> io::Result<Vec<CharacterQuestRecord>> {
        let mut stmt = self
            .conn
            .prepare_cached(
                "SELECT questId, state, variables FROM character_quests WHERE characterId = ?1",
            )
            .map_err(sql_err)?;
        let rows = stmt
            .query_map(params![character_id], |r| {
                Ok((
                    r.get::<_, i32>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<String>>(2)?,
                ))
            })
            .map_err(sql_err)?;
        let mut out = Vec::new();
        for row in rows {
            let (quest_id, state, vars_raw) = row.map_err(sql_err)?;
            out.push(CharacterQuestRecord {
                quest_id,
                state,
                variables: parse_quest_vars_json(vars_raw.as_deref()),
            });
        }
        Ok(out)
    }

    /// Reads `(newbie, newbieShotsReceived, newbie_policy)` for `character_id`.
    pub fn character_newbie_state(&self, character_id: i64) -> io::Result<(i32, i32, NewbiePolicy)> {
        let row: Option<(i32, i32)> = self
            .conn
            .query_row(
                "SELECT newbie, newbieShotsReceived FROM characters WHERE id = ?1",
                params![character_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(sql_err)?;
        let Some((newbie, received)) = row else {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "character not found",
            ));
        };
        Ok((newbie, received, self.newbie_policy))
    }

    /// Reads the persisted death entitlement for `character_id`.
    pub fn fetch_character_death_experience(
        &self,
        character_id: i64,
    ) -> io::Result<Option<DeathExperienceRecord>> {
        read_character_death_experience(&self.conn, character_id)
    }

    /// Clears a pending death entitlement without restoring EXP
    /// (`Database.clearCharacterDeathExperience`): a town/clan-hall restart or
    /// any other non-resurrection recovery. Returns whether a row was cleared.
    pub fn clear_character_death_experience(
        &mut self,
        character_id: i64,
        reason: &str,
        resolved_at: i64,
    ) -> io::Result<bool> {
        self.require_character(character_id)?;
        let affected = self
            .conn
            .execute(
                "UPDATE character_death_experience SET pendingRestoration = 0, resolvedAt = ?1, \
                 resolutionReason = ?2 WHERE characterId = ?3 AND pendingRestoration = 1",
                params![resolved_at, reason, character_id],
            )
            .map_err(sql_err)?;
        Ok(affected > 0)
    }

    /// Atomically persists a death EXP penalty (`Database.applyCharacterDeathExperience`):
    /// updates `characters.level/exp/sp/karma` and upserts the pending
    /// `character_death_experience` row. A retried death whose pending row already
    /// has the current `expAfterDeath` is reported as a duplicate with no write.
    pub fn apply_death_experience(
        &mut self,
        spec: &DeathExperienceApplySpec,
    ) -> io::Result<DeathExperienceApplyOutcome> {
        let character_id = spec.character_id;
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        flush_pending_chars_in_tx(&tx, &self.pending, &[character_id])?;
        tx_require_character(&tx, character_id)?;
        let existing = read_character_death_experience(&tx, character_id)?;
        let character_exp: i64 = tx
            .query_row(
                "SELECT exp FROM characters WHERE id = ?1",
                params![character_id],
                |r| r.get(0),
            )
            .map_err(sql_err)?;
        if let Some(existing) = existing.as_ref() {
            if existing.pending_restoration && existing.exp_after_death == character_exp {
                tx.commit().map_err(sql_err)?;
                self.pending.remove(&character_id);
                return Ok(DeathExperienceApplyOutcome {
                    record: existing.clone(),
                    duplicate: true,
                });
            }
        }
        let sequence = existing
            .as_ref()
            .map(|row| row.death_sequence)
            .unwrap_or(0)
            .saturating_add(1);
        tx.execute(
            "UPDATE characters SET level = ?1, exp = ?2, sp = COALESCE(?3, sp), \
             karma = COALESCE(?4, karma) WHERE id = ?5",
            params![
                spec.level,
                spec.exp_after_death,
                spec.sp,
                spec.karma,
                character_id
            ],
        )
        .map_err(sql_err)?;
        tx.execute(
            "INSERT INTO character_death_experience \
             (characterId, deathSequence, expBeforeDeath, expLost, expAfterDeath, \
              deathContext, penaltyAppliedAt, pendingRestoration, resolvedAt, resolutionReason) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 1, NULL, '') \
             ON CONFLICT(characterId) DO UPDATE SET \
              deathSequence = excluded.deathSequence, \
              expBeforeDeath = excluded.expBeforeDeath, \
              expLost = excluded.expLost, \
              expAfterDeath = excluded.expAfterDeath, \
              deathContext = excluded.deathContext, \
              penaltyAppliedAt = excluded.penaltyAppliedAt, \
              pendingRestoration = 1, \
              resolvedAt = NULL, \
              resolutionReason = ''",
            params![
                character_id,
                sequence,
                spec.exp_before_death,
                spec.exp_lost,
                spec.exp_after_death,
                spec.death_context,
                spec.penalty_applied_at
            ],
        )
        .map_err(sql_err)?;
        tx.commit().map_err(sql_err)?;
        self.pending.remove(&character_id);
        Ok(DeathExperienceApplyOutcome {
            record: DeathExperienceRecord {
                character_id,
                death_sequence: sequence,
                exp_before_death: spec.exp_before_death,
                exp_lost: spec.exp_lost,
                exp_after_death: spec.exp_after_death,
                death_context: spec.death_context.clone(),
                penalty_applied_at: spec.penalty_applied_at,
                pending_restoration: true,
                resolved_at: None,
                resolution_reason: String::new(),
            },
            duplicate: false,
        })
    }

    /// Atomically consumes a pending death entitlement for resurrection
    /// (`Database.restoreCharacterDeathExperience`): restores
    /// `min(expLost, round(expLost * restorePercent / 100))` capped at
    /// `expBeforeDeath`, resolves the level from the C4 table under
    /// `max_level`, and marks the row resolved. Returns `None` when there is
    /// no pending entitlement, so restoration can never be applied twice.
    pub fn restore_character_death_experience(
        &mut self,
        character_id: i64,
        restore_percent: f64,
        resolved_at: i64,
        max_level: u32,
    ) -> io::Result<Option<DeathExperienceRestoreOutcome>> {
        let world_data = self.world_data.clone();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        flush_pending_chars_in_tx(&tx, &self.pending, &[character_id])?;
        tx_require_character(&tx, character_id)?;
        let Some(death) = read_character_death_experience(&tx, character_id)? else {
            tx.commit().map_err(sql_err)?;
            self.pending.remove(&character_id);
            return Ok(None);
        };
        if !death.pending_restoration {
            tx.commit().map_err(sql_err)?;
            self.pending.remove(&character_id);
            return Ok(None);
        }
        let (character_level, character_exp): (i32, i64) = tx
            .query_row(
                "SELECT level, exp FROM characters WHERE id = ?1",
                params![character_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(sql_err)?;
        // Same formula as pre-cutover Database.restoreCharacterDeathExperience /
        // DeathExperience.calculateRestoration (pure l2-cold-world-core rule):
        // `restored_exp` here is the Database credited amount; `total_exp -
        // current_exp` is the applied delta. NaN -> 0, +Infinity -> 100%.
        let restoration = l2_cold_world_core::resurrect::death_restoration(
            death.exp_lost,
            death.exp_before_death,
            character_exp,
            restore_percent,
        );
        let percent = restoration.restore_percent;
        let restored_exp = restoration.credited_exp;
        let total_exp = restoration.total_exp;
        let level = match world_data.as_deref() {
            Some(wd) => {
                let thresholds = &wd.static_world.experience().levels;
                level_for_experience(
                    total_exp.max(0) as u64,
                    character_level.max(1) as u32,
                    max_level.max(1),
                    thresholds,
                ) as i32
            }
            None => character_level,
        };
        let consumed = tx
            .execute(
                "UPDATE character_death_experience SET pendingRestoration = 0, resolvedAt = ?1, \
                 resolutionReason = 'resurrection' WHERE characterId = ?2 AND pendingRestoration = 1",
                params![resolved_at, character_id],
            )
            .map_err(sql_err)?;
        if consumed != 1 {
            tx.commit().map_err(sql_err)?;
            self.pending.remove(&character_id);
            return Ok(None);
        }
        tx.execute(
            "UPDATE characters SET level = ?1, exp = ?2 WHERE id = ?3",
            params![level, total_exp, character_id],
        )
        .map_err(sql_err)?;
        tx.commit().map_err(sql_err)?;
        self.pending.remove(&character_id);
        let mut record = death;
        record.pending_restoration = false;
        record.resolved_at = Some(resolved_at);
        record.resolution_reason = "resurrection".to_string();
        Ok(Some(DeathExperienceRestoreOutcome {
            record,
            restore_percent: percent,
            restored_exp,
            total_exp,
            level,
        }))
    }

    /// Atomically applies a quest transition (`QuestStep.apply` / `Database.applyQuestStep`)
    /// with compare-and-swap on `(state, variables)`, item takes/gives, optional EXP/SP,
    /// and beginner shot receipt tracking.
    #[allow(clippy::too_many_arguments)]
    pub fn apply_quest_step(
        &mut self,
        character_id: i64,
        quest_id: i32,
        expected_state: &str,
        expected_vars: &BTreeMap<String, String>,
        next_state: &str,
        next_vars: &BTreeMap<String, String>,
        takes: &[(u32, i64)],
        gives: &[AddItemSpec],
        exp: i64,
        sp: i64,
        beginner_received: Option<i32>,
        max_level: u32,
    ) -> io::Result<QuestStepCommitOutcome> {
        self.apply_quest_step_with_pk(
            character_id,
            quest_id,
            expected_state,
            expected_vars,
            next_state,
            next_vars,
            takes,
            gives,
            exp,
            sp,
            beginner_received,
            max_level,
            None,
        )
    }

    /// Atomically applies a quest transition with optional single-transaction extras
    /// (`pk_cas`, `pet_give`, `pet_evolve`, `promote_class_to`, in-tx capacity check,
    /// and `delete_recipes`).
    #[allow(clippy::too_many_arguments)]
    pub fn apply_quest_step_with_extras(
        &mut self,
        character_id: i64,
        quest_id: i32,
        expected_state: &str,
        expected_vars: &BTreeMap<String, String>,
        next_state: &str,
        next_vars: &BTreeMap<String, String>,
        takes: &[(u32, i64)],
        gives: &[AddItemSpec],
        exp: i64,
        sp: i64,
        beginner_received: Option<i32>,
        max_level: u32,
        extras: &QuestStepExtras,
    ) -> io::Result<QuestStepCommitOutcome> {
        let world_data = self.world_data.clone();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        flush_pending_chars_in_tx(&tx, &self.pending, &[character_id])?;
        tx_require_character(&tx, character_id)?;

        let row: Option<(String, Option<String>)> = tx
            .query_row(
                "SELECT state, variables FROM character_quests WHERE characterId = ?1 AND questId = ?2",
                params![character_id, quest_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(sql_err)?;

        let (cur_state, cur_vars) = match row {
            Some((st, vars_raw)) => (st, parse_quest_vars_json(vars_raw.as_deref())),
            None => ("created".to_string(), BTreeMap::new()),
        };

        if cur_state != expected_state || &cur_vars != expected_vars {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "quest step changed concurrently",
            ));
        }

        if cur_state != "started" && next_state == "started" {
            let active_count: i64 = tx
                .query_row(
                    "SELECT COUNT(*) FROM character_quests WHERE characterId = ?1 AND state = 'started'",
                    params![character_id],
                    |r| r.get(0),
                )
                .map_err(sql_err)?;
            let active_usize = usize::try_from(active_count.max(0)).unwrap_or(usize::MAX);
            if !l2_quest_core::runtime_rules::can_start_new_quest(active_usize, false) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "quest limit reached",
                ));
            }
        }

        let race: i32 = tx
            .query_row(
                "SELECT race FROM characters WHERE id = ?1",
                params![character_id],
                |r| r.get(0),
            )
            .map_err(sql_err)?;

        let mut items_changed = false;
        for &(self_id, amount) in takes {
            if amount <= 0 {
                continue;
            }
            let mut stmt = tx
                .prepare(
                    "SELECT id, amount FROM items \
                     WHERE characterId = ?1 AND selfId = ?2 AND equipped = 0 AND amount > 0 \
                     ORDER BY id",
                )
                .map_err(sql_err)?;
            let held: Vec<(i64, i64)> = stmt
                .query_map(params![character_id, i64::from(self_id)], |r| {
                    Ok((r.get(0)?, r.get(1)?))
                })
                .map_err(sql_err)?
                .collect::<Result<Vec<_>, _>>()
                .map_err(sql_err)?;
            drop(stmt);

            let total_held: i64 = held
                .iter()
                .map(|&(_, amt)| amt)
                .fold(0i64, i64::saturating_add);
            if total_held < amount {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "required quest items missing",
                ));
            }
            let mut remaining = amount;
            for (row_id, row_amt) in held {
                if remaining <= 0 {
                    break;
                }
                let used = remaining.min(row_amt);
                remaining -= used;
                if used == row_amt {
                    tx.execute(
                        "DELETE FROM items WHERE id = ?1 AND characterId = ?2",
                        params![row_id, character_id],
                    )
                    .map_err(sql_err)?;
                } else {
                    tx.execute(
                        "UPDATE items SET amount = ?1 WHERE id = ?2 AND characterId = ?3",
                        params![row_amt - used, row_id, character_id],
                    )
                    .map_err(sql_err)?;
                }
                items_changed = true;
            }
        }

        for spec in gives {
            if let Some(max_load) = extras.check_capacity_max_load {
                let mass = world_data
                    .as_deref()
                    .and_then(|wd| wd.item_wire.get(&spec.self_id))
                    .map(|w| w.mass)
                    .unwrap_or(0.0);
                tx_check_reward_capacity(
                    &tx,
                    world_data.as_deref(),
                    character_id,
                    race,
                    spec.self_id,
                    spec.amount,
                    spec.stackable,
                    mass,
                    max_load,
                )?;
            }
            let _ = tx_add_item(&tx, world_data.as_deref(), character_id, spec.clone())?;
            items_changed = true;
        }

        if let Some((ref spec, ref pet_rec, max_load)) = extras.pet_give {
            let mass = world_data
                .as_deref()
                .and_then(|wd| wd.item_wire.get(&spec.self_id))
                .map(|w| w.mass)
                .unwrap_or(0.0);
            tx_check_reward_capacity(
                &tx,
                world_data.as_deref(),
                character_id,
                race,
                spec.self_id,
                spec.amount,
                false,
                mass,
                max_load,
            )?;
            let created = tx_add_item(&tx, world_data.as_deref(), character_id, spec.clone())?;
            let new_item = created.first().ok_or_else(|| {
                io::Error::new(io::ErrorKind::Other, "missing created pet control item")
            })?;
            let mut rebound = pet_rec.clone();
            rebound.object_id = new_item.id;
            tx_save_pet_data(&tx, &rebound)?;
            items_changed = true;
        }

        if let Some((hatch_item_id, expected_self_id, ref strider_spec, strider_npc_id, min_level, base_hp, base_mp)) =
            extras.pet_evolve
        {
            let cur_cond = cur_vars
                .get("cond")
                .and_then(|s| s.trim().parse::<i32>().ok())
                .unwrap_or(0);
            let cur_trees = cur_vars
                .get("trees")
                .and_then(|s| s.trim().parse::<i32>().ok())
                .unwrap_or(0);
            let cur_control_id = cur_vars
                .get("controlId")
                .and_then(|s| s.trim().parse::<i64>().ok())
                .unwrap_or(0);
            if expected_state != "started"
                || cur_cond != 3
                || cur_trees != 15
                || cur_control_id != hatch_item_id
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "hatchling evolution quest state not ready or mismatched controlId",
                ));
            }
            let actual_self_id: Option<i64> = tx
                .query_row(
                    "SELECT selfId FROM items WHERE id = ?1 AND characterId = ?2 AND amount > 0",
                    params![hatch_item_id, character_id],
                    |r| r.get(0),
                )
                .optional()
                .map_err(sql_err)?;
            if actual_self_id != Some(i64::from(expected_self_id)) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "hatchling control item missing or mismatched",
                ));
            }
            let old_pet = tx_load_pet_data(&tx, hatch_item_id)?.ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidInput, "hatchling pet_data missing")
            })?;
            if old_pet.dead || old_pet.level < min_level {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "hatchling must be alive and at least minimum evolution level",
                ));
            }
            let _ = tx_consume_item(
                &tx,
                world_data.as_deref(),
                character_id,
                hatch_item_id,
                1,
                false,
            )?;
            tx.execute(
                "DELETE FROM pet_data WHERE object_id = ?1",
                params![hatch_item_id],
            )
            .map_err(sql_err)?;
            let created = tx_add_item(&tx, world_data.as_deref(), character_id, strider_spec.clone())?;
            let new_item = created.first().ok_or_else(|| {
                io::Error::new(io::ErrorKind::Other, "missing created strider control item")
            })?;
            let evolved_level = old_pet.level.max(min_level);
            let (hp, mp, fed) = world_data
                .as_deref()
                .and_then(|wd| wd.pet_catalog.stats_for(strider_npc_id, evolved_level))
                .map(|s| (s.max_hp, s.max_mp, s.max_feed))
                .unwrap_or((base_hp, base_mp, 100));
            let evolved_pet = PetDataRecord {
                object_id: new_item.id,
                npc_id: strider_npc_id,
                level: evolved_level,
                exp: old_pet.exp,
                sp: old_pet.sp,
                hp,
                mp,
                fed,
                dead: false,
                lost_exp: 0,
                name: {
                    let n = old_pet.name.trim();
                    if !n.is_empty()
                        && !n.eq_ignore_ascii_case("Hatchling")
                        && !n.eq_ignore_ascii_case("Hatchling of Wind")
                        && !n.eq_ignore_ascii_case("Hatchling of Star")
                        && !n.eq_ignore_ascii_case("Hatchling of Twilight")
                        && !n.eq_ignore_ascii_case("Strider")
                    {
                        n.to_string()
                    } else {
                        String::new()
                    }
                },
                inventory: old_pet
                    .inventory
                    .into_iter()
                    .map(|mut it| {
                        it.equipped = false;
                        it
                    })
                    .collect(),
            };
            tx_save_pet_data(&tx, &evolved_pet)?;
            items_changed = true;
        }

        let prev_rev = cur_vars
            .get("revision")
            .and_then(|s| s.trim().parse::<i64>().ok())
            .unwrap_or(0);
        let mut committed_vars = next_vars.clone();
        committed_vars.insert("revision".to_string(), (prev_rev + 1).to_string());
        let vars_json = encode_quest_vars_json(&committed_vars);

        tx.execute(
            "INSERT INTO character_quests (characterId, questId, state, variables) \
             VALUES (?1, ?2, ?3, ?4) \
             ON CONFLICT(characterId, questId) DO UPDATE SET state = excluded.state, variables = excluded.variables",
            params![character_id, quest_id, next_state, vars_json],
        )
        .map_err(sql_err)?;

        let (mut level, mut total_exp, mut total_sp): (i32, i64, i64) = tx
            .query_row(
                "SELECT level, exp, sp FROM characters WHERE id = ?1",
                params![character_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .map_err(sql_err)?;
        let level_before = level;
        let mut granted_exp = 0;
        let mut granted_sp = 0;
        let mut exp_sp_changed = false;
        if exp > 0 || sp > 0 {
            let add_exp = exp.max(0);
            let add_sp = sp.max(0);
            let next_sp = total_sp.saturating_add(add_sp);
            let (next_level, next_exp) = if let Some(wd) = world_data.as_deref() {
                let exp_table = wd.static_world.experience();
                let cap = max_level.max(1);
                let progression = resolve_exp_progression(
                    total_exp.max(0) as u64,
                    add_exp as u64,
                    level.max(1) as u32,
                    cap,
                    &exp_table.levels,
                );
                (
                    level.max(i32::try_from(progression.level).unwrap_or(level)),
                    total_exp.max(i64::try_from(progression.total_exp).unwrap_or(i64::MAX)),
                )
            } else {
                (level, total_exp.saturating_add(add_exp))
            };
            level = next_level;
            tx.execute(
                "UPDATE characters SET exp = ?1, sp = ?2, level = ?3 WHERE id = ?4",
                params![next_exp, next_sp, level, character_id],
            )
            .map_err(sql_err)?;
            granted_exp = next_exp - total_exp;
            granted_sp = next_sp - total_sp;
            total_exp = next_exp;
            total_sp = next_sp;
            exp_sp_changed = true;
        }

        if let Some(target_class_id) = extras.promote_class_to {
            let (max_hp, max_mp) = world_data
                .as_deref()
                .map(|wd| {
                    let (h, m, _) = wd.vitals_for(target_class_id.max(0) as u32, level.max(1) as u32);
                    (h, m)
                })
                .unwrap_or((100.0, 50.0));
            tx.execute(
                "UPDATE characters SET classId = ?1, hp = ?2, maxHp = ?3, mp = ?4, maxMp = ?5 WHERE id = ?6",
                params![target_class_id, max_hp, max_hp, max_mp, max_mp, character_id],
            )
            .map_err(sql_err)?;
        }

        if let Some(next_recv) = beginner_received {
            let cur_recv: i32 = tx
                .query_row(
                    "SELECT newbieShotsReceived FROM characters WHERE id = ?1",
                    params![character_id],
                    |r| r.get(0),
                )
                .map_err(sql_err)?;
            if cur_recv + 1 != next_recv {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "beginner reward receipt changed",
                ));
            }
            tx.execute(
                "UPDATE characters SET newbieShotsReceived = ?1 WHERE id = ?2",
                params![next_recv, character_id],
            )
            .map_err(sql_err)?;
        }

        if let Some((expected_pk, next_pk)) = extras.pk_cas {
            let updated = tx
                .execute(
                    "UPDATE characters SET pk = ?1 WHERE id = ?2 AND pk = ?3",
                    params![next_pk, character_id, expected_pk],
                )
                .map_err(sql_err)?;
            if updated == 0 {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "character pk count changed concurrently",
                ));
            }
        }

        for &rid in &extras.delete_recipes {
            tx.execute(
                "DELETE FROM character_recipes WHERE characterId = ?1 AND recipeId = ?2",
                params![character_id, rid],
            )
            .map_err(sql_err)?;
        }

        tx.commit().map_err(sql_err)?;
        self.pending.remove(&character_id);
        Ok(QuestStepCommitOutcome {
            state: next_state.to_string(),
            variables: committed_vars,
            items_changed,
            level_before,
            level,
            total_exp,
            total_sp,
            granted_exp,
            granted_sp,
            exp_sp_changed,
        })
    }

    /// Variant of [`Self::apply_quest_step`] that also checks and updates
    /// `characters.pk` (`(expected_pk, next_pk)`) inside the same `IMMEDIATE`
    /// transaction (used by Q422 Sin Eater).
    #[allow(clippy::too_many_arguments)]
    pub fn apply_quest_step_with_pk(
        &mut self,
        character_id: i64,
        quest_id: i32,
        expected_state: &str,
        expected_vars: &BTreeMap<String, String>,
        next_state: &str,
        next_vars: &BTreeMap<String, String>,
        takes: &[(u32, i64)],
        gives: &[AddItemSpec],
        exp: i64,
        sp: i64,
        beginner_received: Option<i32>,
        max_level: u32,
        pk_cas: Option<(i32, i32)>,
    ) -> io::Result<QuestStepCommitOutcome> {
        let extras = QuestStepExtras {
            pk_cas,
            ..Default::default()
        };
        self.apply_quest_step_with_extras(
            character_id,
            quest_id,
            expected_state,
            expected_vars,
            next_state,
            next_vars,
            takes,
            gives,
            exp,
            sp,
            beginner_received,
            max_level,
            &extras,
        )
    }

    /// Lists all friends of `char_id` ordered by character name, resolving current names.
    pub fn list_friends(&self, char_id: i64) -> io::Result<Vec<(i64, String)>> {
        let mut stmt = self
            .conn
            .prepare_cached(
                "SELECT c.id, c.name FROM character_friends f \
                 JOIN characters c ON c.id = f.friend_id \
                 WHERE f.char_id = ?1 ORDER BY c.name COLLATE NOCASE, c.id",
            )
            .map_err(sql_err)?;
        let rows = stmt
            .query_map(params![char_id], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(sql_err)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(sql_err)?);
        }
        Ok(out)
    }

    /// Atomically inserts both `(a, b)` and `(b, a)` friend rows in one transaction.
    /// Returns `Ok(false)` if either direction already exists or `a == b`.
    /// Propagates constraint failures (e.g., missing character FK) and rolls back.
    pub fn add_friend_pair(&mut self, a: i64, b: i64) -> io::Result<bool> {
        if a <= 0 || b <= 0 || a == b {
            return Ok(false);
        }
        let t0 = self.sqlite_write_start();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        let exists: bool = tx
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM character_friends \
                 WHERE (char_id = ?1 AND friend_id = ?2) \
                    OR (char_id = ?2 AND friend_id = ?1))",
                params![a, b],
                |r| r.get(0),
            )
            .map_err(sql_err)?;
        if exists {
            return Ok(false);
        }
        let r1 = tx
            .execute(
                "INSERT INTO character_friends (char_id, friend_id) VALUES (?1, ?2)",
                params![a, b],
            )
            .map_err(sql_err)?;
        let r2 = tx
            .execute(
                "INSERT INTO character_friends (char_id, friend_id) VALUES (?1, ?2)",
                params![b, a],
            )
            .map_err(sql_err)?;
        if r1 != 1 || r2 != 1 {
            return Err(io::Error::other(
                "friend pair insert affected unexpected row count",
            ));
        }
        tx.commit().map_err(sql_err)?;
        self.finish_sqlite_write(t0);
        Ok(true)
    }

    /// Atomically removes both `(a, b)` and `(b, a)` friend rows in one transaction.
    /// Returns `Ok(true)` if at least one row was deleted.
    pub fn remove_friend_pair(&mut self, a: i64, b: i64) -> io::Result<bool> {
        let t0 = self.sqlite_write_start();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        let d1 = tx
            .execute(
                "DELETE FROM character_friends WHERE char_id = ?1 AND friend_id = ?2",
                params![a, b],
            )
            .map_err(sql_err)?;
        let d2 = tx
            .execute(
                "DELETE FROM character_friends WHERE char_id = ?1 AND friend_id = ?2",
                params![b, a],
            )
            .map_err(sql_err)?;
        tx.commit().map_err(sql_err)?;
        self.finish_sqlite_write(t0);
        Ok(d1 > 0 || d2 > 0)
    }

    /// Loads `(blocked_entries, all_block)` for `char_id`.
    pub fn load_blocks(&self, char_id: i64) -> io::Result<(Vec<(i64, String)>, bool)> {
        let mut stmt = self
            .conn
            .prepare_cached(
                "SELECT c.id, c.name FROM character_blocks b \
                 JOIN characters c ON c.id = b.blocked_id \
                 WHERE b.char_id = ?1 ORDER BY c.name COLLATE NOCASE, c.id",
            )
            .map_err(sql_err)?;
        let rows = stmt
            .query_map(params![char_id], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(sql_err)?;
        let mut blocked = Vec::new();
        for row in rows {
            blocked.push(row.map_err(sql_err)?);
        }
        let all_block = self
            .conn
            .query_row(
                "SELECT all_block FROM character_block_settings WHERE char_id = ?1",
                params![char_id],
                |r| r.get::<_, i64>(0),
            )
            .optional()
            .map_err(sql_err)?
            .unwrap_or(0)
            != 0;
        Ok((blocked, all_block))
    }

    /// Adds `blocked_id` to `char_id`'s block list. Returns `Ok(false)` on duplicate or self.
    pub fn add_block(&mut self, char_id: i64, blocked_id: i64) -> io::Result<bool> {
        if char_id <= 0 || blocked_id <= 0 || char_id == blocked_id {
            return Ok(false);
        }
        let t0 = self.sqlite_write_start();
        let inserted = self
            .conn
            .execute(
                "INSERT OR IGNORE INTO character_blocks (char_id, blocked_id) VALUES (?1, ?2)",
                params![char_id, blocked_id],
            )
            .map_err(sql_err)?;
        self.finish_sqlite_write(t0);
        Ok(inserted > 0)
    }

    /// Removes `blocked_id` from `char_id`'s block list. Returns `Ok(true)` if removed.
    pub fn remove_block(&mut self, char_id: i64, blocked_id: i64) -> io::Result<bool> {
        let t0 = self.sqlite_write_start();
        let deleted = self
            .conn
            .execute(
                "DELETE FROM character_blocks WHERE char_id = ?1 AND blocked_id = ?2",
                params![char_id, blocked_id],
            )
            .map_err(sql_err)?;
        self.finish_sqlite_write(t0);
        Ok(deleted > 0)
    }

    /// Persists the `all_block` (`msg_refusal`) toggle for `char_id`.
    pub fn set_all_block(&mut self, char_id: i64, all_block: bool) -> io::Result<()> {
        let t0 = self.sqlite_write_start();
        self.conn
            .execute(
                "INSERT INTO character_block_settings (char_id, all_block) VALUES (?1, ?2) \
                 ON CONFLICT(char_id) DO UPDATE SET all_block = excluded.all_block",
                params![char_id, i64::from(all_block)],
            )
            .map_err(sql_err)?;
        self.finish_sqlite_write(t0);
        Ok(())
    }

    /// Saves serialized `saveCubicOnExit` cubics for `char_id` (or deletes row when empty).
    pub fn save_character_saved_cubics(
        &mut self,
        char_id: i64,
        cubics_json: &str,
    ) -> io::Result<()> {
        if char_id <= 0 {
            return Ok(());
        }
        let t0 = self.sqlite_write_start();
        if cubics_json.is_empty() || cubics_json == "[]" {
            self.conn
                .execute(
                    "DELETE FROM character_saved_cubics WHERE char_id = ?1",
                    params![char_id],
                )
                .map_err(sql_err)?;
        } else {
            self.conn
                .execute(
                    "INSERT INTO character_saved_cubics (char_id, cubics_json) VALUES (?1, ?2) \
                     ON CONFLICT(char_id) DO UPDATE SET cubics_json = excluded.cubics_json",
                    params![char_id, cubics_json],
                )
                .map_err(sql_err)?;
        }
        self.finish_sqlite_write(t0);
        Ok(())
    }

    /// Reads and atomically deletes persisted `saveCubicOnExit` cubics for `char_id`.
    pub fn take_character_saved_cubics(&mut self, char_id: i64) -> io::Result<Option<String>> {
        if char_id <= 0 {
            return Ok(None);
        }
        let t0 = self.sqlite_write_start();
        let tx = self.conn.transaction().map_err(sql_err)?;
        let json: Option<String> = tx
            .query_row(
                "SELECT cubics_json FROM character_saved_cubics WHERE char_id = ?1",
                params![char_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(sql_err)?;
        let deleted = json.is_some();
        if deleted {
            tx.execute(
                "DELETE FROM character_saved_cubics WHERE char_id = ?1",
                params![char_id],
            )
            .map_err(sql_err)?;
        }
        tx.commit().map_err(sql_err)?;
        if deleted {
            self.finish_sqlite_write(t0);
        }
        Ok(json)
    }

    /// Deletes any persisted `saveCubicOnExit` cubics for `char_id`.
    pub fn delete_character_saved_cubics(&mut self, char_id: i64) -> io::Result<()> {
        if char_id <= 0 {
            return Ok(());
        }
        let t0 = self.sqlite_write_start();
        self.conn
            .execute(
                "DELETE FROM character_saved_cubics WHERE char_id = ?1",
                params![char_id],
            )
            .map_err(sql_err)?;
        self.finish_sqlite_write(t0);
        Ok(())
    }

    /// Refreshes recommendation daily allowance and score decay inside one transaction.
    /// Flushes buffered character stats (such as level-ups) before reading `characters.level`.
    /// Returns updated `(char_id, eval_score, rec_remain)` rows.
    pub fn refresh_recommendations(
        &mut self,
        char_ids: &[i64],
        epoch_now_ms: i64,
    ) -> io::Result<Vec<(i64, i32, i32)>> {
        if char_ids.is_empty() {
            return Ok(Vec::new());
        }
        let mut seen = HashSet::with_capacity(char_ids.len());
        let unique_ids: Vec<i64> = char_ids
            .iter()
            .copied()
            .filter(|&cid| seen.insert(cid))
            .collect();
        let t0 = self.sqlite_write_start();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        flush_pending_chars_in_tx(&tx, &self.pending, &unique_ids)?;
        let mut out = Vec::with_capacity(unique_ids.len());
        for &cid in &unique_ids {
            if let Some(row) = refresh_rec_in_tx(&tx, cid, epoch_now_ms)? {
                out.push((row.id, row.eval_score, row.rec_remain));
            }
        }
        tx.commit().map_err(sql_err)?;
        for cid in unique_ids {
            self.pending.remove(&cid);
        }
        self.finish_sqlite_write(t0);
        Ok(out)
    }

    /// Atomically grants one recommendation from `source_id` to `target_id`.
    /// Flushes buffered character stats and refreshes both characters for the current UTC day
    /// inside the same transaction before enforcing self/level/duplicate/exhausted/cap guards.
    pub fn give_recommendation(
        &mut self,
        source_id: i64,
        target_id: i64,
        epoch_now_ms: i64,
    ) -> Result<RecommendOutcome, RecommendError> {
        if source_id <= 0 || target_id <= 0 {
            return Err(RecommendError::InvalidTarget);
        }
        let flush_ids_buf = [source_id, target_id];
        let flush_ids: &[i64] = if source_id == target_id {
            &flush_ids_buf[..1]
        } else {
            &flush_ids_buf[..]
        };
        let t0 = self.sqlite_write_start();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(|e| RecommendError::Io(sql_err(e)))?;
        flush_pending_chars_in_tx(&tx, &self.pending, flush_ids).map_err(RecommendError::Io)?;
        let Some(mut src) = refresh_rec_in_tx(&tx, source_id, epoch_now_ms)
            .map_err(RecommendError::Io)?
        else {
            return Err(RecommendError::InvalidTarget);
        };
        let mut tgt = if source_id == target_id {
            src.clone()
        } else {
            let Some(t) = refresh_rec_in_tx(&tx, target_id, epoch_now_ms)
                .map_err(RecommendError::Io)?
            else {
                return Err(RecommendError::InvalidTarget);
            };
            t
        };
        let guard_err = if source_id == target_id {
            Some(RecommendError::SelfEval)
        } else if src.level < 10 {
            Some(RecommendError::LevelTooLow)
        } else {
            let dup: bool = tx
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM character_recommendations \
                     WHERE day = ?1 AND sourceId = ?2 AND targetId = ?3)",
                    params![src.rec_day, source_id, target_id],
                    |r| r.get(0),
                )
                .map_err(|e| RecommendError::Io(sql_err(e)))?;
            if dup {
                Some(RecommendError::Duplicate)
            } else if src.rec_remain <= 0 {
                Some(RecommendError::Exhausted)
            } else if tgt.eval_score >= REC_MAX_SCORE {
                Some(RecommendError::TargetFull)
            } else {
                None
            }
        };
        if let Some(err) = guard_err {
            tx.commit().map_err(|e| RecommendError::Io(sql_err(e)))?;
            for &cid in flush_ids {
                self.pending.remove(&cid);
            }
            self.finish_sqlite_write(t0);
            return Err(err);
        }
        tx.execute(
            "INSERT INTO character_recommendations (day, sourceId, targetId, reason, createdAt) \
             VALUES (?1, ?2, ?3, 'player', ?4)",
            params![src.rec_day, source_id, target_id, epoch_now_ms],
        )
        .map_err(|e| RecommendError::Io(sql_err(e)))?;
        src.rec_spent = src.rec_spent.saturating_add(1);
        src.rec_remain = src.rec_remain.saturating_sub(1).max(0);
        tgt.eval_score = tgt.eval_score.saturating_add(1).clamp(0, REC_MAX_SCORE);
        tx.execute(
            "UPDATE characters SET recSpent = ?1, recRemain = ?2, recRevision = recRevision + 1 WHERE id = ?3",
            params![src.rec_spent, src.rec_remain, source_id],
        )
        .map_err(|e| RecommendError::Io(sql_err(e)))?;
        tx.execute(
            "UPDATE characters SET evalScore = ?1, recRevision = recRevision + 1 WHERE id = ?2",
            params![tgt.eval_score, target_id],
        )
        .map_err(|e| RecommendError::Io(sql_err(e)))?;
        tx.commit().map_err(|e| RecommendError::Io(sql_err(e)))?;
        for &cid in flush_ids {
            self.pending.remove(&cid);
        }
        self.finish_sqlite_write(t0);
        Ok(RecommendOutcome {
            source_name: src.name,
            source_eval_score: src.eval_score,
            source_rec_remain: src.rec_remain,
            target_name: tgt.name,
            target_eval_score: tgt.eval_score,
            target_rec_remain: tgt.rec_remain,
        })
    }

    /// Lists Community Board memos owned by `char_id`, newest first.
    pub fn fetch_bbs_memos(&self, char_id: i64) -> io::Result<Vec<BbsMemoRecord>> {
        let mut stmt = self
            .conn
            .prepare_cached(
                "SELECT id, char_id, title, body, created_at FROM bbs_memos \
                 WHERE char_id = ?1 ORDER BY id DESC LIMIT ?2",
            )
            .map_err(sql_err)?;
        let rows = stmt
            .query_map(params![char_id, MAX_BBS_MEMOS_PER_CHAR as i64], |r| {
                Ok(BbsMemoRecord {
                    id: r.get(0)?,
                    char_id: r.get(1)?,
                    title: r.get(2)?,
                    body: r.get(3)?,
                    created_at: r.get(4)?,
                })
            })
            .map_err(sql_err)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(sql_err)
    }

    /// Reads one Community Board memo strictly scoped to `char_id`.
    pub fn get_bbs_memo(&self, char_id: i64, memo_id: i64) -> io::Result<Option<BbsMemoRecord>> {
        self.conn
            .query_row(
                "SELECT id, char_id, title, body, created_at FROM bbs_memos \
                 WHERE id = ?1 AND char_id = ?2",
                params![memo_id, char_id],
                |r| {
                    Ok(BbsMemoRecord {
                        id: r.get(0)?,
                        char_id: r.get(1)?,
                        title: r.get(2)?,
                        body: r.get(3)?,
                        created_at: r.get(4)?,
                    })
                },
            )
            .optional()
            .map_err(sql_err)
    }

    /// Atomically inserts a memo for `char_id` if under `MAX_BBS_MEMOS_PER_CHAR`.
    /// Returns `Ok(None)` when the character has already reached the cap.
    pub fn create_bbs_memo(
        &mut self,
        char_id: i64,
        title: &str,
        body: &str,
        now_ms: i64,
    ) -> io::Result<Option<i64>> {
        if char_id <= 0 || title.is_empty() || body.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid memo input",
            ));
        }
        let t0 = self.sqlite_write_start();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        let count: i64 = tx
            .query_row(
                "SELECT COUNT(*) FROM bbs_memos WHERE char_id = ?1",
                params![char_id],
                |r| r.get(0),
            )
            .map_err(sql_err)?;
        if count >= MAX_BBS_MEMOS_PER_CHAR as i64 {
            return Ok(None);
        }
        tx.execute(
            "INSERT INTO bbs_memos (char_id, title, body, created_at) VALUES (?1, ?2, ?3, ?4)",
            params![char_id, title, body, now_ms],
        )
        .map_err(sql_err)?;
        let id = tx.last_insert_rowid();
        tx.commit().map_err(sql_err)?;
        self.finish_sqlite_write(t0);
        Ok(Some(id))
    }

    /// Deletes one memo strictly scoped to `char_id`.
    pub fn delete_bbs_memo(&mut self, char_id: i64, memo_id: i64) -> io::Result<bool> {
        let t0 = self.sqlite_write_start();
        let deleted = self
            .conn
            .execute(
                "DELETE FROM bbs_memos WHERE id = ?1 AND char_id = ?2",
                params![memo_id, char_id],
            )
            .map_err(sql_err)?;
        self.finish_sqlite_write(t0);
        Ok(deleted > 0)
    }


    /// Atomically sends a Community Board mail to `recipient_name` (enforcing inbox cap).
    pub fn send_bbs_mail_atomic(
        &mut self,
        sender_id: i64,
        sender_name: &str,
        recipient_name: &str,
        title: &str,
        body: &str,
        now_ms: i64,
    ) -> Result<(i64, i64, String), BbsMailError> {
        if sender_id <= 0
            || sender_name.is_empty()
            || recipient_name.is_empty()
            || title.is_empty()
            || body.is_empty()
        {
            return Err(BbsMailError::InvalidInput);
        }
        let t0 = self.sqlite_write_start();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(|e| BbsMailError::Io(e.to_string()))?;
        let recipient: Option<(i64, String)> = tx
            .query_row(
                "SELECT id, name FROM characters WHERE name = ?1 LIMIT 1",
                params![recipient_name],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(|e| BbsMailError::Io(e.to_string()))?;
        let Some((recipient_id, canonical_name)) = recipient else {
            return Err(BbsMailError::RecipientNotFound);
        };
        let count: i64 = tx
            .query_row(
                "SELECT COUNT(*) FROM bbs_mail WHERE recipient_id = ?1",
                params![recipient_id],
                |r| r.get(0),
            )
            .map_err(|e| BbsMailError::Io(e.to_string()))?;
        if count >= MAX_BBS_MAIL_INBOX as i64 {
            return Err(BbsMailError::InboxFull);
        }
        tx.execute(
            "INSERT INTO bbs_mail \
             (sender_id, sender_name, recipient_id, recipient_name, title, body, is_read, created_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0, ?7)",
            params![sender_id, sender_name, recipient_id, canonical_name, title, body, now_ms],
        )
        .map_err(|e| BbsMailError::Io(e.to_string()))?;
        let mail_id = tx.last_insert_rowid();
        tx.commit().map_err(|e| BbsMailError::Io(e.to_string()))?;
        self.finish_sqlite_write(t0);
        Ok((mail_id, recipient_id, canonical_name))
    }

    /// Lists inbox mail rows owned by `char_id`, newest first.
    pub fn fetch_bbs_mail_inbox(&self, char_id: i64) -> io::Result<Vec<BbsMailRecord>> {
        let mut stmt = self
            .conn
            .prepare_cached(
                "SELECT id, sender_id, sender_name, recipient_id, recipient_name, title, body, is_read, created_at \
                 FROM bbs_mail WHERE recipient_id = ?1 ORDER BY id DESC LIMIT ?2",
            )
            .map_err(sql_err)?;
        let rows = stmt
            .query_map(params![char_id, MAX_BBS_MAIL_INBOX as i64], |r| {
                Ok(BbsMailRecord {
                    id: r.get(0)?,
                    sender_id: r.get(1)?,
                    sender_name: r.get(2)?,
                    recipient_id: r.get(3)?,
                    recipient_name: r.get(4)?,
                    title: r.get(5)?,
                    body: r.get(6)?,
                    is_read: r.get::<_, i64>(7)? != 0,
                    created_at: r.get(8)?,
                })
            })
            .map_err(sql_err)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(sql_err)
    }

    /// Reads one Community Board mail visible to `char_id` (recipient or sender),
    /// atomically marking it read when opened by the recipient.
    pub fn get_bbs_mail_and_mark_read(
        &mut self,
        char_id: i64,
        mail_id: i64,
    ) -> io::Result<Option<BbsMailRecord>> {
        let t0 = self.sqlite_write_start();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        let row = tx
            .query_row(
                "SELECT id, sender_id, sender_name, recipient_id, recipient_name, title, body, is_read, created_at \
                 FROM bbs_mail WHERE id = ?1 AND (recipient_id = ?2 OR sender_id = ?2)",
                params![mail_id, char_id],
                |r| {
                    Ok(BbsMailRecord {
                        id: r.get(0)?,
                        sender_id: r.get(1)?,
                        sender_name: r.get(2)?,
                        recipient_id: r.get(3)?,
                        recipient_name: r.get(4)?,
                        title: r.get(5)?,
                        body: r.get(6)?,
                        is_read: r.get::<_, i64>(7)? != 0,
                        created_at: r.get(8)?,
                    })
                },
            )
            .optional()
            .map_err(sql_err)?;
        let Some(mut mail) = row else {
            return Ok(None);
        };
        if mail.recipient_id == char_id && !mail.is_read {
            tx.execute(
                "UPDATE bbs_mail SET is_read = 1 WHERE id = ?1 AND recipient_id = ?2",
                params![mail_id, char_id],
            )
            .map_err(sql_err)?;
            mail.is_read = true;
            tx.commit().map_err(sql_err)?;
            self.finish_sqlite_write(t0);
        }
        Ok(Some(mail))
    }

    /// Deletes one mail strictly scoped to its recipient inbox.
    pub fn delete_bbs_mail(&mut self, char_id: i64, mail_id: i64) -> io::Result<bool> {
        let t0 = self.sqlite_write_start();
        let deleted = self
            .conn
            .execute(
                "DELETE FROM bbs_mail WHERE id = ?1 AND recipient_id = ?2",
                params![mail_id, char_id],
            )
            .map_err(sql_err)?;
        self.finish_sqlite_write(t0);
        Ok(deleted > 0)
    }

    /// Loads the Community Board notice for `clan_id`, if any.
    pub fn get_clan_notice(&self, clan_id: i64) -> io::Result<Option<BbsClanNoticeRecord>> {
        self.conn
            .query_row(
                "SELECT clan_id, notice, enabled, updated_at FROM bbs_clan_notices WHERE clan_id = ?1",
                params![clan_id],
                |r| {
                    Ok(BbsClanNoticeRecord {
                        clan_id: r.get(0)?,
                        notice: r.get(1)?,
                        enabled: r.get::<_, i64>(2)? != 0,
                        updated_at: r.get(3)?,
                    })
                },
            )
            .optional()
            .map_err(sql_err)
    }

    /// Upserts a clan Community Board notice row.
    pub fn set_clan_notice(
        &mut self,
        clan_id: i64,
        notice: &str,
        enabled: bool,
        now_ms: i64,
    ) -> io::Result<()> {
        let t0 = self.sqlite_write_start();
        self.conn
            .execute(
                "INSERT INTO bbs_clan_notices (clan_id, notice, enabled, updated_at) \
                 VALUES (?1, ?2, ?3, ?4) \
                 ON CONFLICT(clan_id) DO UPDATE SET notice = excluded.notice, \
                     enabled = excluded.enabled, updated_at = excluded.updated_at",
                params![clan_id, notice, i64::from(enabled), now_ms],
            )
            .map_err(sql_err)?;
        self.finish_sqlite_write(t0);
        Ok(())
    }

    /// Lists Community Board favorites for `char_id` ordered by slot.
    pub fn fetch_bbs_favorites(&self, char_id: i64) -> io::Result<Vec<BbsFavoriteRecord>> {
        let mut stmt = self
            .conn
            .prepare_cached(
                "SELECT slot, title, bypass FROM bbs_favorites WHERE char_id = ?1 ORDER BY slot ASC",
            )
            .map_err(sql_err)?;
        let rows = stmt
            .query_map(params![char_id], |r| {
                Ok(BbsFavoriteRecord {
                    slot: r.get(0)?,
                    title: r.get(1)?,
                    bypass: r.get(2)?,
                })
            })
            .map_err(sql_err)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(sql_err)
    }

    /// Atomically adds a favorite (or updates if the same bypass exists), capped at `MAX_BBS_FAVORITES_PER_CHAR`.
    pub fn add_bbs_favorite(
        &mut self,
        char_id: i64,
        title: &str,
        bypass: &str,
    ) -> io::Result<Option<i32>> {
        if char_id <= 0 || title.is_empty() || bypass.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid favorite input",
            ));
        }
        let t0 = self.sqlite_write_start();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        let existing_slot: Option<i32> = tx
            .query_row(
                "SELECT slot FROM bbs_favorites WHERE char_id = ?1 AND bypass = ?2 LIMIT 1",
                params![char_id, bypass],
                |r| r.get(0),
            )
            .optional()
            .map_err(sql_err)?;
        let slot = if let Some(s) = existing_slot {
            tx.execute(
                "UPDATE bbs_favorites SET title = ?1 WHERE char_id = ?2 AND slot = ?3",
                params![title, char_id, s],
            )
            .map_err(sql_err)?;
            s
        } else {
            let used: Vec<i32> = {
                let mut stmt = tx
                    .prepare("SELECT slot FROM bbs_favorites WHERE char_id = ?1 ORDER BY slot ASC")
                    .map_err(sql_err)?;
                let rows = stmt
                    .query_map(params![char_id], |r| r.get::<_, i32>(0))
                    .map_err(sql_err)?;
                rows.collect::<Result<Vec<_>, _>>().map_err(sql_err)?
            };
            let Some(next_slot) = (0..MAX_BBS_FAVORITES_PER_CHAR as i32)
                .find(|candidate| !used.contains(candidate))
            else {
                return Ok(None);
            };
            tx.execute(
                "INSERT INTO bbs_favorites (char_id, slot, title, bypass) VALUES (?1, ?2, ?3, ?4)",
                params![char_id, next_slot, title, bypass],
            )
            .map_err(sql_err)?;
            next_slot
        };
        tx.commit().map_err(sql_err)?;
        self.finish_sqlite_write(t0);
        Ok(Some(slot))
    }

    /// Atomically submits a petition into the persistent GM queue enforcing:
    /// - valid type (`1..=9`) and non-empty content
    /// - at most 1 active (`pending`/`in_progress`) petition per character
    /// - at most `MAX_PETITIONS_PER_DAY` petitions submitted per character per UTC day
    pub fn submit_petition_atomic(
        &mut self,
        char_id: i64,
        char_name: &str,
        kind: i32,
        content: &str,
        epoch_now_ms: i64,
    ) -> Result<PetitionSubmitOutcome, PetitionError> {
        if char_id <= 0 || char_name.is_empty() || !(1..=9).contains(&kind) || content.is_empty() {
            return Err(PetitionError::InvalidInput);
        }
        let day = rec_day(epoch_now_ms);
        let t0 = self.sqlite_write_start();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(|e| PetitionError::Io(sql_err(e)))?;
        let has_active: bool = tx
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM petitions WHERE char_id = ?1 AND status IN ('pending', 'in_progress'))",
                params![char_id],
                |r| r.get::<_, i64>(0),
            )
            .map_err(|e| PetitionError::Io(sql_err(e)))?
            != 0;
        if has_active {
            return Err(PetitionError::AlreadyActive);
        }
        let used_today: i64 = tx
            .query_row(
                "SELECT COUNT(*) FROM petitions WHERE char_id = ?1 AND day = ?2",
                params![char_id, day],
                |r| r.get(0),
            )
            .map_err(|e| PetitionError::Io(sql_err(e)))?;
        if used_today >= i64::from(MAX_PETITIONS_PER_DAY) {
            return Err(PetitionError::DailyLimitReached);
        }
        tx.execute(
            "INSERT INTO petitions (char_id, char_name, kind, content, status, day, handler_char_id, created_at, updated_at) \
             VALUES (?1, ?2, ?3, ?4, 'pending', ?5, NULL, ?6, ?6)",
            params![char_id, char_name, kind, content, day, epoch_now_ms],
        )
        .map_err(|e| PetitionError::Io(sql_err(e)))?;
        let row_id = tx.last_insert_rowid();
        let petition_id = i32::try_from(row_id).map_err(|_| PetitionError::Overflow)?;
        let queue_len_i64: i64 = tx
            .query_row(
                "SELECT COUNT(*) FROM petitions WHERE status IN ('pending', 'in_progress')",
                [],
                |r| r.get(0),
            )
            .map_err(|e| PetitionError::Io(sql_err(e)))?;
        let queue_len = i32::try_from(queue_len_i64).unwrap_or(i32::MAX);
        let remaining_today = MAX_PETITIONS_PER_DAY
            .saturating_sub(i32::try_from(used_today.saturating_add(1)).unwrap_or(MAX_PETITIONS_PER_DAY));
        tx.commit().map_err(|e| PetitionError::Io(sql_err(e)))?;
        self.finish_sqlite_write(t0);
        Ok(PetitionSubmitOutcome {
            petition_id,
            queue_len,
            remaining_today,
        })
    }

    /// Atomically cancels `char_id`'s active petition and returns the remaining daily quota.
    pub fn cancel_petition_atomic(
        &mut self,
        char_id: i64,
        epoch_now_ms: i64,
    ) -> Result<(i32, i32), PetitionError> {
        let day = rec_day(epoch_now_ms);
        let t0 = self.sqlite_write_start();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(|e| PetitionError::Io(sql_err(e)))?;
        let active_id: Option<i64> = tx
            .query_row(
                "SELECT id FROM petitions WHERE char_id = ?1 AND status IN ('pending', 'in_progress') \
                 ORDER BY id DESC LIMIT 1",
                params![char_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| PetitionError::Io(sql_err(e)))?;
        let Some(row_id) = active_id else {
            return Err(PetitionError::NotFound);
        };
        let petition_id = i32::try_from(row_id).map_err(|_| PetitionError::Overflow)?;
        tx.execute(
            "UPDATE petitions SET status = 'cancelled', updated_at = ?1 WHERE id = ?2",
            params![epoch_now_ms, row_id],
        )
        .map_err(|e| PetitionError::Io(sql_err(e)))?;
        let used_today: i64 = tx
            .query_row(
                "SELECT COUNT(*) FROM petitions WHERE char_id = ?1 AND day = ?2",
                params![char_id, day],
                |r| r.get(0),
            )
            .map_err(|e| PetitionError::Io(sql_err(e)))?;
        let remaining_today = MAX_PETITIONS_PER_DAY
            .saturating_sub(i32::try_from(used_today).unwrap_or(MAX_PETITIONS_PER_DAY));
        tx.commit().map_err(|e| PetitionError::Io(sql_err(e)))?;
        self.finish_sqlite_write(t0);
        Ok((petition_id, remaining_today))
    }

    /// Lists active (`pending` or `in_progress`) petitions ordered oldest-first.
    pub fn list_active_petitions(&self, limit: usize) -> io::Result<Vec<PetitionRecord>> {
        let mut stmt = self
            .conn
            .prepare_cached(
                "SELECT id, char_id, char_name, kind, content, status, day, handler_char_id, created_at, updated_at \
                 FROM petitions WHERE status IN ('pending', 'in_progress') ORDER BY id ASC LIMIT ?1",
            )
            .map_err(sql_err)?;
        let rows = stmt
            .query_map(params![limit.max(1) as i64], |r| {
                let id_i64: i64 = r.get(0)?;
                Ok(PetitionRecord {
                    id: i32::try_from(id_i64).unwrap_or(i32::MAX),
                    char_id: r.get(1)?,
                    char_name: r.get(2)?,
                    kind: r.get(3)?,
                    content: r.get(4)?,
                    status: r.get(5)?,
                    day: r.get(6)?,
                    handler_char_id: r.get(7)?,
                    created_at: r.get(8)?,
                    updated_at: r.get(9)?,
                })
            })
            .map_err(sql_err)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(sql_err)
    }

    /// Atomically transitions a petition (`pending -> in_progress | closed`, `in_progress -> closed`).
    /// Returns the petitioner's `(char_id, char_name)` so the server can notify them online.
    pub fn transition_petition_status(
        &mut self,
        petition_id: i32,
        handler_char_id: i64,
        target_status: &str,
        epoch_now_ms: i64,
    ) -> Result<(i64, String), PetitionError> {
        if petition_id <= 0 || handler_char_id <= 0 {
            return Err(PetitionError::InvalidInput);
        }
        let t0 = self.sqlite_write_start();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(|e| PetitionError::Io(sql_err(e)))?;
        let row: Option<(String, i64, String)> = tx
            .query_row(
                "SELECT status, char_id, char_name FROM petitions WHERE id = ?1",
                params![i64::from(petition_id)],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .map_err(|e| PetitionError::Io(sql_err(e)))?;
        let Some((current, petitioner_id, petitioner_name)) = row else {
            return Err(PetitionError::NotFound);
        };
        let allowed = matches!(
            (current.as_str(), target_status),
            ("pending", "in_progress")
                | ("pending", "closed")
                | ("in_progress", "closed")
        );
        if !allowed {
            return Err(PetitionError::InvalidTransition);
        }
        tx.execute(
            "UPDATE petitions SET status = ?1, handler_char_id = ?2, updated_at = ?3 WHERE id = ?4",
            params![target_status, handler_char_id, epoch_now_ms, i64::from(petition_id)],
        )
        .map_err(|e| PetitionError::Io(sql_err(e)))?;
        tx.commit().map_err(|e| PetitionError::Io(sql_err(e)))?;
        self.finish_sqlite_write(t0);
        Ok((petitioner_id, petitioner_name))
    }
}

pub const REC_DAY_MS: i64 = 86_400_000;
pub const REC_MAX_SCORE: i32 = 255;

pub fn rec_day(epoch_ms: i64) -> i64 {
    epoch_ms.div_euclid(REC_DAY_MS)
}

pub fn rec_allowance(level: i32) -> i32 {
    if level < 10 {
        0
    } else if level < 20 {
        3
    } else if level < 40 {
        6
    } else {
        9
    }
}

pub fn rec_decay(level: i32) -> i32 {
    if level < 20 {
        1
    } else if level < 40 {
        2
    } else {
        3
    }
}

#[derive(Clone, Debug)]
struct RecRow {
    id: i64,
    name: String,
    level: i32,
    eval_score: i32,
    rec_remain: i32,
    rec_day: i64,
    rec_spent: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecommendOutcome {
    pub source_name: String,
    pub source_eval_score: i32,
    pub source_rec_remain: i32,
    pub target_name: String,
    pub target_eval_score: i32,
    pub target_rec_remain: i32,
}

#[derive(Debug)]
pub enum RecommendError {
    InvalidTarget,
    SelfEval,
    LevelTooLow,
    Duplicate,
    Exhausted,
    TargetFull,
    Io(io::Error),
}

fn refresh_rec_in_tx(
    tx: &Transaction<'_>,
    char_id: i64,
    epoch_now_ms: i64,
) -> io::Result<Option<RecRow>> {
    let row = tx
        .query_row(
            "SELECT id, name, level, evalScore, recRemain, recDay, recSpent \
             FROM characters WHERE id = ?1",
            params![char_id],
            |r| {
                Ok(RecRow {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    level: r.get(2)?,
                    eval_score: r.get(3)?,
                    rec_remain: r.get(4)?,
                    rec_day: r.get(5)?,
                    rec_spent: r.get(6)?,
                })
            },
        )
        .optional()
        .map_err(sql_err)?;
    let Some(mut rec) = row else {
        return Ok(None);
    };
    let today = rec_day(epoch_now_ms);
    let next_day = today.max(rec.rec_day);
    let elapsed = if rec.rec_day < 0 {
        0i64
    } else {
        next_day.saturating_sub(rec.rec_day)
    };
    let next_spent = if next_day != rec.rec_day {
        0
    } else {
        rec.rec_spent.max(0)
    };
    let decay_total = elapsed
        .saturating_mul(i64::from(rec_decay(rec.level)))
        .min(i64::from(REC_MAX_SCORE)) as i32;
    let next_score = rec
        .eval_score
        .clamp(0, REC_MAX_SCORE)
        .saturating_sub(decay_total)
        .max(0);
    let next_remain = rec_allowance(rec.level).saturating_sub(next_spent).max(0);
    if next_day != rec.rec_day
        || next_score != rec.eval_score
        || next_remain != rec.rec_remain
        || next_spent != rec.rec_spent
    {
        tx.execute(
            "UPDATE characters SET evalScore = ?1, recRemain = ?2, recDay = ?3, recSpent = ?4, \
             recRevision = recRevision + 1 WHERE id = ?5",
            params![next_score, next_remain, next_day, next_spent, char_id],
        )
        .map_err(sql_err)?;
        rec.eval_score = next_score;
        rec.rec_remain = next_remain;
        rec.rec_day = next_day;
        rec.rec_spent = next_spent;
    }
    Ok(Some(rec))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct TempDirGuard {
        path: PathBuf,
    }

    impl TempDirGuard {
        fn new(tag: &str) -> Self {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "l2-server-sql-{tag}-{}-{nanos}",
                std::process::id()
            ));
            fs::create_dir_all(&path).unwrap();
            Self { path }
        }

        fn db(&self) -> PathBuf {
            self.path.join("world.sqlite")
        }
    }

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    fn spec(user: &str, name: &str) -> NewCharacterSpec {
        NewCharacterSpec {
            username: user.to_string(),
            name: name.to_string(),
            class_id: 0,
            race: 0,
            sex: 0,
            face: 0,
            hair: 0,
            hair_color: 0,
            level: 1,
            hp: 80.0,
            max_hp: 80.0,
            mp: 30.0,
            max_mp: 30.0,
            cp: 32.0,
            max_cp: 32.0,
            loc_x: -71338,
            loc_y: 258271,
            loc_z: -3104,
            starter_items: vec![
                NewItemSpec {
                    self_id: 57,
                    name: "Adena".to_string(),
                    amount: 10,
                    equipped: false,
                    slot: 0,
                    class1: 4,
                    class2: 4,
                },
                NewItemSpec {
                    self_id: 10,
                    name: "Dagger".to_string(),
                    amount: 1,
                    equipped: true,
                    slot: 7,
                    class1: 0,
                    class2: 0,
                },
            ],
            starter_skills: Vec::new(),
            starter_shortcuts: Vec::new(),
        }
    }

    #[test]
    fn skills_and_shortcuts_are_persisted_and_upserted() {
        let dir = TempDirGuard::new("skills-shortcuts");
        let (mut s, _) = WorldStore::open(&dir.db()).unwrap();
        s.ensure_account("alice", "pw").unwrap();
        let mut sp = spec("alice", "Hero");
        sp.cp = 0.0;
        sp.max_cp = 0.0;
        sp.starter_skills = vec![NewSkillSpec {
            self_id: 194,
            name: "Lucky".to_string(),
            passive: true,
            level: 1,
        }];
        sp.starter_shortcuts = vec![
            NewShortcutSpec { id: 2, kind: 3, slot: 0, unknown: 1 },
            NewShortcutSpec { id: 5, kind: 3, slot: 3, unknown: 1 },
        ];
        let created = s.create_character(sp).unwrap();
        assert_eq!(created.cp, 0.0);
        assert_eq!(created.max_cp, 0.0);
        assert_eq!(s.skills_for_character(created.id), vec![(194, 1, true)]);
        assert_eq!(
            s.shortcuts_for_character(created.id),
            vec![
                NewShortcutSpec { id: 2, kind: 3, slot: 0, unknown: 1 },
                NewShortcutSpec { id: 5, kind: 3, slot: 3, unknown: 1 },
            ]
        );
        s.upsert_skills(
            created.id,
            &[NewSkillSpec {
                self_id: 1322,
                name: "Common Craft".to_string(),
                passive: false,
                level: 1,
            }],
        )
        .unwrap();
        assert_eq!(
            s.skills_for_character(created.id),
            vec![(194, 1, true), (1322, 1, false)]
        );
    }

    #[test]
    fn skills_are_read_from_the_skills_table() {
        let dir = TempDirGuard::new("skills");
        let (mut s, _) = WorldStore::open(&dir.db()).unwrap();
        s.ensure_account("alice", "pw").unwrap();
        let a = s.create_character(spec("alice", "Hero")).unwrap();
        let b = s.create_character(spec("alice", "Other")).unwrap();
        assert!(s.skills_for_character(a.id).is_empty());
        {
            let other = Connection::open(dir.db()).unwrap();
            other
                .execute(
                    "INSERT INTO skills(selfId, name, passive, level, characterId) VALUES (1322, 'Contract', 0, 1, ?1), (194, 'Lucky', 1, 1, ?1)",
                    params![a.id],
                )
                .unwrap();
        }
        assert_eq!(s.skills_for_character(a.id), vec![(194, 1, true), (1322, 1, false)]);
        assert!(s.skills_for_character(b.id).is_empty());
    }

    #[test]
    fn bbs_memos_clan_notices_favorites_and_petitions_atomic_roundtrip() {
        let dir = TempDirGuard::new("bbs-petitions");
        let (mut s, _) = WorldStore::open(&dir.path.join("world.sqlite")).unwrap();
        s.ensure_account("headless_1", "pw").unwrap();
        s.ensure_account("headless_2", "pw").unwrap();
        let alice = s.create_character(spec("headless_1", "AliceBbs")).unwrap();
        let bob = s.create_character(spec("headless_2", "BobBbs")).unwrap();
        let clan = s.create_clan("BbsClan", alice.id).unwrap();

        // Atomic macro + kind=4 shortcut delete.
        let m = MacroRecord {
            id: 1000,
            icon: 1,
            name: "Ping".to_string(),
            descr: String::new(),
            acronym: String::new(),
            commands: vec![],
        };
        s.set_macro(alice.id, &m).unwrap();
        s.set_shortcut(alice.id, &NewShortcutSpec { id: 1000, kind: 4, slot: 2, unknown: 0 }).unwrap();
        s.set_shortcut(alice.id, &NewShortcutSpec { id: 2, kind: 3, slot: 0, unknown: 0 }).unwrap();
        assert_eq!(s.delete_macro_and_shortcuts(alice.id, 1000).unwrap(), (true, 1));
        assert!(s.fetch_macros(alice.id).is_empty());
        assert_eq!(s.shortcuts_for_character(alice.id).len(), 1);

        // BBS memos: owner isolation + cap 50.
        let m1 = s.create_bbs_memo(alice.id, "T1", "Body1", 100).unwrap().unwrap();
        assert!(s.get_bbs_memo(alice.id, m1).unwrap().is_some());
        assert!(s.get_bbs_memo(bob.id, m1).unwrap().is_none());
        assert!(!s.delete_bbs_memo(bob.id, m1).unwrap());
        assert!(s.delete_bbs_memo(alice.id, m1).unwrap());
        for i in 0..MAX_BBS_MEMOS_PER_CHAR {
            assert!(s.create_bbs_memo(alice.id, &format!("M{i}"), "B", 200).unwrap().is_some());
        }
        assert!(s.create_bbs_memo(alice.id, "Over", "B", 200).unwrap().is_none());


        // BBS mail: missing recipient, inbox cap 50, read flag, sender vs recipient delete ACL.
        assert_eq!(
            s.send_bbs_mail_atomic(alice.id, "AliceBbs", "GhostChar", "Hi", "B", 400),
            Err(BbsMailError::RecipientNotFound)
        );
        let (mail_id, rec_id, rec_name) = s
            .send_bbs_mail_atomic(alice.id, "AliceBbs", "BobBbs", "Meet", "At Giran", 400)
            .unwrap();
        assert_eq!((rec_id, rec_name.as_str()), (bob.id, "BobBbs"));
        assert!(!s.fetch_bbs_mail_inbox(bob.id).unwrap()[0].is_read);
        assert!(s.get_bbs_mail_and_mark_read(alice.id, mail_id).unwrap().is_some());
        assert!(!s.fetch_bbs_mail_inbox(bob.id).unwrap()[0].is_read, "sender view must not mark read");
        assert!(s.get_bbs_mail_and_mark_read(bob.id, mail_id).unwrap().unwrap().is_read);
        assert!(s.fetch_bbs_mail_inbox(bob.id).unwrap()[0].is_read);
        assert!(!s.delete_bbs_mail(alice.id, mail_id).unwrap(), "sender cannot delete recipient copy");
        assert!(s.delete_bbs_mail(bob.id, mail_id).unwrap());
        for i in 0..MAX_BBS_MAIL_INBOX {
            s.send_bbs_mail_atomic(alice.id, "AliceBbs", "BobBbs", &format!("S{i}"), "Body", 500).unwrap();
        }
        assert_eq!(
            s.send_bbs_mail_atomic(alice.id, "AliceBbs", "BobBbs", "Over", "Body", 500),
            Err(BbsMailError::InboxFull)
        );

        // Clan notice upsert.
        s.set_clan_notice(clan.id, "Raid 20:00", true, 300).unwrap();
        let cn = s.get_clan_notice(clan.id).unwrap().unwrap();
        assert_eq!((cn.notice.as_str(), cn.enabled), ("Raid 20:00", true));

        // Favorites cap 12 + upsert by bypass.
        assert_eq!(s.add_bbs_favorite(alice.id, "Home", "_bbshome").unwrap(), Some(0));
        assert_eq!(s.add_bbs_favorite(alice.id, "Home2", "_bbshome").unwrap(), Some(0));
        for i in 1..MAX_BBS_FAVORITES_PER_CHAR {
            assert!(s.add_bbs_favorite(alice.id, &format!("F{i}"), &format!("_bbsloc {i}")).unwrap().is_some());
        }
        assert_eq!(s.add_bbs_favorite(alice.id, "Over", "_bbsmemo").unwrap(), None);

        // Petitions: duplicate guard, cancel quota, daily cap 5, GM transitions.
        let day0 = 1_700_000_000_000i64;
        assert!(matches!(
            s.submit_petition_atomic(alice.id, "AliceBbs", 0, "bad kind", day0),
            Err(PetitionError::InvalidInput)
        ));
        let p1 = s.submit_petition_atomic(alice.id, "AliceBbs", 3, "Bug 1", day0).unwrap();
        assert_eq!(p1.remaining_today, 4);
        assert!(matches!(
            s.submit_petition_atomic(alice.id, "AliceBbs", 3, "Dup", day0),
            Err(PetitionError::AlreadyActive)
        ));
        assert_eq!(s.list_active_petitions(10).unwrap().len(), 1);
        assert_eq!(
            s.transition_petition_status(p1.petition_id, bob.id, "in_progress", day0 + 1).unwrap().0,
            alice.id
        );
        assert!(matches!(
            s.transition_petition_status(p1.petition_id, bob.id, "in_progress", day0 + 2),
            Err(PetitionError::InvalidTransition)
        ));
        assert_eq!(s.cancel_petition_atomic(alice.id, day0 + 3).unwrap(), (p1.petition_id, 4));
        assert!(matches!(
            s.cancel_petition_atomic(alice.id, day0 + 4),
            Err(PetitionError::NotFound)
        ));
        for idx in 2..=MAX_PETITIONS_PER_DAY {
            let p = s.submit_petition_atomic(alice.id, "AliceBbs", 1, &format!("P{idx}"), day0).unwrap();
            assert_eq!(p.remaining_today, MAX_PETITIONS_PER_DAY - idx);
            if idx < MAX_PETITIONS_PER_DAY {
                s.cancel_petition_atomic(alice.id, day0).unwrap();
            } else {
                s.transition_petition_status(p.petition_id, bob.id, "closed", day0).unwrap();
            }
        }
        assert!(matches!(
            s.submit_petition_atomic(alice.id, "AliceBbs", 1, "P6", day0),
            Err(PetitionError::DailyLimitReached)
        ));
        // Positive control: next UTC day resets quota.
        let p_next = s.submit_petition_atomic(alice.id, "AliceBbs", 1, "NextDay", day0 + REC_DAY_MS).unwrap();
        assert_eq!(p_next.remaining_today, 4);
    }

    #[test]
    fn macros_shortcuts_and_clan_state_roundtrip() {
        let dir = TempDirGuard::new("macros-shortcuts-clan");
        let (mut s, _) = WorldStore::open(&dir.db()).unwrap();
        s.ensure_account("alice", "pw").unwrap();
        s.ensure_account("bob", "pw").unwrap();
        let alice = s.create_character(spec("alice", "AliceChar")).unwrap();
        let bob = s.create_character(spec("bob", "BobChar")).unwrap();

        // Shortcut: insert, then upsert on PK(characterId, slot) replaces the slot.
        s.set_shortcut(
            alice.id,
            &NewShortcutSpec { id: 2, kind: 3, slot: 0, unknown: 1 },
        )
        .unwrap();
        s.set_shortcut(
            alice.id,
            &NewShortcutSpec { id: 5, kind: 3, slot: 3, unknown: 1 },
        )
        .unwrap();
        s.set_shortcut(
            alice.id,
            &NewShortcutSpec { id: 100, kind: 1, slot: 3, unknown: 0 },
        )
        .unwrap();
        assert_eq!(
            s.shortcuts_for_character(alice.id),
            vec![
                NewShortcutSpec { id: 2, kind: 3, slot: 0, unknown: 1 },
                NewShortcutSpec { id: 100, kind: 1, slot: 3, unknown: 0 },
            ]
        );
        assert!(s.delete_shortcut(alice.id, 0).unwrap());
        assert!(!s.delete_shortcut(alice.id, 0).unwrap());
        assert!(!s.delete_shortcut(bob.id, 3).unwrap());
        assert_eq!(s.shortcuts_for_character(alice.id).len(), 1);

        // Macro: insert, update in place, and roundtrip the command JSON.
        let commands = vec![
            MacroCommandRecord {
                entry: 1,
                cmd_type: 1,
                d1: 0,
                d2: 0,
                command: "/useskill Self Heal".to_string(),
            },
            MacroCommandRecord {
                entry: 2,
                cmd_type: 4,
                d1: 57,
                d2: 3,
                command: "/target BobChar".to_string(),
            },
        ];
        let macro_1000 = MacroRecord {
            id: 1000,
            icon: 3,
            name: "Heal".to_string(),
            descr: "Self heal".to_string(),
            acronym: "HL".to_string(),
            commands: commands.clone(),
        };
        s.set_macro(alice.id, &macro_1000).unwrap();
        s.set_macro(
            alice.id,
            &MacroRecord {
                icon: 4,
                name: "Heal2".to_string(),
                ..macro_1000.clone()
            },
        )
        .unwrap();
        s.set_shortcut(
            alice.id,
            &NewShortcutSpec { id: 1000, kind: 4, slot: 4, unknown: 0 },
        )
        .unwrap();
        s.set_shortcut(
            alice.id,
            &NewShortcutSpec { id: 1001, kind: 4, slot: 5, unknown: 0 },
        )
        .unwrap();
        let fetched = s.fetch_macros(alice.id);
        assert_eq!(fetched.len(), 1);
        assert_eq!(fetched[0].icon, 4);
        assert_eq!(fetched[0].name, "Heal2");
        assert_eq!(fetched[0].commands, commands);
        assert!(s.fetch_macros(bob.id).is_empty());

        // Macro delete also removes only kind=4 shortcuts matching the macro id.
        assert!(s.delete_macro(alice.id, 1000).unwrap());
        assert!(!s.delete_macro(alice.id, 1000).unwrap());
        assert_eq!(s.delete_macro_shortcuts(alice.id, 1000).unwrap(), 1);
        let remaining: Vec<i32> = s
            .shortcuts_for_character(alice.id)
            .into_iter()
            .map(|shortcut| shortcut.slot)
            .collect();
        assert_eq!(remaining, vec![3, 5]);

        // Malformed external commands JSON degrades to an empty command list.
        {
            let other = Connection::open(dir.db()).unwrap();
            other
                .execute(
                    "INSERT INTO macros(characterId, id, icon, name, descr, acronym, commands) VALUES (?1, 2000, 1, 'Bad', '', '', 'not-json')",
                    params![alice.id],
                )
                .unwrap();
        }
        let fetched = s.fetch_macros(alice.id);
        assert_eq!(fetched.len(), 1);
        assert_eq!(fetched[0].id, 2000);
        assert!(fetched[0].commands.is_empty());

        // Clan state: privileges/title updates, crest create/read/clear, member removal.
        let clan = s.create_clan("NativeClan", alice.id).unwrap();
        assert_eq!(s.character_by_id(alice.id).unwrap().clan_privileges, 2047);
        assert!(s.add_clan_member(bob.id, clan.id, 0).unwrap());
        assert!(s.set_character_title(bob.id, "Recruit").unwrap());
        assert!(!s.set_character_title(999_999, "Nobody").unwrap());
        assert!(s.set_character_clan_privileges(bob.id, 8).unwrap());
        assert_eq!(s.character_by_id(bob.id).unwrap().title, "Recruit");
        assert_eq!(s.character_by_id(bob.id).unwrap().clan_privileges, 8);

        assert!(s.fetch_clan_crest(12345).is_none());
        let crest_id = s
            .set_clan_crest(clan.id, b"DDS crest-bytes")
            .unwrap()
            .expect("crest id");
        assert!(
            (MIN_CLAN_CREST_ID..=MAX_CLAN_CREST_ID).contains(&crest_id),
            "crest id {crest_id:#x} must be in the C4 high random range"
        );
        assert_eq!(s.clan_by_id(clan.id).unwrap().crest_id, crest_id);
        let crest = s.fetch_clan_crest(crest_id).unwrap();
        assert_eq!(crest.clan_id, clan.id);
        assert_eq!(crest.kind, "pledge");
        assert_eq!(crest.data, b"DDS crest-bytes");
        assert!(s.set_clan_crest(clan.id, &[]).unwrap().is_none());
        assert_eq!(s.clan_by_id(clan.id).unwrap().crest_id, 0);
        assert!(s.set_clan_crest(999_999, b"x").is_err());

        assert!(s.remove_clan_member(bob.id, 123_456).unwrap());
        assert!(!s.remove_clan_member(bob.id, 123_456).unwrap());
        let after = s.character_by_id(bob.id).unwrap();
        assert_eq!(after.clan_id, 0);
        assert_eq!(after.clan_privileges, 0);
        assert_eq!(after.title, "");
        assert_eq!(after.clan_join_expiry_time, 123_456);
    }

    #[test]
    fn character_reads_include_passive_skills_only() {
        let dir = TempDirGuard::new("passive-skills");
        let (mut s, _) = WorldStore::open(&dir.db()).unwrap();
        s.ensure_account("alice", "pw").unwrap();
        let created = s.create_character(spec("alice", "Hero")).unwrap();
        assert!(created.passive_skills.is_empty());
        {
            let other = Connection::open(dir.db()).unwrap();
            other
                .execute(
                    "INSERT INTO skills(selfId, name, passive, level, characterId) \
                     VALUES (1322, 'Common Craft', 0, 1, ?1), (194, 'Lucky', 1, 1, ?1), \
                            (217, 'Sword Blunt Mastery', 1, 8, ?1)",
                    params![created.id],
                )
                .unwrap();
        }
        let expected = vec![(194u32, 1i32), (217, 8)];
        // Every character read path used by UserInfo/stat builders carries passives.
        assert_eq!(s.character_by_id(created.id).unwrap().passive_skills, expected);
        assert_eq!(s.character_by_name("Hero").unwrap().passive_skills, expected);
        let account_chars = s.characters_for_account("alice");
        assert_eq!(account_chars[0].passive_skills, expected);
        assert_eq!(s.search_characters("Her", 10)[0].passive_skills, expected);
        // Active skills stay out of passive_skills.
        assert!(!account_chars[0]
            .passive_skills
            .iter()
            .any(|&(self_id, _)| self_id == 1322));

        // Passive starter skills are exposed immediately from create_character.
        let mut sp = spec("alice", "Starter");
        sp.starter_skills = vec![
            NewSkillSpec {
                self_id: 217,
                name: "Sword Blunt Mastery".to_string(),
                passive: true,
                level: 8,
            },
            NewSkillSpec {
                self_id: 1322,
                name: "Common Craft".to_string(),
                passive: false,
                level: 1,
            },
        ];
        let starter = s.create_character(sp).unwrap();
        assert_eq!(starter.passive_skills, vec![(217, 8)]);
    }

    #[test]
    fn clan_crest_ids_use_c4_high_random_range_and_stay_unique() {
        let dir = TempDirGuard::new("crest-ids");
        let (mut s, _) = WorldStore::open(&dir.db()).unwrap();
        s.ensure_account("alice", "pw").unwrap();
        let leader = s.create_character(spec("alice", "CrestLead")).unwrap();
        let clan = s.create_clan("CrestClan", leader.id).unwrap();

        // Range mapping boundaries for the reference randomInt(0x10000000, 0x80000000) span.
        assert_eq!(clan_crest_id_from_seed(0), MIN_CLAN_CREST_ID);
        assert_eq!(
            clan_crest_id_from_seed(CLAN_CREST_ID_SPAN - 1),
            MAX_CLAN_CREST_ID
        );
        for seed in [0u64, 1, 12_345, CLAN_CREST_ID_SPAN, u64::MAX] {
            let id = clan_crest_id_from_seed(seed);
            assert!(
                (MIN_CLAN_CREST_ID..=MAX_CLAN_CREST_ID).contains(&id),
                "seed {seed} mapped to {id:#x}"
            );
        }

        // Uploads get distinct high ids instead of sequential table rowids.
        let first = s.set_clan_crest(clan.id, b"DDS one").unwrap().unwrap();
        let second = s.set_clan_crest(clan.id, b"DDS two").unwrap().unwrap();
        assert!(first >= MIN_CLAN_CREST_ID, "first id {first:#x}");
        assert!(second >= MIN_CLAN_CREST_ID, "second id {second:#x}");
        assert_ne!(first, second);
        assert_eq!(s.clan_by_id(clan.id).unwrap().crest_id, second);
        assert_eq!(s.fetch_clan_crest(first).unwrap().data, b"DDS one");
        assert_eq!(s.fetch_clan_crest(second).unwrap().data, b"DDS two");

        // After 32 seeded collisions the allocator falls back past the high max.
        let base_seed = 0x1234_5678_9abc_def0u64;
        let tx = s
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .unwrap();
        let mut seeded = Vec::new();
        for attempt in 0..CLAN_CREST_RETRY_LIMIT {
            let candidate = clan_crest_id_from_seed(
                base_seed.wrapping_add(attempt.wrapping_mul(0x9E37_79B9_7F4A_7C15)),
            );
            tx.execute(
                "INSERT INTO clan_crests (id, clanId, kind, data, createdAt) VALUES (?1, ?2, 'pledge', ?3, 0)",
                params![candidate, clan.id, b"seed".to_vec()],
            )
            .unwrap();
            seeded.push(candidate);
        }
        let fallback = allocate_clan_crest_id(&tx, base_seed).unwrap();
        assert!(!seeded.contains(&fallback));
        assert!((MIN_CLAN_CREST_ID..=MAX_CLAN_CREST_ID).contains(&fallback));
        let max_existing: i64 = tx
            .query_row(
                "SELECT MAX(id) FROM clan_crests WHERE id >= ?1",
                params![MIN_CLAN_CREST_ID],
                |row| row.get(0),
            )
            .unwrap();
        if max_existing < i64::from(MAX_CLAN_CREST_ID) {
            assert_eq!(i64::from(fallback), max_existing + 1);
        }
        tx.rollback().unwrap();
    }

    #[test]
    fn accounts_authenticate_create_and_reject() {
        let dir = TempDirGuard::new("auth");
        let (mut s, stats) = WorldStore::open(&dir.db()).unwrap();
        assert!(!stats.snapshot_loaded);
        assert_eq!(
            s.authenticate_account("Alice", "pw", false).unwrap(),
            AccountAuthOutcome::NotFound
        );
        assert_eq!(
            s.authenticate_account("Alice", "pw", true).unwrap(),
            AccountAuthOutcome::Authenticated("alice".to_string())
        );
        assert_eq!(
            s.authenticate_account("ALICE", "pw", false).unwrap(),
            AccountAuthOutcome::Authenticated("alice".to_string())
        );
        assert_eq!(
            s.authenticate_account("alice", "other", false).unwrap(),
            AccountAuthOutcome::WrongPassword
        );
        assert!(s.ensure_account("bob", "").is_ok());
        assert!(s.account_exists("BOB"));
        assert_eq!(s.account_count(), 2);
    }

    #[test]
    fn character_lifecycle_and_limits() {
        let dir = TempDirGuard::new("chars");
        let (mut s, _) = WorldStore::open(&dir.db()).unwrap();
        s.ensure_account("alice", "pw").unwrap();
        let created = s.create_character(spec("alice", "Hero")).unwrap();
        assert!(created.id >= 2_000_000);
        assert_eq!(created.items.len(), 2);
        assert_eq!(
            s.create_character(spec("alice", "hero")),
            Err(CreateCharError::NameAlreadyExists)
        );
        assert_eq!(
            s.create_character(spec("alice", "bad name!")),
            Err(CreateCharError::InvalidName)
        );
        let by_name = s.character_by_name("HERO").unwrap();
        assert_eq!(by_name.id, created.id);
        assert_eq!(by_name.items[0].self_id, 57);
        for i in 0..6 {
            s.create_character(spec("alice", &format!("Hero{i}")))
                .unwrap();
        }
        assert_eq!(
            s.create_character(spec("alice", "OneTooMany")),
            Err(CreateCharError::TooManyCharacters)
        );
        // Non-contiguous ids: delete slot 2, then slot 0, and check what remains.
        let items_before: i64 = Connection::open(dir.db())
            .unwrap()
            .query_row("SELECT COUNT(*) FROM items WHERE characterId = ?1", params![created.id], |r| r.get(0))
            .unwrap();
        assert_eq!(items_before, 2);
        let before: Vec<i64> = s.characters_for_account("alice").iter().map(|c| c.id).collect();
        assert!(s.delete_character("alice", 2).unwrap());
        let after: Vec<i64> = s.characters_for_account("alice").iter().map(|c| c.id).collect();
        assert_eq!(after.len(), before.len() - 1);
        assert!(!after.contains(&before[2]) && after.contains(&before[1]));
        assert!(s.delete_character("alice", 0).unwrap());
        assert!(s.character_by_id(created.id).is_none());
        // Deleting a character cascades to its items and skills.
        let leftover: i64 = Connection::open(dir.db())
            .unwrap()
            .query_row("SELECT COUNT(*) FROM items WHERE characterId = ?1", params![created.id], |r| r.get(0))
            .unwrap();
        assert_eq!(leftover, 0);
        assert!(!s.delete_character("alice", 99).unwrap());
        assert_eq!(s.characters_for_account("ALICE").len(), 5);
    }

    #[test]
    fn hot_updates_overlay_then_flush_and_survive_reopen() {
        let dir = TempDirGuard::new("hot");
        let id;
        {
            let (mut s, _) = WorldStore::open(&dir.db()).unwrap();
            s.ensure_account("alice", "pw").unwrap();
            let ch = s.create_character(spec("alice", "Hero")).unwrap();
            id = ch.id;
            s.record_location(id, 1, 2, 3, 4, false).unwrap();
            s.record_vitals(id, 10.0, 80.0, 5.0, 30.0, 32.0, false).unwrap();
            s.record_experience(id, 2, 500, 40, false).unwrap();
            s.record_item_amount(id, ch.items[0].id, 77, false).unwrap();
            // Pending values are visible before the flush.
            let view = s.character_by_id(id).unwrap();
            assert_eq!(
                (view.loc_x, view.loc_y, view.loc_z, view.head),
                (1, 2, 3, 4)
            );
            assert_eq!(view.items[0].amount, 77);
            assert_eq!(s.durable_hot_wal_seq(), 0);
            let seq = s.flush_hot_wal().unwrap();
            assert_eq!(seq, 1);
            // Positive control: unrelated character data is untouched.
            assert_eq!(s.character_by_id(id).unwrap().items[1].amount, 1);
            // Dropping without shutdown simulates a kill after the flush.
        }
        let (s, stats) = WorldStore::open(&dir.db()).unwrap();
        assert!(stats.snapshot_loaded);
        assert_eq!((stats.accounts, stats.characters), (1, 1));
        let ch = s.character_by_id(id).unwrap();
        assert_eq!((ch.loc_x, ch.loc_y, ch.loc_z, ch.head), (1, 2, 3, 4));
        assert_eq!((ch.level, ch.exp, ch.sp), (2, 500, 40));
        assert_eq!((ch.hp, ch.mp), (10.0, 5.0));
        assert_eq!(ch.items[0].amount, 77);
    }

    #[test]
    fn unflushed_hot_updates_are_lost_but_committed_rows_survive() {
        let dir = TempDirGuard::new("kill");
        let id;
        {
            let (mut s, _) = WorldStore::open(&dir.db()).unwrap();
            s.ensure_account("alice", "pw").unwrap();
            id = s.create_character(spec("alice", "Hero")).unwrap().id;
            s.record_location(id, 9, 9, 9, 9, false).unwrap();
        }
        let (s, _) = WorldStore::open(&dir.db()).unwrap();
        let ch = s.character_by_id(id).unwrap();
        // The unflushed location is lost; the committed creation row survives intact.
        assert_eq!((ch.loc_x, ch.loc_y, ch.loc_z), (-71338, 258271, -3104));
        assert_eq!(ch.items.len(), 2);
        assert_eq!(ch.name, "Hero");
    }

    #[test]
    fn external_row_update_is_visible_on_next_load() {
        let dir = TempDirGuard::new("external");
        let (mut s, _) = WorldStore::open(&dir.db()).unwrap();
        s.ensure_account("alice", "pw").unwrap();
        let a = s.create_character(spec("alice", "Hero")).unwrap();
        let b = s.create_character(spec("alice", "Other")).unwrap();
        {
            let other = Connection::open(dir.db()).unwrap();
            other
                .execute(
                    "UPDATE characters SET locX = 123, level = 9 WHERE id = ?1",
                    params![a.id],
                )
                .unwrap();
            other
                .execute(
                    "INSERT INTO items(selfId, name, amount, characterId) VALUES (1060, 'Lesser Healing Potion', 5, ?1)",
                    params![a.id],
                )
                .unwrap();
        }
        let a2 = s.character_by_id(a.id).unwrap();
        assert_eq!((a2.loc_x, a2.level, a2.items.len()), (123, 9, 3));
        let b2 = s.character_by_id(b.id).unwrap();
        assert_eq!((b2.loc_x, b2.level, b2.items.len()), (-71338, 1, 2));
    }

    #[test]
    fn opens_database_with_js_schema_and_rejects_missing_records() {
        let dir = TempDirGuard::new("js-schema");
        {
            let conn = Connection::open(dir.db()).unwrap();
            conn.execute_batch(BASE_SCHEMA_SQL).unwrap();
            conn.execute(
                "INSERT INTO accounts(username, password) VALUES ('Headless_1', 'pw')",
                [],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO characters(username, name, race, classId, maxHp, maxMp, sex, face, hair, hairColor, locX, locY, locZ) \
                 VALUES ('Headless_1', 'WireHuman1', 0, 0, 100, 50, 0, 0, 0, 0, 10, 20, 30)",
                [],
            )
            .unwrap();
        }
        let (mut s, stats) = WorldStore::open(&dir.db()).unwrap();
        assert!(stats.snapshot_loaded);
        let chars = s.characters_for_account("headless_1");
        assert_eq!(chars.len(), 1);
        assert_eq!(chars[0].username, "Headless_1");
        assert_eq!(
            (chars[0].loc_x, chars[0].loc_y, chars[0].loc_z),
            (10, 20, 30)
        );
        assert_eq!(chars[0].id, 2_000_000);
        assert_eq!(
            s.authenticate_account("HEADLESS_1", "pw", false).unwrap(),
            AccountAuthOutcome::Authenticated("Headless_1".to_string())
        );
        assert_eq!(
            s.record_location(424242, 1, 2, 3, 4, false)
                .unwrap_err()
                .kind(),
            io::ErrorKind::NotFound
        );
        assert_eq!(
            s.record_item_amount(chars[0].id, 424242, 1, false)
                .unwrap_err()
                .kind(),
            io::ErrorKind::NotFound
        );
    }

    #[test]
    fn newbie_flag_follows_policy_and_account_character_count() {
        let dir = TempDirGuard::new("newbie");
        let (mut s, _) = WorldStore::open(&dir.db()).unwrap();
        s.ensure_account("Alice", "pw").unwrap();
        let first = s.create_character(spec("ALICE", "First")).unwrap();
        let second = s.create_character(spec("alice", "Second")).unwrap();
        let conn = Connection::open(dir.db()).unwrap();
        let flag = |id: i64| -> i64 {
            conn.query_row("SELECT newbie FROM characters WHERE id = ?1", params![id], |r| r.get(0))
                .unwrap()
        };
        assert_eq!((flag(first.id), flag(second.id)), (1, 0));
        assert_eq!(first.username, "alice");
        s.set_newbie_policy(NewbiePolicy::Always);
        let third = s.create_character(spec("alice", "Third")).unwrap();
        assert_eq!(flag(third.id), 1);
    }

    #[test]
    fn castle_finance_and_tax_income_roundtrip_and_preserve_siege_state() {
        let dir = TempDirGuard::new("castle-finance");
        let (mut s, _) = WorldStore::open(&dir.db()).unwrap();
        // Seed a JS-shaped full siege state; native tax updates must preserve
        // owner/schedule/other residence fields while updating tax and treasury.
        {
            let conn = Connection::open(dir.db()).unwrap();
            conn.execute(
                "INSERT INTO castle_sieges(castleId, state) VALUES (1, ?1)",
                params![
                    r#"{"owner":10,"startsAt":123,"residence":{"tax":5,"treasury":10,"manor":{"seed":1}}}"#
                ],
            )
            .unwrap();
        }
        assert_eq!(
            s.load_castle_finance().unwrap(),
            vec![CastleFinanceRow { castle_id: 1, tax_percent: 5, treasury: 10 }]
        );
        s.ensure_account("headless_1", "pw").unwrap();
        let ch = s.create_character(spec("headless_1", "TaxHero")).unwrap();
        let buy_one = |self_id: u32| AddItemSpec {
            self_id,
            name: "Item".to_string(),
            amount: 1,
            enchant: 0,
            slot: 0,
            stackable: true,
        };
        s.purchase_from_npc_with_castle_finance(
            ch.id,
            5,
            &[buy_one(1060)],
            &[
                CastleFinanceUpdate { castle_id: 1, tax_percent: 15, treasury: 20 },
                CastleFinanceUpdate { castle_id: 5, tax_percent: 5, treasury: 7 },
            ],
            &[
                CastleTaxIncomeEntry { castle_id: 1, amount: 15, minute: 100 },
                CastleTaxIncomeEntry { castle_id: 5, amount: 1, minute: 100 },
            ],
        )
        .unwrap();
        let after = s.character_by_id(ch.id).unwrap();
        assert_eq!(
            after.items.iter().filter(|it| it.self_id == 57).map(|it| it.amount).sum::<i64>(),
            5
        );
        assert!(after.items.iter().any(|it| it.self_id == 1060));
        assert_eq!(
            s.load_castle_finance().unwrap(),
            vec![
                CastleFinanceRow { castle_id: 1, tax_percent: 15, treasury: 20 },
                CastleFinanceRow { castle_id: 5, tax_percent: 5, treasury: 7 },
            ]
        );
        let income = s.castle_tax_income_24h(100 * 60_000 + 30_000).unwrap();
        assert_eq!(income.get(&1), Some(&15));
        assert_eq!(income.get(&5), Some(&1));
        // A later minute bucket prunes old buckets outside the 24h window.
        s.purchase_from_npc_with_castle_finance(
            ch.id,
            5,
            &[buy_one(1061)],
            &[CastleFinanceUpdate { castle_id: 1, tax_percent: 15, treasury: 25 }],
            &[CastleTaxIncomeEntry { castle_id: 1, amount: 5, minute: 1_540 }],
        )
        .unwrap();
        assert_eq!(
            s.castle_tax_income_24h(1_540 * 60_000).unwrap().get(&1),
            Some(&5)
        );
        assert!(!s.castle_tax_income_24h(1_540 * 60_000).unwrap().contains_key(&5));
        drop(s);
        let (reopened, _) = WorldStore::open(&dir.db()).unwrap();
        assert_eq!(
            reopened.load_castle_finance().unwrap(),
            vec![
                CastleFinanceRow { castle_id: 1, tax_percent: 15, treasury: 25 },
                CastleFinanceRow { castle_id: 5, tax_percent: 5, treasury: 7 },
            ]
        );
        let conn = Connection::open(dir.db()).unwrap();
        let raw: String = conn
            .query_row("SELECT state FROM castle_sieges WHERE castleId = 1", [], |r| r.get(0))
            .unwrap();
        let state: serde_json::Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(state["owner"], 10);
        assert_eq!(state["startsAt"], 123);
        assert_eq!(state["residence"]["manor"]["seed"], 1);
        assert_eq!(state["residence"]["tax"], 15);
        assert_eq!(state["residence"]["treasury"], 25);
    }

    #[test]
    fn delete_is_refused_while_trade_meeting_rows_exist() {
        let dir = TempDirGuard::new("trade-guard");
        let (mut s, _) = WorldStore::open(&dir.db()).unwrap();
        s.ensure_account("alice", "pw").unwrap();
        let ch = s.create_character(spec("alice", "Hero")).unwrap();
        {
            let other = Connection::open(dir.db()).unwrap();
            other
                .execute_batch(
                    "CREATE TABLE board_trade_participants (characterId INTEGER PRIMARY KEY, meetingId INTEGER)",
                )
                .unwrap();
            other
                .execute(
                    "INSERT INTO board_trade_participants(characterId) VALUES (?1)",
                    params![ch.id],
                )
                .unwrap();
        }
        assert_eq!(
            s.delete_character("alice", 0).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
        assert!(s.character_by_id(ch.id).is_some());
        Connection::open(dir.db())
            .unwrap()
            .execute("DELETE FROM board_trade_participants", [])
            .unwrap();
        assert!(s.delete_character("alice", 0).unwrap());
        assert!(s.character_by_id(ch.id).is_none());
    }

    #[test]
    fn world_data_computes_max_cp_and_initializes_null_or_zero_cp() {
        let dir = TempDirGuard::new("cp-vitals");
        let world_data = Arc::new(LoadedWorldData::minimal_builtin());
        let (_, _, expected_max_cp) = world_data.vitals_for(0, 1);
        assert!(expected_max_cp > 0.0);

        let (mut s, _) = WorldStore::open(&dir.db()).unwrap();
        s.set_world_data(world_data);
        s.ensure_account("alice", "pw").unwrap();

        let mut sp = spec("alice", "NullCpHero");
        sp.cp = 0.0;
        sp.max_cp = 0.0;
        let created = s.create_character(sp).unwrap();

        // NULL stored cp initializes to class max_cp on read.
        let loaded = s.character_by_id(created.id).unwrap();
        assert!((loaded.max_cp - expected_max_cp).abs() < 1e-6);
        assert!((loaded.cp - expected_max_cp).abs() < 1e-6);

        // Positive stored cp is preserved (clamped to max_cp).
        Connection::open(dir.db())
            .unwrap()
            .execute("UPDATE characters SET cp = 12.5 WHERE id = ?1", params![created.id])
            .unwrap();
        let partial = s.character_by_id(created.id).unwrap();
        assert!((partial.max_cp - expected_max_cp).abs() < 1e-6);
        assert!((partial.cp - 12.5).abs() < 1e-6);
    }

    #[test]
    fn open_migrates_skill_cooldowns_column_and_roundtrips_js_json() {
        let dir = TempDirGuard::new("skill-cooldowns");
        let (mut s, _) = WorldStore::open(&dir.db()).unwrap();
        s.ensure_account("alice", "pw").unwrap();
        let hero = s.create_character(spec("alice", "CooldownHero")).unwrap();

        // Simulate a save created by an older native build without the column.
        Connection::open(dir.db())
            .unwrap()
            .execute("ALTER TABLE characters DROP COLUMN skillCooldowns", [])
            .expect("drop column to simulate pre-migration DB");
        drop(s);

        // Re-opening migrates the existing save in place.
        let (mut s, _) = WorldStore::open(&dir.db()).unwrap();
        assert_eq!(
            s.fetch_character_skill_cooldowns(hero.id),
            "[]",
            "migrated column gets the JS default empty array"
        );

        let saved = r#"[{"id":1216,"until":1797405000000,"level":1,"duration":10000}]"#;
        s.save_character_skill_cooldowns(hero.id, saved).unwrap();
        assert_eq!(s.fetch_character_skill_cooldowns(hero.id), saved);
        assert_eq!(s.fetch_character_skill_cooldowns(999_999), "");

        // The value survives a reopen (existing JS databases keep their column).
        drop(s);
        let (s, _) = WorldStore::open(&dir.db()).unwrap();
        assert_eq!(s.fetch_character_skill_cooldowns(hero.id), saved);
    }

    #[test]
    fn record_vitals_persists_cp_and_explicit_zero_restores_exactly() {
        let dir = TempDirGuard::new("cp-persist");
        let world_data = Arc::new(LoadedWorldData::minimal_builtin());
        let (_, _, max_cp) = world_data.vitals_for(0, 1);
        let (mut s, _) = WorldStore::open(&dir.db()).unwrap();
        s.set_world_data(world_data);
        s.ensure_account("alice", "pw").unwrap();
        let mut sp = spec("alice", "CpHero");
        sp.cp = 0.0;
        sp.max_cp = 0.0;
        let created = s.create_character(sp).unwrap();

        // NULL stored cp initializes to the class base max.
        assert!((s.character_by_id(created.id).unwrap().cp - max_cp).abs() < 1e-6);

        // An explicit stored zero is restored exactly (JS CharacterStatus restores 0).
        Connection::open(dir.db())
            .unwrap()
            .execute("UPDATE characters SET cp = 0 WHERE id = ?1", params![created.id])
            .unwrap();
        assert_eq!(s.character_by_id(created.id).unwrap().cp, 0.0);

        // record_vitals carries cp through the pending overlay and the flush.
        s.record_vitals(created.id, 40.0, 80.0, 20.0, 30.0, 0.0, false)
            .unwrap();
        let pending = s.character_by_id(created.id).unwrap();
        assert_eq!(pending.cp, 0.0);
        assert_eq!(pending.hp, 40.0);
        s.flush_hot_wal().unwrap();
        let persisted = s.character_by_id(created.id).unwrap();
        assert_eq!(persisted.cp, 0.0);
        assert_eq!(persisted.hp, 40.0);
        assert_eq!(persisted.mp, 20.0);

        s.record_vitals(created.id, 55.0, 80.0, 25.0, 30.0, 12.5, true)
            .unwrap();
        let loaded = s.character_by_id(created.id).unwrap();
        assert!((loaded.cp - 12.5).abs() < 1e-9);
        assert!((loaded.hp - 55.0).abs() < 1e-9);
        assert!((loaded.mp - 25.0).abs() < 1e-9);
    }

    #[test]
    fn item_ops_add_consume_equip_enchant_owner_and_pending_overlay() {
        let dir = TempDirGuard::new("item-ops");
        let (mut s, _) = WorldStore::open(&dir.db()).unwrap();
        s.ensure_account("alice", "pw").unwrap();
        let hero = s.create_character(spec("alice", "Hero")).unwrap();
        let peer = s.create_character(spec("alice", "Peer")).unwrap();

        // 1. Add stackable item (creates new row, then merges onto existing row).
        let added1 = s
            .add_item(
                hero.id,
                AddItemSpec {
                    self_id: 1060,
                    name: "Lesser Healing Potion".to_string(),
                    amount: 5,
                    enchant: 4, // ignored for stackable
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();
        assert_eq!(added1.len(), 1);
        assert_eq!(added1[0].amount, 5);
        assert_eq!(added1[0].enchant, 0);

        let added2 = s
            .add_item(
                hero.id,
                AddItemSpec {
                    self_id: 1060,
                    name: "Lesser Healing Potion".to_string(),
                    amount: 3,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();
        assert_eq!(added2.len(), 1);
        assert_eq!(added2[0].id, added1[0].id);
        assert_eq!(added2[0].amount, 8);

        // Non-stackable adds one row per copy and preserves enchant.
        let swords = s
            .add_item(
                hero.id,
                AddItemSpec {
                    self_id: 2369,
                    name: "Squire's Sword".to_string(),
                    amount: 2,
                    enchant: 3,
                    slot: 7,
                    stackable: false,
                },
            )
            .unwrap();
        assert_eq!(swords.len(), 2);
        assert_ne!(swords[0].id, swords[1].id);
        assert_eq!((swords[0].amount, swords[0].enchant), (1, 3));
        assert_eq!((swords[1].amount, swords[1].enchant), (1, 3));

        // 2. Pending overlay consistency: record_item_amount(50) then consume(20) -> 30,
        // and subsequent flush_hot_wal must not overwrite with stale 50.
        let potion_id = added1[0].id;
        s.record_item_amount(hero.id, potion_id, 50, false).unwrap();
        assert_eq!(
            s.character_by_id(hero.id)
                .unwrap()
                .items
                .iter()
                .find(|i| i.id == potion_id)
                .unwrap()
                .amount,
            50
        );
        let consumed = s.consume_item(hero.id, potion_id, 20, true).unwrap();
        assert!(matches!(
            consumed,
            ConsumeItemOutcome::Updated(ref rec) if rec.id == potion_id && rec.amount == 30
        ));
        s.flush_hot_wal().unwrap();
        assert_eq!(
            s.character_by_id(hero.id)
                .unwrap()
                .items
                .iter()
                .find(|i| i.id == potion_id)
                .unwrap()
                .amount,
            30
        );

        // Negative controls for add_item / consume_item.
        assert_eq!(
            s.consume_item(hero.id, potion_id, 31, true)
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidInput
        );
        assert_eq!(
            s.consume_item(hero.id, swords[0].id, 2, false)
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidInput
        );
        assert_eq!(
            s.add_item(
                hero.id,
                AddItemSpec {
                    self_id: 1060,
                    name: "Lesser Healing Potion".to_string(),
                    amount: i64::from(i32::MAX),
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap_err()
            .kind(),
            io::ErrorKind::InvalidInput
        );
        assert_eq!(
            s.add_item(
                999_999,
                AddItemSpec {
                    self_id: 1060,
                    name: "Lesser Healing Potion".to_string(),
                    amount: 1,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap_err()
            .kind(),
            io::ErrorKind::NotFound
        );

        // 3. Equip/unequip and enchant.
        let starter_dagger = hero.items.iter().find(|i| i.self_id == 10).unwrap().id;
        let eq = s
            .set_item_equip_state(hero.id, swords[0].id, true, 7)
            .unwrap();
        assert!(eq.equipped && eq.slot == 7);
        s.apply_equip_changes(
            hero.id,
            &[
                EquipStateChange {
                    item_id: starter_dagger,
                    equipped: false,
                    slot: 0,
                },
                EquipStateChange {
                    item_id: swords[0].id,
                    equipped: false,
                    slot: 0,
                },
            ],
        )
        .unwrap();
        let ench = s.set_item_enchant(hero.id, swords[0].id, 7).unwrap();
        assert_eq!(ench.enchant, 7);
        assert_eq!(
            s.set_item_enchant(hero.id, swords[0].id, -1)
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidInput
        );

        // Consuming an equipped item removes the row and reports was_equipped.
        let eq2 = s
            .set_item_equip_state(hero.id, swords[1].id, true, 7)
            .unwrap();
        assert!(eq2.equipped);
        let del_eq = s.consume_item(hero.id, swords[1].id, 1, false).unwrap();
        assert_eq!(
            del_eq,
            ConsumeItemOutcome::Deleted {
                id: swords[1].id,
                self_id: 2369,
                was_equipped: true,
                slot: 7,
            }
        );

        // 4. change_item_owner: stackable split + merge, non-stackable row move, and negative guards.
        let stack_xfer = s
            .change_item_owner(
                hero.id,
                potion_id,
                ItemOwnerTarget::CharacterBag(peer.id),
                12,
                true,
            )
            .unwrap();
        match stack_xfer {
            ChangeOwnerOutcome::TransferredStack {
                source_remaining,
                dest_item,
            } => {
                assert_eq!(source_remaining.unwrap().amount, 18);
                assert_eq!(dest_item.amount, 12);
            }
            other => panic!("unexpected outcome: {other:?}"),
        }

        let moved = s
            .change_item_owner(
                hero.id,
                swords[0].id,
                ItemOwnerTarget::CharacterBag(peer.id),
                1,
                false,
            )
            .unwrap();
        assert!(matches!(
            moved,
            ChangeOwnerOutcome::MovedRow(ref r) if r.id == swords[0].id && r.enchant == 7 && !r.equipped
        ));
        assert!(s
            .character_by_id(hero.id)
            .unwrap()
            .items
            .iter()
            .all(|i| i.id != swords[0].id));
        assert!(s
            .character_by_id(peer.id)
            .unwrap()
            .items
            .iter()
            .any(|i| i.id == swords[0].id && i.enchant == 7));

        // Negative control: transferring to non-existent character rolls back atomically.
        assert_eq!(
            s.change_item_owner(
                hero.id,
                potion_id,
                ItemOwnerTarget::CharacterBag(999_999),
                5,
                true,
            )
            .unwrap_err()
            .kind(),
            io::ErrorKind::NotFound
        );
        assert_eq!(
            s.character_by_id(hero.id)
                .unwrap()
                .items
                .iter()
                .find(|i| i.id == potion_id)
                .unwrap()
                .amount,
            18
        );

        // Negative control: equipped item cannot be transferred; missing account/character fails cleanly.
        let peer_dagger = peer.items.iter().find(|i| i.self_id == 10).unwrap().id;
        assert_eq!(
            s.change_item_owner(
                peer.id,
                peer_dagger,
                ItemOwnerTarget::CharacterBag(hero.id),
                1,
                false,
            )
            .unwrap_err()
            .kind(),
            io::ErrorKind::InvalidInput
        );
        assert_eq!(
            s.change_item_owner(
                hero.id,
                potion_id,
                ItemOwnerTarget::AccountWarehouse("no_such_account".to_string()),
                1,
                true,
            )
            .unwrap_err()
            .kind(),
            io::ErrorKind::NotFound
        );
        // Positive control: AccountWarehouse + CharacterWarehouse move & merge cleanly.
        let wh_stack = s
            .change_item_owner(
                hero.id,
                potion_id,
                ItemOwnerTarget::AccountWarehouse("ALICE".to_string()),
                3,
                true,
            )
            .unwrap();
        assert!(matches!(
            wh_stack,
            ChangeOwnerOutcome::TransferredStack {
                source_remaining: Some(ref rem),
                dest_item: ref dst,
            } if rem.amount == 15 && dst.amount == 3
        ));
        let wh_merge = s
            .change_item_owner(
                hero.id,
                potion_id,
                ItemOwnerTarget::AccountWarehouse("alice".to_string()),
                2,
                true,
            )
            .unwrap();
        assert!(matches!(
            wh_merge,
            ChangeOwnerOutcome::TransferredStack {
                source_remaining: Some(ref rem),
                dest_item: ref dst,
            } if rem.amount == 13 && dst.amount == 5
        ));
        let bot_sword = s
            .add_item(
                hero.id,
                AddItemSpec {
                    self_id: 2369,
                    name: "Squire's Sword".to_string(),
                    amount: 1,
                    enchant: 4,
                    slot: 7,
                    stackable: false,
                },
            )
            .unwrap()
            .pop()
            .unwrap();
        let moved_bot_wh = s
            .change_item_owner(
                hero.id,
                bot_sword.id,
                ItemOwnerTarget::CharacterWarehouse(peer.id),
                1,
                false,
            )
            .unwrap();
        assert!(matches!(
            moved_bot_wh,
            ChangeOwnerOutcome::MovedRow(ref r) if r.self_id == 2369 && r.enchant == 4
        ));

        // 5. Concurrent second connection transaction check: external connection observes committed state.
        let (mut s2, _) = WorldStore::open(&dir.db()).unwrap();
        let added_s2 = s2
            .add_item(
                peer.id,
                AddItemSpec {
                    self_id: 1060,
                    name: "Lesser Healing Potion".to_string(),
                    amount: 4,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();
        assert_eq!(added_s2[0].amount, 16);
        assert_eq!(
            s.character_by_id(peer.id)
                .unwrap()
                .items
                .iter()
                .find(|i| i.self_id == 1060)
                .unwrap()
                .amount,
            16
        );
    }

    #[test]
    fn enchant_inventory_item_persists_success_and_break_atomically() {
        let dir = TempDirGuard::new("enchant_persist");
        let (mut s, _) = WorldStore::open(&dir.db()).unwrap();
        s.ensure_account("headless_1", "pw").unwrap();
        let hero = s
            .create_character(NewCharacterSpec {
                username: "headless_1".to_string(),
                name: "EnchDb".to_string(),
                class_id: 0,
                race: 0,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 20,
                hp: 200.0,
                max_hp: 200.0,
                mp: 100.0,
                max_mp: 100.0,
                cp: 50.0,
                max_cp: 50.0,
                loc_x: 0,
                loc_y: 0,
                loc_z: 0,
                starter_items: Vec::new(),
                starter_skills: Vec::new(),
                starter_shortcuts: Vec::new(),
            })
            .unwrap();
        let sword = s
            .add_item(
                hero.id,
                AddItemSpec {
                    self_id: 129,
                    name: "Sword of Revolution".to_string(),
                    amount: 1,
                    enchant: 0,
                    slot: 7,
                    stackable: false,
                },
            )
            .unwrap()
            .pop()
            .unwrap();
        let scroll = s
            .add_item(
                hero.id,
                AddItemSpec {
                    self_id: 955,
                    name: "Scroll: Enchant Weapon (Grade D)".to_string(),
                    amount: 2,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap()
            .pop()
            .unwrap();

        let ok = s
            .enchant_inventory_item(
                hero.id,
                scroll.id,
                955,
                sword.id,
                129,
                0,
                EnchantPersistAction::SetEnchant(1),
            )
            .unwrap();
        assert_eq!(ok.target_enchant, Some(1));
        assert!(matches!(ok.scroll, ConsumeItemOutcome::Updated(ref r) if r.amount == 1));

        // Mismatched expected enchant must fail without consuming the remaining scroll.
        assert!(s
            .enchant_inventory_item(
                hero.id,
                scroll.id,
                955,
                sword.id,
                129,
                0,
                EnchantPersistAction::SetEnchant(2),
            )
            .is_err());
        assert_eq!(
            s.character_by_id(hero.id)
                .unwrap()
                .items
                .iter()
                .find(|i| i.id == scroll.id)
                .unwrap()
                .amount,
            1
        );

        let brk = s
            .enchant_inventory_item(
                hero.id,
                scroll.id,
                955,
                sword.id,
                129,
                1,
                EnchantPersistAction::BreakToCrystals {
                    crystal_self_id: 1458,
                    crystal_name: "Crystal: D-Grade".to_string(),
                    crystal_amount: 50,
                },
            )
            .unwrap();
        assert!(matches!(brk.scroll, ConsumeItemOutcome::Deleted { .. }));
        assert_eq!(brk.crystals.as_ref().unwrap().amount, 50);
        let after = s.character_by_id(hero.id).unwrap();
        assert!(after.items.iter().all(|i| i.id != sword.id && i.id != scroll.id));
        assert_eq!(
            after.items.iter().find(|i| i.self_id == 1458).unwrap().amount,
            50
        );
    }

    #[test]
    fn recipes_and_craft_items_persist_atomically() {
        let dir = TempDirGuard::new("craft_persist");
        let (mut s, _) = WorldStore::open(&dir.db()).unwrap();
        s.ensure_account("headless_2", "pw").unwrap();
        let dwarf = s
            .create_character(NewCharacterSpec {
                username: "headless_2".to_string(),
                name: "CraftDb".to_string(),
                class_id: 53,
                race: 4,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 10,
                hp: 200.0,
                max_hp: 200.0,
                mp: 106.0,
                max_mp: 106.0,
                cp: 50.0,
                max_cp: 50.0,
                loc_x: 0,
                loc_y: 0,
                loc_z: 0,
                starter_items: Vec::new(),
                starter_skills: Vec::new(),
                starter_shortcuts: Vec::new(),
            })
            .unwrap();
        let rec_item = s
            .add_item(
                dwarf.id,
                AddItemSpec {
                    self_id: 1666,
                    name: "Recipe: Wooden Arrow".to_string(),
                    amount: 1,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap()
            .pop()
            .unwrap();
        let stem = s
            .add_item(
                dwarf.id,
                AddItemSpec {
                    self_id: 1864,
                    name: "Stem".to_string(),
                    amount: 4,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap()
            .pop()
            .unwrap();
        let ore = s
            .add_item(
                dwarf.id,
                AddItemSpec {
                    self_id: 1869,
                    name: "Iron Ore".to_string(),
                    amount: 2,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap()
            .pop()
            .unwrap();

        let consumed = s
            .register_recipe_from_item(dwarf.id, rec_item.id, 1, "dwarven")
            .unwrap();
        assert!(matches!(consumed, ConsumeItemOutcome::Deleted { .. }));
        assert_eq!(
            s.fetch_character_recipes(dwarf.id),
            vec![(1, "dwarven".to_string())]
        );

        let arrow_spec = AddItemSpec {
            self_id: 17,
            name: "Wooden Arrow".to_string(),
            amount: 500,
            enchant: 0,
            slot: 0,
            stackable: true,
        };
        s.craft_items(
            dwarf.id,
            &[(stem.id, 1864, 4), (ore.id, 1869, 2)],
            Some(&arrow_spec),
            76.0,
            100,
        )
        .unwrap();

        let ch = s.character_by_id(dwarf.id).unwrap();
        assert_eq!(ch.mp, 76.0);
        assert!(ch.items.iter().all(|i| i.self_id != 1864 && i.self_id != 1869));
        assert_eq!(
            ch.items.iter().find(|i| i.self_id == 17).unwrap().amount,
            500
        );

        // Negative control: insufficient material leaves inventory & MP unchanged.
        assert!(s
            .craft_items(
                dwarf.id,
                &[(stem.id, 1864, 4)],
                Some(&arrow_spec),
                46.0,
                100,
            )
            .is_err());
        assert_eq!(s.character_by_id(dwarf.id).unwrap().mp, 76.0);
    }

    #[test]
    fn account_warehouse_deposit_and_withdraw_enforce_fees_merges_and_limits() {
        let dir = TempDirGuard::new("warehouse_batch");
        let world_data = Arc::new(LoadedWorldData::minimal_builtin());
        let (mut s, _) = WorldStore::open(&dir.db()).unwrap();
        s.set_world_data(Arc::clone(&world_data));
        s.ensure_account("headless_1", "pw").unwrap();
        let hero = s
            .create_character(NewCharacterSpec {
                username: "headless_1".to_string(),
                name: "WhHero".to_string(),
                class_id: 0,
                race: 0,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 5,
                hp: 100.0,
                max_hp: 100.0,
                mp: 50.0,
                max_mp: 50.0,
                cp: 32.0,
                max_cp: 32.0,
                loc_x: 0,
                loc_y: 0,
                loc_z: 0,
                starter_items: vec![
                    NewItemSpec {
                        self_id: 57,
                        name: "Adena".to_string(),
                        amount: 100,
                        equipped: false,
                        slot: 0,
                        class1: 4,
                        class2: 4,
                    },
                    NewItemSpec {
                        self_id: 1060,
                        name: "Lesser Healing Potion".to_string(),
                        amount: 10,
                        equipped: false,
                        slot: 0,
                        class1: 4,
                        class2: 5,
                    },
                ],
                starter_skills: vec![],
                starter_shortcuts: vec![],
            })
            .unwrap();
        let sword = s
            .add_item(
                hero.id,
                AddItemSpec {
                    self_id: 2369,
                    name: "Squire's Sword".to_string(),
                    amount: 1,
                    enchant: 5,
                    slot: 7,
                    stackable: false,
                },
            )
            .unwrap()
            .pop()
            .unwrap();
        let adena_id = hero.items.iter().find(|i| i.self_id == 57).unwrap().id;
        let potion_id = hero.items.iter().find(|i| i.self_id == 1060).unwrap().id;

        // Pending WAL item overlay must be flushed before deposit check.
        s.record_item_amount(hero.id, potion_id, 12, false).unwrap();

        // Negative control: depositing 80 of 100 Adena leaves 20 < 30 fee -> NotEnoughAdena, no mutation.
        assert_eq!(
            s.warehouse_deposit_batch(
                hero.id,
                "headless_1",
                &[WarehouseLineSpec {
                    item_id: adena_id,
                    self_id: 57,
                    amount: 80,
                    stackable: true,
                }],
                crate::warehouse_limits::personal_warehouse_capacity(0, 0),
                WAREHOUSE_DEPOSIT_FEE_PER_SLOT,
            )
            .unwrap_err(),
            WarehouseError::NotEnoughAdena
        );
        assert_eq!(
            s.character_by_id(hero.id)
                .unwrap()
                .items
                .iter()
                .find(|i| i.id == adena_id)
                .unwrap()
                .amount,
            100
        );

        // Positive deposit: 2 lines (4 potions + +5 sword) -> fee 60 Adena deducted (100 -> 40).
        let wh1 = s
            .warehouse_deposit_batch(
                hero.id,
                "headless_1",
                &[
                    WarehouseLineSpec {
                        item_id: potion_id,
                        self_id: 1060,
                        amount: 4,
                        stackable: true,
                    },
                    WarehouseLineSpec {
                        item_id: sword.id,
                        self_id: 2369,
                        amount: 1,
                        stackable: false,
                    },
                ],
                crate::warehouse_limits::personal_warehouse_capacity(0, 0),
                WAREHOUSE_DEPOSIT_FEE_PER_SLOT,
            )
            .unwrap();
        assert_eq!(wh1.len(), 2);
        assert_eq!(wh1[0].amount, 4);
        assert_eq!(wh1[1].enchant, 5);
        let after_dep = s.character_by_id(hero.id).unwrap();
        assert_eq!(
            after_dep.items.iter().find(|i| i.id == adena_id).unwrap().amount,
            40
        );
        assert_eq!(
            after_dep.items.iter().find(|i| i.id == potion_id).unwrap().amount,
            8
        );
        assert!(after_dep.items.iter().all(|i| i.id != sword.id));

        // Negative control: warehouse capacity limit (2 slots already used, cap=2, adding new selfId fails).
        assert_eq!(
            s.warehouse_deposit_batch(
                hero.id,
                "headless_1",
                &[WarehouseLineSpec {
                    item_id: adena_id,
                    self_id: 57,
                    amount: 10,
                    stackable: true,
                }],
                2,
                WAREHOUSE_DEPOSIT_FEE_PER_SLOT,
            )
            .unwrap_err(),
            WarehouseError::WarehouseFull
        );

        // Positive control: stackable merge into existing warehouse slot succeeds even at cap=2!
        let wh2 = s
            .warehouse_deposit_batch(
                hero.id,
                "headless_1",
                &[WarehouseLineSpec {
                    item_id: potion_id,
                    self_id: 1060,
                    amount: 8,
                    stackable: true,
                }],
                2,
                WAREHOUSE_DEPOSIT_FEE_PER_SLOT,
            )
            .unwrap();
        assert_eq!(wh2.len(), 2);
        assert_eq!(wh2.iter().find(|i| i.self_id == 1060).unwrap().amount, 12);
        assert_eq!(
            s.character_by_id(hero.id)
                .unwrap()
                .items
                .iter()
                .find(|i| i.id == adena_id)
                .unwrap()
                .amount,
            10
        );

        let wh_pot_id = wh2.iter().find(|i| i.self_id == 1060).unwrap().id;
        let wh_sword_id = wh2.iter().find(|i| i.self_id == 2369).unwrap().id;

        // Negative control: weight limit blocks withdraw cleanly.
        assert_eq!(
            s.warehouse_withdraw_batch(
                hero.id,
                "headless_1",
                &[WarehouseLineSpec {
                    item_id: wh_sword_id,
                    self_id: 2369,
                    amount: 1,
                    stackable: false,
                }],
                1.0,
            )
            .unwrap_err(),
            WarehouseError::WeightLimit
        );

        // Negative control: inventory slot limit (human cap 80; fill 79 more rows -> 80 total, sword fails).
        for idx in 0..79 {
            s.add_item(
                hero.id,
                AddItemSpec {
                    self_id: 1,
                    name: format!("Short Sword {idx}"),
                    amount: 1,
                    enchant: 0,
                    slot: 7,
                    stackable: false,
                },
            )
            .unwrap();
        }
        assert_eq!(
            s.warehouse_withdraw_batch(
                hero.id,
                "headless_1",
                &[WarehouseLineSpec {
                    item_id: wh_sword_id,
                    self_id: 2369,
                    amount: 1,
                    stackable: false,
                }],
                100_000.0,
            )
            .unwrap_err(),
            WarehouseError::InventoryFull
        );

        // Remove 2 filler rows and withdraw both potions and +5 sword.
        let filler_ids: Vec<i64> = s
            .character_by_id(hero.id)
            .unwrap()
            .items
            .iter()
            .filter(|i| i.self_id == 1)
            .take(2)
            .map(|i| i.id)
            .collect();
        for fid in filler_ids {
            s.consume_item(hero.id, fid, 1, false).unwrap();
        }

        let wh3 = s
            .warehouse_withdraw_batch(
                hero.id,
                "headless_1",
                &[
                    WarehouseLineSpec {
                        item_id: wh_pot_id,
                        self_id: 1060,
                        amount: 5,
                        stackable: true,
                    },
                    WarehouseLineSpec {
                        item_id: wh_sword_id,
                        self_id: 2369,
                        amount: 1,
                        stackable: false,
                    },
                ],
                100_000.0,
            )
            .unwrap();
        assert_eq!(wh3.len(), 1);
        assert_eq!(wh3[0].amount, 7);
        let after_wd = s.character_by_id(hero.id).unwrap();
        assert_eq!(
            after_wd.items.iter().find(|i| i.self_id == 1060).unwrap().amount,
            5
        );
        assert_eq!(
            after_wd.items.iter().find(|i| i.self_id == 2369).unwrap().enchant,
            5
        );
    }

    #[test]
    fn private_store_buy_settles_adena_and_items_atomically() {
        let dir = TempDirGuard::new("private_store_buy");
        let world_data = Arc::new(LoadedWorldData::minimal_builtin());
        let (mut s, _) = WorldStore::open(&dir.db()).unwrap();
        s.set_world_data(Arc::clone(&world_data));
        s.ensure_account("headless_1", "pw").unwrap();
        s.ensure_account("headless_2", "pw").unwrap();

        let seller = s.create_character(spec("headless_1", "SellerChar")).unwrap();
        let buyer = s.create_character(spec("headless_2", "BuyerChar")).unwrap();
        let s_adena = s
            .add_item(
                seller.id,
                AddItemSpec {
                    self_id: 57,
                    name: "Adena".to_string(),
                    amount: 5000,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap()
            .pop()
            .unwrap();
        let s_pot = s
            .add_item(
                seller.id,
                AddItemSpec {
                    self_id: 1060,
                    name: "Lesser Healing Potion".to_string(),
                    amount: 10,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap()
            .pop()
            .unwrap();
        let s_sword = s
            .add_item(
                seller.id,
                AddItemSpec {
                    self_id: 2369,
                    name: "Squire's Sword".to_string(),
                    amount: 1,
                    enchant: 3,
                    slot: 7,
                    stackable: false,
                },
            )
            .unwrap()
            .pop()
            .unwrap();
        let b_adena = s
            .add_item(
                buyer.id,
                AddItemSpec {
                    self_id: 57,
                    name: "Adena".to_string(),
                    amount: 10_000,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap()
            .pop()
            .unwrap();

        // Negative control: insufficient buyer Adena rolls back completely (seller stock untouched).
        assert!(s
            .buy_items_from_live_private_store(
                buyer.id,
                seller.id,
                &[PrivateStoreBuyLineSpec {
                    object_id: s_pot.id,
                    self_id: 1060,
                    amount: 2,
                    price: 6000,
                    expected_enchant: 0,
                    stackable: true,
                }],
                100_000.0,
            )
            .is_err());
        assert_eq!(
            s.character_by_id(seller.id)
                .unwrap()
                .items
                .iter()
                .find(|i| i.id == s_pot.id)
                .unwrap()
                .amount,
            10
        );
        assert_eq!(
            s.character_by_id(buyer.id)
                .unwrap()
                .items
                .iter()
                .find(|i| i.id == b_adena.id)
                .unwrap()
                .amount,
            10_010
        );

        // Positive control: atomic multi-line purchase (1x potion @ 777 + 1x +3 sword @ 1223 = 2000).
        let outcome = s
            .buy_items_from_live_private_store(
                buyer.id,
                seller.id,
                &[
                    PrivateStoreBuyLineSpec {
                        object_id: s_pot.id,
                        self_id: 1060,
                        amount: 1,
                        price: 777,
                        expected_enchant: 0,
                        stackable: true,
                    },
                    PrivateStoreBuyLineSpec {
                        object_id: s_sword.id,
                        self_id: 2369,
                        amount: 1,
                        price: 1223,
                        expected_enchant: 3,
                        stackable: false,
                    },
                ],
                100_000.0,
            )
            .unwrap();
        assert_eq!(outcome.total_adena, 2000);
        assert_eq!(outcome.lines.len(), 2);

        let seller_after = s.character_by_id(seller.id).unwrap();
        let buyer_after = s.character_by_id(buyer.id).unwrap();
        assert_eq!(
            seller_after.items.iter().find(|i| i.id == s_adena.id).unwrap().amount,
            7010
        );
        assert_eq!(
            seller_after.items.iter().find(|i| i.id == s_pot.id).unwrap().amount,
            9
        );
        assert!(seller_after.items.iter().all(|i| i.id != s_sword.id));
        assert_eq!(
            buyer_after.items.iter().find(|i| i.id == b_adena.id).unwrap().amount,
            8010
        );
        assert_eq!(
            buyer_after.items.iter().find(|i| i.self_id == 1060).unwrap().amount,
            1
        );
        assert_eq!(
            buyer_after.items.iter().find(|i| i.self_id == 2369).unwrap().enchant,
            3
        );
    }

    #[test]
    fn enchant_inventory_item_rejects_same_scroll_and_target_id() {
        let dir = TempDirGuard::new("enchant_same_id");
        let (mut s, _) = WorldStore::open(&dir.db()).unwrap();
        s.ensure_account("headless_1", "pw").unwrap();
        let hero = s
            .create_character(NewCharacterSpec {
                username: "headless_1".to_string(),
                name: "SameId1".to_string(),
                class_id: 0,
                race: 0,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 20,
                hp: 200.0,
                max_hp: 200.0,
                mp: 100.0,
                max_mp: 100.0,
                cp: 50.0,
                max_cp: 50.0,
                loc_x: 0,
                loc_y: 0,
                loc_z: 0,
                starter_items: Vec::new(),
                starter_skills: Vec::new(),
                starter_shortcuts: Vec::new(),
            })
            .unwrap();
        let scroll = s
            .add_item(
                hero.id,
                AddItemSpec {
                    self_id: 955,
                    name: "Scroll: Enchant Weapon (Grade D)".to_string(),
                    amount: 1,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap()
            .pop()
            .unwrap();

        let err = s
            .enchant_inventory_item(
                hero.id,
                scroll.id,
                955,
                scroll.id,
                955,
                0,
                EnchantPersistAction::SetEnchant(1),
            )
            .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
        let after = s.character_by_id(hero.id).unwrap();
        assert_eq!(after.items.iter().find(|i| i.id == scroll.id).unwrap().amount, 1);
    }

    #[test]
    fn warehouse_deposit_fee_near_i32_max_enforces_fee_and_overflow_bounds() {
        let dir = TempDirGuard::new("wh_fee_max");
        let world_data = Arc::new(LoadedWorldData::minimal_builtin());
        let (mut s, _) = WorldStore::open(&dir.db()).unwrap();
        s.set_world_data(Arc::clone(&world_data));
        s.ensure_account("headless_1", "pw").unwrap();
        let hero = s
            .create_character(NewCharacterSpec {
                username: "headless_1".to_string(),
                name: "WhMax1".to_string(),
                class_id: 0,
                race: 0,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 5,
                hp: 100.0,
                max_hp: 100.0,
                mp: 50.0,
                max_mp: 50.0,
                cp: 32.0,
                max_cp: 32.0,
                loc_x: 0,
                loc_y: 0,
                loc_z: 0,
                starter_items: vec![NewItemSpec {
                    self_id: 57,
                    name: "Adena".to_string(),
                    amount: i64::from(i32::MAX),
                    equipped: false,
                    slot: 0,
                    class1: 4,
                    class2: 4,
                }],
                starter_skills: Vec::new(),
                starter_shortcuts: Vec::new(),
            })
            .unwrap();
        let adena_id = hero.items.iter().find(|i| i.self_id == 57).unwrap().id;

        // Depositing i32::MAX - 29 leaves only 29 < 30 fee -> NotEnoughAdena, inventory unchanged.
        assert_eq!(
            s.warehouse_deposit_batch(
                hero.id,
                "headless_1",
                &[WarehouseLineSpec {
                    item_id: adena_id,
                    self_id: 57,
                    amount: i64::from(i32::MAX) - 29,
                    stackable: true,
                }],
                crate::warehouse_limits::personal_warehouse_capacity(0, 0),
                WAREHOUSE_DEPOSIT_FEE_PER_SLOT,
            )
            .unwrap_err(),
            WarehouseError::NotEnoughAdena
        );
        assert_eq!(
            s.character_by_id(hero.id)
                .unwrap()
                .items
                .iter()
                .find(|i| i.id == adena_id)
                .unwrap()
                .amount,
            i64::from(i32::MAX)
        );

        // Positive boundary: depositing i32::MAX - 30 leaves exactly 30 Adena for the 30 Adena fee.
        let wh = s
            .warehouse_deposit_batch(
                hero.id,
                "headless_1",
                &[WarehouseLineSpec {
                    item_id: adena_id,
                    self_id: 57,
                    amount: i64::from(i32::MAX) - WAREHOUSE_DEPOSIT_FEE_PER_SLOT,
                    stackable: true,
                }],
                crate::warehouse_limits::personal_warehouse_capacity(0, 0),
                WAREHOUSE_DEPOSIT_FEE_PER_SLOT,
            )
            .unwrap();
        assert_eq!(
            wh.iter().find(|i| i.self_id == 57).unwrap().amount,
            i64::from(i32::MAX) - WAREHOUSE_DEPOSIT_FEE_PER_SLOT
        );
        assert!(s
            .character_by_id(hero.id)
            .unwrap()
            .items
            .iter()
            .all(|i| i.self_id != 57));
    }

    #[test]
    fn c4_warehouse_capacity_and_expand_skill_boundaries() {
        let dir = TempDirGuard::new("warehouse_c4_cap");
        let world_data = Arc::new(LoadedWorldData::minimal_builtin());
        let (mut s, _) = WorldStore::open(&dir.db()).unwrap();
        s.set_world_data(Arc::clone(&world_data));
        s.ensure_account("headless_1", "pw").unwrap();
        let hero = s
            .create_character(NewCharacterSpec {
                username: "headless_1".to_string(),
                name: "WhCapHuman".to_string(),
                class_id: 0,
                race: 0,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 5,
                hp: 100.0,
                max_hp: 100.0,
                mp: 50.0,
                max_mp: 50.0,
                cp: 32.0,
                max_cp: 32.0,
                loc_x: 0,
                loc_y: 0,
                loc_z: 0,
                starter_items: Vec::new(),
                starter_skills: Vec::new(),
                starter_shortcuts: Vec::new(),
            })
            .unwrap();
        let human_cap = crate::warehouse_limits::personal_warehouse_capacity(0, 0);
        assert_eq!(human_cap, 100);
        let mut lines = Vec::new();
        for idx in 0..99u32 {
            let item = s
                .add_item(
                    hero.id,
                    AddItemSpec {
                        self_id: 9000 + idx,
                        name: format!("Cap Filler {idx}"),
                        amount: 1,
                        enchant: 0,
                        slot: 7,
                        stackable: false,
                    },
                )
                .unwrap()
                .pop()
                .unwrap();
            lines.push(WarehouseLineSpec {
                item_id: item.id,
                self_id: 9000 + idx,
                amount: 1,
                stackable: false,
            });
        }
        let potion = s
            .add_item(
                hero.id,
                AddItemSpec {
                    self_id: 1060,
                    name: "Lesser Healing Potion".to_string(),
                    amount: 5,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap()
            .pop()
            .unwrap();
        lines.push(WarehouseLineSpec {
            item_id: potion.id,
            self_id: 1060,
            amount: 1,
            stackable: true,
        });
        let wh = s
            .warehouse_deposit_batch(hero.id, "headless_1", &lines, human_cap, 0)
            .unwrap();
        assert_eq!(wh.len(), 100, "C4 non-dwarf base warehouse capacity is 100 rows");

        // New row at exact capacity is refused; merge at capacity still works.
        let new_item = s
            .add_item(
                hero.id,
                AddItemSpec {
                    self_id: 9100,
                    name: "Cap New".to_string(),
                    amount: 1,
                    enchant: 0,
                    slot: 7,
                    stackable: false,
                },
            )
            .unwrap()
            .pop()
            .unwrap();
        assert_eq!(
            s.warehouse_deposit_batch(
                hero.id,
                "headless_1",
                &[WarehouseLineSpec {
                    item_id: new_item.id,
                    self_id: 9100,
                    amount: 1,
                    stackable: false,
                }],
                human_cap,
                0,
            )
            .unwrap_err(),
            WarehouseError::WarehouseFull
        );
        let merged = s
            .warehouse_deposit_batch(
                hero.id,
                "headless_1",
                &[WarehouseLineSpec {
                    item_id: potion.id,
                    self_id: 1060,
                    amount: 1,
                    stackable: true,
                }],
                human_cap,
                0,
            )
            .unwrap();
        assert_eq!(merged.len(), 100);
        assert_eq!(merged.iter().find(|i| i.self_id == 1060).unwrap().amount, 2);

        // Legacy migration edge: a warehouse already over the C4 capacity (for
        // example 101 rows from the old 300-slot policy) still allows merges and
        // withdrawals but refuses new rows.
        let legacy_extra = s
            .add_item(
                hero.id,
                AddItemSpec {
                    self_id: 9101,
                    name: "Legacy Extra".to_string(),
                    amount: 1,
                    enchant: 0,
                    slot: 7,
                    stackable: false,
                },
            )
            .unwrap()
            .pop()
            .unwrap();
        let over = s
            .warehouse_deposit_batch(
                hero.id,
                "headless_1",
                &[WarehouseLineSpec {
                    item_id: legacy_extra.id,
                    self_id: 9101,
                    amount: 1,
                    stackable: false,
                }],
                300,
                0,
            )
            .unwrap();
        assert_eq!(over.len(), 101);
        let another = s
            .add_item(
                hero.id,
                AddItemSpec {
                    self_id: 9102,
                    name: "Legacy New".to_string(),
                    amount: 1,
                    enchant: 0,
                    slot: 7,
                    stackable: false,
                },
            )
            .unwrap()
            .pop()
            .unwrap();
        assert_eq!(
            s.warehouse_deposit_batch(
                hero.id,
                "headless_1",
                &[WarehouseLineSpec {
                    item_id: another.id,
                    self_id: 9102,
                    amount: 1,
                    stackable: false,
                }],
                human_cap,
                0,
            )
            .unwrap_err(),
            WarehouseError::WarehouseFull
        );
        let legacy_merge = s
            .warehouse_deposit_batch(
                hero.id,
                "headless_1",
                &[WarehouseLineSpec {
                    item_id: potion.id,
                    self_id: 1060,
                    amount: 1,
                    stackable: true,
                }],
                human_cap,
                0,
            )
            .unwrap();
        assert_eq!(legacy_merge.len(), 101, "merge at 101/100 rows still succeeds");
        assert_eq!(legacy_merge.iter().find(|i| i.self_id == 1060).unwrap().amount, 3);

        // Legacy over-capacity withdrawal: a migrated account holding 101 rows
        // (> C4 capacity 100) may withdraw rows; withdrawal is bounded by the
        // receiver inventory capacity/weight, not by warehouse capacity.
        let legacy_filler = legacy_merge.iter().find(|i| i.self_id == 9000).unwrap();
        let after_over_capacity_withdraw = s
            .warehouse_withdraw_batch(
                hero.id,
                "headless_1",
                &[WarehouseLineSpec {
                    item_id: legacy_filler.id,
                    self_id: 9000,
                    amount: 1,
                    stackable: false,
                }],
                100_000.0,
            )
            .unwrap();
        assert_eq!(
            after_over_capacity_withdraw.len(),
            100,
            "legacy 101/100-row warehouse permits withdrawal down to C4 capacity"
        );
        assert!(s
            .character_by_id(hero.id)
            .unwrap()
            .items
            .iter()
            .any(|i| i.self_id == 9000 && i.amount == 1));

        // Withdraw capacity uses the pure inventory formula with the Expand
        // Inventory (1372) skill level read from the database: dwarf race 4 with
        // level 8 has capacity 148 (not the human base 80 or dwarf base 100).
        s.ensure_account("headless_2", "pw").unwrap();
        let dwarf = s
            .create_character(NewCharacterSpec {
                username: "headless_2".to_string(),
                name: "WhCapDwarf".to_string(),
                class_id: 53,
                race: 4,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 5,
                hp: 100.0,
                max_hp: 100.0,
                mp: 50.0,
                max_mp: 50.0,
                cp: 32.0,
                max_cp: 32.0,
                loc_x: 0,
                loc_y: 0,
                loc_z: 0,
                starter_items: Vec::new(),
                starter_skills: vec![NewSkillSpec {
                    self_id: 1372,
                    name: "Expand Inventory".to_string(),
                    passive: true,
                    level: 8,
                }],
                starter_shortcuts: Vec::new(),
            })
            .unwrap();
        let sword_a = s
            .add_item(
                dwarf.id,
                AddItemSpec {
                    self_id: 2000,
                    name: "Withdraw Sword A".to_string(),
                    amount: 1,
                    enchant: 0,
                    slot: 7,
                    stackable: false,
                },
            )
            .unwrap()
            .pop()
            .unwrap();
        let sword_b = s
            .add_item(
                dwarf.id,
                AddItemSpec {
                    self_id: 2001,
                    name: "Withdraw Sword B".to_string(),
                    amount: 1,
                    enchant: 10,
                    slot: 7,
                    stackable: false,
                },
            )
            .unwrap()
            .pop()
            .unwrap();
        let dwarf_wh = s
            .warehouse_deposit_batch(
                dwarf.id,
                "headless_2",
                &[
                    WarehouseLineSpec { item_id: sword_a.id, self_id: 2000, amount: 1, stackable: false },
                    WarehouseLineSpec { item_id: sword_b.id, self_id: 2001, amount: 1, stackable: false },
                ],
                crate::warehouse_limits::personal_warehouse_capacity(4, 8),
                0,
            )
            .unwrap();
        assert_eq!(dwarf_wh.len(), 2);
        let wh_a = dwarf_wh.iter().find(|i| i.self_id == 2000).unwrap().id;
        let wh_b = dwarf_wh.iter().find(|i| i.self_id == 2001).unwrap().id;
        for idx in 0..147u32 {
            s.add_item(
                dwarf.id,
                AddItemSpec {
                    self_id: 9200 + idx,
                    name: format!("Bag Filler {idx}"),
                    amount: 1,
                    enchant: 0,
                    slot: 7,
                    stackable: false,
                },
            )
            .unwrap();
        }
        assert_eq!(
            s.warehouse_withdraw_batch(
                dwarf.id,
                "headless_2",
                &[
                    WarehouseLineSpec { item_id: wh_a, self_id: 2000, amount: 1, stackable: false },
                    WarehouseLineSpec { item_id: wh_b, self_id: 2001, amount: 1, stackable: false },
                ],
                100_000.0,
            )
            .unwrap_err(),
            WarehouseError::InventoryFull,
            "147 + 2 > 148 inventory capacity for dwarf with Expand Inventory 8"
        );
        let after_one = s
            .warehouse_withdraw_batch(
                dwarf.id,
                "headless_2",
                &[WarehouseLineSpec { item_id: wh_a, self_id: 2000, amount: 1, stackable: false }],
                100_000.0,
            )
            .unwrap();
        assert_eq!(after_one.len(), 1);
        assert_eq!(
            s.warehouse_withdraw_batch(
                dwarf.id,
                "headless_2",
                &[WarehouseLineSpec { item_id: wh_b, self_id: 2001, amount: 1, stackable: false }],
                100_000.0,
            )
            .unwrap_err(),
            WarehouseError::InventoryFull,
            "148 + 1 > 148 inventory capacity"
        );
    }

    #[test]
    fn save_location_caps_at_100_and_frees_slot_on_delete() {
        let dir = TempDirGuard::new("saved_loc_cap");
        let (mut s, _) = WorldStore::open(&dir.db()).unwrap();
        s.ensure_account("headless_1", "pw").unwrap();
        let hero = s
            .create_character(NewCharacterSpec {
                username: "headless_1".to_string(),
                name: "LocCap1".to_string(),
                class_id: 0,
                race: 0,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 10,
                hp: 100.0,
                max_hp: 100.0,
                mp: 50.0,
                max_mp: 50.0,
                cp: 32.0,
                max_cp: 32.0,
                loc_x: 0,
                loc_y: 0,
                loc_z: 0,
                starter_items: Vec::new(),
                starter_skills: Vec::new(),
                starter_shortcuts: Vec::new(),
            })
            .unwrap();

        let mut first_id = 0i64;
        for i in 0..WorldStore::MAX_SAVED_LOCATIONS_PER_CHARACTER {
            let id = s
                .save_location(hero.id, &format!("Spot {i}"), i as i32, 0, 0, 0)
                .expect("save within cap");
            if i == 0 {
                first_id = id;
            }
        }
        assert_eq!(s.fetch_saved_locations(hero.id).unwrap().len(), 100);

        let err = s
            .save_location(hero.id, "Spot 101", 101, 0, 0, 0)
            .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
        assert_eq!(s.fetch_saved_locations(hero.id).unwrap().len(), 100);

        assert!(s.delete_saved_location(hero.id, first_id).unwrap());
        let after_del = s
            .save_location(hero.id, "Spot Freed", 200, 0, 0, 0)
            .expect("save after delete frees a slot");
        assert!(after_del > 0);
        assert_eq!(s.fetch_saved_locations(hero.id).unwrap().len(), 100);
    }
    #[test]
    fn quest_step_respects_effective_level_cap_for_exp_and_level() {
        let dir = TempDirGuard::new("quest-cap");
        let world_data = Arc::new(LoadedWorldData::minimal_builtin());
        let (mut s, _) = WorldStore::open(&dir.db()).unwrap();
        s.set_world_data(Arc::clone(&world_data));
        s.ensure_account("alice", "pw").unwrap();
        let mut sp = spec("alice", "CapHero");
        sp.level = 39;
        let created = s.create_character(sp).unwrap();
        let levels = &world_data.static_world.experience().levels;
        let max_allowed_40 = levels[40] - 1;

        // Level 39 + a huge quest EXP award under effective cap 40: level stops at
        // 40 and total EXP clamps to maximumAllowedExperience(40) = levels[40] - 1.
        let outcome = s
            .apply_quest_step(
                created.id,
                999,
                "created",
                &BTreeMap::new(),
                "started",
                &BTreeMap::new(),
                &[],
                &[],
                10_000_000_000,
                7,
                None,
                40,
            )
            .unwrap();
        assert_eq!(outcome.level, 40);
        assert_eq!(outcome.total_exp as u64, max_allowed_40);
        assert_eq!(outcome.granted_exp as u64, max_allowed_40);
        assert_eq!(outcome.granted_sp, 7);
        let ch = s.character_by_id(created.id).unwrap();
        assert_eq!((ch.level, ch.exp as u64), (40, max_allowed_40));

        // The same award under effective cap 30 clamps to level 30 / levels[30] - 1.
        s.ensure_account("alice2", "pw").unwrap();
        let mut sp2 = spec("alice2", "CapHero2");
        sp2.level = 1;
        let ch2 = s.create_character(sp2).unwrap();
        let max_allowed_30 = levels[30] - 1;
        let outcome2 = s
            .apply_quest_step(
                ch2.id,
                999,
                "created",
                &BTreeMap::new(),
                "started",
                &BTreeMap::new(),
                &[],
                &[],
                10_000_000_000,
                0,
                None,
                30,
            )
            .unwrap();
        assert_eq!(outcome2.level, 30);
        assert_eq!(outcome2.total_exp as u64, max_allowed_30);
        let ch2_row = s.character_by_id(ch2.id).unwrap();
        assert_eq!((ch2_row.level, ch2_row.exp as u64), (30, max_allowed_30));
    }
    #[test]
    fn quest_step_does_not_downgrade_over_cap_character() {
        let dir = TempDirGuard::new("quest-overcap");
        let world_data = Arc::new(LoadedWorldData::minimal_builtin());
        let (mut s, _) = WorldStore::open(&dir.db()).unwrap();
        s.set_world_data(Arc::clone(&world_data));
        s.ensure_account("alice", "pw").unwrap();
        let mut sp = spec("alice", "OverCapHero");
        sp.level = 60;
        let created = s.create_character(sp).unwrap();
        let levels = &world_data.static_world.experience().levels;
        let exp_at_60 = levels[59];
        s.record_experience(created.id, 60, exp_at_60 as i64, 0, true)
            .unwrap();

        // SP-only quest under contentCap 40: keep the over-cap level and EXP.
        let outcome = s
            .apply_quest_step(
                created.id,
                999,
                "created",
                &BTreeMap::new(),
                "started",
                &BTreeMap::new(),
                &[],
                &[],
                0,
                5,
                None,
                40,
            )
            .unwrap();
        assert_eq!(outcome.level, 60, "SP-only quest must not downgrade level 60");
        assert_eq!(outcome.total_exp as u64, exp_at_60);
        assert_eq!(outcome.granted_exp, 0);
        assert_eq!(outcome.granted_sp, 5);

        // EXP award on an over-cap character also keeps its level/EXP and accepts 0.
        let outcome2 = s
            .apply_quest_step(
                created.id,
                999,
                "started",
                &outcome.variables,
                "started",
                &outcome.variables,
                &[],
                &[],
                10_000_000_000,
                0,
                None,
                40,
            )
            .unwrap();
        assert_eq!(outcome2.level, 60);
        assert_eq!(outcome2.total_exp as u64, exp_at_60);
        assert_eq!(outcome2.granted_exp, 0);
        let ch = s.character_by_id(created.id).unwrap();
        assert_eq!((ch.level, ch.exp as u64), (60, exp_at_60));
    }

    #[test]
    fn death_experience_apply_restore_clear_and_karma_update() {
        let dir = TempDirGuard::new("death_exp");
        let world = Arc::new(LoadedWorldData::minimal_builtin());
        let (mut s, _) = WorldStore::open(&dir.db()).unwrap();
        s.set_world_data(Arc::clone(&world));
        s.ensure_account("headless_1", "pw").unwrap();
        let hero = s.create_character(spec("headless_1", "DeathHero")).unwrap();
        s.record_experience(hero.id, 10, 55_000, 77, true).unwrap();
        s.update_character_pvp_pk_karma(hero.id, 3, 6, 500).unwrap();
        let before = s.character_by_id(hero.id).unwrap();
        assert_eq!(
            (before.level, before.exp, before.pvp, before.pk, before.karma),
            (10, 55_000, 3, 6, 500)
        );

        // 10% of the level-10 interval (22972) = 2297; 55000 - 2297 = 52703 still level 10.
        let applied = s
            .apply_death_experience(&DeathExperienceApplySpec {
                character_id: hero.id,
                level: 10,
                exp_before_death: 55_000,
                exp_lost: 2_297,
                exp_after_death: 52_703,
                death_context: "{\"killerPlayable\":false}".to_string(),
                penalty_applied_at: 1_000,
                sp: None,
                karma: Some(492),
            })
            .unwrap();
        assert!(!applied.duplicate);
        assert_eq!(applied.record.death_sequence, 1);
        assert!(applied.record.pending_restoration);
        let after = s.character_by_id(hero.id).unwrap();
        assert_eq!(
            (after.level, after.exp, after.pvp, after.pk, after.karma),
            (10, 52_703, 3, 6, 492)
        );
        let row = s.fetch_character_death_experience(hero.id).unwrap().unwrap();
        assert_eq!(row.exp_before_death, 55_000);
        assert_eq!(row.exp_lost, 2_297);
        assert_eq!(row.exp_after_death, 52_703);
        assert_eq!(row.death_context, "{\"killerPlayable\":false}");
        assert_eq!(row.penalty_applied_at, 1_000);
        assert!(row.pending_restoration);
        assert_eq!(row.resolved_at, None);
        assert!(row.resolution_reason.is_empty());

        // A retried death whose pending row already records the current DB EXP is
        // reported as a duplicate and never applies the loss or karma twice.
        let duplicate = s
            .apply_death_experience(&DeathExperienceApplySpec {
                character_id: hero.id,
                level: 10,
                exp_before_death: 55_000,
                exp_lost: 2_297,
                exp_after_death: 50_000,
                death_context: String::new(),
                penalty_applied_at: 2_000,
                sp: None,
                karma: Some(1),
            })
            .unwrap();
        assert!(duplicate.duplicate);
        assert_eq!(duplicate.record.exp_after_death, 52_703);
        let unchanged = s.character_by_id(hero.id).unwrap();
        assert_eq!((unchanged.exp, unchanged.karma), (52_703, 492));

        // Resurrection restore 40%: round(2297 * 0.4) = 919; total =
        // min(expBeforeDeath 55000, 52703 + 919 = 53622) = 53622, level 10.
        let restored = s
            .restore_character_death_experience(hero.id, 40.0, 2_000, 78)
            .unwrap()
            .expect("pending death restored");
        assert_eq!(restored.restored_exp, 919);
        assert_eq!(restored.total_exp, 53_622);
        assert_eq!(restored.level, 10);
        assert_eq!(restored.restore_percent, 40.0);
        assert_eq!(restored.record.resolution_reason, "resurrection");
        assert!(!restored.record.pending_restoration);
        assert_eq!(restored.record.resolved_at, Some(2_000));
        let ch = s.character_by_id(hero.id).unwrap();
        assert_eq!((ch.level, ch.exp), (10, 53_622));
        // A death entitlement is consumed once: restoration cannot be replayed.
        assert!(s
            .restore_character_death_experience(hero.id, 100.0, 2_500, 78)
            .unwrap()
            .is_none());

        // Second death (new sequence) then a town restart clears the pending row.
        let applied2 = s
            .apply_death_experience(&DeathExperienceApplySpec {
                character_id: hero.id,
                level: 10,
                exp_before_death: 53_622,
                exp_lost: 2_297,
                exp_after_death: 51_325,
                death_context: "{}".to_string(),
                penalty_applied_at: 3_000,
                sp: None,
                karma: None,
            })
            .unwrap();
        assert!(!applied2.duplicate);
        assert_eq!(applied2.record.death_sequence, 2);
        assert!(s
            .clear_character_death_experience(hero.id, "restart_to_town", 3_500)
            .unwrap());
        let row2 = s.fetch_character_death_experience(hero.id).unwrap().unwrap();
        assert!(!row2.pending_restoration);
        assert_eq!(row2.resolution_reason, "restart_to_town");
        assert_eq!(row2.resolved_at, Some(3_500));
        assert!(!s
            .clear_character_death_experience(hero.id, "restart_to_town", 3_600)
            .unwrap());
        let ch2 = s.character_by_id(hero.id).unwrap();
        assert_eq!((ch2.level, ch2.exp), (10, 51_325));
    }

    #[test]
    fn death_restore_resolves_downward_level_boundary_from_experience_table() {
        let dir = TempDirGuard::new("death_boundary");
        let world = Arc::new(LoadedWorldData::minimal_builtin());
        let (mut s, _) = WorldStore::open(&dir.db()).unwrap();
        s.set_world_data(Arc::clone(&world));
        s.ensure_account("headless_1", "pw").unwrap();
        let hero = s.create_character(spec("headless_1", "BoundaryHero")).unwrap();
        // Level 20 threshold is levels[19] = 835854; a death at 835855 loses
        // 7% of the level-20 interval (187921) = 13154 and delevels to 19.
        s.record_experience(hero.id, 20, 835_855, 0, true).unwrap();
        let applied = s
            .apply_death_experience(&DeathExperienceApplySpec {
                character_id: hero.id,
                level: 19,
                exp_before_death: 835_855,
                exp_lost: 13_154,
                exp_after_death: 822_701,
                death_context: "{}".to_string(),
                penalty_applied_at: 1,
                sp: None,
                karma: None,
            })
            .unwrap();
        assert!(!applied.duplicate);
        let ch = s.character_by_id(hero.id).unwrap();
        assert_eq!((ch.level, ch.exp), (19, 822_701));
        // Restoring 100% returns to 835855 and resolves level 20 again.
        let restored = s
            .restore_character_death_experience(hero.id, 100.0, 2, 78)
            .unwrap()
            .unwrap();
        assert_eq!(restored.restored_exp, 13_154);
        assert_eq!(restored.total_exp, 835_855);
        assert_eq!(restored.level, 20);
        let ch2 = s.character_by_id(hero.id).unwrap();
        assert_eq!((ch2.level, ch2.exp), (20, 835_855));
    }

    // -----------------------------------------------------------------------
    // Player-to-player trade settlement (`settle_player_trade`)
    // -----------------------------------------------------------------------

    fn trade_fixture(tag: &str) -> (TempDirGuard, WorldStore, i64, i64) {
        let dir = TempDirGuard::new(tag);
        let world_data = Arc::new(LoadedWorldData::minimal_builtin());
        let (mut s, _) = WorldStore::open(&dir.db()).unwrap();
        s.set_world_data(world_data);
        s.ensure_account("alice", "pw").unwrap();
        s.ensure_account("bob", "pw").unwrap();
        let mut a = spec("alice", "TradeA");
        a.starter_items.clear();
        let a_id = s.create_character(a).unwrap().id;
        let mut b = spec("bob", "TradeB");
        b.starter_items.clear();
        let b_id = s.create_character(b).unwrap().id;
        (dir, s, a_id, b_id)
    }

    fn trade_add_stack(
        s: &mut WorldStore,
        char_id: i64,
        self_id: u32,
        amount: i64,
        stackable: bool,
    ) -> i64 {
        let name = s.item_default_name(self_id);
        let rows = s
            .add_item(
                char_id,
                AddItemSpec {
                    self_id,
                    name,
                    amount,
                    enchant: 0,
                    slot: 0,
                    stackable,
                },
            )
            .unwrap();
        rows[0].id
    }

    fn trade_item_total(s: &WorldStore, char_id: i64, self_id: u32) -> i64 {
        s.character_by_id(char_id)
            .unwrap()
            .items
            .iter()
            .filter(|item| item.self_id == self_id)
            .map(|item| item.amount)
            .sum()
    }

    fn trade_item_rows(s: &WorldStore, char_id: i64, self_id: u32) -> Vec<(i64, i64)> {
        let mut rows: Vec<(i64, i64)> = s
            .character_by_id(char_id)
            .unwrap()
            .items
            .iter()
            .filter(|item| item.self_id == self_id)
            .map(|item| (item.id, item.amount))
            .collect();
        rows.sort_unstable();
        rows
    }

    fn trade_line(
        object_id: i64,
        self_id: u32,
        amount: i64,
        expected_enchant: i16,
        stackable: bool,
    ) -> PlayerTradeLineSpec {
        PlayerTradeLineSpec {
            object_id,
            self_id,
            amount,
            expected_enchant,
            stackable,
        }
    }

    #[test]
    fn economy_guards_handle_multistack_negative_adena_and_wh_error_codes() {
        let (_dir, mut store, a, b) = trade_fixture("econ-guards");
        // Multi-stack sender > MAX_ADENA can still spend 100 Adena cleanly.
        store
            .conn
            .execute(
                "INSERT INTO items(selfId, name, amount, enchant, equipped, slot, characterId) \
                 VALUES (57, 'Adena', ?1, 0, 0, 0, ?2), (57, 'Adena', 500, 0, 0, 0, ?2)",
                params![MAX_ADENA as i64, a],
            )
            .unwrap();
        let tx = store.conn.transaction().unwrap();
        assert!(tx_verify_adena_transfer(&tx, a, b, 100).is_ok());
        // SQLite CHECK(amount >= 0) rejects negative Adena rows at storage level.
        assert!(tx
            .execute(
                "INSERT INTO items(selfId, name, amount, enchant, equipped, slot, characterId) \
                 VALUES (57, 'Adena', -5, 0, 0, 0, ?1)",
                params![b],
            )
            .is_err());
        // Single-stack destination check rejects overflowing b's lowest-id Adena row.
        tx.execute(
            "INSERT INTO items(selfId, name, amount, enchant, equipped, slot, characterId) \
             VALUES (57, 'Adena', ?1, 0, 0, 0, ?2)",
            params![MAX_ADENA as i64 - 50, b],
        )
        .unwrap();
        assert!(tx_verify_adena_transfer(&tx, a, b, 100).is_err());
        drop(tx);

        // Fresh fixture for warehouse deposit/withdraw error-code checks.
        let (_dir2, mut store, a, _b) = trade_fixture("econ-guards-wh");
        let _ = trade_add_stack(&mut store, a, 57, 100, true);
        // Invalid deposit amount returns InvalidTransfer (NOT NotEnoughAdena).
        let pot_id = trade_add_stack(&mut store, a, 1060, 2, true);
        let bad_dep = store.warehouse_deposit_batch(
            a,
            "alice",
            &[WarehouseLineSpec {
                item_id: pot_id,
                self_id: 1060,
                amount: 99,
                stackable: true,
            }],
            80,
            30,
        );
        assert_eq!(bad_dep, Err(WarehouseError::InvalidTransfer));

        // Withdraw that would overflow the lowest-id inventory stack returns StackOverflow.
        let wh_pot_id = {
            let wh_rows = store
                .warehouse_deposit_batch(
                    a,
                    "alice",
                    &[WarehouseLineSpec {
                        item_id: pot_id,
                        self_id: 1060,
                        amount: 2,
                        stackable: true,
                    }],
                    80,
                    30,
                )
                .unwrap();
            wh_rows[0].id
        };
        store
            .conn
            .execute(
                "INSERT INTO items(selfId, name, amount, enchant, equipped, slot, characterId) \
                 VALUES (1060, 'Lesser Healing Potion', ?1, 0, 0, 0, ?2)",
                params![MAX_STACK as i64 - 1, a],
            )
            .unwrap();
        let ov_wd = store.warehouse_withdraw_batch(
            a,
            "alice",
            &[WarehouseLineSpec {
                item_id: wh_pot_id,
                self_id: 1060,
                amount: 2,
                stackable: true,
            }],
            0.0,
        );
        assert_eq!(ov_wd, Err(WarehouseError::StackOverflow));
        // Positive control on the same fixture: withdrawing 1 fits exactly at MAX_STACK.
        let ok_wd = store.warehouse_withdraw_batch(
            a,
            "alice",
            &[WarehouseLineSpec {
                item_id: wh_pot_id,
                self_id: 1060,
                amount: 1,
                stackable: true,
            }],
            0.0,
        );
        assert!(ok_wd.is_ok(), "withdrawing 1 into MAX_STACK-1 must succeed: {ok_wd:?}");

        // Legacy DB migration: reopening an existing DB missing clan_warehouse_items recreates it.
        store
            .conn
            .execute("DROP TABLE clan_warehouse_items", [])
            .unwrap();
        let db_path = _dir2.path.join("world.sqlite");
        drop(store);
        let (reopened, _) = WorldStore::open(&db_path).unwrap();
        let exists: i64 = reopened
            .conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='clan_warehouse_items'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(exists, 1, "WorldStore::open must migrate missing clan_warehouse_items");
    }

    #[test]
    fn settle_player_trade_nets_same_item_stacks_and_moves_non_stackables() {
        let (_dir, mut s, a_id, b_id) = trade_fixture("trade-netting");
        let a_adena = trade_add_stack(&mut s, a_id, 57, 100, true);
        let a_potion = trade_add_stack(&mut s, a_id, 1060, 10, true);
        let a_dagger = trade_add_stack(&mut s, a_id, 10, 1, false);
        let b_adena = trade_add_stack(&mut s, b_id, 57, 50, true);
        let b_potion = trade_add_stack(&mut s, b_id, 1060, 5, true);
        let a_items = vec![
            trade_line(a_adena, 57, 30, 0, true),
            trade_line(a_potion, 1060, 6, 0, true),
            trade_line(a_dagger, 10, 1, 0, false),
        ];
        let b_items = vec![
            trade_line(b_adena, 57, 20, 0, true),
            trade_line(b_potion, 1060, 2, 0, true),
        ];
        s.settle_player_trade(a_id, b_id, &a_items, &b_items, 100_000.0, 100_000.0)
            .unwrap();
        assert_eq!(trade_item_total(&s, a_id, 57), 90, "A Adena 100-30+20");
        assert_eq!(trade_item_total(&s, a_id, 1060), 6, "A potions 10-6+2");
        assert_eq!(trade_item_total(&s, a_id, 10), 0, "A gave its dagger");
        assert_eq!(trade_item_total(&s, b_id, 57), 60, "B Adena 50-20+30");
        assert_eq!(trade_item_total(&s, b_id, 1060), 9, "B potions 5-2+6");
        assert_eq!(trade_item_rows(&s, b_id, 10).len(), 1, "B received the dagger");
        assert_eq!(trade_item_rows(&s, a_id, 57), vec![(a_adena, 90)]);
        assert_eq!(trade_item_rows(&s, b_id, 57), vec![(b_adena, 60)]);
        assert_eq!(trade_item_rows(&s, b_id, 1060), vec![(b_potion, 9)]);
        assert_eq!(trade_item_rows(&s, a_id, 1060), vec![(a_potion, 6)]);
    }

    #[test]
    fn settle_player_trade_enforces_weight_after_outgoing_release() {
        let (_dir, mut s, a_id, b_id) = trade_fixture("trade-weight");
        // Builtin item table: Dagger (10) mass 1160, Adena (57) mass 0.
        let a_adena = trade_add_stack(&mut s, a_id, 57, 10, true);
        let a_dagger = trade_add_stack(&mut s, a_id, 10, 1, false);
        let a_items = vec![
            trade_line(a_adena, 57, 5, 0, true),
            trade_line(a_dagger, 10, 1, 0, false),
        ];
        // B (empty) has max load 1000 < 1160: rejected before any item moves.
        let err = s
            .settle_player_trade(a_id, b_id, &a_items, &[], 100_000.0, 1000.0)
            .unwrap_err();
        assert_eq!(err, PlayerTradeFailure::WeightLimit);
        assert_eq!(trade_item_total(&s, a_id, 57), 10, "Adena offer not partially removed");
        assert_eq!(trade_item_total(&s, a_id, 10), 1, "Dagger offer not removed");
        assert_eq!(trade_item_total(&s, b_id, 57), 0);
        assert_eq!(trade_item_total(&s, b_id, 10), 0);

        // Outgoing offers release weight: swapping the same 1160-mass dagger
        // each way fits in a 1200 max load only after each side's own offer is
        // released.
        let b_dagger = trade_add_stack(&mut s, b_id, 10, 1, false);
        s.settle_player_trade(
            a_id,
            b_id,
            &[trade_line(a_dagger, 10, 1, 0, false)],
            &[trade_line(b_dagger, 10, 1, 0, false)],
            1200.0,
            1200.0,
        )
        .unwrap();
        assert_eq!(trade_item_total(&s, a_id, 10), 1);
        assert_eq!(trade_item_total(&s, b_id, 10), 1);
        assert_eq!(trade_item_rows(&s, a_id, 10).len(), 1);
        assert_eq!(trade_item_rows(&s, b_id, 10).len(), 1);
        assert_eq!(trade_item_total(&s, a_id, 57), 10, "Adena untouched by dagger swap");
    }

    #[test]
    fn settle_player_trade_enforces_slot_limit_including_equipped_rows() {
        let (_dir, mut s, a_id, b_id) = trade_fixture("trade-slots");
        let a_dagger = trade_add_stack(&mut s, a_id, 10, 1, false);
        // 80 daggers with one equipped = 80 inventory rows (slot cap 80).
        let _ = trade_add_stack(&mut s, b_id, 10, 80, false);
        let equipped = trade_item_rows(&s, b_id, 10)[0].0;
        s.conn
            .execute("UPDATE items SET equipped = 1 WHERE id = ?1", params![equipped])
            .unwrap();
        let err = s
            .settle_player_trade(
                a_id,
                b_id,
                &[trade_line(a_dagger, 10, 1, 0, false)],
                &[],
                100_000.0,
                100_000.0,
            )
            .unwrap_err();
        assert_eq!(err, PlayerTradeFailure::SlotsFull);
        assert_eq!(trade_item_total(&s, a_id, 10), 1, "A keeps its dagger");
        assert_eq!(trade_item_total(&s, b_id, 10), 80);

        // Free one slot: the same incoming dagger now fits exactly at 80/80.
        s.conn
            .execute("DELETE FROM items WHERE id = ?1", params![equipped])
            .unwrap();
        s.settle_player_trade(
            a_id,
            b_id,
            &[trade_line(a_dagger, 10, 1, 0, false)],
            &[],
            100_000.0,
            100_000.0,
        )
        .unwrap();
        assert_eq!(trade_item_total(&s, a_id, 10), 0);
        assert_eq!(trade_item_total(&s, b_id, 10), 80);
    }

    #[test]
    fn settle_player_trade_handles_stack_overflow_and_duplicate_stack_rows() {
        // Overflow check: receiver's first Adena row is near MAX_STACK.
        let (_dir, mut s, a_id, b_id) = trade_fixture("trade-stack");
        let a_adena = trade_add_stack(&mut s, a_id, 57, 20, true);
        let b_adena = trade_add_stack(&mut s, b_id, 57, MAX_STACK as i64 - 10, true);
        let err = s
            .settle_player_trade(
                a_id,
                b_id,
                &[trade_line(a_adena, 57, 20, 0, true)],
                &[],
                100_000.0,
                100_000.0,
            )
            .unwrap_err();
        assert_eq!(err, PlayerTradeFailure::StackOverflow);
        assert_eq!(trade_item_rows(&s, b_id, 57), vec![(b_adena, MAX_STACK as i64 - 10)]);
        assert_eq!(trade_item_total(&s, a_id, 57), 20);

        // Duplicate stackable rows: delivery merges into the target's first
        // (lowest-id) row, so that row's headroom decides overflow. A huge later
        // row must not cause a false StackOverflow for a small incoming stack.
        let (_dir2, mut s2, a2, b2) = trade_fixture("trade-dup-stack");
        let a2_adena = trade_add_stack(&mut s2, a2, 57, 100, true);
        s2.conn
            .execute(
                "INSERT INTO items(selfId, name, amount, enchant, equipped, slot, characterId) \
                 VALUES (57, 'Adena', 10, 0, 0, 0, ?1)",
                params![b2],
            )
            .unwrap();
        let first = s2.conn.last_insert_rowid();
        s2.conn
            .execute(
                "INSERT INTO items(selfId, name, amount, enchant, equipped, slot, characterId) \
                 VALUES (57, 'Adena', ?1, 0, 0, 0, ?2)",
                params![MAX_STACK as i64 - 5, b2],
            )
            .unwrap();
        let second = s2.conn.last_insert_rowid();
        s2.settle_player_trade(
            a2,
            b2,
            &[trade_line(a2_adena, 57, 100, 0, true)],
            &[],
            100_000.0,
            100_000.0,
        )
        .unwrap();
        assert_eq!(trade_item_total(&s2, a2, 57), 0);
        assert_eq!(
            trade_item_rows(&s2, b2, 57),
            vec![(first, 110), (second, MAX_STACK as i64 - 5)]
        );

        // When the *first* row itself lacks headroom, the settlement is rejected
        // and rolled back instead of failing after outgoing removal.
        let (_dir3, mut s3, a3, b3) = trade_fixture("trade-dup-stack-overflow");
        let a3_adena = trade_add_stack(&mut s3, a3, 57, 100, true);
        s3.conn
            .execute(
                "INSERT INTO items(selfId, name, amount, enchant, equipped, slot, characterId) \
                 VALUES (57, 'Adena', ?1, 0, 0, 0, ?2)",
                params![MAX_STACK as i64 - 5, b3],
            )
            .unwrap();
        s3.conn
            .execute(
                "INSERT INTO items(selfId, name, amount, enchant, equipped, slot, characterId) \
                 VALUES (57, 'Adena', 10, 0, 0, 0, ?1)",
                params![b3],
            )
            .unwrap();
        assert_eq!(
            s3.settle_player_trade(
                a3,
                b3,
                &[trade_line(a3_adena, 57, 100, 0, true)],
                &[],
                100_000.0,
                100_000.0,
            )
            .unwrap_err(),
            PlayerTradeFailure::StackOverflow
        );
        assert_eq!(trade_item_total(&s3, a3, 57), 100);
        assert_eq!(trade_item_total(&s3, b3, 57), MAX_STACK as i64 - 5 + 10);
    }

    #[test]
    fn settle_player_trade_allows_valid_two_sided_adena_swap_and_rejects_net_overflow() {
        // Positive control: B holds 1.5B and offers 1.0B; A holds 1.6B and offers 1.6B.
        // Pre-outgoing B would exceed MAX_STACK (3.1B), but post-outgoing B nets to 2.1B.
        let (_dir, mut s, a_id, b_id) = trade_fixture("trade-two-sided-adena-ok");
        let a_adena = trade_add_stack(&mut s, a_id, 57, 1_600_000_000, true);
        let b_adena = trade_add_stack(&mut s, b_id, 57, 1_500_000_000, true);
        s.settle_player_trade(
            a_id,
            b_id,
            &[trade_line(a_adena, 57, 1_600_000_000, 0, true)],
            &[trade_line(b_adena, 57, 1_000_000_000, 0, true)],
            100_000.0,
            100_000.0,
        )
        .unwrap();
        assert_eq!(trade_item_total(&s, a_id, 57), 1_000_000_000);
        assert_eq!(trade_item_total(&s, b_id, 57), 2_100_000_000);

        // Negative control: A offers 1.7B -> B nets to 2.2B (> MAX_STACK) -> StackOverflow.
        let (_dir2, mut s2, a2, b2) = trade_fixture("trade-two-sided-adena-overflow");
        let a2_adena = trade_add_stack(&mut s2, a2, 57, 1_700_000_000, true);
        let b2_adena = trade_add_stack(&mut s2, b2, 57, 1_500_000_000, true);
        let err = s2
            .settle_player_trade(
                a2,
                b2,
                &[trade_line(a2_adena, 57, 1_700_000_000, 0, true)],
                &[trade_line(b2_adena, 57, 1_000_000_000, 0, true)],
                100_000.0,
                100_000.0,
            )
            .unwrap_err();
        assert_eq!(err, PlayerTradeFailure::StackOverflow);
        assert_eq!(trade_item_total(&s2, a2, 57), 1_700_000_000);
        assert_eq!(trade_item_total(&s2, b2, 57), 1_500_000_000);
    }

    #[test]
    fn settle_player_trade_rejects_items_changed_after_add() {
        let (_dir, mut s, a_id, b_id) = trade_fixture("trade-changed");
        let a_adena = trade_add_stack(&mut s, a_id, 57, 100, true);
        let a_potion = trade_add_stack(&mut s, a_id, 1060, 10, true);
        let a_dagger = trade_add_stack(&mut s, a_id, 10, 1, false);
        let b_adena = trade_add_stack(&mut s, b_id, 57, 50, true);
        let a_items = vec![
            trade_line(a_adena, 57, 30, 0, true),
            trade_line(a_potion, 1060, 5, 0, true),
            trade_line(a_dagger, 10, 1, 0, false),
        ];
        let b_items = vec![trade_line(b_adena, 57, 20, 0, true)];
        let assert_no_move = |s: &WorldStore| {
            assert_eq!(trade_item_total(s, a_id, 57), 100, "A Adena unchanged");
            assert_eq!(trade_item_total(s, a_id, 1060), 10, "A potions unchanged");
            assert_eq!(trade_item_total(s, b_id, 57), 50, "B Adena unchanged");
            assert_eq!(trade_item_total(s, b_id, 1060), 0);
        };

        // Deleted after add: ItemChanged, nothing moves.
        s.conn
            .execute("DELETE FROM items WHERE id = ?1", params![a_dagger])
            .unwrap();
        assert_eq!(
            s.settle_player_trade(a_id, b_id, &a_items, &b_items, 100_000.0, 100_000.0)
                .unwrap_err(),
            PlayerTradeFailure::ItemChanged
        );
        assert_no_move(&s);
        s.conn
            .execute(
                "INSERT INTO items(id, selfId, name, amount, enchant, equipped, slot, characterId) \
                 VALUES (?1, 10, 'Dagger', 1, 0, 0, 0, ?2)",
                params![a_dagger, a_id],
            )
            .unwrap();

        // Reduced below the offered count.
        s.conn
            .execute("UPDATE items SET amount = 29 WHERE id = ?1", params![a_adena])
            .unwrap();
        assert_eq!(
            s.settle_player_trade(a_id, b_id, &a_items, &b_items, 100_000.0, 100_000.0)
                .unwrap_err(),
            PlayerTradeFailure::ItemChanged
        );
        assert_eq!(trade_item_total(&s, b_id, 57), 50);
        s.conn
            .execute("UPDATE items SET amount = 100 WHERE id = ?1", params![a_adena])
            .unwrap();

        // Equipped after being offered.
        s.conn
            .execute("UPDATE items SET equipped = 1 WHERE id = ?1", params![a_dagger])
            .unwrap();
        assert_eq!(
            s.settle_player_trade(a_id, b_id, &a_items, &b_items, 100_000.0, 100_000.0)
                .unwrap_err(),
            PlayerTradeFailure::ItemChanged
        );
        assert_no_move(&s);
        assert_eq!(trade_item_total(&s, a_id, 10), 1);
        s.conn
            .execute("UPDATE items SET equipped = 0 WHERE id = ?1", params![a_dagger])
            .unwrap();

        // Enchant changed after being offered.
        s.conn
            .execute("UPDATE items SET enchant = 2 WHERE id = ?1", params![a_dagger])
            .unwrap();
        assert_eq!(
            s.settle_player_trade(a_id, b_id, &a_items, &b_items, 100_000.0, 100_000.0)
                .unwrap_err(),
            PlayerTradeFailure::ItemChanged
        );
        assert_no_move(&s);
        s.conn
            .execute("UPDATE items SET enchant = 0 WHERE id = ?1", params![a_dagger])
            .unwrap();

        // All original state restored: the settlement now succeeds.
        s.settle_player_trade(a_id, b_id, &a_items, &b_items, 100_000.0, 100_000.0)
            .unwrap();
        assert_eq!(trade_item_total(&s, a_id, 57), 90);
        assert_eq!(trade_item_total(&s, a_id, 1060), 5);
        assert_eq!(trade_item_total(&s, b_id, 57), 60);
        assert_eq!(trade_item_total(&s, b_id, 1060), 5);
        assert_eq!(trade_item_total(&s, b_id, 10), 1);
    }

    #[test]
    fn settle_player_trade_rolls_back_when_delivery_fails_mid_transaction() {
        let (_dir, mut s, a_id, b_id) = trade_fixture("trade-rollback");
        let a_adena = trade_add_stack(&mut s, a_id, 57, 10, true);
        // A's outgoing row is updated/deleted first; force the delivery INSERT
        // into B to fail so the whole transaction must roll back.
        s.conn
            .execute_batch(&format!(
                "CREATE TRIGGER fail_trade_delivery BEFORE INSERT ON items \
                 WHEN NEW.characterId = {b_id} \
                 BEGIN SELECT RAISE(ABORT, 'injected delivery failure'); END;"
            ))
            .unwrap();
        let err = s
            .settle_player_trade(
                a_id,
                b_id,
                &[trade_line(a_adena, 57, 10, 0, true)],
                &[],
                100_000.0,
                100_000.0,
            )
            .unwrap_err();
        assert_eq!(err, PlayerTradeFailure::Storage);
        assert_eq!(
            trade_item_rows(&s, a_id, 57),
            vec![(a_adena, 10)],
            "outgoing removal rolled back"
        );
        assert_eq!(trade_item_total(&s, b_id, 57), 0, "failed delivery inserted nothing");
    }

    #[test]
    fn settle_player_trade_rejects_invalid_specs_and_allows_empty_swap() {
        let (_dir, mut s, a_id, b_id) = trade_fixture("trade-invalid");
        let a_adena = trade_add_stack(&mut s, a_id, 57, 10, true);
        let a_daggers = trade_add_stack(&mut s, a_id, 10, 2, false);
        // Make one non-stackable row report amount 2 so the line-amount guard is
        // reached (normal non-stackable rows are one copy each).
        s.conn
            .execute("UPDATE items SET amount = 2 WHERE id = ?1", params![a_daggers])
            .unwrap();
        assert_eq!(
            s.settle_player_trade(a_id, a_id, &[], &[], 100_000.0, 100_000.0)
                .unwrap_err(),
            PlayerTradeFailure::InvalidTrade,
            "self trade"
        );
        assert_eq!(
            s.settle_player_trade(
                a_id,
                b_id,
                &[trade_line(a_adena, 57, 0, 0, true)],
                &[],
                100_000.0,
                100_000.0,
            )
            .unwrap_err(),
            PlayerTradeFailure::InvalidTrade,
            "zero amount"
        );
        assert_eq!(
            s.settle_player_trade(
                a_id,
                b_id,
                &[trade_line(a_adena, 0, 1, 0, true)],
                &[],
                100_000.0,
                100_000.0,
            )
            .unwrap_err(),
            PlayerTradeFailure::InvalidTrade,
            "zero self id"
        );
        assert_eq!(
            s.settle_player_trade(
                a_id,
                b_id,
                &[trade_line(a_adena, 57, 1, -1, true)],
                &[],
                100_000.0,
                100_000.0,
            )
            .unwrap_err(),
            PlayerTradeFailure::InvalidTrade,
            "negative expected enchant"
        );
        assert_eq!(
            s.settle_player_trade(
                a_id,
                b_id,
                &[trade_line(a_adena, 57, 1, 0, true), trade_line(a_adena, 57, 2, 0, true)],
                &[],
                100_000.0,
                100_000.0,
            )
            .unwrap_err(),
            PlayerTradeFailure::InvalidTrade,
            "duplicate object id"
        );
        assert_eq!(
            s.settle_player_trade(
                a_id,
                b_id,
                &[trade_line(a_daggers, 10, 2, 0, false)],
                &[],
                100_000.0,
                100_000.0,
            )
            .unwrap_err(),
            PlayerTradeFailure::InvalidTrade,
            "non-stackable amount must be 1"
        );
        s.conn
            .execute("UPDATE items SET amount = 1 WHERE id = ?1", params![a_daggers])
            .unwrap();
        assert_eq!(
            s.settle_player_trade(a_id, 999_999, &[], &[], 100_000.0, 100_000.0)
                .unwrap_err(),
            PlayerTradeFailure::Storage,
            "unknown character maps to Storage"
        );
        // C4 allows confirming an empty trade: a no-op settlement succeeds.
        s.settle_player_trade(a_id, b_id, &[], &[], 100_000.0, 100_000.0)
            .unwrap();
        assert_eq!(trade_item_total(&s, a_id, 57), 10);
        assert_eq!(trade_item_total(&s, a_id, 10), 2);
    }

    #[test]
    fn death_restore_rounding_percent_extremes_and_db_credit_semantics() {
        let dir = TempDirGuard::new("death_restore_edges");
        let world = Arc::new(LoadedWorldData::minimal_builtin());
        let (mut s, _) = WorldStore::open(&dir.db()).unwrap();
        s.set_world_data(Arc::clone(&world));
        s.ensure_account("headless_1", "pw").unwrap();
        let hero = s.create_character(spec("headless_1", "RestoreEdgeHero")).unwrap();
        s.record_experience(hero.id, 10, 55_000, 0, true).unwrap();
        let death_spec = || DeathExperienceApplySpec {
            character_id: hero.id,
            level: 10,
            exp_before_death: 55_000,
            exp_lost: 2_297,
            exp_after_death: 52_703,
            death_context: "{}".to_string(),
            penalty_applied_at: 10,
            sp: None,
            karma: None,
        };

        // Half tie: round(2297 * 50 / 100) = round(1148.5) = 1149.
        s.apply_death_experience(&death_spec()).unwrap();
        let half = s
            .restore_character_death_experience(hero.id, 50.0, 20, 78)
            .unwrap()
            .unwrap();
        assert_eq!((half.restored_exp, half.total_exp, half.level), (1_149, 53_852, 10));
        assert_eq!(s.character_by_id(hero.id).unwrap().exp, 53_852);

        // NaN clamps to 0% and consumes the entitlement.
        s.apply_death_experience(&death_spec()).unwrap();
        let nan = s
            .restore_character_death_experience(hero.id, f64::NAN, 30, 78)
            .unwrap()
            .unwrap();
        assert_eq!(nan.restore_percent, 0.0);
        assert_eq!((nan.restored_exp, nan.total_exp), (0, 52_703));
        assert_eq!(s.character_by_id(hero.id).unwrap().exp, 52_703);

        // +Infinity clamps to 100% like JS Math.min(100, Infinity); -25 clamps to 0.
        s.apply_death_experience(&death_spec()).unwrap();
        let inf = s
            .restore_character_death_experience(hero.id, f64::INFINITY, 40, 78)
            .unwrap()
            .unwrap();
        assert_eq!(inf.restore_percent, 100.0);
        assert_eq!((inf.restored_exp, inf.total_exp), (2_297, 55_000));
        assert_eq!(s.character_by_id(hero.id).unwrap().exp, 55_000);
        s.apply_death_experience(&death_spec()).unwrap();
        let negative = s
            .restore_character_death_experience(hero.id, -25.0, 45, 78)
            .unwrap()
            .unwrap();
        assert_eq!(negative.restore_percent, 0.0);
        assert_eq!((negative.restored_exp, negative.total_exp), (0, 52_703));

        // expBeforeDeath cap: current EXP 54900 while the row lost 2297. The DB
        // outcome restored_exp is the credited 2297; total_exp 55000 means the
        // applied delta is only 100 (matching Database.restoreCharacterDeathExperience
        // vs DeathExperience.calculateRestoration).
        s.apply_death_experience(&death_spec()).unwrap();
        s.record_experience(hero.id, 10, 54_900, 0, true).unwrap();
        let capped = s
            .restore_character_death_experience(hero.id, 100.0, 50, 78)
            .unwrap()
            .unwrap();
        assert_eq!((capped.restored_exp, capped.total_exp), (2_297, 55_000));
        assert_eq!(s.character_by_id(hero.id).unwrap().exp, 55_000);
    }

    #[test]
    fn death_entitlement_relogin_duplicate_nonpenalty_and_restore_once() {
        let dir = TempDirGuard::new("death_lifecycle_relogin");
        let world = Arc::new(LoadedWorldData::minimal_builtin());
        let db_path = dir.db();
        let hero_id = {
            let (mut s, _) = WorldStore::open(&db_path).unwrap();
            s.set_world_data(Arc::clone(&world));
            s.ensure_account("headless_1", "pw").unwrap();
            let hero = s.create_character(spec("headless_1", "ReloginHero")).unwrap();
            s.record_experience(hero.id, 10, 55_000, 0, true).unwrap();
            let spec = DeathExperienceApplySpec {
                character_id: hero.id,
                level: 10,
                exp_before_death: 55_000,
                exp_lost: 2_297,
                exp_after_death: 52_703,
                death_context: "{}".to_string(),
                penalty_applied_at: 10,
                sp: None,
                karma: None,
            };
            let applied = s.apply_death_experience(&spec).unwrap();
            assert!(!applied.duplicate);
            // A retried death on the pending row at the current EXP is a duplicate.
            let duplicate = s.apply_death_experience(&spec).unwrap();
            assert!(duplicate.duplicate);
            assert_eq!(s.character_by_id(hero.id).unwrap().exp, 52_703);
            hero.id
        };

        // Relogin: reopen the same SQLite file; the pending row and EXP persist.
        let (mut s, _) = WorldStore::open(&db_path).unwrap();
        s.set_world_data(Arc::clone(&world));
        let pending = s
            .fetch_character_death_experience(hero_id)
            .unwrap()
            .expect("pending row after relogin");
        assert!(pending.pending_restoration);
        assert_eq!(
            (pending.exp_before_death, pending.exp_lost, pending.exp_after_death),
            (55_000, 2_297, 52_703)
        );
        // Restore once after relogin: round(2297 * 40 / 100) = 919.
        let restored = s
            .restore_character_death_experience(hero_id, 40.0, 200, 78)
            .unwrap()
            .unwrap();
        assert_eq!((restored.restored_exp, restored.total_exp, restored.level), (919, 53_622, 10));
        // Restore twice: the entitlement is single-use.
        assert!(s
            .restore_character_death_experience(hero_id, 100.0, 250, 78)
            .unwrap()
            .is_none());
        // New death, then a non-penalized death clear: no EXP restoration and
        // no pending row; a later resurrection is a no-op.
        s.apply_death_experience(&DeathExperienceApplySpec {
            character_id: hero_id,
            level: 10,
            exp_before_death: 53_622,
            exp_lost: 2_297,
            exp_after_death: 51_325,
            death_context: "{}".to_string(),
            penalty_applied_at: 300,
            sp: None,
            karma: None,
        })
        .unwrap();
        assert!(s
            .clear_character_death_experience(hero_id, "lucky", 350)
            .unwrap());
        assert!(!s
            .clear_character_death_experience(hero_id, "lucky", 360)
            .unwrap());
        let cleared = s
            .fetch_character_death_experience(hero_id)
            .unwrap()
            .unwrap();
        assert!(!cleared.pending_restoration);
        assert_eq!(cleared.resolution_reason, "lucky");
        assert!(s
            .restore_character_death_experience(hero_id, 100.0, 400, 78)
            .unwrap()
            .is_none());
        let ch = s.character_by_id(hero_id).unwrap();
        assert_eq!((ch.level, ch.exp), (10, 51_325));
    }
    #[test]
    fn settle_player_trade_allows_overweight_give_away_and_weight_neutral_swap() {
        let (_dir, mut s, a_id, b_id) = trade_fixture("trade-overweight-give");
        // Builtin Dagger (10) mass 1160. A carries 2320 > its 1000 max load.
        let a_d1 = trade_add_stack(&mut s, a_id, 10, 1, false);
        let a_d2 = trade_add_stack(&mut s, a_id, 10, 1, false);
        // Giving one dagger away lowers load to 1160 <= max(1000, 2320).
        s.settle_player_trade(
            a_id,
            b_id,
            &[trade_line(a_d1, 10, 1, 0, false)],
            &[],
            1000.0,
            100_000.0,
        )
        .unwrap();
        assert_eq!(trade_item_rows(&s, a_id, 10), vec![(a_d2, 1)]);
        assert_eq!(trade_item_rows(&s, b_id, 10).len(), 1);

        // Both sides overloaded and swapping equal weight keep exactly their load.
        let (_dir2, mut s2, a2, b2) = trade_fixture("trade-overweight-swap");
        let a2_d1 = trade_add_stack(&mut s2, a2, 10, 1, false);
        let _a2_d2 = trade_add_stack(&mut s2, a2, 10, 1, false);
        let b2_d1 = trade_add_stack(&mut s2, b2, 10, 1, false);
        let _b2_d2 = trade_add_stack(&mut s2, b2, 10, 1, false);
        s2.settle_player_trade(
            a2,
            b2,
            &[trade_line(a2_d1, 10, 1, 0, false)],
            &[trade_line(b2_d1, 10, 1, 0, false)],
            1000.0,
            1000.0,
        )
        .unwrap();
        assert_eq!(trade_item_total(&s2, a2, 10), 2);
        assert_eq!(trade_item_total(&s2, b2, 10), 2);
    }

    #[test]
    fn settle_player_trade_allows_over_capacity_give_away() {
        let (_dir, mut s, a_id, b_id) = trade_fixture("trade-over-capacity-give");
        // 83 raw rows > 80-row cap; giving one dagger drops to 82 <= max(80, 83).
        let mut a_daggers = Vec::new();
        for _ in 0..83 {
            a_daggers.push(trade_add_stack(&mut s, a_id, 10, 1, false));
        }
        s.settle_player_trade(
            a_id,
            b_id,
            &[trade_line(a_daggers[0], 10, 1, 0, false)],
            &[],
            1_000_000.0,
            1_000_000.0,
        )
        .unwrap();
        assert_eq!(trade_item_rows(&s, a_id, 10).len(), 82);
        assert_eq!(trade_item_rows(&s, b_id, 10).len(), 1);

        // Duplicate stackable rows each count as a raw row: an 82-row bag with
        // two potion rows can give one whole potion row (81 remaining <= 82).
        let (_dir2, mut s2, a2, b2) = trade_fixture("trade-over-capacity-dup");
        for _ in 0..80 {
            trade_add_stack(&mut s2, a2, 10, 1, false);
        }
        let a_potion = trade_add_stack(&mut s2, a2, 1060, 2, true);
        let a_potion_dup = trade_add_stack(&mut s2, a2, 1060, 1, true);
        s2.settle_player_trade(
            a2,
            b2,
            &[trade_line(a_potion_dup, 1060, 1, 0, true)],
            &[],
            1_000_000.0,
            1_000_000.0,
        )
        .unwrap();
        assert_eq!(trade_item_rows(&s2, a2, 1060), vec![(a_potion, 2)]);
        assert_eq!(trade_item_total(&s2, b2, 1060), 1);
    }

    #[test]
    fn settle_player_trade_rejects_growing_overweight_or_over_capacity_state() {
        let (_dir, mut s, a_id, b_id) = trade_fixture("trade-overweight-grow");
        let _a1 = trade_add_stack(&mut s, a_id, 10, 1, false);
        let _a2 = trade_add_stack(&mut s, a_id, 10, 1, false);
        let b_dagger = trade_add_stack(&mut s, b_id, 10, 1, false);
        // A already carries 2320 > 1000; receiving another 1160 dagger -> 3480.
        assert_eq!(
            s.settle_player_trade(
                a_id,
                b_id,
                &[],
                &[trade_line(b_dagger, 10, 1, 0, false)],
                1000.0,
                100_000.0,
            )
            .unwrap_err(),
            PlayerTradeFailure::WeightLimit
        );
        assert_eq!(trade_item_rows(&s, a_id, 10).len(), 2);
        assert_eq!(trade_item_rows(&s, b_id, 10).len(), 1);

        // An 83-row bag giving one dagger but receiving two new stack kinds
        // would grow to 84 rows > max(80, 83).
        let (_dir2, mut s2, a2, b2) = trade_fixture("trade-overcapacity-grow");
        let mut a_daggers = Vec::new();
        for _ in 0..83 {
            a_daggers.push(trade_add_stack(&mut s2, a2, 10, 1, false));
        }
        let b_potion = trade_add_stack(&mut s2, b2, 1060, 1, true);
        let b_shot = trade_add_stack(&mut s2, b2, 1835, 1, true);
        assert_eq!(
            s2.settle_player_trade(
                a2,
                b2,
                &[trade_line(a_daggers[0], 10, 1, 0, false)],
                &[
                    trade_line(b_potion, 1060, 1, 0, true),
                    trade_line(b_shot, 1835, 1, 0, true),
                ],
                1_000_000.0,
                1_000_000.0,
            )
            .unwrap_err(),
            PlayerTradeFailure::SlotsFull
        );
        assert_eq!(trade_item_rows(&s2, a2, 10).len(), 83);
        assert_eq!(trade_item_total(&s2, b2, 1060), 1);
        assert_eq!(trade_item_total(&s2, b2, 1835), 1);
    }

    #[test]
    fn settle_player_trade_stacks_follow_delivery_target_keys() {
        // Receiver full at 80 rows with an enchant-0 potion row; an enchant-1
        // potion offer needs its own delivery row (81 > 80), so it is rejected.
        let (_dir, mut s, a_id, b_id) = trade_fixture("trade-enchant-mismatch");
        let a_enchant1 = trade_add_stack(&mut s, a_id, 1060, 1, true);
        s.conn
            .execute("UPDATE items SET enchant = 1 WHERE id = ?1", params![a_enchant1])
            .unwrap();
        trade_add_stack(&mut s, b_id, 10, 79, false);
        trade_add_stack(&mut s, b_id, 1060, 1, true);
        assert_eq!(
            s.settle_player_trade(
                a_id,
                b_id,
                &[trade_line(a_enchant1, 1060, 1, 1, true)],
                &[],
                100_000.0,
                100_000.0,
            )
            .unwrap_err(),
            PlayerTradeFailure::SlotsFull
        );
        assert_eq!(trade_item_total(&s, a_id, 1060), 1);
        assert_eq!(trade_item_total(&s, b_id, 1060), 1);

        // With a matching enchant-1 target the offer merges and is admitted.
        let (_dir2, mut s2, a2, b2) = trade_fixture("trade-enchant-merge");
        let a2_enchant1 = trade_add_stack(&mut s2, a2, 1060, 1, true);
        s2.conn
            .execute("UPDATE items SET enchant = 1 WHERE id = ?1", params![a2_enchant1])
            .unwrap();
        trade_add_stack(&mut s2, b2, 10, 79, false);
        let b2_target = trade_add_stack(&mut s2, b2, 1060, 1, true);
        s2.conn
            .execute("UPDATE items SET enchant = 1 WHERE id = ?1", params![b2_target])
            .unwrap();
        s2.settle_player_trade(
            a2,
            b2,
            &[trade_line(a2_enchant1, 1060, 1, 1, true)],
            &[],
            100_000.0,
            100_000.0,
        )
        .unwrap();
        assert_eq!(trade_item_rows(&s2, b2, 1060), vec![(b2_target, 2)]);
        assert_eq!(trade_item_total(&s2, a2, 1060), 0);

        // An equipped stackable row is not a delivery merge target: the
        // incoming potion needs a new row, so the full receiver is rejected.
        let (_dir3, mut s3, a3, b3) = trade_fixture("trade-equipped-target");
        let a3_potion = trade_add_stack(&mut s3, a3, 1060, 1, true);
        trade_add_stack(&mut s3, b3, 10, 79, false);
        let b3_potion = trade_add_stack(&mut s3, b3, 1060, 1, true);
        s3.conn
            .execute("UPDATE items SET equipped = 1 WHERE id = ?1", params![b3_potion])
            .unwrap();
        assert_eq!(
            s3.settle_player_trade(
                a3,
                b3,
                &[trade_line(a3_potion, 1060, 1, 0, true)],
                &[],
                100_000.0,
                100_000.0,
            )
            .unwrap_err(),
            PlayerTradeFailure::SlotsFull
        );
        assert_eq!(trade_item_total(&s3, b3, 1060), 1);
        assert_eq!(trade_item_total(&s3, a3, 1060), 1);
    }

    #[test]
    fn settle_player_trade_reports_capacity_before_weight_before_stack() {
        // A fails weight (gives Adena+potion, receives a 1160-mass dagger on a
        // 100 max load); B fails slots (80 daggers - 1 + two new stack kinds).
        let (_dir, mut s, a_id, b_id) = trade_fixture("trade-priority-slots-weight");
        let a_adena = trade_add_stack(&mut s, a_id, 57, 10, true);
        let a_potion = trade_add_stack(&mut s, a_id, 1060, 1, true);
        let b_dagger = trade_add_stack(&mut s, b_id, 10, 80, false);
        assert_eq!(
            s.settle_player_trade(
                a_id,
                b_id,
                &[
                    trade_line(a_adena, 57, 5, 0, true),
                    trade_line(a_potion, 1060, 1, 0, true),
                ],
                &[trade_line(b_dagger, 10, 1, 0, false)],
                100.0,
                100_000.0,
            )
            .unwrap_err(),
            PlayerTradeFailure::SlotsFull
        );
        assert_eq!(trade_item_total(&s, a_id, 57), 10);
        assert_eq!(trade_item_total(&s, a_id, 1060), 1);
        assert_eq!(trade_item_rows(&s, b_id, 10).len(), 80);

        // A fails stack overflow (Adena near MAX_STACK receives 100 more); B
        // fails weight (gives Adena, receives a 1160-mass dagger on a 100 max).
        let (_dir2, mut s2, a2, b2) = trade_fixture("trade-priority-weight-stack");
        let a2_adena = trade_add_stack(&mut s2, a2, 57, MAX_STACK as i64 - 5, true);
        let a2_dagger = trade_add_stack(&mut s2, a2, 10, 1, false);
        let _b2_dagger = trade_add_stack(&mut s2, b2, 10, 1, false);
        let b2_adena = trade_add_stack(&mut s2, b2, 57, 100, true);
        assert_eq!(
            s2.settle_player_trade(
                a2,
                b2,
                &[trade_line(a2_dagger, 10, 1, 0, false)],
                &[trade_line(b2_adena, 57, 100, 0, true)],
                100_000.0,
                100.0,
            )
            .unwrap_err(),
            PlayerTradeFailure::WeightLimit
        );
        assert_eq!(trade_item_total(&s2, a2, 57), MAX_STACK as i64 - 5);
        assert_eq!(trade_item_total(&s2, a2, 10), 1);
        assert_eq!(trade_item_total(&s2, b2, 57), 100);
        assert_eq!(trade_item_total(&s2, b2, 10), 1);
        assert_eq!(trade_item_rows(&s2, a2, 57), vec![(a2_adena, MAX_STACK as i64 - 5)]);
    }

    #[test]
    fn settle_player_trade_respects_dwarf_and_expanded_slot_limits() {
        // Dwarf race 4 has a 100-slot base: 102 rows giving one dagger drop to
        // 101 <= max(100, 102).
        let (_dir, mut s, a_id, b_id) = trade_fixture("trade-dwarf-slots");
        s.conn
            .execute("UPDATE characters SET race = 4 WHERE id = ?1", params![b_id])
            .unwrap();
        let mut b_daggers = Vec::new();
        for _ in 0..102 {
            b_daggers.push(trade_add_stack(&mut s, b_id, 10, 1, false));
        }
        s.settle_player_trade(
            a_id,
            b_id,
            &[],
            &[trade_line(b_daggers[0], 10, 1, 0, false)],
            1_000_000.0,
            1_000_000.0,
        )
        .unwrap();
        assert_eq!(trade_item_rows(&s, b_id, 10).len(), 101);
        assert_eq!(trade_item_rows(&s, a_id, 10).len(), 1);

        // Expand Inventory Lv2 (skill 1372) gives 80 + 12 = 92 slots: 95 rows
        // giving one dagger drop to 94 <= max(92, 95).
        let (_dir2, mut s2, a2, b2) = trade_fixture("trade-expand-slots");
        s2.conn
            .execute(
                "INSERT INTO skills (selfId, name, passive, level, characterId) \
                 VALUES (1372, 'Expand Inventory', 1, 2, ?1)",
                params![b2],
            )
            .unwrap();
        let mut b2_daggers = Vec::new();
        for _ in 0..95 {
            b2_daggers.push(trade_add_stack(&mut s2, b2, 10, 1, false));
        }
        s2.settle_player_trade(
            a2,
            b2,
            &[],
            &[trade_line(b2_daggers[0], 10, 1, 0, false)],
            1_000_000.0,
            1_000_000.0,
        )
        .unwrap();
        assert_eq!(trade_item_rows(&s2, b2, 10).len(), 94);
        assert_eq!(trade_item_rows(&s2, a2, 10).len(), 1);

        // The allowance is not unbounded: 94 rows receiving two new stack kinds
        // would grow to 96 > max(92, 94).
        let a_potion = trade_add_stack(&mut s2, a2, 1060, 1, true);
        let a_shot = trade_add_stack(&mut s2, a2, 1835, 1, true);
        assert_eq!(
            s2.settle_player_trade(
                a2,
                b2,
                &[
                    trade_line(a_potion, 1060, 1, 0, true),
                    trade_line(a_shot, 1835, 1, 0, true),
                ],
                &[],
                1_000_000.0,
                1_000_000.0,
            )
            .unwrap_err(),
            PlayerTradeFailure::SlotsFull
        );
        assert_eq!(trade_item_rows(&s2, b2, 10).len(), 94);
    }

}

#[cfg(test)]
mod native_persistence_tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_db(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "l2-native-persist-{tag}-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir.join("world.sqlite")
    }

    #[test]
    fn clan_bot_life_and_search_roundtrip() {
        let db = temp_db("clan");
        let (mut store, _) = WorldStore::open(&db).unwrap();
        let leader = store
            .create_bot_character(
                "bot_pop_1",
                "LeaderBot",
                0,
                0,
                0,
                5,
                (-70000, 250000, -3100),
                80.0,
                80.0,
                30.0,
                30.0,
            )
            .unwrap();
        let member = store
            .create_bot_character(
                "bot_pop_2",
                "MemberBot",
                4,
                0,
                53,
                5,
                (-70100, 250100, -3100),
                80.0,
                80.0,
                30.0,
                30.0,
            )
            .unwrap();
        assert!(leader >= 2_000_000 && member > leader);
        assert!(store.character_name_taken("leaderbot"));
        assert!(!store.character_name_taken("NoSuchBot"));

        let clan = store.create_clan("NativeTest", leader).unwrap();
        assert!(clan.id >= 6_000_000);
        assert!(store.add_clan_member(member, clan.id, 0).unwrap());
        assert_eq!(store.fetch_clan_members(clan.id).len(), 2);
        assert_eq!(store.clan_by_name("nativetest").unwrap().id, clan.id);
        assert_eq!(store.character_by_id(leader).unwrap().clan_id, clan.id);
        assert_eq!(store.search_characters("Leader", 10)[0].id, leader);

        store.set_clan_level(clan.id, 2).unwrap();
        assert_eq!(store.clan_by_id(clan.id).unwrap().level, 2);

        let bystander = store
            .create_bot_character(
                "bot_pop_3",
                "BystanderBot",
                4,
                0,
                53,
                5,
                (0, 0, 0),
                80.0,
                80.0,
                30.0,
                30.0,
            )
            .unwrap();
        store
            .conn
            .execute(
                "UPDATE characters SET title = 'KeepMe' WHERE id = ?1",
                params![bystander],
            )
            .unwrap();
        store
            .conn
            .execute(
                "UPDATE characters SET title = 'ClearLeader' WHERE id = ?1",
                params![leader],
            )
            .unwrap();
        store
            .conn
            .execute(
                "UPDATE characters SET title = 'ClearMe' WHERE id = ?1",
                params![member],
            )
            .unwrap();

        // Grant siege leader skills (246/247) before dissolving and verify atomic removal.
        store
            .upsert_skills(
                leader,
                &[
                    NewSkillSpec { self_id: 246, name: "Seal of Ruler".into(), passive: false, level: 1 },
                    NewSkillSpec { self_id: 247, name: "Build Headquarters".into(), passive: false, level: 1 },
                ],
            )
            .unwrap();
        let released = store.dissolve_clan(clan.id, leader).unwrap().unwrap();
        assert!(released.contains(&member));
        let leader_skills: Vec<i32> = store.skills_for_character(leader).into_iter().map(|s| s.0).collect();
        assert!(!leader_skills.contains(&246) && !leader_skills.contains(&247), "dissolve_clan must delete 246/247 atomically: {leader_skills:?}");
        assert!(store.clan_by_id(clan.id).is_none());
        let cleared_leader = store.character_by_id(leader).unwrap();
        assert_eq!(cleared_leader.clan_id, 0);
        assert_eq!(cleared_leader.title, "");
        let cleared = store.character_by_id(member).unwrap();
        assert_eq!(cleared.clan_id, 0);
        assert_eq!(cleared.clan_privileges, 0);
        assert_eq!(cleared.title, "");
        assert_eq!(store.character_by_id(bystander).unwrap().title, "KeepMe");

        // Clan war persistence lifecycle + dissolve cleanup (reuses `bystander` above).
        let c1 = store.create_clan("WarAlpha", leader).unwrap();
        let c2 = store.create_clan("WarBeta", member).unwrap();
        let c3 = store.create_clan("WarGamma", bystander).unwrap();
        assert_eq!(store.clan_war_outgoing_count(c1.id).unwrap(), 0);
        assert!(!store.has_clan_war(c1.id, c2.id).unwrap());
        assert!(store.declare_clan_war(c1.id, c2.id, 1234).unwrap());
        assert!(!store.declare_clan_war(c1.id, c2.id, 5678).unwrap());
        assert_eq!(store.clan_war_outgoing_count(c1.id).unwrap(), 1);
        assert!(store.has_clan_war(c1.id, c2.id).unwrap());
        assert!(!store.has_clan_war(c2.id, c1.id).unwrap());
        assert_eq!(store.fetch_all_clan_wars().unwrap(), vec![(c1.id, c2.id)]);
        assert!(store.stop_clan_war(c1.id, c2.id).unwrap());
        assert!(!store.stop_clan_war(c1.id, c2.id).unwrap());
        assert_eq!(store.clan_war_outgoing_count(c1.id).unwrap(), 0);
        assert!(store.declare_clan_war(c1.id, c2.id, 2000).unwrap());
        assert!(store.declare_clan_war(c2.id, c1.id, 2001).unwrap());
        assert!(store.declare_clan_war(c2.id, c3.id, 2002).unwrap());
        let _ = store.dissolve_clan(c1.id, leader).unwrap().unwrap();
        assert_eq!(store.fetch_all_clan_wars().unwrap(), vec![(c2.id, c3.id)]);
        assert!(store.declare_clan_war(c2.id, c3.id, 2002).is_ok());
        assert!(store.declare_clan_war(c3.id, c2.id, 5000).unwrap());
        let expired = store.expire_clan_wars_where(|started_at| started_at <= 3000).unwrap();
        assert_eq!(expired, vec![(c2.id, c3.id)]);
        assert_eq!(store.fetch_all_clan_wars().unwrap(), vec![(c3.id, c2.id)]);
        assert!(store.stop_clan_war(c3.id, c2.id).unwrap());

        let row = BotLifeRow {
            character_id: member,
            account_name: "bot_pop_2".to_string(),
            character_name: "MemberBot".to_string(),
            level: 5,
            class_id: 53,
            exp: 100,
            sp: 20,
            adena: 1234,
            home_region: Some("dwarf".to_string()),
            current_region: Some("Dwarven Village".to_string()),
            spot_id: Some("native_spot_1".to_string()),
            activity: "hunting".to_string(),
            phase: "cold".to_string(),
            loc_x: -70100,
            loc_y: 250100,
            loc_z: -3100,
            hp: 80.0,
            max_hp: 80.0,
            mp: 30.0,
            max_mp: 30.0,
            party_id: None,
            stats_json: "{}".to_string(),
            activity_started_at: Some(100),
            next_resolve_at: Some(200),
            last_resolved_at: Some(150),
            updated_at: 123,
        };
        store.upsert_bot_life_states(std::slice::from_ref(&row)).unwrap();
        let loaded = store.load_bot_life_states();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].adena, 1234);
        assert_eq!(loaded[0].class_id, 53);
        assert_eq!(loaded[0].activity_started_at, Some(100));
        assert_eq!(loaded[0].next_resolve_at, Some(200));
        assert_eq!(loaded[0].last_resolved_at, Some(150));
        assert_eq!(store.character_by_id(member).unwrap().class_id, 53);
        let mut updated = row.clone();
        updated.level = 7;
        updated.adena = 4321;
        // A bot-life batch carrying a promoted class mirrors it into characters.classId.
        updated.class_id = 56;
        // Preserves existing activityStartedAt across resolve ticks while advancing lastResolvedAt/nextResolveAt.
        updated.activity_started_at = Some(300);
        updated.next_resolve_at = Some(600);
        updated.last_resolved_at = Some(450);
        store.upsert_bot_life_states(&[updated.clone()]).unwrap();
        let loaded = store.load_bot_life_states();
        assert_eq!(loaded[0].level, 7);
        assert_eq!(loaded[0].adena, 4321);
        assert_eq!(loaded[0].class_id, 56);
        assert_eq!(loaded[0].activity_started_at, Some(100));
        assert_eq!(loaded[0].next_resolve_at, Some(600));
        assert_eq!(loaded[0].last_resolved_at, Some(450));
        // Activity change resets activityStartedAt when a new timestamp is supplied.
        let mut transitioned = updated;
        transitioned.activity = "siege".to_string();
        transitioned.activity_started_at = Some(700);
        store.upsert_bot_life_states(&[transitioned]).unwrap();
        let loaded = store.load_bot_life_states();
        assert_eq!(loaded[0].activity_started_at, Some(700));
        // None values preserve stored timestamps instead of clearing them.
        let mut partial = loaded[0].clone();
        partial.activity_started_at = None;
        partial.next_resolve_at = None;
        partial.last_resolved_at = None;
        store.upsert_bot_life_states(&[partial]).unwrap();
        let loaded = store.load_bot_life_states();
        assert_eq!(loaded[0].activity_started_at, Some(700));
        assert_eq!(loaded[0].next_resolve_at, Some(600));
        assert_eq!(loaded[0].last_resolved_at, Some(450));
        assert_eq!(store.character_by_id(member).unwrap().class_id, 56);
        let _ = fs::remove_file(&db);
    }

    #[test]
    fn raid_boss_state_roundtrip_persists_and_deletes() {
        let db = temp_db("raid_boss_state");
        let (store, _) = WorldStore::open(&db).unwrap();
        assert!(store.load_raid_boss_respawns().unwrap().is_empty());
        store.save_raid_boss_respawn(12001, 1_700_000_000_000, 1_699_999_000_000).unwrap();
        store.save_raid_boss_respawn(12052, 1_700_010_000_000, 1_699_999_000_000).unwrap();
        // Upsert updates existing deadline.
        store.save_raid_boss_respawn(12001, 1_700_020_000_000, 1_699_999_500_000).unwrap();
        let mut loaded = store.load_raid_boss_respawns().unwrap();
        loaded.sort_by_key(|(id, _)| *id);
        assert_eq!(loaded, vec![(12001, 1_700_020_000_000), (12052, 1_700_010_000_000)]);
        drop(store);
        // Survives reopen (server restart).
        let (reopened, _) = WorldStore::open(&db).unwrap();
        let mut loaded2 = reopened.load_raid_boss_respawns().unwrap();
        loaded2.sort_by_key(|(id, _)| *id);
        assert_eq!(loaded2, vec![(12001, 1_700_020_000_000), (12052, 1_700_010_000_000)]);
        reopened.delete_raid_boss_respawn(12001).unwrap();
        assert_eq!(reopened.load_raid_boss_respawns().unwrap(), vec![(12052, 1_700_010_000_000)]);
        let _ = fs::remove_file(&db);
    }

    #[test]
    fn castle_siege_registrations_roundtrip_without_clobbering_other_fields() {
        let db = std::env::temp_dir().join(format!("l2_siege_regs_{}.sqlite", std::process::id()));
        let _ = fs::remove_file(&db);
        let (mut store, _) = WorldStore::open(&db).unwrap();
        store
            .save_castle_ownership_atomic(1, 77, &[11, 22], Some(11), Some(999_000), false)
            .unwrap();
        store
            .save_castle_finance(&[CastleFinanceUpdate {
                castle_id: 1,
                tax_percent: 12,
                treasury: 5000,
            }])
            .unwrap();
        let regs = vec![
            (101i64, "attacker".to_string()),
            (102i64, "defender".to_string()),
            (103i64, "defender_pending".to_string()),
        ];
        store.save_castle_siege_registrations(1, &regs).unwrap();
        let loaded = store.load_castle_siege_registrations().unwrap();
        assert_eq!(loaded.get(&1), Some(&regs));
        // Existing ownership and residence fields stay intact.
        let ownership = store.load_castle_ownership().unwrap();
        let own = ownership.iter().find(|r| r.castle_id == 1).unwrap();
        assert_eq!(own.owner_clan_id, 77);
        assert_eq!(own.former_owners, vec![11, 22]);
        assert_eq!(own.original_owner, Some(11));
        assert_eq!(own.battle_ends_at, Some(999_000));
        store.clear_castle_battle_owners(1).unwrap();
        let after_clear = store.load_castle_ownership().unwrap();
        let cleared = after_clear.iter().find(|r| r.castle_id == 1).unwrap();
        assert_eq!(cleared.owner_clan_id, 77);
        assert!(cleared.former_owners.is_empty());
        assert_eq!(cleared.original_owner, None);
        assert_eq!(cleared.battle_ends_at, None);
        assert_eq!(store.load_castle_siege_registrations().unwrap().get(&1), Some(&regs));
        let hv_db = temp_db("harvester-tax");
        let (mut hv_store, _) = WorldStore::open(&hv_db).unwrap();
        let hv_buyer = hv_store
            .create_bot_character("harv_acc", "HarvBuyer", 0, 0, 0, 10, (0, 0, 0), 100.0, 100.0, 50.0, 50.0)
            .unwrap();
        hv_store
            .add_item(
                hv_buyer,
                AddItemSpec { self_id: 57, name: "Adena".into(), amount: 5_000, enchant: 0, slot: 0, stackable: true },
            )
            .unwrap();
        let (_, treas_after) = hv_store.manor_buy_harvester(hv_buyer, 9, 5125, 500, 0, 0.0).unwrap();
        assert_eq!(treas_after, 500);
        let hv_fin = hv_store.load_castle_finance().unwrap();
        let c9 = hv_fin.iter().find(|r| r.castle_id == 9).expect("castle 9 finance row");
        assert_eq!(c9.tax_percent, l2_siege_core::tax::STARTING_TAX_PCT, "manor_buy_harvester must not zero default 15% tax");
        assert_eq!(c9.treasury, 500);
        let _ = fs::remove_file(&hv_db);
        let finance = store.load_castle_finance().unwrap();
        let fin = finance.iter().find(|r| r.castle_id == 1).unwrap();
        assert_eq!(fin.tax_percent, 12);
        assert_eq!(fin.treasury, 5000);
        // Clearing registrations removes the entry cleanly.
        store.save_castle_siege_registrations(1, &[]).unwrap();
        assert!(store.load_castle_siege_registrations().unwrap().is_empty());
        let _ = fs::remove_file(&db);
    }

    #[test]
    fn load_castle_finance_defaults_missing_residence_tax_to_starting_pct() {
        struct DbGuard(std::path::PathBuf);
        impl Drop for DbGuard {
            fn drop(&mut self) {
                let _ = fs::remove_file(&self.0);
                let _ = fs::remove_file(self.0.with_extension("sqlite-wal"));
                let _ = fs::remove_file(self.0.with_extension("sqlite-shm"));
            }
        }
        let db = DbGuard(std::env::temp_dir().join(format!(
            "l2_castle_finance_default_{}.sqlite",
            std::process::id()
        )));
        let _ = fs::remove_file(&db.0);
        let (mut store, _) = WorldStore::open(&db.0).unwrap();

        // Siege registration writes `castle_sieges.state` without a `residence` object.
        store
            .save_castle_siege_registrations(1, &[(77, "attacker".to_string())])
            .unwrap();
        let after_reg = store.load_castle_finance().unwrap();
        assert_eq!(
            after_reg,
            vec![CastleFinanceRow {
                castle_id: 1,
                tax_percent: l2_siege_core::tax::STARTING_TAX_PCT,
                treasury: 0,
            }]
        );

        // Seal of Ruler ownership transfer also persists without creating `residence`.
        store
            .save_castle_ownership_with_reg_atomic(1, 77, &[], None, None, false, Some(77))
            .unwrap();
        drop(store);

        let (mut reopened, _) = WorldStore::open(&db.0).unwrap();
        assert_eq!(
            reopened.load_castle_finance().unwrap(),
            vec![CastleFinanceRow {
                castle_id: 1,
                tax_percent: l2_siege_core::tax::STARTING_TAX_PCT,
                treasury: 0,
            }]
        );

        // Residence object with treasury but no `tax` still defaults tax to 15%.
        {
            let conn = Connection::open(&db.0).unwrap();
            conn.execute(
                "INSERT INTO castle_sieges (castleId, state) VALUES (2, ?1)",
                params![r#"{"ownerClanId":88,"residence":{"treasury":50}}"#],
            )
            .unwrap();
        }
        // Positive control: explicit 0% tax must remain 0% across restart.
        reopened
            .save_castle_finance(&[CastleFinanceUpdate {
                castle_id: 1,
                tax_percent: 0,
                treasury: 123,
            }])
            .unwrap();
        drop(reopened);

        let (reopened2, _) = WorldStore::open(&db.0).unwrap();
        assert_eq!(
            reopened2.load_castle_finance().unwrap(),
            vec![
                CastleFinanceRow {
                    castle_id: 1,
                    tax_percent: 0,
                    treasury: 123,
                },
                CastleFinanceRow {
                    castle_id: 2,
                    tax_percent: l2_siege_core::tax::STARTING_TAX_PCT,
                    treasury: 50,
                },
            ]
        );
    }

    #[test]
    fn afk_trade_persistence_relocation_and_atomic_settlement_work() {
        struct DbGuard(std::path::PathBuf);
        impl Drop for DbGuard {
            fn drop(&mut self) {
                let _ = fs::remove_file(&self.0);
                let _ = fs::remove_file(self.0.with_extension("sqlite-wal"));
                let _ = fs::remove_file(self.0.with_extension("sqlite-shm"));
            }
        }
        let db = std::env::temp_dir().join(format!("l2_afk_trade_persistence_{}.sqlite", std::process::id()));
        let _guard = DbGuard(db.clone());
        let _ = fs::remove_file(&db);
        let (mut store, _) = WorldStore::open(&db).unwrap();
        let now = 10_000_000i64;
        let bot_id = store
            .create_bot_character(
                "bot_persist_1",
                "PersistBot1",
                4,
                0,
                56,
                40,
                (81920, 148600, -3466),
                900.0,
                900.0,
                400.0,
                400.0,
            )
            .unwrap();
        store.ensure_account("headless_1", "pw").unwrap();
        let player_id = store
            .create_character(NewCharacterSpec {
                username: "headless_1".to_string(),
                name: "PersistPlayer1".to_string(),
                class_id: 0,
                race: 0,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 10,
                hp: 500.0,
                max_hp: 500.0,
                mp: 200.0,
                max_mp: 200.0,
                cp: 100.0,
                max_cp: 100.0,
                loc_x: 81200,
                loc_y: 147900,
                loc_z: -3466,
                starter_items: vec![NewItemSpec {
                    self_id: l2_world_data::ADENA_ITEM_ID,
                    name: "Adena".to_string(),
                    amount: 1_000,
                    equipped: false,
                    slot: 0,
                    class1: 0,
                    class2: 0,
                }],
                starter_skills: Vec::new(),
                starter_shortcuts: Vec::new(),
            })
            .unwrap()
            .id;

        let (bot_shop_id, player_shop_id, ad_shop_id, l1_id, l2_id) = {
            let conn = rusqlite::Connection::open(&db).unwrap();
            conn.execute(
                "INSERT INTO bot_life_state (characterId, accountName, characterName, level, exp, sp, adena, homeRegion, currentRegion, spotId, activity, phase, locX, locY, locZ, hp, maxHp, mp, maxMp, statsJson, updatedAt)
                 VALUES (?1, 'bot_persist_1', 'PersistBot1', 40, 15422851, 0, 0, 'dwarf', 'Giran', 's', 'merchant', 'cold', 81920, 148600, -3466, 900, 900, 400, 400, '{}', ?2)",
                params![bot_id, now],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO afk_trade_shops (ownerId, storeType, status, title, town, locX, locY, locZ, head, appearanceJson, packageSale, escrowAdena, revision, createdAt, updatedAt, kind, expiresAt)
                 VALUES (?1, 1, 'active', 'BotSell', 'Giran', 81920, 148600, -3466, 0, '{}', 0, 0, 1, ?2, ?2, 'shop', 0)",
                params![bot_id, now],
            )
            .unwrap();
            let bsid = conn.last_insert_rowid();
            conn.execute(
                "INSERT INTO afk_trade_lines (shopId, sourceObjectId, selfId, name, count, initialCount, price, enchant, slot, stackable, createdAt, updatedAt)
                 VALUES (?1, 10, 1, 'Short Sword', 2, 2, 200, 0, 0, 0, ?2, ?2)",
                params![bsid, now],
            )
            .unwrap();
            let line1 = conn.last_insert_rowid();
            conn.execute(
                "INSERT INTO afk_trade_lines (shopId, sourceObjectId, selfId, name, count, initialCount, price, enchant, slot, stackable, createdAt, updatedAt)
                 VALUES (?1, 11, 1864, 'Stem', 3, 3, 100, 0, 0, 1, ?2, ?2)",
                params![bsid, now],
            )
            .unwrap();
            let line2 = conn.last_insert_rowid();
            conn.execute(
                "INSERT INTO afk_trade_shops (ownerId, storeType, status, title, town, locX, locY, locZ, head, appearanceJson, packageSale, escrowAdena, revision, createdAt, updatedAt, kind, expiresAt)
                 VALUES (?1, 1, 'active', 'PlayerSell', 'Giran', 81200, 147900, -3466, 0, '{}', 0, 0, 1, ?2, ?2, 'shop', 0)",
                params![player_id, now],
            )
            .unwrap();
            let psid = conn.last_insert_rowid();
            conn.execute(
                "INSERT INTO afk_trade_lines (shopId, selfId, name, count, initialCount, price, enchant, slot, stackable, createdAt, updatedAt)
                 VALUES (?1, 1864, 'PlayerStem', 2, 2, 100, 0, 0, 1, ?2, ?2)",
                params![psid, now],
            )
            .unwrap();
            let bot2_id = store
                .create_bot_character(
                    "bot_persist_2",
                    "PersistBot2",
                    4,
                    0,
                    56,
                    40,
                    (81200, 147900, -3466),
                    900.0,
                    900.0,
                    400.0,
                    400.0,
                )
                .unwrap();
            conn.execute(
                "INSERT INTO afk_trade_shops (ownerId, storeType, status, title, town, locX, locY, locZ, head, appearanceJson, packageSale, escrowAdena, revision, createdAt, updatedAt, kind, expiresAt)
                 VALUES (?1, 1, 'active', 'SellAd', 'Giran', 81200, 147900, -3466, 0, '{}', 0, 0, 1, ?2, ?2, 'sell_ad', 0)",
                params![bot2_id, now],
            )
            .unwrap();
            let asid = conn.last_insert_rowid();
            (bsid, psid, asid, line1, line2)
        };

        assert!(!store.has_world_meta("giranShopDistributionV1").unwrap());
        let shops = store.load_active_afk_trade_shops().unwrap();
        assert!(shops.iter().any(|s| s.id == bot_shop_id && s.lines.len() == 2));
        assert!(shops.iter().any(|s| s.id == player_shop_id));
        assert!(!shops.iter().any(|s| s.id == ad_shop_id), "kind != 'shop' must be excluded");

        // Negative controls for relocate_bot_afk_trade_shops:
        // 1) player-owned shop refused, 2) revision mismatch refused, 3) non-Giran refused.
        assert_eq!(
            store
                .relocate_bot_afk_trade_shops(
                    "Giran",
                    &[AfkShopPlacement {
                        id: player_shop_id,
                        owner_id: player_id,
                        expected_revision: 1,
                        loc_x: 81500,
                        loc_y: 148000,
                        loc_z: -3466,
                    }],
                    "giranShopDistributionV1",
                    now,
                )
                .unwrap(),
            (true, 0)
        );
        assert_eq!(
            store
                .relocate_bot_afk_trade_shops(
                    "Giran",
                    &[AfkShopPlacement {
                        id: bot_shop_id,
                        owner_id: bot_id,
                        expected_revision: 99,
                        loc_x: 81500,
                        loc_y: 148000,
                        loc_z: -3466,
                    }],
                    "giranShopDistributionV1",
                    now,
                )
                .unwrap(),
            (true, 0)
        );
        // 3) non-Giran town guard: passing "Dion" for a Giran shop must skip cleanly.
        assert_eq!(
            store
                .relocate_bot_afk_trade_shops(
                    "Dion",
                    &[AfkShopPlacement {
                        id: bot_shop_id,
                        owner_id: bot_id,
                        expected_revision: 1,
                        loc_x: 16800,
                        loc_y: 144700,
                        loc_z: -2900,
                    }],
                    "giranShopDistributionV1",
                    now,
                )
                .unwrap(),
            (true, 0)
        );
        assert!(!store.has_world_meta("giranShopDistributionV1").unwrap());

        // Valid relocation updates afk_trade_shops, bot_life_state, characters, and marker atomically.
        assert_eq!(
            store
                .relocate_bot_afk_trade_shops(
                    "Giran",
                    &[AfkShopPlacement {
                        id: bot_shop_id,
                        owner_id: bot_id,
                        expected_revision: 1,
                        loc_x: 82500,
                        loc_y: 149200,
                        loc_z: -3466,
                    }],
                    "giranShopDistributionV1",
                    now + 100,
                )
                .unwrap(),
            (false, 1)
        );
        assert!(store.has_world_meta("giranShopDistributionV1").unwrap());
        {
            let conn = rusqlite::Connection::open(&db).unwrap();
            let life_xy: (i32, i32) = conn
                .query_row("SELECT locX, locY FROM bot_life_state WHERE characterId = ?1", [bot_id], |r| Ok((r.get(0)?, r.get(1)?)))
                .unwrap();
            let char_xy: (i32, i32) = conn
                .query_row("SELECT locX, locY FROM characters WHERE id = ?1", [bot_id], |r| Ok((r.get(0)?, r.get(1)?)))
                .unwrap();
            assert_eq!(life_xy, (82500, 149200));
            assert_eq!(char_xy, (82500, 149200));
        }

        // Atomic failure test: second line debit exceeds stock -> Adena and non-stackable item roll back completely!
        let err = store.settle_bot_afk_sell_store(
            player_id,
            bot_id,
            bot_shop_id,
            2,
            500,
            &[(l1_id, 2), (l2_id, 99)],
            &[
                AddItemSpec {
                    self_id: 1,
                    name: "Short Sword".to_string(),
                    amount: 2,
                    enchant: 0,
                    slot: 0,
                    stackable: false,
                },
                AddItemSpec {
                    self_id: 1864,
                    name: "Stem".to_string(),
                    amount: 1,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            ],
            false,
            now + 200,
        );
        assert!(err.is_err(), "oversold line must fail atomic transaction");
        let after_fail = store.character_by_id(player_id).unwrap();
        assert_eq!(
            after_fail.items.len(),
            1,
            "failed atomic sell must not leave partial non-stackable items: {:?}",
            after_fail.items
        );
        assert_eq!(after_fail.items[0].self_id, l2_world_data::ADENA_ITEM_ID);
        assert_eq!(after_fail.items[0].amount, 1_000, "Adena must be untouched on rollback");

        // Valid multi-line atomic sell bumps revision by exactly 1 and persists bot Adena.
        let new_rev = store
            .settle_bot_afk_sell_store(
                player_id,
                bot_id,
                bot_shop_id,
                2,
                500,
                &[(l1_id, 2), (l2_id, 1)],
                &[
                    AddItemSpec {
                        self_id: 1,
                        name: "Short Sword".to_string(),
                        amount: 2,
                        enchant: 0,
                        slot: 0,
                        stackable: false,
                    },
                    AddItemSpec {
                        self_id: 1864,
                        name: "Stem".to_string(),
                        amount: 1,
                        enchant: 0,
                        slot: 0,
                        stackable: true,
                    },
                ],
                false,
                now + 300,
            )
            .unwrap();
        assert_eq!(new_rev, 3, "multi-line settlement must bump revision once");

        // Direct settle_bot_afk_buy_store tests: guards & atomic rollback.
        let (buy_shop_id, buy_l1, buy_l2, stem_id) = {
            let conn = rusqlite::Connection::open(&db).unwrap();
            conn.execute("UPDATE afk_trade_shops SET status = 'closed' WHERE id = ?1", [bot_shop_id]).unwrap();
            conn.execute(
                "INSERT INTO afk_trade_shops (ownerId, storeType, status, title, town, locX, locY, locZ, head, appearanceJson, packageSale, escrowAdena, revision, createdAt, updatedAt, kind, expiresAt)
                 VALUES (?1, 3, 'active', 'BotBuy', 'Giran', 82500, 149200, -3466, 0, '{}', 0, 500, 1, ?2, ?2, 'shop', 0)",
                params![bot_id, now],
            )
            .unwrap();
            let sid = conn.last_insert_rowid();
            conn.execute(
                "INSERT INTO afk_trade_lines (shopId, selfId, name, count, initialCount, price, enchant, slot, stackable, createdAt, updatedAt)
                 VALUES (?1, 1864, 'Stem', 2, 2, 100, 0, 0, 1, ?2, ?2)",
                params![sid, now],
            )
            .unwrap();
            let bl1 = conn.last_insert_rowid();
            conn.execute(
                "INSERT INTO afk_trade_lines (shopId, selfId, name, count, initialCount, price, enchant, slot, stackable, createdAt, updatedAt)
                 VALUES (?1, 1865, 'Varnish', 1, 1, 200, 0, 0, 1, ?2, ?2)",
                params![sid, now],
            )
            .unwrap();
            let bl2 = conn.last_insert_rowid();
            let item_id: i64 = conn
                .query_row(
                    "SELECT id FROM items WHERE characterId = ?1 AND selfId = 1864 LIMIT 1",
                    [player_id],
                    |r| r.get(0),
                )
                .unwrap();
            (sid, bl1, bl2, item_id)
        };
        // Reject escrow overdraft.
        assert!(store
            .settle_bot_afk_buy_store(player_id, bot_id, buy_shop_id, 1, 600, 600, 0, &[(buy_l1, 1)], &[(stem_id, 1864, 0, 1, true)], false, now + 400)
            .is_err());
        // Reject enchant mismatch.
        assert!(store
            .settle_bot_afk_buy_store(player_id, bot_id, buy_shop_id, 1, 100, 100, 0, &[(buy_l1, 1)], &[(stem_id, 1864, 3, 1, true)], false, now + 400)
            .is_err());
        // Reject second-line rollback (leaves stem & Adena untouched).
        assert!(store
            .settle_bot_afk_buy_store(player_id, bot_id, buy_shop_id, 1, 100, 100, 0, &[(buy_l1, 1), (buy_l2, 99)], &[(stem_id, 1864, 0, 1, true)], false, now + 400)
            .is_err());
        let stem_still = store
            .character_by_id(player_id)
            .unwrap()
            .items
            .into_iter()
            .find(|it| it.id == stem_id)
            .unwrap();
        assert_eq!(stem_still.amount, 1, "rolled-back buy store must preserve seller item");
        // Valid fill using escrow + wallet debit persists atomically, then close_shop=true closes cleanly.
        let b_rev = store
            .settle_bot_afk_buy_store(player_id, bot_id, buy_shop_id, 1, 100, 50, 50, &[(buy_l1, 1)], &[(stem_id, 1864, 0, 1, true)], true, now + 500)
            .unwrap();
        assert_eq!(b_rev, 2);
        {
            let conn = rusqlite::Connection::open(&db).unwrap();
            let (escrow, rev, status, closed_at): (i64, i64, String, Option<i64>) = conn
                .query_row("SELECT escrowAdena, revision, status, closedAt FROM afk_trade_shops WHERE id = ?1", [buy_shop_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
                .unwrap();
            let (bot_adena, bot_act): (i64, String) = conn
                .query_row("SELECT adena, activity FROM bot_life_state WHERE characterId = ?1", [bot_id], |r| Ok((r.get(0)?, r.get(1)?)))
                .unwrap();
            assert_eq!((escrow, rev, bot_adena), (450, 2, 450));
            assert_eq!(status, "filled");
            assert!(closed_at.is_some());
            assert_eq!(bot_act, "resting");
            let bot_stem: i64 = conn
                .query_row(
                    "SELECT COALESCE(SUM(amount), 0) FROM items WHERE characterId = ?1 AND selfId = 1864",
                    [bot_id],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(bot_stem, 1, "bot buy store must credit purchased item to bot inventory");
        }

        // Malformed-line quarantine test: corrupt shop is dropped whole while sibling shop still loads.
        let pet_bot_id = store
            .create_bot_character(
                "bot_persist_pet",
                "PersistPetBot",
                4,
                0,
                56,
                40,
                (81210, 147900, -3466),
                900.0,
                900.0,
                400.0,
                400.0,
            )
            .unwrap();
        {
            let conn = rusqlite::Connection::open(&db).unwrap();
            conn.execute(
                "INSERT INTO afk_trade_shops (ownerId, storeType, status, title, town, locX, locY, locZ, head, appearanceJson, packageSale, escrowAdena, revision, createdAt, updatedAt, kind, expiresAt)
                 VALUES (?1, 1, 'active', 'CorruptShop', 'Giran', 81200, 147900, -3466, 0, '{}', 1, 0, 1, ?2, ?2, 'shop', 0)",
                params![bot_id, now],
            )
            .unwrap();
            let bad_sid = conn.last_insert_rowid();
            conn.execute(
                "INSERT INTO afk_trade_lines (shopId, selfId, name, count, initialCount, price, enchant, slot, stackable, createdAt, updatedAt)
                 VALUES (?1, 1864, 'GoodLine', 1, 1, 100, 0, 0, 1, ?2, ?2)",
                params![bad_sid, now],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO afk_trade_lines (shopId, selfId, name, count, initialCount, price, enchant, slot, stackable, createdAt, updatedAt)
                 VALUES (?1, -5, 'BadSelfIdLine', 1, 1, 100, 0, 0, 1, ?2, ?2)",
                params![bad_sid, now],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO afk_trade_shops (ownerId, storeType, status, title, town, locX, locY, locZ, head, appearanceJson, packageSale, escrowAdena, revision, createdAt, updatedAt, kind, expiresAt)
                 VALUES (?1, 1, 'active', 'PetDataShop', 'Giran', 81210, 147900, -3466, 0, '{}', 0, 0, 1, ?2, ?2, 'shop', 0)",
                params![pet_bot_id, now],
            )
            .unwrap();
            let pet_sid = conn.last_insert_rowid();
            conn.execute(
                "INSERT INTO afk_trade_lines (shopId, selfId, name, count, initialCount, price, enchant, slot, stackable, petData, createdAt, updatedAt)
                 VALUES (?1, 2375, 'Wolf Collar', 1, 1, 1000, 0, 0, 0, '{\"level\":15}', ?2, ?2)",
                params![pet_sid, now],
            )
            .unwrap();
        }
        let reloaded = store.load_active_afk_trade_shops().unwrap();
        let corrupt_row = reloaded.iter().find(|s| s.title == "CorruptShop").expect("quarantined row retained");
        assert!(corrupt_row.corrupt && corrupt_row.lines.is_empty(), "corrupt shop must be quarantined whole");
        let pet_row = reloaded.iter().find(|s| s.title == "PetDataShop").expect("petData row retained");
        assert!(pet_row.corrupt && pet_row.lines.is_empty(), "petData line must quarantine shop whole");
        let sibling_row = reloaded.iter().find(|s| s.id == player_shop_id).expect("valid sibling shop must still load");
        assert!(!sibling_row.corrupt && sibling_row.lines.len() == 1, "sibling shop lines must still decode cleanly");
    }

    #[test]
    fn bot_afk_trade_shop_open_lifecycle_and_guards() {
        struct DropDir(PathBuf);
        impl Drop for DropDir {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let dir = temp_db("afk_crud");
        let _guard = DropDir(dir.clone());
        let db = dir.join("nodel2.sqlite");
        let (mut store, _) = WorldStore::open(&db).unwrap();
        let now = 1_700_000_000_000i64;
        let bot_id = store
            .create_bot_character(
                "headless-account-afk-1",
                "headless-char-afk-1",
                4,
                0,
                56,
                25,
                (-84_108, 244_604, -3_728),
                500.0,
                500.0,
                200.0,
                200.0,
            )
            .unwrap();
        let orphan_id = store
            .create_bot_character(
                "headless-account-afk-orphan",
                "headless-char-afk-orphan",
                0,
                0,
                0,
                20,
                (81_920, 148_000, -3_466),
                300.0,
                300.0,
                100.0,
                100.0,
            )
            .unwrap();
        let ad_owner_id = store
            .create_bot_character(
                "headless-account-afk-ad",
                "headless-char-afk-ad",
                0,
                0,
                0,
                25,
                (81_920, 148_000, -3_466),
                300.0,
                300.0,
                100.0,
                100.0,
            )
            .unwrap();
        store
            .upsert_bot_life_states(&[
                BotLifeRow {
                    character_id: bot_id,
                    account_name: "headless-account-afk-1".to_string(),
                    character_name: "headless-char-afk-1".to_string(),
                    level: 25,
                    class_id: 56,
                    exp: 100_000,
                    sp: 5_000,
                    adena: 50_000,
                    home_region: Some("Dwarven Village".to_string()),
                    current_region: Some("Dwarven Village".to_string()),
                    spot_id: None,
                    activity: "hunting".to_string(),
                    phase: "cold".to_string(),
                    loc_x: -84_108,
                    loc_y: 244_604,
                    loc_z: -3_728,
                    hp: 500.0,
                    max_hp: 500.0,
                    mp: 200.0,
                    max_mp: 200.0,
                    party_id: None,
                    stats_json: "{}".to_string(),
                    activity_started_at: Some(now),
                    next_resolve_at: Some(now),
                    last_resolved_at: Some(now),
                    updated_at: now,
                },
                BotLifeRow {
                    character_id: ad_owner_id,
                    account_name: "headless-account-afk-ad".to_string(),
                    character_name: "headless-char-afk-ad".to_string(),
                    level: 25,
                    class_id: 0,
                    exp: 100_000,
                    sp: 5_000,
                    adena: 10_000,
                    home_region: Some("Giran".to_string()),
                    current_region: Some("Giran".to_string()),
                    spot_id: None,
                    activity: "hunting".to_string(),
                    phase: "cold".to_string(),
                    loc_x: 81_920,
                    loc_y: 148_000,
                    loc_z: -3_466,
                    hp: 300.0,
                    max_hp: 300.0,
                    mp: 100.0,
                    max_mp: 100.0,
                    party_id: None,
                    stats_json: "{}".to_string(),
                    activity_started_at: Some(now),
                    next_resolve_at: Some(now),
                    last_resolved_at: Some(now),
                    updated_at: now,
                },
            ])
            .unwrap();
        store
            .conn
            .execute(
                "INSERT INTO afk_trade_shops (ownerId, storeType, status, title, town, locX, locY, locZ, head, appearanceJson, packageSale, escrowAdena, revision, createdAt, updatedAt, kind, expiresAt)
                 VALUES (?1, 1, 'active', 'SellAd', 'Giran', 81920, 148000, -3466, 0, '{}', 0, 0, 1, ?2, ?2, 'sell_ad', 0)",
                params![ad_owner_id, now],
            )
            .unwrap();

        let valid_sell = NewAfkTradeShopSpec {
            owner_id: bot_id,
            store_type: 1,
            title: "D-Grade Shots".to_string(),
            town: "Dion".to_string(),
            loc_x: 15_631,
            loc_y: 142_885,
            loc_z: -2_704,
            head: 0,
            package_sale: false,
            escrow_adena: 0,
            owner_adena_snapshot: None,
            lines: vec![
                NewAfkTradeLineSpec {
                    self_id: 1463,
                    name: "Soulshot: D-Grade".to_string(),
                    count: 50,
                    price: 15,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
                NewAfkTradeLineSpec {
                    self_id: 2510,
                    name: "Spiritshot: D-Grade".to_string(),
                    count: 10,
                    price: 30,
                    enchant: 0,
                    slot: 1,
                    stackable: true,
                },
            ],
        };

        // Negative controls on validation guards.
        let mut bad_type = valid_sell.clone();
        bad_type.store_type = 2;
        assert!(store.open_bot_afk_trade_shop(&bad_type, now).is_err());
        let mut empty_lines = valid_sell.clone();
        empty_lines.lines.clear();
        assert!(store.open_bot_afk_trade_shop(&empty_lines, now).is_err());
        let mut too_many_lines = valid_sell.clone();
        too_many_lines.lines = (1..=21u32)
            .map(|i| NewAfkTradeLineSpec {
                self_id: 1800 + i,
                name: format!("Item{i}"),
                count: 1,
                price: 1,
                enchant: 0,
                slot: i as i32,
                stackable: true,
            })
            .collect();
        assert!(store.open_bot_afk_trade_shop(&too_many_lines, now).is_err());
        let mut dup_item = valid_sell.clone();
        dup_item.lines[1].self_id = dup_item.lines[0].self_id;
        assert!(store.open_bot_afk_trade_shop(&dup_item, now).is_err());
        let mut sell_with_escrow = valid_sell.clone();
        sell_with_escrow.escrow_adena = 100;
        assert!(store.open_bot_afk_trade_shop(&sell_with_escrow, now).is_err());
        let mut adena_line = valid_sell.clone();
        adena_line.lines[0].self_id = l2_world_data::ADENA_ITEM_ID;
        assert!(store.open_bot_afk_trade_shop(&adena_line, now).is_err());
        let mut neg_escrow = valid_sell.clone();
        neg_escrow.escrow_adena = -1;
        assert!(store.open_bot_afk_trade_shop(&neg_escrow, now).is_err());
        let mut orphan_spec = valid_sell.clone();
        orphan_spec.owner_id = orphan_id;
        assert!(store.open_bot_afk_trade_shop(&orphan_spec, now).is_err());
        // Active non-'shop' row returns AlreadyExists instead of colliding with unique index.
        let mut ad_owner_spec = valid_sell.clone();
        ad_owner_spec.owner_id = ad_owner_id;
        let ad_err = store.open_bot_afk_trade_shop(&ad_owner_spec, now).unwrap_err();
        assert_eq!(ad_err.kind(), io::ErrorKind::AlreadyExists);

        // Positive control: open sell shop, verify DB round-trip and char/life sync.
        let opened_sell = store.open_bot_afk_trade_shop(&valid_sell, now).unwrap();
        let sell_row = opened_sell.shop;
        assert_eq!(opened_sell.refunded_prior_escrow, 0);
        assert_eq!(opened_sell.owner_adena, 50_000);
        assert_eq!(sell_row.revision, 1);
        assert_eq!(sell_row.lines.len(), 2);
        let ch = store.character_by_id(bot_id).unwrap();
        assert_eq!((ch.loc_x, ch.loc_y, ch.loc_z), (15_631, 142_885, -2_704));
        let life = store.load_bot_life_states();
        let bl = life.iter().find(|r| r.character_id == bot_id).unwrap();
        assert_eq!(bl.activity, "merchant");
        assert_eq!(bl.current_region.as_deref(), Some("Dion"));
        let active = store.load_active_afk_trade_shops().unwrap();
        assert_eq!(active.len(), 1);
        assert_eq!(active[0].id, sell_row.id);

        // Re-opening a buy shop cleanly supersedes an active shop without unique-index collision.
        let buy_spec = NewAfkTradeShopSpec {
            owner_id: bot_id,
            store_type: 3,
            title: "WTB Mats".to_string(),
            town: "Giran".to_string(),
            loc_x: 81_920,
            loc_y: 148_000,
            loc_z: -3_466,
            head: 0,
            package_sale: false,
            escrow_adena: 5_000,
            owner_adena_snapshot: None,
            lines: vec![NewAfkTradeLineSpec {
                self_id: 1870,
                name: "Coal".to_string(),
                count: 25,
                price: 200,
                enchant: 0,
                slot: 0,
                stackable: true,
            }],
        };
        let mut mismatched_escrow = buy_spec.clone();
        mismatched_escrow.escrow_adena = 4_999;
        assert!(store.open_bot_afk_trade_shop(&mismatched_escrow, now + 9).is_err());

        let opened_buy1 = store.open_bot_afk_trade_shop(&buy_spec, now + 10).unwrap();
        let buy1 = opened_buy1.shop;
        assert_eq!(opened_buy1.owner_adena, 45_000);
        // Verify escrow debited from bot_life_state.adena (50_000 - 5_000 = 45_000).
        let after_buy1 = store.load_bot_life_states();
        assert_eq!(after_buy1.iter().find(|r| r.character_id == bot_id).unwrap().adena, 45_000);

        // Negative control: escrow exceeding bot_life_state.adena is rejected atomically.
        let mut too_expensive = buy_spec.clone();
        too_expensive.escrow_adena = 999_999;
        too_expensive.lines[0].count = 1;
        too_expensive.lines[0].price = 999_999;
        assert!(store.open_bot_afk_trade_shop(&too_expensive, now + 10).is_err());
        // Verify immediate rollback atomicity before opening buy2.
        let mid_buy1: (String, i64) = store
            .conn
            .query_row(
                "SELECT status, escrowAdena FROM afk_trade_shops WHERE id = ?1",
                params![buy1.id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(mid_buy1, ("active".to_string(), 5_000));
        let after_fail = store.load_bot_life_states();
        assert_eq!(after_fail.iter().find(|r| r.character_id == bot_id).unwrap().adena, 45_000);

        // owner_adena_snapshot syncs unsaved wallet balance before refunding prior_escrow.
        let mut snap_buy = buy_spec.clone();
        snap_buy.owner_adena_snapshot = Some(40_000);
        let opened_buy2 = store.open_bot_afk_trade_shop(&snap_buy, now + 11).unwrap();
        let buy2 = opened_buy2.shop;
        assert_ne!(buy1.id, buy2.id);
        assert_eq!(opened_buy2.refunded_prior_escrow, 5_000);
        // 40_000 (snapshot) + 5_000 (refund) - 5_000 (new escrow) = 40_000.
        assert_eq!(opened_buy2.owner_adena, 40_000);
        let buy1_status: (String, i64, i64) = store
            .conn
            .query_row(
                "SELECT status, closedAt, escrowAdena FROM afk_trade_shops WHERE id = ?1",
                params![buy1.id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(buy1_status, ("closed".to_string(), now + 11, 0));
        let after_buy2 = store.load_bot_life_states();
        assert_eq!(after_buy2.iter().find(|r| r.character_id == bot_id).unwrap().adena, 40_000);
        let active2 = store.load_active_afk_trade_shops().unwrap();
        assert_eq!(active2.len(), 1);
        assert_eq!(active2[0].id, buy2.id);
        assert_eq!(active2[0].store_type, 3);
        assert_eq!(active2[0].escrow_adena, 5_000);
    }

    #[test]
    fn settle_cold_bot_afk_sell_line_lifecycle_and_negative_controls() {
        struct DropDir(PathBuf);
        impl Drop for DropDir {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let dir = temp_db("afk_settle");
        let _guard = DropDir(dir.clone());
        let db = dir.join("nodel2.sqlite");
        let (mut store, _) = WorldStore::open(&db).unwrap();
        let now = 1_700_000_000_000i64;
        let seller_id = store
            .create_bot_character(
                "headless-account-seller",
                "headless-char-seller",
                4,
                0,
                56,
                25,
                (81_920, 148_000, -3_466),
                500.0,
                500.0,
                200.0,
                200.0,
            )
            .unwrap();
        let buyer_id = store
            .create_bot_character(
                "headless-account-buyer",
                "headless-char-buyer",
                0,
                0,
                0,
                25,
                (81_900, 148_000, -3_466),
                500.0,
                500.0,
                200.0,
                200.0,
            )
            .unwrap();
        store
            .upsert_bot_life_states(&[
                BotLifeRow {
                    character_id: seller_id,
                    account_name: "headless-account-seller".to_string(),
                    character_name: "headless-char-seller".to_string(),
                    level: 25,
                    class_id: 56,
                    exp: 100_000,
                    sp: 5_000,
                    adena: 1_000,
                    home_region: Some("Giran".to_string()),
                    current_region: Some("Giran".to_string()),
                    spot_id: None,
                    activity: "hunting".to_string(),
                    phase: "cold".to_string(),
                    loc_x: 81_920,
                    loc_y: 148_000,
                    loc_z: -3_466,
                    hp: 500.0,
                    max_hp: 500.0,
                    mp: 200.0,
                    max_mp: 200.0,
                    party_id: None,
                    stats_json: "{}".to_string(),
                    activity_started_at: Some(now),
                    next_resolve_at: Some(now),
                    last_resolved_at: Some(now),
                    updated_at: now,
                },
                BotLifeRow {
                    character_id: buyer_id,
                    account_name: "headless-account-buyer".to_string(),
                    character_name: "headless-char-buyer".to_string(),
                    level: 25,
                    class_id: 0,
                    exp: 100_000,
                    sp: 5_000,
                    adena: 500,
                    home_region: Some("Giran".to_string()),
                    current_region: Some("Giran".to_string()),
                    spot_id: None,
                    activity: "hunting".to_string(),
                    phase: "cold".to_string(),
                    loc_x: 81_900,
                    loc_y: 148_000,
                    loc_z: -3_466,
                    hp: 500.0,
                    max_hp: 500.0,
                    mp: 200.0,
                    max_mp: 200.0,
                    party_id: None,
                    stats_json: "{}".to_string(),
                    activity_started_at: Some(now),
                    next_resolve_at: Some(now),
                    last_resolved_at: Some(now),
                    updated_at: now,
                },
            ])
            .unwrap();

        let opened = store
            .open_bot_afk_trade_shop(
                &NewAfkTradeShopSpec {
                    owner_id: seller_id,
                    store_type: 1,
                    title: "Shots".to_string(),
                    town: "Giran".to_string(),
                    loc_x: 81_920,
                    loc_y: 148_000,
                    loc_z: -3_466,
                    head: 0,
                    package_sale: false,
                    escrow_adena: 0,
                    owner_adena_snapshot: None,
                    lines: vec![
                        NewAfkTradeLineSpec {
                            self_id: 1463,
                            name: "Soulshot: D-Grade".to_string(),
                            count: 10,
                            price: 20,
                            enchant: 0,
                            slot: 0,
                            stackable: true,
                        },
                        NewAfkTradeLineSpec {
                            self_id: 2510,
                            name: "Spiritshot: D-Grade".to_string(),
                            count: 5,
                            price: 30,
                            enchant: 0,
                            slot: 1,
                            stackable: true,
                        },
                    ],
                },
                now,
            )
            .unwrap();
        let shop = opened.shop;
        let base = ColdAfkSellSettlement {
            shop_id: shop.id,
            owner_id: seller_id,
            buyer_id,
            line_id: shop.lines[0].id,
            new_count: 6,
            adena: 80,
            expected_revision: 1,
            buyer_adena_snapshot: None,
            seller_adena_snapshot: None,
            now_ms: now + 1,
        };

        // Negative controls.
        let mut self_buy = base;
        self_buy.buyer_id = seller_id;
        assert!(store.settle_cold_bot_afk_sell_line(&self_buy).is_err());
        let mut zero_adena = base;
        zero_adena.adena = 0;
        assert!(store.settle_cold_bot_afk_sell_line(&zero_adena).is_err());
        let mut huge_adena = base;
        huge_adena.adena = i64::from(i32::MAX) + 1;
        assert!(store.settle_cold_bot_afk_sell_line(&huge_adena).is_err());
        let mut stale_rev = base;
        stale_rev.expected_revision = 99;
        assert_eq!(store.settle_cold_bot_afk_sell_line(&stale_rev).unwrap(), None);
        let mut non_decreasing = base;
        non_decreasing.new_count = 10;
        assert_eq!(store.settle_cold_bot_afk_sell_line(&non_decreasing).unwrap(), None);
        let mut too_poor = base;
        too_poor.adena = 10_000;
        assert_eq!(store.settle_cold_bot_afk_sell_line(&too_poor).unwrap(), None);
        let mut missing_buyer = base;
        missing_buyer.buyer_id = 999_999;
        assert_eq!(store.settle_cold_bot_afk_sell_line(&missing_buyer).unwrap(), None);

        // Positive control 1: partial settle with stale DB buyer adena synced via snapshot.
        let partial1 = ColdAfkSellSettlement {
            buyer_adena_snapshot: Some(1_200),
            seller_adena_snapshot: Some(1_500),
            ..base
        };
        assert_eq!(
            store.settle_cold_bot_afk_sell_line(&partial1).unwrap(),
            Some((2, false))
        );
        let life1 = store.load_bot_life_states();
        assert_eq!(life1.iter().find(|r| r.character_id == buyer_id).unwrap().adena, 1_120);
        assert_eq!(life1.iter().find(|r| r.character_id == seller_id).unwrap().adena, 1_580);
        assert_eq!(life1.iter().find(|r| r.character_id == seller_id).unwrap().activity, "merchant");

        // Positive control 2: exhaust line 0 (shop stays active), then exhaust line 1 (filled -> hunting).
        let partial2 = ColdAfkSellSettlement {
            new_count: 0,
            adena: 120,
            expected_revision: 2,
            now_ms: now + 2,
            ..base
        };
        assert_eq!(
            store.settle_cold_bot_afk_sell_line(&partial2).unwrap(),
            Some((3, false))
        );
        let final_fill = ColdAfkSellSettlement {
            line_id: shop.lines[1].id,
            new_count: 0,
            adena: 150,
            expected_revision: 3,
            now_ms: now + 3,
            ..base
        };
        assert_eq!(
            store.settle_cold_bot_afk_sell_line(&final_fill).unwrap(),
            Some((4, true))
        );
        let status: (String, i64, i64) = store
            .conn
            .query_row(
                "SELECT status, closedAt, revision FROM afk_trade_shops WHERE id = ?1",
                params![shop.id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(status, ("filled".to_string(), now + 3, 4));
        let life_end = store.load_bot_life_states();
        let seller_end = life_end.iter().find(|r| r.character_id == seller_id).unwrap();
        let buyer_end = life_end.iter().find(|r| r.character_id == buyer_id).unwrap();
        assert_eq!(seller_end.activity, "hunting");
        assert_eq!(seller_end.adena, 1_850);
        assert_eq!(buyer_end.adena, 850);
        assert!(store.load_active_afk_trade_shops().unwrap().is_empty());

        // Type-3 buy shop must be rejected by settle_cold_bot_afk_sell_line.
        let buy_opened = store
            .open_bot_afk_trade_shop(
                &NewAfkTradeShopSpec {
                    owner_id: seller_id,
                    store_type: 3,
                    title: "WTB Coal".to_string(),
                    town: "Giran".to_string(),
                    loc_x: 81_920,
                    loc_y: 148_000,
                    loc_z: -3_466,
                    head: 0,
                    package_sale: false,
                    escrow_adena: 200,
                    owner_adena_snapshot: None,
                    lines: vec![NewAfkTradeLineSpec {
                        self_id: 1870,
                        name: "Coal".to_string(),
                        count: 2,
                        price: 100,
                        enchant: 0,
                        slot: 0,
                        stackable: true,
                    }],
                },
                now + 4,
            )
            .unwrap();
        let buy_settle = ColdAfkSellSettlement {
            shop_id: buy_opened.shop.id,
            line_id: buy_opened.shop.lines[0].id,
            new_count: 1,
            adena: 100,
            expected_revision: 1,
            now_ms: now + 5,
            ..base
        };
        assert_eq!(store.settle_cold_bot_afk_sell_line(&buy_settle).unwrap(), None);
    }

    #[test]
    fn henna_equip_list_remove_roundtrip_and_rollback() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let db_path = std::env::temp_dir().join(format!(
            "l2_henna_persist_{}_{nanos}.sqlite",
            std::process::id()
        ));
        let (mut store, _) = WorldStore::open(&db_path).unwrap();
        store.ensure_account("headless_henna", "pw").unwrap();
        let ch = store
            .create_character(NewCharacterSpec {
                username: "headless_henna".to_string(),
                name: "HeadlessHenna".to_string(),
                race: 0,
                sex: 0,
                class_id: 2,
                level: 40,
                loc_x: 0,
                loc_y: 0,
                loc_z: 0,
                hp: 100.0,
                max_hp: 100.0,
                mp: 100.0,
                max_mp: 100.0,
                cp: 50.0,
                max_cp: 50.0,
                hair: 0,
                hair_color: 0,
                face: 0,
                starter_items: vec![
                    NewItemSpec {
                        self_id: 57,
                        name: "Adena".to_string(),
                        amount: 700_000,
                        equipped: false,
                        slot: 0,
                        class1: 0,
                        class2: 0,
                    },
                    NewItemSpec {
                        self_id: 4613,
                        name: "Greater Dye of STR".to_string(),
                        amount: 10,
                        equipped: false,
                        slot: 0,
                        class1: 0,
                        class2: 0,
                    },
                ],
                starter_skills: Vec::new(),
                starter_shortcuts: Vec::new(),
            })
            .unwrap();
        assert!(store.list_character_hennas(ch.id).unwrap().is_empty());

        // Insufficient adena rolls back cleanly (keeps dyes and zero rows).
        assert!(store
            .equip_character_henna(ch.id, 1, 169, 4613, 10, 900_000)
            .is_err());
        assert!(store.list_character_hennas(ch.id).unwrap().is_empty());
        assert_eq!(
            store
                .character_by_id(ch.id)
                .unwrap()
                .items
                .iter()
                .filter(|i| i.self_id == 4613)
                .map(|i| i.amount)
                .sum::<i64>(),
            10
        );

        // Equip symbol 169 (10 dyes + 628,000 adena -> 72,000 adena left).
        store
            .equip_character_henna(ch.id, 1, 169, 4613, 10, 628_000)
            .unwrap();
        assert_eq!(store.list_character_hennas(ch.id).unwrap(), vec![(1, 169)]);

        // Removal fee exceeds remaining adena -> rolls back cleanly.
        assert!(store
            .remove_character_henna(ch.id, 169, 4613, "Greater Dye of STR", 5, 125_600)
            .is_err());
        assert_eq!(store.list_character_hennas(ch.id).unwrap(), vec![(1, 169)]);

        // Valid removal refunds 5 dyes and charges fee.
        store
            .remove_character_henna(ch.id, 169, 4613, "Greater Dye of STR", 5, 50_000)
            .unwrap();
        assert!(store.list_character_hennas(ch.id).unwrap().is_empty());
        let after = store.character_by_id(ch.id).unwrap();
        assert_eq!(
            after
                .items
                .iter()
                .filter(|i| i.self_id == 4613)
                .map(|i| i.amount)
                .sum::<i64>(),
            5
        );
        assert_eq!(
            after
                .items
                .iter()
                .filter(|i| i.self_id == 57)
                .map(|i| i.amount)
                .sum::<i64>(),
            22_000
        );
        let _ = std::fs::remove_file(&db_path);
    }

    #[test]
    fn friends_blocks_and_recommendations_persist_atomically() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let db_path = std::env::temp_dir().join(format!("l2_d9_social_{nanos}.sqlite"));
        let (mut store, _) = WorldStore::open(&db_path).unwrap();
        let make = |store: &mut WorldStore, acc: &str, name: &str, lvl: i32| {
            store.ensure_account(acc, "pw").unwrap();
            let ch = store
                .create_character(NewCharacterSpec {
                    username: acc.to_string(),
                    name: name.to_string(),
                    race: 0,
                    sex: 0,
                    class_id: 0,
                    hair: 0,
                    hair_color: 0,
                    face: 0,
                    level: lvl,
                    hp: 100.0,
                    max_hp: 100.0,
                    mp: 50.0,
                    max_mp: 50.0,
                    cp: 40.0,
                    max_cp: 40.0,
                    loc_x: 0,
                    loc_y: 0,
                    loc_z: 0,
                    starter_items: Vec::new(),
                    starter_skills: Vec::new(),
                    starter_shortcuts: Vec::new(),
                })
                .unwrap();
            ch.id
        };
        let a = make(&mut store, "headless_1", "AlphaChar", 10);
        let b = make(&mut store, "headless_2", "BravoChar", 5);
        let c = make(&mut store, "headless_3", "CharlieChar", 20);
        let d = make(&mut store, "headless_4", "DeltaChar", 40);
        let e = make(&mut store, "headless_5", "EchoChar", 15);

        // Friends: self rejected, missing FK rolls back with Err, reverse partial row rejected, bidirectional add/duplicate/remove.
        assert!(!store.add_friend_pair(a, a).unwrap());
        assert!(store.add_friend_pair(a, 999_999).is_err());
        assert!(store.list_friends(a).unwrap().is_empty());
        store
            .conn
            .execute(
                "INSERT INTO character_friends (char_id, friend_id) VALUES (?1, ?2)",
                params![b, a],
            )
            .unwrap();
        assert!(!store.add_friend_pair(a, b).unwrap());
        assert!(store.remove_friend_pair(a, b).unwrap());
        assert!(store.add_friend_pair(a, b).unwrap());
        assert!(!store.add_friend_pair(a, b).unwrap());
        assert_eq!(
            store.list_friends(a).unwrap(),
            vec![(b, "BravoChar".to_string())]
        );
        assert_eq!(
            store.list_friends(b).unwrap(),
            vec![(a, "AlphaChar".to_string())]
        );
        assert!(store.remove_friend_pair(a, b).unwrap());
        assert!(!store.remove_friend_pair(a, b).unwrap());
        assert!(store.list_friends(a).unwrap().is_empty());
        assert!(store.list_friends(b).unwrap().is_empty());

        // Blocks: self rejected, duplicate rejected, all_block toggle persists.
        assert!(!store.add_block(a, a).unwrap());
        assert!(store.add_block(a, b).unwrap());
        assert!(!store.add_block(a, b).unwrap());
        store.set_all_block(a, true).unwrap();
        let (blks, all) = store.load_blocks(a).unwrap();
        assert_eq!(blks, vec![(b, "BravoChar".to_string())]);
        assert!(all);
        assert!(store.remove_block(a, b).unwrap());
        store.set_all_block(a, false).unwrap();
        assert_eq!(store.load_blocks(a).unwrap(), (Vec::new(), false));

        // Recommendations: allowance tiers, self, level<10, duplicate, exhaustion, rollover, decay, monotonic clock, 255 cap.
        let day0 = 100 * REC_DAY_MS;
        assert_eq!(rec_allowance(9), 0);
        assert_eq!(rec_allowance(10), 3);
        assert_eq!(rec_allowance(20), 6);
        assert_eq!(rec_allowance(40), 9);
        assert_eq!(rec_decay(19), 1);
        assert_eq!(rec_decay(39), 2);
        assert_eq!(rec_decay(40), 3);

        assert!(matches!(
            store.give_recommendation(b, a, day0),
            Err(RecommendError::LevelTooLow)
        ));
        assert!(matches!(
            store.give_recommendation(a, a, day0),
            Err(RecommendError::SelfEval)
        ));
        let r1 = store.give_recommendation(a, b, day0).unwrap();
        assert_eq!((r1.source_rec_remain, r1.target_eval_score), (2, 1));
        assert!(matches!(
            store.give_recommendation(a, b, day0),
            Err(RecommendError::Duplicate)
        ));
        assert_eq!(store.give_recommendation(a, c, day0).unwrap().source_rec_remain, 1);
        assert_eq!(store.give_recommendation(a, d, day0).unwrap().source_rec_remain, 0);
        assert!(matches!(
            store.give_recommendation(a, e, day0),
            Err(RecommendError::Exhausted)
        ));

        // Backward clock must NOT reopen spent day0 allowance.
        let back = store.refresh_recommendations(&[a], day0 - REC_DAY_MS).unwrap();
        assert_eq!(back, vec![(a, 0, 0)]);

        // Next UTC day resets recRemain -> 3 and decays target score (Lv5 decay=1 -> 0).
        let day1 = day0 + REC_DAY_MS;
        let rolled = store.refresh_recommendations(&[a, b], day1).unwrap();
        assert_eq!(rolled, vec![(a, 0, 3), (b, 0, 0)]);

        // Cap at REC_MAX_SCORE (255).
        store
            .conn
            .execute("UPDATE characters SET evalScore = 255, recDay = ?1 WHERE id = ?2", params![rec_day(day1), d])
            .unwrap();
        assert!(matches!(
            store.give_recommendation(a, d, day1),
            Err(RecommendError::TargetFull)
        ));

        // Buffered level-up in `pending` must be flushed before reading `characters.level`.
        let f = make(&mut store, "headless_6", "FoxtrotChar", 1);
        let g = make(&mut store, "headless_7", "GolfChar", 1);
        store.record_experience(f, 10, 1_000, 100, false).unwrap();
        assert!(store.pending.contains_key(&f));
        let flushed = store.refresh_recommendations(&[f, f], day1).unwrap();
        assert_eq!(flushed, vec![(f, 0, 3)]);
        assert!(!store.pending.contains_key(&f));

        store.record_experience(g, 10, 1_000, 100, false).unwrap();
        assert!(store.pending.contains_key(&g));
        let granted = store.give_recommendation(g, a, day1).unwrap();
        assert_eq!((granted.source_rec_remain, granted.target_eval_score), (2, 1));
        assert!(!store.pending.contains_key(&g));

        let _ = std::fs::remove_file(&db_path);
    }

    #[test]
    fn enchant_skill_atomic_commits_and_rolls_back_cleanly() {
        let db_path = std::env::temp_dir().join(format!(
            "l2-skill-enchant-tx-{}.sqlite",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&db_path);
        let (mut store, _) = WorldStore::open(&db_path).expect("open store");
        store.ensure_account("headless_se_tx", "pw").expect("acct");
        let ch = store
            .create_character(NewCharacterSpec {
                username: "headless_se_tx".to_string(),
                name: "HeadlessSeTx".to_string(),
                race: 0,
                sex: 0,
                class_id: 94,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 77,
                hp: 2000.0,
                max_hp: 2000.0,
                mp: 2000.0,
                max_mp: 2000.0,
                cp: 500.0,
                max_cp: 500.0,
                loc_x: 0,
                loc_y: 0,
                loc_z: 0,
                starter_items: vec![],
                starter_skills: vec![NewSkillSpec {
                    self_id: 1230,
                    name: "Prominence".to_string(),
                    passive: false,
                    level: 28,
                }],
                starter_shortcuts: vec![],
            })
            .expect("char")
            .id;
        store.record_experience(ch, 77, 10_000_000, 500_000, true).unwrap();
        let book = store
            .add_item(
                ch,
                AddItemSpec {
                    self_id: 6622,
                    name: "Secret Book of Giants".to_string(),
                    amount: 1,
                    enchant: 0,
                    slot: 0,
                    stackable: false,
                },
            )
            .unwrap()[0]
            .id;
        let skill_101 = NewSkillSpec {
            self_id: 1230,
            name: "Prominence".to_string(),
            passive: false,
            level: 101,
        };
        let floors = [(76, 5_000_000i64), (77, 10_000_000i64), (78, 20_000_000i64)];
        assert!(store.enchant_skill_atomic(ch, 600_000, 3_060_000, 5_000_000, &floors, Some(book), &skill_101).is_err());
        assert!(store.enchant_skill_atomic(ch, 250_000, 3_060_000, 8_000_000, &floors, Some(book), &skill_101).is_err());
        assert!(store.enchant_skill_atomic(ch, 250_000, 3_060_000, 5_000_000, &floors, Some(999_999), &skill_101).is_err());
        let after_fail = store.character_by_id(ch).unwrap();
        assert_eq!((after_fail.sp, after_fail.exp, after_fail.level), (500_000, 10_000_000, 77));
        assert_eq!(after_fail.items.iter().filter(|i| i.self_id == 6622).count(), 1);
        assert_eq!(store.skills_for_character(ch)[0].1, 28);

        let (sp, exp, char_lv, lv) = store
            .enchant_skill_atomic(ch, 250_000, 3_060_000, 5_000_000, &floors, Some(book), &skill_101)
            .expect("commit");
        assert_eq!((sp, exp, char_lv, lv), (250_000, 6_940_000, 76, 101));
        assert_eq!(store.character_by_id(ch).unwrap().level, 76);
        assert_eq!(store.character_by_id(ch).unwrap().items.iter().filter(|i| i.self_id == 6622).count(), 0);
        assert_eq!(store.skills_for_character(ch)[0].1, 101);
        let _ = std::fs::remove_file(&db_path);
    }

    #[test]
    fn acquire_skill_atomic_rolls_back_and_enforces_book_sp_level() {
        let dir = std::env::temp_dir().join(format!("l2_acq_atomic_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("test.sqlite");
        let (mut store, _) = WorldStore::open(&db_path).unwrap();
        store.ensure_account("headless_acq", "pw").unwrap();
        let cid = store
            .create_character(NewCharacterSpec {
                username: "headless_acq".to_string(),
                name: "HeadlessAcq1".to_string(),
                race: 0,
                sex: 0,
                class_id: 10,
                hair: 0,
                hair_color: 0,
                face: 0,
                level: 1,
                hp: 100.0,
                max_hp: 100.0,
                mp: 50.0,
                max_mp: 50.0,
                cp: 40.0,
                max_cp: 40.0,
                loc_x: 0,
                loc_y: 0,
                loc_z: 0,
                starter_items: Vec::new(),
                starter_skills: Vec::new(),
                starter_shortcuts: Vec::new(),
            })
            .unwrap()
            .id;
        store.record_experience(cid, 7, 11_287, 200, true).unwrap();
        let heal1 = NewSkillSpec { self_id: 1011, name: "Heal".to_string(), passive: false, level: 1 };
        let heal2 = NewSkillSpec { self_id: 1011, name: "Heal".to_string(), passive: false, level: 2 };

        // Missing book must reject and leave SP untouched.
        assert_eq!(store.acquire_skill_atomic(cid, 160, Some(1152), &heal1), Err(AcquireSkillError::MissingItem));
        assert_eq!(store.character_by_id(cid).unwrap().sp, 200);
        assert!(store.skills_for_character(cid).is_empty());

        // Add book, but try skipping straight to level 2 -> rejected, book & SP untouched.
        store.add_item(cid, AddItemSpec { self_id: 1152, name: "Spellbook: Heal".to_string(), amount: 1, enchant: 0, slot: 0, stackable: true }).unwrap();
        assert_eq!(store.acquire_skill_atomic(cid, 160, None, &heal2), Err(AcquireSkillError::UnexpectedLevel { current: 0 }));
        assert_eq!(store.character_by_id(cid).unwrap().sp, 200);

        // Insufficient SP must reject and leave book untouched.
        assert_eq!(store.acquire_skill_atomic(cid, 250, Some(1152), &heal1), Err(AcquireSkillError::InsufficientSp));
        assert_eq!(store.character_by_id(cid).unwrap().items.iter().filter(|i| i.self_id == 1152).map(|i| i.amount).sum::<i64>(), 1);

        // Valid acquisition consumes 1 book, deducts 160 SP, inserts skill 1011 lv 1.
        assert_eq!(
            store.acquire_skill_atomic(cid, 160, Some(1152), &heal1),
            Ok(AcquireSkillOutcome { new_sp: 40, consumed_book: true })
        );
        let ch = store.character_by_id(cid).unwrap();
        assert_eq!(ch.sp, 40);
        assert_eq!(ch.items.iter().filter(|i| i.self_id == 1152).map(|i| i.amount).sum::<i64>(), 0);
        assert_eq!(store.skills_for_character(cid), vec![(1011, 1, false)]);

        // Duplicate level 1 rejected.
        assert_eq!(store.acquire_skill_atomic(cid, 160, Some(1152), &heal1), Err(AcquireSkillError::UnexpectedLevel { current: 1 }));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn freight_migrates_pet_data_enforces_20_slots_and_rejects_untradeables() {
        let db_path = std::env::temp_dir().join(format!(
            "l2-freight-pet-cap-{}-{}.sqlite",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let (mut store, _) = WorldStore::open(&db_path).unwrap();
        let make = |st: &mut WorldStore, acc: &str, name: &str| {
            st.ensure_account(acc, "hash").unwrap();
            let ch = st
                .create_character(NewCharacterSpec {
                    username: acc.to_string(),
                    name: name.to_string(),
                    class_id: 0,
                    race: 0,
                    sex: 0,
                    face: 0,
                    hair: 0,
                    hair_color: 0,
                    level: 10,
                    hp: 100.0,
                    max_hp: 100.0,
                    mp: 50.0,
                    max_mp: 50.0,
                    cp: 50.0,
                    max_cp: 50.0,
                    loc_x: 0,
                    loc_y: 0,
                    loc_z: 0,
                    starter_items: vec![],
                    starter_skills: vec![],
                    starter_shortcuts: vec![],
                })
                .unwrap();
            ch.id
        };
        let sender = make(&mut store, "headless_fp1", "SenderChar");
        let recipient = make(&mut store, "headless_fp1", "RecvChar");

        // 1. Add unsummoned persistent pet collar (2375) with custom pet_data progression.
        let collar_rec = PetDataRecord {
            object_id: 0,
            npc_id: 12077,
            level: 25,
            exp: 123_456,
            sp: 500,
            hp: 310.0,
            mp: 140.0,
            fed: 800,
            dead: false,
            lost_exp: 7,
            name: "Fang".to_string(),
            inventory: Vec::new(),
        };
        let collar_id = store
            .add_item_with_pet_data(
                sender,
                AddItemSpec {
                    self_id: 2375,
                    name: "Wolf Collar".to_string(),
                    amount: 1,
                    enchant: 0,
                    slot: 0,
                    stackable: false,
                },
                Some(&collar_rec),
            )
            .unwrap()[0]
            .id;

        // Rollback check: insufficient fee leaves both items and pet_data untouched.
        let err = store.freight_deposit_batch(
            sender,
            recipient,
            "headless_fp1",
            &[WarehouseLineSpec {
                item_id: collar_id,
                self_id: 2375,
                amount: 1,
                stackable: false,
            }],
            FREIGHT_DEPOSIT_FEE_PER_SLOT,
            1000,
        );
        assert!(matches!(err, Err(WarehouseError::NotEnoughAdena)));
        assert!(store.load_pet_data(collar_id).unwrap().is_some());
        assert!(store
            .fetch_freight_items(recipient, "headless_fp1")
            .unwrap()
            .is_empty());

        // Fund sender with enough Adena for 25 slots + test deposits.
        let _ = store
            .add_item(
                sender,
                AddItemSpec {
                    self_id: 57,
                    name: "Adena".to_string(),
                    amount: 50_000,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();

        // Untradeable/drop-restricted and Hero weapon negative controls.
        for (bad_id, bad_name, stackable) in [
            (5789u32, "Beginner Soulshot", true),
            (5790, "Beginner Spiritshot", true),
            (3870, "Seal of Aspiration", false),
            (6611, "Infinity Blade", false),
        ] {
            let item_id = store
                .add_item(
                    sender,
                    AddItemSpec {
                        self_id: bad_id,
                        name: bad_name.to_string(),
                        amount: 1,
                        enchant: 0,
                        slot: 0,
                        stackable,
                    },
                )
                .unwrap()[0]
                .id;
            let res = store.freight_deposit_batch(
                sender,
                recipient,
                "headless_fp1",
                &[WarehouseLineSpec {
                    item_id,
                    self_id: bad_id,
                    amount: 1,
                    stackable,
                }],
                FREIGHT_DEPOSIT_FEE_PER_SLOT,
                1001,
            );
            assert!(
                matches!(res, Err(WarehouseError::InvalidTransfer)),
                "expected InvalidTransfer for restricted item {bad_id}, got {res:?}"
            );
        }

        // Positive pet collar freight deposit: old pet_data row removed, JSON stored in freight_items.
        store
            .freight_deposit_batch(
                sender,
                recipient,
                "headless_fp1",
                &[WarehouseLineSpec {
                    item_id: collar_id,
                    self_id: 2375,
                    amount: 1,
                    stackable: false,
                }],
                FREIGHT_DEPOSIT_FEE_PER_SLOT,
                1002,
            )
            .unwrap();
        assert!(
            store.load_pet_data(collar_id).unwrap().is_none(),
            "old pet_data row must not be orphaned after freight deposit"
        );
        let fr_items = store.fetch_freight_items(recipient, "headless_fp1").unwrap();
        assert_eq!(fr_items.len(), 1);
        let fr_collar_id = fr_items[0].id;

        // Recipient withdraws collar -> new items.id gets rebound pet_data with exact fields and NULL inline petData.
        store
            .freight_withdraw_batch(
                recipient,
                "headless_fp1",
                &[WarehouseLineSpec {
                    item_id: fr_collar_id,
                    self_id: 2375,
                    amount: 1,
                    stackable: false,
                }],
                100_000.0,
            )
            .unwrap();
        let recv_collar_id = store
            .character_by_id(recipient)
            .unwrap()
            .items
            .iter()
            .find(|i| i.self_id == 2375)
            .unwrap()
            .id;
        assert_ne!(recv_collar_id, collar_id);
        let inline_is_null: i64 = store
            .conn
            .query_row(
                "SELECT petData IS NULL FROM items WHERE id = ?1",
                params![recv_collar_id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(inline_is_null, 1, "restored native pet collar must keep items.petData NULL");
        let restored = store
            .load_pet_data(recv_collar_id)
            .unwrap()
            .expect("restored pet_data row missing");
        assert_eq!(restored.object_id, recv_collar_id);
        assert_eq!(restored.npc_id, 12077);
        assert_eq!(restored.level, 25);
        assert_eq!(restored.exp, 123_456);
        assert_eq!(restored.sp, 500);
        assert_eq!(restored.hp, 310.0);
        assert_eq!(restored.mp, 140.0);
        assert_eq!(restored.fed, 800);
        assert!(!restored.dead);
        assert_eq!(restored.lost_exp, 7);
        assert_eq!(restored.name, "Fang");

        // 2. Enforce C4 20-slot Freight cap + stack merge allowed at 20/20.
        let pot_id = store
            .add_item(
                sender,
                AddItemSpec {
                    self_id: 1060,
                    name: "Healing Potion".to_string(),
                    amount: 5,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap()[0]
            .id;
        let mut lines = vec![WarehouseLineSpec {
            item_id: pot_id,
            self_id: 1060,
            amount: 2,
            stackable: true,
        }];
        for idx in 1..=19 {
            let sid = idx as u32;
            let iid = store
                .add_item(
                    sender,
                    AddItemSpec {
                        self_id: sid,
                        name: format!("Sword {sid}"),
                        amount: 1,
                        enchant: 0,
                        slot: 0,
                        stackable: false,
                    },
                )
                .unwrap()[0]
                .id;
            lines.push(WarehouseLineSpec {
                item_id: iid,
                self_id: sid,
                amount: 1,
                stackable: false,
            });
        }
        store
            .freight_deposit_batch(
                sender,
                recipient,
                "headless_fp1",
                &lines,
                FREIGHT_DEPOSIT_FEE_PER_SLOT,
                1003,
            )
            .unwrap();
        assert_eq!(
            store.fetch_freight_items(recipient, "headless_fp1").unwrap().len(),
            MAX_FREIGHT_SLOTS
        );

        let extra_id = store
            .add_item(
                sender,
                AddItemSpec {
                    self_id: 20,
                    name: "Slot 21".to_string(),
                    amount: 1,
                    enchant: 0,
                    slot: 0,
                    stackable: false,
                },
            )
            .unwrap()[0]
            .id;
        let cap_err = store.freight_deposit_batch(
            sender,
            recipient,
            "headless_fp1",
            &[WarehouseLineSpec {
                item_id: extra_id,
                self_id: 20,
                amount: 1,
                stackable: false,
            }],
            FREIGHT_DEPOSIT_FEE_PER_SLOT,
            1004,
        );
        assert!(matches!(cap_err, Err(WarehouseError::WarehouseFull)));

        // Merging into existing stackable slot at 20/20 must succeed (0 new slots).
        store
            .freight_deposit_batch(
                sender,
                recipient,
                "headless_fp1",
                &[WarehouseLineSpec {
                    item_id: pot_id,
                    self_id: 1060,
                    amount: 3,
                    stackable: true,
                }],
                FREIGHT_DEPOSIT_FEE_PER_SLOT,
                1005,
            )
            .unwrap();
        let after_merge = store.fetch_freight_items(recipient, "headless_fp1").unwrap();
        assert_eq!(after_merge.len(), MAX_FREIGHT_SLOTS);
        assert_eq!(
            after_merge.iter().find(|i| i.self_id == 1060).unwrap().amount,
            5
        );

        let _ = std::fs::remove_file(&db_path);
    }

    #[test]
    fn olympiad_hero_and_clan_dissolve_revoke_subclass_skills_and_eval_base_class() {
        let db_path = temp_db("r1-hero-subclass-skills");
        let (mut store, _) = WorldStore::open(&db_path).unwrap();
        let make = |st: &mut WorldStore, acc: &str, name: &str, class_id: i32, level: i32| {
            st.ensure_account(acc, "hash").unwrap();
            st.create_character(NewCharacterSpec {
                username: acc.to_string(),
                name: name.to_string(),
                class_id,
                race: 0,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level,
                hp: 100.0,
                max_hp: 100.0,
                mp: 50.0,
                max_mp: 50.0,
                cp: 50.0,
                max_cp: 50.0,
                loc_x: 0,
                loc_y: 0,
                loc_z: 0,
                starter_items: vec![],
                starter_skills: vec![],
                starter_shortcuts: vec![],
            })
            .unwrap()
            .id
        };
        let insert_both_skills = |st: &WorldStore, cid: i64, sid: i64, name: &str| {
            st.conn
                .execute(
                    "INSERT INTO skills (selfId, name, passive, level, characterId) VALUES (?1, ?2, 0, 1, ?3)",
                    params![sid, name, cid],
                )
                .unwrap();
            st.conn
                .execute(
                    "INSERT INTO character_subclass_skills (characterId, classIndex, selfId, name, passive, level)                      VALUES (?1, 0, ?2, ?3, 0, 1)",
                    params![cid, sid, name],
                )
                .unwrap();
        };
        let count_skill = |st: &WorldStore, table: &str, cid: i64, sid: i64| -> i64 {
            let sql = format!("SELECT COUNT(*) FROM {table} WHERE characterId = ?1 AND selfId = ?2");
            st.conn.query_row(&sql, params![cid, sid], |r| r.get(0)).unwrap()
        };

        // Case A: return_hero_weapon_atomic revokes legacy Hero skill 395 from both tables, keeping 1323.
        let hero_ret = make(&mut store, "headless_h1", "HeroRet", 12, 40);
        insert_both_skills(&store, hero_ret, 395, "Heroic Miracle");
        insert_both_skills(&store, hero_ret, 1323, "Noblesse Blessing");
        store
            .conn
            .execute(
                "INSERT INTO heroes (char_id, class_id, char_name, cycle, stand_by, abilities_active, weapon_item_id, win_count, updated_at)                  VALUES (?1, 88, 'HeroRet', 1, 0, 1, 6611, 1, 1000)",
                params![hero_ret],
            )
            .unwrap();
        store.return_hero_weapon_atomic(hero_ret, 1500).unwrap();
        assert_eq!(count_skill(&store, "skills", hero_ret, 395), 0);
        assert_eq!(count_skill(&store, "character_subclass_skills", hero_ret, 395), 0);
        assert_eq!(count_skill(&store, "skills", hero_ret, 1323), 1);
        assert_eq!(count_skill(&store, "character_subclass_skills", hero_ret, 1323), 1);

        // Case B: settle_olympiad_cycle_atomic revokes legacy Hero skill 396 from both tables,
        // elects base-class Lv78 Duelist (88) currently on Lv40 subclass (12), and rejects a
        // negative control whose base class is Lv70 (94) despite active subclass Lv78 (94).
        let hero_old = make(&mut store, "headless_h2", "HeroOld", 12, 40);
        insert_both_skills(&store, hero_old, 396, "Heroic Berserker");
        insert_both_skills(&store, hero_old, 1323, "Noblesse Blessing");
        store
            .conn
            .execute(
                "INSERT INTO heroes (char_id, class_id, char_name, cycle, stand_by, abilities_active, weapon_item_id, win_count, updated_at)                  VALUES (?1, 88, 'HeroOld', 1, 0, 1, NULL, 1, 1000)",
                params![hero_old],
            )
            .unwrap();

        let hero_roll = make(&mut store, "headless_h3", "HeroRoll", 12, 40);
        store
            .conn
            .execute(
                "INSERT INTO character_subclasses (characterId, classIndex, classId, level, exp, sp, hp, mp, cp, active)                  VALUES (?1, 0, 88, 78, 0, 0, 100.0, 50.0, 50.0, 0)",
                params![hero_roll],
            )
            .unwrap();
        store
            .conn
            .execute(
                "INSERT INTO olympiad_nobles (char_id, class_id, char_name, olympiad_points, competitions_done, competitions_won, competitions_lost, is_noblesse, updated_at)                  VALUES (?1, 88, 'HeroRoll', 50, 5, 3, 2, 1, 1000)",
                params![hero_roll],
            )
            .unwrap();

        let hero_neg = make(&mut store, "headless_h4", "HeroNeg", 94, 78);
        store
            .conn
            .execute(
                "INSERT INTO character_subclasses (characterId, classIndex, classId, level, exp, sp, hp, mp, cp, active)                  VALUES (?1, 0, 94, 70, 0, 0, 100.0, 50.0, 50.0, 0)",
                params![hero_neg],
            )
            .unwrap();
        store
            .conn
            .execute(
                "INSERT INTO olympiad_nobles (char_id, class_id, char_name, olympiad_points, competitions_done, competitions_won, competitions_lost, is_noblesse, updated_at)                  VALUES (?1, 94, 'HeroNeg', 50, 5, 3, 2, 1, 1000)",
                params![hero_neg],
            )
            .unwrap();

        // Canonical C4 path: active base class whose classIndex=0 snapshot is stale at Lv75
        // while live `characters.level` is 78 (Hell Knight 91) MUST still win Hero rollover.
        let hero_active_db = make(&mut store, "headless_h5", "HeroActDb", 91, 78);
        store
            .conn
            .execute(
                "INSERT INTO character_subclasses (characterId, classIndex, classId, level, exp, sp, hp, mp, cp, active) \
                 VALUES (?1, 0, 91, 75, 0, 0, 100.0, 50.0, 50.0, 1)",
                params![hero_active_db],
            )
            .unwrap();
        store
            .conn
            .execute(
                "INSERT INTO olympiad_nobles (char_id, class_id, char_name, olympiad_points, competitions_done, competitions_won, competitions_lost, is_noblesse, updated_at) \
                 VALUES (?1, 91, 'HeroActDb', 50, 5, 3, 2, 1, 1000)",
                params![hero_active_db],
            )
            .unwrap();

        // Pending hot level-up: DB `characters.level` and active snapshot are still 75,
        // buffered `self.pending` experience holds level 78 (Phoenix Knight 90) -> must flush & win.
        let hero_active_pend = make(&mut store, "headless_h6", "HeroActPend", 90, 75);
        store
            .conn
            .execute(
                "INSERT INTO character_subclasses (characterId, classIndex, classId, level, exp, sp, hp, mp, cp, active) \
                 VALUES (?1, 0, 90, 75, 0, 0, 100.0, 50.0, 50.0, 1)",
                params![hero_active_pend],
            )
            .unwrap();
        store
            .conn
            .execute(
                "INSERT INTO olympiad_nobles (char_id, class_id, char_name, olympiad_points, competitions_done, competitions_won, competitions_lost, is_noblesse, updated_at) \
                 VALUES (?1, 90, 'HeroActPend', 50, 5, 3, 2, 1, 1000)",
                params![hero_active_pend],
            )
            .unwrap();
        store
            .record_experience(hero_active_pend, 78, 1_511_275_834, 0, false)
            .unwrap();

        let settlement = store
            .settle_olympiad_cycle_atomic(&l2_siege_core::olympiad::OlympiadParams::default(), 2000)
            .unwrap();
        assert_eq!(count_skill(&store, "skills", hero_old, 396), 0);
        assert_eq!(count_skill(&store, "character_subclass_skills", hero_old, 396), 0);
        assert_eq!(count_skill(&store, "skills", hero_old, 1323), 1);
        assert_eq!(count_skill(&store, "character_subclass_skills", hero_old, 1323), 1);
        assert!(
            settlement.new_hero_ids.contains(&hero_roll),
            "base-class Lv78 Duelist on Lv40 subclass must still win Hero rollover: {:?}",
            settlement.new_hero_ids
        );
        assert!(
            settlement.new_hero_ids.contains(&hero_active_db),
            "active base-class Lv78 Hell Knight with stale classIndex=0 snapshot (Lv75, active=1) must win Hero rollover: {:?}",
            settlement.new_hero_ids
        );
        assert!(
            settlement.new_hero_ids.contains(&hero_active_pend),
            "active base-class noble with buffered pending Lv78 must flush and win Hero rollover: {:?}",
            settlement.new_hero_ids
        );
        assert!(!store.pending.contains_key(&hero_active_pend), "flushed noble pending entry must be cleared after commit");
        let flushed_lv: i64 = store
            .conn
            .query_row("SELECT level FROM characters WHERE id = ?1", params![hero_active_pend], |r| r.get(0))
            .unwrap();
        assert_eq!(flushed_lv, 78);
        assert!(
            !settlement.new_hero_ids.contains(&hero_neg),
            "noble with Lv70 base class must NOT win Hero rollover via Lv78 active subclass: {:?}",
            settlement.new_hero_ids
        );

        // Case C: tx_finalize_clan_dissolve revokes clan siege leader skills 246/247 from both tables, keeping 1323.
        let leader = make(&mut store, "headless_c1", "ClanLead", 12, 40);
        let clan = store.create_clan("HeadlessDissolve", leader).unwrap();
        insert_both_skills(&store, leader, i64::from(l2_siege_core::rules::SEAL), "Seal of Ruler");
        insert_both_skills(&store, leader, i64::from(l2_siege_core::rules::HEADQUARTERS), "Build Headquarters");
        insert_both_skills(&store, leader, 1323, "Noblesse Blessing");
        store.dissolve_clan(clan.id, leader).unwrap().expect("clan must dissolve");
        for sid in [
            i64::from(l2_siege_core::rules::SEAL),
            i64::from(l2_siege_core::rules::HEADQUARTERS),
        ] {
            assert_eq!(count_skill(&store, "skills", leader, sid), 0);
            assert_eq!(count_skill(&store, "character_subclass_skills", leader, sid), 0);
        }
        assert_eq!(count_skill(&store, "skills", leader, 1323), 1);
        assert_eq!(count_skill(&store, "character_subclass_skills", leader, 1323), 1);

        let _ = std::fs::remove_file(&db_path);
    }

    #[test]
    fn transfer_class_consuming_items_is_atomic_and_rejects_equipped_or_stale_class() {
        let db_path = temp_db("transfer_class_consuming_items");
        let (mut store, _) = WorldStore::open(&db_path).unwrap();
        store.ensure_account("headless_tc", "pw").unwrap();
        let cid = store
            .create_character(NewCharacterSpec {
                username: "headless_tc".to_string(),
                name: "HeadlessTc1".to_string(),
                race: 0,
                sex: 0,
                class_id: 4,
                hair: 0,
                hair_color: 0,
                face: 0,
                level: 40,
                hp: 1000.0,
                max_hp: 1000.0,
                mp: 400.0,
                max_mp: 400.0,
                cp: 300.0,
                max_cp: 300.0,
                loc_x: 0,
                loc_y: 0,
                loc_z: 0,
                starter_items: Vec::new(),
                starter_skills: Vec::new(),
                starter_shortcuts: Vec::new(),
            })
            .unwrap()
            .id;

        // Add 2 of the 3 Paladin marks (2633, 2820; missing 2734).
        for (sid, name) in [(2633u32, "Mark of Duty"), (2820u32, "Mark of Healer")] {
            store
                .add_item(
                    cid,
                    AddItemSpec {
                        self_id: sid,
                        name: name.to_string(),
                        amount: 1,
                        enchant: 0,
                        slot: 0,
                        stackable: true,
                    },
                )
                .unwrap();
        }

        // (a) Partial-mark rollback: returns missing_required_item, retains both marks, class unchanged.
        assert_eq!(
            store
                .transfer_class_consuming_items(cid, 4, 5, &[2633, 2734, 2820], 1250.0, 1250.0, 520.0, 520.0)
                .unwrap(),
            Err("missing_required_item")
        );
        let ch_a = store.character_by_id(cid).unwrap();
        assert_eq!(ch_a.class_id, 4);
        assert_eq!(ch_a.max_hp, 1000.0);
        assert!(ch_a.items.iter().any(|it| it.self_id == 2633 && it.amount == 1));
        assert!(ch_a.items.iter().any(|it| it.self_id == 2820 && it.amount == 1));

        // Add the 3rd mark (2734), initially marked equipped=1.
        let m2734_id = store
            .add_item(
                cid,
                AddItemSpec {
                    self_id: 2734,
                    name: "Mark of Trust".to_string(),
                    amount: 1,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap()[0]
            .id;
        store
            .conn
            .execute("UPDATE items SET equipped = 1 WHERE id = ?1", params![m2734_id])
            .unwrap();

        // (c) Equipped mark rejection: equipped mark is not consumed and prior marks roll back.
        assert_eq!(
            store
                .transfer_class_consuming_items(cid, 4, 5, &[2633, 2734, 2820], 1250.0, 1250.0, 520.0, 520.0)
                .unwrap(),
            Err("missing_required_item")
        );
        let ch_c = store.character_by_id(cid).unwrap();
        assert_eq!(ch_c.class_id, 4);
        assert!(ch_c.items.iter().any(|it| it.self_id == 2633 && it.amount == 1));
        assert!(ch_c.items.iter().any(|it| it.self_id == 2734 && it.equipped && it.amount == 1));
        assert!(ch_c.items.iter().any(|it| it.self_id == 2820 && it.amount == 1));

        // Unequip 2734 for stale-class and happy-path checks.
        store
            .conn
            .execute("UPDATE items SET equipped = 0 WHERE id = ?1", params![m2734_id])
            .unwrap();

        // (b) expected_class_id mismatch: returns class_changed, retains all 3 marks, class unchanged.
        assert_eq!(
            store
                .transfer_class_consuming_items(cid, 1, 5, &[2633, 2734, 2820], 1250.0, 1250.0, 520.0, 520.0)
                .unwrap(),
            Err("class_changed")
        );
        let ch_b = store.character_by_id(cid).unwrap();
        assert_eq!(ch_b.class_id, 4);
        assert!(ch_b.items.iter().any(|it| it.self_id == 2633 && it.amount == 1));
        assert!(ch_b.items.iter().any(|it| it.self_id == 2734 && it.amount == 1));
        assert!(ch_b.items.iter().any(|it| it.self_id == 2820 && it.amount == 1));

        // (d) Happy path: consumes all 3 marks and updates classId + vitals atomically.
        assert_eq!(
            store
                .transfer_class_consuming_items(cid, 4, 5, &[2633, 2734, 2820], 1250.0, 1250.0, 520.0, 520.0)
                .unwrap(),
            Ok(())
        );
        let ch_d = store.character_by_id(cid).unwrap();
        assert_eq!(ch_d.class_id, 5);
        assert_eq!(ch_d.hp, 1250.0);
        assert_eq!(ch_d.max_hp, 1250.0);
        assert_eq!(ch_d.mp, 520.0);
        assert_eq!(ch_d.max_mp, 520.0);
        assert!(!ch_d.items.iter().any(|it| matches!(it.self_id, 2633 | 2734 | 2820)));

        let _ = fs::remove_dir_all(db_path.parent().unwrap());
    }
}
