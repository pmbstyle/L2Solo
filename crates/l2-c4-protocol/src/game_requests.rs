//! Pure-safe Lineage 2 Chronicle 4 inbound GameServer request packet decoders.
//!
//! Provides:
//! 1. Single-pass schema decoder (`decode_fields`) for all fixed-layout C4 request opcodes
//!    (`c` = u8, `h` = i16 LE, `d` = i32 LE, `s` = NUL-terminated UTF-16LE string).
//! 2. Specialized bounds-validated decoders for every variable-length and conditional C4
//!    request (`Speak`, `Purchase`, `Sell`, `WarehouseDeposit`/`Withdraw`, `PrivateStore*`,
//!    `RecipeShopListSet`, `Macro`, `RequestPledgeCrest`, `RequestSetPledgeCrest`,
//!    `RequestPledgePower`, `ClanWar`).
//! 3. Canonical typed `GameRequest` enum + `decode_game_request(buf)` covering all C4
//!    GameServer inbound opcodes for direct use in pure-Rust server loops.

use std::fmt;

use crate::wire::{PacketReader, WireError};

pub const MAX_WAREHOUSE_LINES: usize = 100;
pub const MAX_RECIPE_SHOP_ENTRIES: usize = 100;
pub const MAX_INVENTORY_CAPACITY: usize = 148;
pub const MAX_PRIVATE_STORE_ROWS: usize = 100;
pub const MAX_MACRO_COMMANDS: usize = 12;
const MIN_MAKE_MACRO_BYTES: usize = 13;
const MIN_MACRO_COMMAND_BYTES: usize = 9;
const MAX_CLAN_WAR_NAME_UTF16: usize = 16;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RequestDecodeError {
    Wire(WireError),
    InvalidSpec(u8),
    InvalidCount(i32),
    InvalidLength { expected: usize, actual: usize },
    UnknownOpcode(u8),
}

impl From<WireError> for RequestDecodeError {
    fn from(value: WireError) -> Self {
        Self::Wire(value)
    }
}

impl fmt::Display for RequestDecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            RequestDecodeError::Wire(ref err) => write!(f, "{err}"),
            RequestDecodeError::InvalidSpec(b) => write!(f, "unsupported field spec byte 0x{b:02x}"),
            RequestDecodeError::InvalidCount(c) => write!(f, "invalid item count {c}"),
            RequestDecodeError::InvalidLength { expected, actual } => {
                write!(f, "invalid packet length {actual} (expected {expected})")
            }
            RequestDecodeError::UnknownOpcode(op) => {
                write!(f, "unknown GameServer request opcode 0x{op:02x}")
            }
        }
    }
}

impl std::error::Error for RequestDecodeError {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecodedFields {
    pub ints: Vec<i32>,
    pub strings: Vec<String>,
    pub end_offset: usize,
}

/// Decodes a sequence of C4 wire fields starting at offset `1` (immediately after the opcode byte).
///
/// Spec characters:
/// - `'c'`: unsigned 8-bit integer (`u8` widened to `i32`, appended to `ints`)
/// - `'h'`: signed 16-bit LE integer (`i16` widened to `i32`, appended to `ints`)
/// - `'d'`: signed 32-bit LE integer (`i32`, appended to `ints`)
/// - `'s'`: NUL-terminated UTF-16LE string (appended to `strings`)
pub fn decode_fields(buf: &[u8], spec: &str) -> Result<DecodedFields, RequestDecodeError> {
    let mut reader = PacketReader::new_from_offset(buf, 1);
    let mut ints = Vec::new();
    let mut strings = Vec::new();
    for &b in spec.as_bytes() {
        match b {
            b'c' => ints.push(i32::from(reader.read_c()?)),
            b'h' => ints.push(i32::from(reader.read_h()?)),
            b'd' => ints.push(reader.read_d()?),
            b's' => strings.push(reader.read_s()?),
            other => return Err(RequestDecodeError::InvalidSpec(other)),
        }
    }
    Ok(DecodedFields {
        ints,
        strings,
        end_offset: reader.offset(),
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpeakRequest {
    pub text: String,
    pub kind: i32,
    pub target: Option<String>,
}

/// Decodes `Say2` / `Speak` (0x38): `text (S)`, `kind (D)`, and if `kind == 2` (Tell) `target (S)`.
pub fn decode_speak(buf: &[u8]) -> Result<SpeakRequest, RequestDecodeError> {
    let mut r = PacketReader::new_from_offset(buf, 1);
    let text = r.read_s()?;
    let kind = r.read_d()?;
    let target = if kind == 2 { Some(r.read_s()?) } else { None };
    Ok(SpeakRequest { text, kind, target })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PurchaseRequest {
    pub list_id: i32,
    /// Flat `(self_id, amount)` pairs (`len == count * 2`).
    pub items_flat: Vec<i32>,
}

/// Decodes `RequestBuyItem` / `Purchase` (0x1F) with exact packet length enforcement (`9 + count * 8`).
/// Returns `Ok(None)` when header/count/length validation fails (matching `Purchase.js`).
pub fn decode_purchase(buf: &[u8], max_count: usize) -> Result<Option<PurchaseRequest>, RequestDecodeError> {
    if buf.len() < 9 {
        return Ok(None);
    }
    let mut r = PacketReader::new_from_offset(buf, 1);
    let list_id = r.read_d()?;
    let count_raw = r.read_d()?;
    if count_raw < 1 || (count_raw as usize) > max_count {
        return Ok(None);
    }
    let count = count_raw as usize;
    let expected = match count.checked_mul(8).and_then(|n| n.checked_add(9)) {
        Some(v) => v,
        None => return Ok(None),
    };
    if buf.len() != expected {
        return Ok(None);
    }
    let mut items_flat = Vec::with_capacity(count * 2);
    for _ in 0..count {
        items_flat.push(r.read_d()?);
        items_flat.push(r.read_d()?);
    }
    Ok(Some(PurchaseRequest { list_id, items_flat }))
}

/// Decodes `RequestSellItem` / `Sell` (0x1E) with exact packet length enforcement (`9 + count * 12`).
/// Returns `Ok(None)` when header/count/length validation fails (matching `Sell.js`).
/// On success returns flat `(object_id, self_id, amount)` triples (`len == count * 3`).
pub fn decode_sell(buf: &[u8], max_count: usize) -> Result<Option<Vec<i32>>, RequestDecodeError> {
    if buf.len() < 9 {
        return Ok(None);
    }
    let mut r = PacketReader::new_from_offset(buf, 1);
    let _list_id = r.read_d()?;
    let count_raw = r.read_d()?;
    if count_raw < 1 || (count_raw as usize) > max_count {
        return Ok(None);
    }
    let count = count_raw as usize;
    let expected = match count.checked_mul(12).and_then(|n| n.checked_add(9)) {
        Some(v) => v,
        None => return Ok(None),
    };
    if buf.len() != expected {
        return Ok(None);
    }
    let mut triples = Vec::with_capacity(count * 3);
    for _ in 0..count {
        triples.push(r.read_d()?);
        triples.push(r.read_d()?);
        triples.push(r.read_d()?);
    }
    Ok(Some(triples))
}

/// Decodes `SendWareHouseDepositList` (0x31) / `SendWareHouseWithDrawList` (0x32) item lines.
/// Enforces `0 <= count <= 100` and exact `buf.len() == 5 + count * 8`.
/// Returns flat `(object_id, amount)` pairs (`len == count * 2`), or `None` if malformed.
pub fn decode_warehouse_lines(buf: &[u8]) -> Option<Vec<i32>> {
    if buf.len() < 5 {
        return None;
    }
    let mut r = PacketReader::new_from_offset(buf, 1);
    let count_raw = r.read_d().ok()?;
    if count_raw < 0 || (count_raw as usize) > MAX_WAREHOUSE_LINES {
        return None;
    }
    let count = count_raw as usize;
    let expected = count.checked_mul(8)?.checked_add(5)?;
    if buf.len() != expected {
        return None;
    }
    let mut pairs = Vec::with_capacity(count * 2);
    for _ in 0..count {
        pairs.push(r.read_d().ok()?);
        pairs.push(r.read_d().ok()?);
    }
    Some(pairs)
}

/// Decodes C4 `RequestPackageSend` (0x9f): exact length `9 + count * 8`,
/// returning `(target_char_id, flat_pairs)`.
pub fn decode_package_send_request(buf: &[u8]) -> Option<(i32, Vec<i32>)> {
    if buf.len() < 9 {
        return None;
    }
    let mut r = PacketReader::new_from_offset(buf, 1);
    let target_char_id = r.read_d().ok()?;
    let count_raw = r.read_d().ok()?;
    if count_raw < 0 || (count_raw as usize) > MAX_WAREHOUSE_LINES {
        return None;
    }
    let count = count_raw as usize;
    let expected = count.checked_mul(8)?.checked_add(9)?;
    if buf.len() != expected {
        return None;
    }
    let mut pairs = Vec::with_capacity(count * 2);
    for _ in 0..count {
        pairs.push(r.read_d().ok()?);
        pairs.push(r.read_d().ok()?);
    }
    Some((target_char_id, pairs))
}

/// Decodes `RequestPrivateStoreBuy` (0x79) rows starting at offset 9:
/// `count` rows of `(object_id: i32, amount: i32, price: i32)` -> flat `Vec<i32>` of length `count * 3`.
pub fn decode_private_store_buy_rows(buf: &[u8], count: usize) -> Result<Vec<i32>, RequestDecodeError> {
    let needed = count
        .checked_mul(12)
        .and_then(|n| n.checked_add(9))
        .ok_or(RequestDecodeError::InvalidCount(count.min(i32::MAX as usize) as i32))?;
    if buf.len() < needed {
        return Err(RequestDecodeError::InvalidLength {
            expected: needed,
            actual: buf.len(),
        });
    }
    let mut r = PacketReader::new_from_offset(buf, 9);
    let mut out = Vec::with_capacity(count * 3);
    for _ in 0..count {
        out.push(r.read_d()?);
        out.push(r.read_d()?);
        out.push(r.read_d()?);
    }
    Ok(out)
}

/// Decodes `RequestPrivateStoreSell` (0x96) rows starting at offset 9:
/// `count` rows of `(object_id: D, self_id: D, _unk1: H, _unk2: H, amount: D, price: D)` ->
/// flat `(object_id, self_id, amount, price)` quads (`len == count * 4`).
pub fn decode_private_store_sell_rows(buf: &[u8], count: usize) -> Result<Vec<i32>, RequestDecodeError> {
    let needed = count
        .checked_mul(20)
        .and_then(|n| n.checked_add(9))
        .ok_or(RequestDecodeError::InvalidCount(count.min(i32::MAX as usize) as i32))?;
    if buf.len() < needed {
        return Err(RequestDecodeError::InvalidLength {
            expected: needed,
            actual: buf.len(),
        });
    }
    let mut r = PacketReader::new_from_offset(buf, 9);
    let mut out = Vec::with_capacity(count * 4);
    for _ in 0..count {
        let object_id = r.read_d()?;
        let self_id = r.read_d()?;
        let _unk1 = r.read_h()?;
        let _unk2 = r.read_h()?;
        let amount = r.read_d()?;
        let price = r.read_d()?;
        out.push(object_id);
        out.push(self_id);
        out.push(amount);
        out.push(price);
    }
    Ok(out)
}

/// Decodes `SetPrivateStoreListBuy` (0x91) rows starting at offset 5:
/// `count` rows of `(self_id: D, enchant: H, _unk: H, count: D, price: D)` ->
/// flat `(self_id, enchant, count, price)` quads (`len == count * 4`).
pub fn decode_private_store_list_buy_rows(buf: &[u8], count: usize) -> Result<Vec<i32>, RequestDecodeError> {
    let needed = count
        .checked_mul(16)
        .and_then(|n| n.checked_add(5))
        .ok_or(RequestDecodeError::InvalidCount(count.min(i32::MAX as usize) as i32))?;
    if buf.len() < needed {
        return Err(RequestDecodeError::InvalidLength {
            expected: needed,
            actual: buf.len(),
        });
    }
    let mut r = PacketReader::new_from_offset(buf, 5);
    let mut out = Vec::with_capacity(count * 4);
    for _ in 0..count {
        let self_id = r.read_d()?;
        let enchant = i32::from(r.read_h()?);
        let _unk = r.read_h()?;
        let qty = r.read_d()?;
        let price = r.read_d()?;
        out.push(self_id);
        out.push(enchant);
        out.push(qty);
        out.push(price);
    }
    Ok(out)
}

/// Decodes `SetPrivateStoreListSell` (0x74) rows starting at offset 9:
/// `count` rows of `(object_id: D, count: D, price: D)` -> flat triples (`len == count * 3`).
pub fn decode_private_store_list_sell_rows(buf: &[u8], count: usize) -> Result<Vec<i32>, RequestDecodeError> {
    decode_private_store_buy_rows(buf, count)
}

/// Decodes `RequestRecipeShopListSet` (0xB2) with exact length `5 + count * 8` and `0 <= count <= 100`.
/// Returns flat `(recipe_id, price)` pairs (`len == count * 2`), or `None` if malformed.
pub fn decode_recipe_shop_list_set(buf: &[u8]) -> Option<Vec<i32>> {
    if buf.len() < 5 {
        return None;
    }
    let mut r = PacketReader::new_from_offset(buf, 1);
    let count_raw = r.read_d().ok()?;
    if count_raw < 0 || (count_raw as usize) > MAX_RECIPE_SHOP_ENTRIES {
        return None;
    }
    let count = count_raw as usize;
    let expected = count.checked_mul(8)?.checked_add(5)?;
    if buf.len() != expected {
        return None;
    }
    let mut pairs = Vec::with_capacity(count * 2);
    for _ in 0..count {
        pairs.push(r.read_d().ok()?);
        pairs.push(r.read_d().ok()?);
    }
    Some(pairs)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MacroCommandInput {
    pub entry: u8,
    pub cmd_type: u8,
    pub d1: i32,
    pub d2: u8,
    pub command: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MacroMakeRequest {
    pub id: i32,
    pub name: String,
    pub descr: String,
    pub acronym: String,
    pub icon: u8,
    pub commands: Vec<MacroCommandInput>,
}

/// Decodes `RequestMakeMacro` (0xC1) matching `Macro.js::readMacro`.
/// Returns `Ok(None)` on truncated framing or `count > 12`, and `Err(Wire(UnterminatedString))`
/// when any UTF-16LE string lacks its terminator.
pub fn decode_macro_make(buf: &[u8]) -> Result<Option<MacroMakeRequest>, RequestDecodeError> {
    if buf.len() < MIN_MAKE_MACRO_BYTES {
        return Ok(None);
    }
    let mut r = PacketReader::new_from_offset(buf, 1);
    let id = r.read_d()?;
    let name = r.read_s()?;
    let descr = r.read_s()?;
    let acronym = r.read_s()?;
    if r.offset() + 2 > buf.len() {
        return Ok(None);
    }
    let icon = r.read_c()?;
    let count = usize::from(r.read_c()?);
    if count > MAX_MACRO_COMMANDS {
        return Ok(None);
    }
    let mut commands = Vec::with_capacity(count);
    for _ in 0..count {
        if r.offset() + MIN_MACRO_COMMAND_BYTES > buf.len() {
            return Ok(None);
        }
        let entry = r.read_c()?;
        let cmd_type = r.read_c()?;
        let d1 = r.read_d()?;
        let d2 = r.read_c()?;
        let command = r.read_s()?;
        commands.push(MacroCommandInput {
            entry,
            cmd_type,
            d1,
            d2,
            command,
        });
    }
    Ok(Some(MacroMakeRequest {
        id,
        name,
        descr,
        acronym,
        icon,
        commands,
    }))
}

/// Decodes `RequestPledgeCrest` (0x68): `crest_id (D)` + optional `clan_id (D)` when `buf.len() >= 9`.
pub fn decode_pledge_crest(buf: &[u8]) -> Result<(i32, i32), RequestDecodeError> {
    let mut r = PacketReader::new_from_offset(buf, 1);
    let crest_id = r.read_d()?;
    let clan_id = if buf.len() >= 9 { r.read_d()? } else { 0 };
    Ok((crest_id, clan_id))
}

/// C4 `RequestSetPledgeCrest` (`0x53`) maximum payload size in bytes (matches `MAX_CLAN_CREST_BYTES`).
pub const MAX_SET_PLEDGE_CREST_BYTES: usize = 3072;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SetPledgeCrestOutcome {
    TruncatedHeader,
    InvalidSize(i32),
    TruncatedData(i32),
    Valid { length: i32, data: Vec<u8> },
}

/// Decodes `RequestSetPledgeCrest` (0x53) matching `RequestSetPledgeCrest.js` rejection reasons.
pub fn decode_set_pledge_crest(buf: &[u8], max_bytes: usize) -> SetPledgeCrestOutcome {
    if buf.len() < 5 {
        return SetPledgeCrestOutcome::TruncatedHeader;
    }
    let mut r = PacketReader::new_from_offset(buf, 1);
    let Ok(length) = r.read_d() else {
        return SetPledgeCrestOutcome::TruncatedHeader;
    };
    if length < 0 || (length as usize) > max_bytes {
        return SetPledgeCrestOutcome::InvalidSize(length);
    }
    let len_usize = length as usize;
    if buf.len() < 5 + len_usize {
        return SetPledgeCrestOutcome::TruncatedData(length);
    }
    let Ok(bytes) = r.read_b(len_usize) else {
        return SetPledgeCrestOutcome::TruncatedData(length);
    };
    SetPledgeCrestOutcome::Valid {
        length,
        data: bytes.to_vec(),
    }
}

/// Decodes `RequestPledgePower` (0xC0): `member_id (D)`, `action (D)`, and when `action == 3`,
/// `privileges (D)`. Returns `Ok(None)` when packet is truncated (matching `RequestPledgePower.js`).
pub fn decode_pledge_power(buf: &[u8]) -> Result<Option<(i32, i32, i32)>, RequestDecodeError> {
    if buf.len() < 9 {
        return Ok(None);
    }
    let mut r = PacketReader::new_from_offset(buf, 1);
    let member_id = r.read_d()?;
    let action = r.read_d()?;
    let privileges = if action == 3 {
        if buf.len() < 13 {
            return Ok(None);
        }
        r.read_d()?
    } else {
        0
    };
    Ok(Some((member_id, action, privileges)))
}

/// Decodes `RequestStartPledgeWar` (0x4D) / `RequestStopPledgeWar` (0x4F):
/// reads a NUL-terminated UTF-16LE clan name and verifies `offset == buf.len()` and
/// UTF-16 code unit length `<= 16`. Returns `Err(Wire(UnterminatedString))` when unterminated.
pub fn decode_clan_war_name(buf: &[u8]) -> Result<Option<String>, RequestDecodeError> {
    let mut r = PacketReader::new_from_offset(buf, 1);
    let name = r.read_s()?;
    if r.offset() != buf.len() || name.encode_utf16().count() > MAX_CLAN_WAR_NAME_UTF16 {
        return Ok(None);
    }
    Ok(Some(name))
}

/// Decodes `RequestBlock` (0xA0): `action (D)` (`0`=block, `1`=unblock, `2`=list,
/// `3`=allblock, `4`=allunblock), plus `name (S)` when `action` is `0` or `1`.
/// Returns `Ok(None)` for truncated or unknown action codes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BlockRequest {
    Block { name: String },
    Unblock { name: String },
    BlockList,
    AllBlock,
    AllUnblock,
}

pub fn decode_block_request(buf: &[u8]) -> Result<Option<BlockRequest>, RequestDecodeError> {
    if buf.len() < 5 {
        return Ok(None);
    }
    let mut r = PacketReader::new_from_offset(buf, 1);
    let kind = r.read_d()?;
    match kind {
        0 => Ok(r.read_s().ok().map(|name| BlockRequest::Block { name })),
        1 => Ok(r.read_s().ok().map(|name| BlockRequest::Unblock { name })),
        2 => Ok(Some(BlockRequest::BlockList)),
        3 => Ok(Some(BlockRequest::AllBlock)),
        4 => Ok(Some(BlockRequest::AllUnblock)),
        _ => Ok(None),
    }
}

/// Canonical typed pure-Rust representation of L2 C4 inbound GameServer requests.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GameRequest {
    ProtocolVersion { protocol: i32 },
    MoveToLocation { dst_x: i32, dst_y: i32, dst_z: i32, src_x: i32, src_y: i32, src_z: i32 },
    EnterWorld,
    Action { id: i32, loc_x: i32, loc_y: i32, loc_z: i32, action_id: u8 },
    AuthLogin { username: String, key2: i32, key1: i32 },
    Logout,
    Attack { id: i32, loc_x: i32, loc_y: i32, loc_z: i32, action_id: u8 },
    CreateNewChar { name: String, race: i32, sex: i32, class_id: i32, hair: i32, hair_color: i32, face: i32 },
    CharDelete { slot: i32 },
    CharSelected { slot: i32 },
    EnterCharCreation,
    ItemsList,
    UnequipItem { slot: i32 },
    DropItem { id: i32, count: i32, loc_x: i32, loc_y: i32, loc_z: i32 },
    UseItem { id: i32 },
    TradeRequest { target_id: i32 },
    AddTradeItem { trade_id: i32, object_id: i32, count: i32 },
    TradeDone { response: i32 },
    /// C4 client opcode `0x44` (trade request answer; `1` accepts, `0`/`-1` declines).
    AnswerTradeRequest { response: i32 },
    SocialAction { action_id: i32 },
    ChangeWaitType { wait_type: i32 },
    Sell { items_flat: Option<Vec<i32>> },
    Purchase(Option<PurchaseRequest>),
    HtmlLink { link: String },
    RequestJoinPledge { target_id: i32 },
    RequestAnswerJoinPledge { answer: i32 },
    RequestWithdrawalPledge,
    RequestOustPledgeMember { name: String },
    AskForTeamUp { name: String, distribution: i32 },
    AnswerForTeamUp { answer: i32 },
    DismissParty,
    /// C4 client opcode `0x2d` (party leader dismisses/disbands the party).
    RequestDismissParty,
    OustPartyMember { name: String },
    /// C4 client opcode `0xee` (party leader transfers leadership to another member).
    ChangePartyLeader { name: String },
    SkillUse { skill_id: i32, ctrl: i32, shift: u8 },
    Appeared,
    WarehouseDeposit { pairs_flat: Option<Vec<i32>> },
    WarehouseWithdraw { pairs_flat: Option<Vec<i32>> },
    /// C4 client opcode `0x9e` (`RequestPackageSendableItemList`).
    RequestPackageSendableItemList { object_id: i32 },
    /// C4 client opcode `0x9f` (`RequestPackageSend`).
    RequestPackageSend { parsed: Option<(i32, Vec<i32>)> },
    AddShortcut { kind: i32, slot: i32, id: i32, unknown: i32 },
    RemoveShortcut { slot: i32 },
    StopMove { loc_x: i32, loc_y: i32, loc_z: i32, head: i32 },
    DestCancel { unselect_mode: i16 },
    Speak(SpeakRequest),
    RequestPledgeMemberList,
    SkillsList,
    ActionUse { action_id: i32, ctrl: i32, shift: u8 },
    Restart,
    ValidatePosition { loc_x: i32, loc_y: i32, loc_z: i32, head: i32, vehicle_id: i32 },
    StartRotating,
    FinishRotating,
    ClanWarDeclare { name: Option<String> },
    ClanWarWithdraw { name: Option<String> },
    RequestSetPledgeCrest(SetPledgeCrestOutcome),
    RequestGiveNickName { name: String, title: String },
    ShowBoard,
    EnchantItem { object_id: i32 },
    TrashItem { id: i32, count: i32 },
    /// C4 `0x5c` boarding request (17B: opcode + `vehicle_id, loc_x, loc_y, loc_z`).
    GetOnVehicle { vehicle_id: i32, loc_x: i32, loc_y: i32, loc_z: i32 },
    /// C4 `0x5c` in-vehicle movement request (29B: opcode + `vehicle_id, dst_x..z, orig_x..z`).
    MoveToLocationInVehicle {
        vehicle_id: i32,
        dst_x: i32,
        dst_y: i32,
        dst_z: i32,
        orig_x: i32,
        orig_y: i32,
        orig_z: i32,
    },
    /// C4 `0x5d` disembark request (17B: opcode + `vehicle_id, loc_x, loc_y, loc_z`).
    GetOffVehicle { vehicle_id: i32, loc_x: i32, loc_y: i32, loc_z: i32 },
    /// C4 `0x5d` stop-in-vehicle request (21B: opcode + `vehicle_id, loc_x, loc_y, loc_z, head`).
    CannotMoveAnymoreInVehicle {
        vehicle_id: i32,
        loc_x: i32,
        loc_y: i32,
        loc_z: i32,
        head: i32,
    },
    FriendInvite { name: String },
    AnswerFriendInvite { response: i32 },
    FriendList,
    FriendDel { name: String },
    QuestList,
    QuestAbort { quest_id: i32 },
    RequestPledgeInfo { clan_id: i32 },
    RequestPledgeCrest { crest_id: i32, clan_id: i32 },
    RequestAcquireSkillInfo { id: i32, level: i32, skill_type: i32 },
    RequestAcquireSkill { id: i32, level: i32, skill_type: i32 },
    RestartPoint { location: i32 },
    CrystallizeItem { object_id: i32, count: i32 },
    PrivateStoreManageSell,
    PrivateStoreListSell { parsed: Option<(bool, Vec<i32>)> },
    PrivateStoreQuitSell,
    PrivateStoreTitle { store_type: u8, title: String },
    PrivateStoreBuy { parsed: Option<(i32, Vec<i32>)> },
    PetitionSubmit { content: String, kind: i32 },
    PetitionCancel,
    GmList,
    RequestJoinAlly { target_id: i32 },
    RequestAnswerJoinAlly { answer: i32 },
    RequestWithdrawalAlly,
    RequestOustAlly { name: String },
    RequestDismissAlly,
    RequestSetAllyCrest(SetPledgeCrestOutcome),
    RequestAllyCrest { crest_id: i32 },
    RequestAllyInfo,
    PetRename { name: String },
    PetUseItem { object_id: i32 },
    PetDepositItem { object_id: i32, amount: i32 },
    PetWithdrawItem { object_id: i32, amount: i32 },
    PrivateStoreManageBuy,
    PrivateStoreListBuy { rows_flat: Option<Vec<i32>> },
    PrivateStoreQuitBuy,
    PrivateStoreSell { parsed: Option<(i32, Vec<i32>)> },
    RequestSkillCoolTime,
    RequestBlock { action: Option<BlockRequest> },
    UserCommand { command: i32 },
    MultiSellChoose { list_id: i32, entry_id: i32, amount: i32 },
    RecipeBookOpen { book_type: i32 },
    RecipeItemMakeInfo { recipe_id: i32 },
    RecipeItemMakeSelf { recipe_id: i32 },
    RecipeShopManageList,
    RecipeShopMessageSet { title: String },
    RecipeShopListSet { pairs_flat: Option<Vec<i32>> },
    RecipeShopManageQuit,
    RecipeShopManageCancel,
    RecipeShopMakeInfo { crafter_id: i32, recipe_id: i32 },
    RecipeShopMakeItem { crafter_id: i32, recipe_id: i32, unknown: i32 },
    RecipeShopManagePrev,
    Recommend { target_id: i32 },
    HennaList,
    HennaItemInfo { symbol_id: i32 },
    HennaEquip { symbol_id: i32 },
    HennaRemoveList,
    HennaItemRemoveInfo { symbol_id: i32 },
    HennaRemove { symbol_id: i32 },
    DlgAnswer { message_id: i32, answer: i32, requester_id: i32 },
    RequestPledgePower { parsed: Option<(i32, i32, i32)> },
    MacroMake(Option<MacroMakeRequest>),
    MacroDelete { macro_id: i32 },
    RequestSsqStatus { page: u8 },
    ShowMap,
    ExtendedAutoSoulShot { item_id: i32, enabled: i32 },
    ExtendedEnchantSkillInfo { skill_id: i32, skill_level: i32 },
    ExtendedEnchantSkill { skill_id: i32, skill_level: i32 },
    ExtendedOther { sub_opcode: i16 },
}

impl GameRequest {
    /// Returns a static, allocation-free label for hot-path opcode profiling.
    pub const fn perf_label(&self) -> &'static str {
        match self {
            Self::ProtocolVersion { .. } => "ProtocolVersion",
            Self::MoveToLocation { .. } => "MoveToLocation",
            Self::EnterWorld => "EnterWorld",
            Self::Action { .. } => "Action",
            Self::AuthLogin { .. } => "AuthLogin",
            Self::Logout => "Logout",
            Self::Attack { .. } => "Attack",
            Self::CreateNewChar { .. } => "CreateNewChar",
            Self::CharDelete { .. } => "CharDelete",
            Self::CharSelected { .. } => "CharSelected",
            Self::EnterCharCreation => "EnterCharCreation",
            Self::ItemsList => "ItemsList",
            Self::UnequipItem { .. } => "UnequipItem",
            Self::DropItem { .. } => "DropItem",
            Self::UseItem { .. } => "UseItem",
            Self::TradeRequest { .. } => "TradeRequest",
            Self::AddTradeItem { .. } => "AddTradeItem",
            Self::TradeDone { .. } => "TradeDone",
            Self::AnswerTradeRequest { .. } => "AnswerTradeRequest",
            Self::SocialAction { .. } => "SocialAction",
            Self::ChangeWaitType { .. } => "ChangeWaitType",
            Self::Sell { .. } => "Sell",
            Self::Purchase(_) => "Purchase",
            Self::HtmlLink { .. } => "HtmlLink",
            Self::RequestJoinPledge { .. } => "RequestJoinPledge",
            Self::RequestAnswerJoinPledge { .. } => "RequestAnswerJoinPledge",
            Self::RequestWithdrawalPledge => "RequestWithdrawalPledge",
            Self::RequestOustPledgeMember { .. } => "RequestOustPledgeMember",
            Self::AskForTeamUp { .. } => "AskForTeamUp",
            Self::AnswerForTeamUp { .. } => "AnswerForTeamUp",
            Self::DismissParty => "DismissParty",
            Self::RequestDismissParty => "RequestDismissParty",
            Self::OustPartyMember { .. } => "OustPartyMember",
            Self::ChangePartyLeader { .. } => "ChangePartyLeader",
            Self::SkillUse { .. } => "SkillUse",
            Self::Appeared => "Appeared",
            Self::WarehouseDeposit { .. } => "WarehouseDeposit",
            Self::WarehouseWithdraw { .. } => "WarehouseWithdraw",
            Self::RequestPackageSendableItemList { .. } => "RequestPackageSendableItemList",
            Self::RequestPackageSend { .. } => "RequestPackageSend",
            Self::AddShortcut { .. } => "AddShortcut",
            Self::RemoveShortcut { .. } => "RemoveShortcut",
            Self::StopMove { .. } => "StopMove",
            Self::DestCancel { .. } => "DestCancel",
            Self::Speak(_) => "Speak",
            Self::RequestPledgeMemberList => "RequestPledgeMemberList",
            Self::SkillsList => "SkillsList",
            Self::ActionUse { .. } => "ActionUse",
            Self::Restart => "Restart",
            Self::ValidatePosition { .. } => "ValidatePosition",
            Self::StartRotating => "StartRotating",
            Self::FinishRotating => "FinishRotating",
            Self::ClanWarDeclare { .. } => "ClanWarDeclare",
            Self::ClanWarWithdraw { .. } => "ClanWarWithdraw",
            Self::RequestSetPledgeCrest(_) => "RequestSetPledgeCrest",
            Self::RequestGiveNickName { .. } => "RequestGiveNickName",
            Self::ShowBoard => "ShowBoard",
            Self::EnchantItem { .. } => "EnchantItem",
            Self::TrashItem { .. } => "TrashItem",
            Self::GetOnVehicle { .. } => "GetOnVehicle",
            Self::MoveToLocationInVehicle { .. } => "MoveToLocationInVehicle",
            Self::GetOffVehicle { .. } => "GetOffVehicle",
            Self::CannotMoveAnymoreInVehicle { .. } => "CannotMoveAnymoreInVehicle",
            Self::FriendInvite { .. } => "FriendInvite",
            Self::AnswerFriendInvite { .. } => "AnswerFriendInvite",
            Self::FriendList => "FriendList",
            Self::FriendDel { .. } => "FriendDel",
            Self::QuestList => "QuestList",
            Self::QuestAbort { .. } => "QuestAbort",
            Self::RequestPledgeInfo { .. } => "RequestPledgeInfo",
            Self::RequestPledgeCrest { .. } => "RequestPledgeCrest",
            Self::RequestAcquireSkillInfo { .. } => "RequestAcquireSkillInfo",
            Self::RequestAcquireSkill { .. } => "RequestAcquireSkill",
            Self::RestartPoint { .. } => "RestartPoint",
            Self::CrystallizeItem { .. } => "CrystallizeItem",
            Self::PrivateStoreManageSell => "PrivateStoreManageSell",
            Self::PrivateStoreListSell { .. } => "PrivateStoreListSell",
            Self::PrivateStoreQuitSell => "PrivateStoreQuitSell",
            Self::PrivateStoreTitle { .. } => "PrivateStoreTitle",
            Self::PrivateStoreBuy { .. } => "PrivateStoreBuy",
            Self::PetitionSubmit { .. } => "PetitionSubmit",
            Self::PetitionCancel => "PetitionCancel",
            Self::GmList => "GmList",
            Self::RequestJoinAlly { .. } => "RequestJoinAlly",
            Self::RequestAnswerJoinAlly { .. } => "RequestAnswerJoinAlly",
            Self::RequestWithdrawalAlly => "RequestWithdrawalAlly",
            Self::RequestOustAlly { .. } => "RequestOustAlly",
            Self::RequestDismissAlly => "RequestDismissAlly",
            Self::RequestSetAllyCrest(_) => "RequestSetAllyCrest",
            Self::RequestAllyCrest { .. } => "RequestAllyCrest",
            Self::RequestAllyInfo => "RequestAllyInfo",
            Self::PetRename { .. } => "PetRename",
            Self::PetUseItem { .. } => "PetUseItem",
            Self::PetDepositItem { .. } => "PetDepositItem",
            Self::PetWithdrawItem { .. } => "PetWithdrawItem",
            Self::PrivateStoreManageBuy => "PrivateStoreManageBuy",
            Self::PrivateStoreListBuy { .. } => "PrivateStoreListBuy",
            Self::PrivateStoreQuitBuy => "PrivateStoreQuitBuy",
            Self::PrivateStoreSell { .. } => "PrivateStoreSell",
            Self::RequestSkillCoolTime => "RequestSkillCoolTime",
            Self::RequestBlock { .. } => "RequestBlock",
            Self::UserCommand { .. } => "UserCommand",
            Self::MultiSellChoose { .. } => "MultiSellChoose",
            Self::RecipeBookOpen { .. } => "RecipeBookOpen",
            Self::RecipeItemMakeInfo { .. } => "RecipeItemMakeInfo",
            Self::RecipeItemMakeSelf { .. } => "RecipeItemMakeSelf",
            Self::RecipeShopManageList => "RecipeShopManageList",
            Self::RecipeShopMessageSet { .. } => "RecipeShopMessageSet",
            Self::RecipeShopListSet { .. } => "RecipeShopListSet",
            Self::RecipeShopManageQuit => "RecipeShopManageQuit",
            Self::RecipeShopManageCancel => "RecipeShopManageCancel",
            Self::RecipeShopMakeInfo { .. } => "RecipeShopMakeInfo",
            Self::RecipeShopMakeItem { .. } => "RecipeShopMakeItem",
            Self::RecipeShopManagePrev => "RecipeShopManagePrev",
            Self::Recommend { .. } => "Recommend",
            Self::HennaList => "HennaList",
            Self::HennaItemInfo { .. } => "HennaItemInfo",
            Self::HennaEquip { .. } => "HennaEquip",
            Self::HennaRemoveList => "HennaRemoveList",
            Self::HennaItemRemoveInfo { .. } => "HennaItemRemoveInfo",
            Self::HennaRemove { .. } => "HennaRemove",
            Self::DlgAnswer { .. } => "DlgAnswer",
            Self::RequestPledgePower { .. } => "RequestPledgePower",
            Self::MacroMake(_) => "MacroMake",
            Self::MacroDelete { .. } => "MacroDelete",
            Self::RequestSsqStatus { .. } => "RequestSsqStatus",
            Self::ShowMap => "ShowMap",
            Self::ExtendedAutoSoulShot { .. } => "ExtendedAutoSoulShot",
            Self::ExtendedEnchantSkillInfo { .. } => "ExtendedEnchantSkillInfo",
            Self::ExtendedEnchantSkill { .. } => "ExtendedEnchantSkill",
            Self::ExtendedOther { .. } => "ExtendedOther",
        }
    }
}

/// Decodes a raw decrypted C4 GameServer inbound packet buffer (starting with opcode byte at `[0]`).
pub fn decode_game_request(buf: &[u8]) -> Result<GameRequest, RequestDecodeError> {
    let &opcode = buf.first().ok_or(RequestDecodeError::Wire(WireError::UnexpectedEof {
        offset: 0,
        needed: 1,
    }))?;
    let mut r = PacketReader::new_from_offset(buf, 1);
    match opcode {
        0x00 => Ok(GameRequest::ProtocolVersion { protocol: r.read_d()? }),
        0x01 => Ok(GameRequest::MoveToLocation {
            dst_x: r.read_d()?,
            dst_y: r.read_d()?,
            dst_z: r.read_d()?,
            src_x: r.read_d()?,
            src_y: r.read_d()?,
            src_z: r.read_d()?,
        }),
        0x03 => Ok(GameRequest::EnterWorld),
        0x04 => Ok(GameRequest::Action {
            id: r.read_d()?,
            loc_x: r.read_d()?,
            loc_y: r.read_d()?,
            loc_z: r.read_d()?,
            action_id: r.read_c()?,
        }),
        0x08 => Ok(GameRequest::AuthLogin {
            username: r.read_s()?,
            key2: r.read_d()?,
            key1: r.read_d()?,
        }),
        0x09 => Ok(GameRequest::Logout),
        0x0a => Ok(GameRequest::Attack {
            id: r.read_d()?,
            loc_x: r.read_d()?,
            loc_y: r.read_d()?,
            loc_z: r.read_d()?,
            action_id: r.read_c()?,
        }),
        0x0b => {
            let name = r.read_s()?;
            let race = r.read_d()?;
            let sex = r.read_d()?;
            let class_id = r.read_d()?;
            for _ in 0..6 {
                let _ = r.read_d()?;
            }
            let hair = r.read_d()?;
            let hair_color = r.read_d()?;
            let face = r.read_d()?;
            Ok(GameRequest::CreateNewChar {
                name,
                race,
                sex,
                class_id,
                hair,
                hair_color,
                face,
            })
        }
        0x0c => Ok(GameRequest::CharDelete { slot: r.read_d()? }),
        0x0d => Ok(GameRequest::CharSelected { slot: r.read_d()? }),
        0x0e => Ok(GameRequest::EnterCharCreation),
        0x0f => Ok(GameRequest::ItemsList),
        0x11 => Ok(GameRequest::UnequipItem { slot: r.read_d()? }),
        0x12 => Ok(GameRequest::DropItem {
            id: r.read_d()?,
            count: r.read_d()?,
            loc_x: r.read_d()?,
            loc_y: r.read_d()?,
            loc_z: r.read_d()?,
        }),
        0x14 => Ok(GameRequest::UseItem { id: r.read_d()? }),
        0x15 => Ok(GameRequest::TradeRequest { target_id: r.read_d()? }),
        0x16 => Ok(GameRequest::AddTradeItem {
            trade_id: r.read_d()?,
            object_id: r.read_d()?,
            count: r.read_d()?,
        }),
        0x17 => Ok(GameRequest::TradeDone { response: r.read_d()? }),
        0x1b => Ok(GameRequest::SocialAction { action_id: r.read_d()? }),
        0x1d => Ok(GameRequest::ChangeWaitType { wait_type: r.read_d()? }),
        0x1e => Ok(GameRequest::Sell {
            items_flat: decode_sell(buf, MAX_INVENTORY_CAPACITY)?,
        }),
        0x1f => Ok(GameRequest::Purchase(decode_purchase(
            buf,
            MAX_INVENTORY_CAPACITY,
        )?)),
        0x21 => Ok(GameRequest::HtmlLink { link: r.read_s()? }),
        0x24 => Ok(GameRequest::RequestJoinPledge { target_id: r.read_d()? }),
        0x25 => Ok(GameRequest::RequestAnswerJoinPledge { answer: r.read_d()? }),
        0x26 => Ok(GameRequest::RequestWithdrawalPledge),
        0x27 => Ok(GameRequest::RequestOustPledgeMember { name: r.read_s()? }),
        0x29 => Ok(GameRequest::AskForTeamUp {
            name: r.read_s()?,
            distribution: r.read_d()?,
        }),
        0x2a => Ok(GameRequest::AnswerForTeamUp { answer: r.read_d()? }),
        0x2b => Ok(GameRequest::DismissParty),
        0x2c => Ok(GameRequest::OustPartyMember { name: r.read_s()? }),
        0x2d => Ok(GameRequest::RequestDismissParty),
        0xee => Ok(GameRequest::ChangePartyLeader { name: r.read_s()? }),
        0x2f => Ok(GameRequest::SkillUse {
            skill_id: r.read_d()?,
            ctrl: r.read_d()?,
            shift: r.read_c()?,
        }),
        0x30 => Ok(GameRequest::Appeared),
        0x31 => Ok(GameRequest::WarehouseDeposit {
            pairs_flat: decode_warehouse_lines(buf),
        }),
        0x32 => Ok(GameRequest::WarehouseWithdraw {
            pairs_flat: decode_warehouse_lines(buf),
        }),
        0x33 => Ok(GameRequest::AddShortcut {
            kind: r.read_d()?,
            slot: r.read_d()?,
            id: r.read_d()?,
            unknown: r.read_d()?,
        }),
        0x35 => Ok(GameRequest::RemoveShortcut { slot: r.read_d()? }),
        0x36 => Ok(GameRequest::StopMove {
            loc_x: r.read_d()?,
            loc_y: r.read_d()?,
            loc_z: r.read_d()?,
            head: r.read_d()?,
        }),
        0x37 => Ok(GameRequest::DestCancel { unselect_mode: r.read_h()? }),
        0x38 => Ok(GameRequest::Speak(decode_speak(buf)?)),
        0x3c => Ok(GameRequest::RequestPledgeMemberList),
        0x3f => Ok(GameRequest::SkillsList),
        0x44 => Ok(GameRequest::AnswerTradeRequest { response: r.read_d()? }),
        0x45 => Ok(GameRequest::ActionUse {
            action_id: r.read_d()?,
            ctrl: r.read_d()?,
            shift: r.read_c()?,
        }),
        0x46 => Ok(GameRequest::Restart),
        0x48 => Ok(GameRequest::ValidatePosition {
            loc_x: r.read_d()?,
            loc_y: r.read_d()?,
            loc_z: r.read_d()?,
            head: r.read_d()?,
            vehicle_id: r.read_d()?,
        }),
        0x4a => Ok(GameRequest::StartRotating),
        0x4b => Ok(GameRequest::FinishRotating),
        0x4d => Ok(GameRequest::ClanWarDeclare {
            name: decode_clan_war_name(buf)?,
        }),
        0x4f => Ok(GameRequest::ClanWarWithdraw {
            name: decode_clan_war_name(buf)?,
        }),
        0x53 => Ok(GameRequest::RequestSetPledgeCrest(decode_set_pledge_crest(
            buf,
            MAX_SET_PLEDGE_CREST_BYTES,
        ))),
        0x55 => Ok(GameRequest::RequestGiveNickName {
            name: r.read_s()?,
            title: r.read_s()?,
        }),
        0x57 => Ok(GameRequest::ShowBoard),
        0x58 => Ok(GameRequest::EnchantItem { object_id: r.read_d()? }),
        0x59 => Ok(GameRequest::TrashItem {
            id: r.read_d()?,
            count: r.read_d()?,
        }),
        0x5c => {
            if buf.len() >= 29 {
                Ok(GameRequest::MoveToLocationInVehicle {
                    vehicle_id: r.read_d()?,
                    dst_x: r.read_d()?,
                    dst_y: r.read_d()?,
                    dst_z: r.read_d()?,
                    orig_x: r.read_d()?,
                    orig_y: r.read_d()?,
                    orig_z: r.read_d()?,
                })
            } else {
                Ok(GameRequest::GetOnVehicle {
                    vehicle_id: r.read_d()?,
                    loc_x: r.read_d()?,
                    loc_y: r.read_d()?,
                    loc_z: r.read_d()?,
                })
            }
        }
        0x5d => {
            // C4 GameServer wire (unpadded or `PacketWriter::finish(false)`):
            // GetOffVehicle=17B raw / 20B finish(false);
            // CannotMoveAnymoreInVehicle=21B raw / 24B finish(false) / 32B finish(true).
            // Never pass `finish(true)` for GetOffVehicle (24B collides with 4-byte-padded stop).
            if buf.len() >= 21 {
                Ok(GameRequest::CannotMoveAnymoreInVehicle {
                    vehicle_id: r.read_d()?,
                    loc_x: r.read_d()?,
                    loc_y: r.read_d()?,
                    loc_z: r.read_d()?,
                    head: r.read_d()?,
                })
            } else {
                Ok(GameRequest::GetOffVehicle {
                    vehicle_id: r.read_d()?,
                    loc_x: r.read_d()?,
                    loc_y: r.read_d()?,
                    loc_z: r.read_d()?,
                })
            }
        }
        0x5e => Ok(GameRequest::FriendInvite { name: r.read_s()? }),
        0x5f => Ok(GameRequest::AnswerFriendInvite { response: r.read_d()? }),
        0x60 => Ok(GameRequest::FriendList),
        0x61 => Ok(GameRequest::FriendDel { name: r.read_s()? }),
        0x63 => Ok(GameRequest::QuestList),
        0x64 => Ok(GameRequest::QuestAbort { quest_id: r.read_d()? }),
        0x66 => Ok(GameRequest::RequestPledgeInfo { clan_id: r.read_d()? }),
        0x68 => {
            let (crest_id, clan_id) = decode_pledge_crest(buf)?;
            Ok(GameRequest::RequestPledgeCrest { crest_id, clan_id })
        }
        0x6b => Ok(GameRequest::RequestAcquireSkillInfo {
            id: r.read_d()?,
            level: r.read_d()?,
            skill_type: r.read_d()?,
        }),
        0x6c => Ok(GameRequest::RequestAcquireSkill {
            id: r.read_d()?,
            level: r.read_d()?,
            skill_type: r.read_d()?,
        }),
        0x6d => Ok(GameRequest::RestartPoint { location: r.read_d()? }),
        0x72 => Ok(GameRequest::CrystallizeItem {
            object_id: r.read_d()?,
            count: r.read_d()?,
        }),
        0x73 => Ok(GameRequest::PrivateStoreManageSell),
        0x74 => {
            let parsed = if buf.len() >= 9 {
                let package_sale = r.read_d()? == 1;
                let count_raw = r.read_d()?;
                if count_raw >= 0 && (count_raw as usize) <= MAX_PRIVATE_STORE_ROWS {
                    decode_private_store_list_sell_rows(buf, count_raw as usize)
                        .ok()
                        .map(|rows| (package_sale, rows))
                } else {
                    None
                }
            } else {
                None
            };
            Ok(GameRequest::PrivateStoreListSell { parsed })
        }
        0x76 => Ok(GameRequest::PrivateStoreQuitSell),
        0x77 => Ok(GameRequest::PrivateStoreTitle {
            store_type: 1,
            title: r.read_s()?,
        }),
        0x79 => {
            let parsed = if buf.len() >= 9 {
                let merchant_id = r.read_d()?;
                let count_raw = r.read_d()?;
                if count_raw >= 1 && (count_raw as usize) <= MAX_PRIVATE_STORE_ROWS {
                    decode_private_store_buy_rows(buf, count_raw as usize)
                        .ok()
                        .map(|rows| (merchant_id, rows))
                } else {
                    None
                }
            } else {
                None
            };
            Ok(GameRequest::PrivateStoreBuy { parsed })
        }
        0x7f => Ok(GameRequest::PetitionSubmit {
            content: r.read_s()?,
            kind: r.read_d()?,
        }),
        0x80 => Ok(GameRequest::PetitionCancel),
        0x81 => Ok(GameRequest::GmList),
        0x82 => Ok(GameRequest::RequestJoinAlly {
            target_id: r.read_d()?,
        }),
        0x83 => Ok(GameRequest::RequestAnswerJoinAlly {
            answer: r.read_d()?,
        }),
        0x84 => Ok(GameRequest::RequestWithdrawalAlly),
        0x85 => Ok(GameRequest::RequestOustAlly { name: r.read_s()? }),
        0x86 => Ok(GameRequest::RequestDismissAlly),
        0x87 => Ok(GameRequest::RequestSetAllyCrest(decode_set_pledge_crest(
            buf,
            MAX_SET_PLEDGE_CREST_BYTES,
        ))),
        0x88 => Ok(GameRequest::RequestAllyCrest {
            crest_id: r.read_d()?,
        }),
        0x8e => Ok(GameRequest::RequestAllyInfo),
        0x89 => Ok(GameRequest::PetRename { name: r.read_s()? }),
        0x8a => Ok(GameRequest::PetUseItem { object_id: r.read_d()? }),
        0x8b => Ok(GameRequest::PetDepositItem {
            object_id: r.read_d()?,
            amount: r.read_d()?,
        }),
        0x8c => Ok(GameRequest::PetWithdrawItem {
            object_id: r.read_d()?,
            amount: r.read_d()?,
        }),
        0x90 => Ok(GameRequest::PrivateStoreManageBuy),
        0x91 => {
            let rows_flat = if buf.len() >= 5 {
                let count_raw = r.read_d()?;
                if count_raw >= 0 && (count_raw as usize) <= MAX_PRIVATE_STORE_ROWS {
                    decode_private_store_list_buy_rows(buf, count_raw as usize).ok()
                } else {
                    None
                }
            } else {
                None
            };
            Ok(GameRequest::PrivateStoreListBuy { rows_flat })
        }
        0x93 => Ok(GameRequest::PrivateStoreQuitBuy),
        0x94 => Ok(GameRequest::PrivateStoreTitle {
            store_type: 3,
            title: r.read_s()?,
        }),
        0x96 => {
            let parsed = if buf.len() >= 9 {
                let merchant_id = r.read_d()?;
                let count_raw = r.read_d()?;
                if count_raw >= 1 && (count_raw as usize) <= MAX_PRIVATE_STORE_ROWS {
                    decode_private_store_sell_rows(buf, count_raw as usize)
                        .ok()
                        .map(|rows| (merchant_id, rows))
                } else {
                    None
                }
            } else {
                None
            };
            Ok(GameRequest::PrivateStoreSell { parsed })
        }
        0x9d => Ok(GameRequest::RequestSkillCoolTime),
        0x9e => Ok(GameRequest::RequestPackageSendableItemList {
            object_id: r.read_d()?,
        }),
        0x9f => Ok(GameRequest::RequestPackageSend {
            parsed: decode_package_send_request(buf),
        }),
        0xa0 => Ok(GameRequest::RequestBlock {
            action: decode_block_request(buf)?,
        }),
        0xa7 => Ok(GameRequest::MultiSellChoose {
            list_id: r.read_d()?,
            entry_id: r.read_d()?,
            amount: r.read_d()?,
        }),
        0xaa => Ok(GameRequest::UserCommand { command: r.read_d()? }),
        0xac => Ok(GameRequest::RecipeBookOpen { book_type: r.read_d()? }),
        0xae => Ok(GameRequest::RecipeItemMakeInfo { recipe_id: r.read_d()? }),
        0xaf => Ok(GameRequest::RecipeItemMakeSelf { recipe_id: r.read_d()? }),
        0xb0 => Ok(GameRequest::RecipeShopManageList),
        0xb1 => Ok(GameRequest::RecipeShopMessageSet { title: r.read_s()? }),
        0xb2 => Ok(GameRequest::RecipeShopListSet {
            pairs_flat: decode_recipe_shop_list_set(buf),
        }),
        0xb3 => Ok(GameRequest::RecipeShopManageQuit),
        0xb4 => Ok(GameRequest::RecipeShopManageCancel),
        0xb5 => Ok(GameRequest::RecipeShopMakeInfo {
            crafter_id: r.read_d()?,
            recipe_id: r.read_d()?,
        }),
        0xb6 => Ok(GameRequest::RecipeShopMakeItem {
            crafter_id: r.read_d()?,
            recipe_id: r.read_d()?,
            unknown: r.read_d()?,
        }),
        0xb7 => Ok(GameRequest::RecipeShopManagePrev),
        0xb9 => Ok(GameRequest::Recommend { target_id: r.read_d()? }),
        0xba => Ok(GameRequest::HennaList),
        0xbb => Ok(GameRequest::HennaItemInfo { symbol_id: r.read_d()? }),
        0xbc => Ok(GameRequest::HennaEquip { symbol_id: r.read_d()? }),
        0xbd => Ok(GameRequest::HennaRemoveList),
        0xbe => Ok(GameRequest::HennaItemRemoveInfo { symbol_id: r.read_d()? }),
        0xbf => Ok(GameRequest::HennaRemove { symbol_id: r.read_d()? }),
        0xc5 => {
            let message_id = r.read_d()?;
            let answer = r.read_d()?;
            let requester_id = if r.remaining() >= 4 { r.read_d()? } else { 0 };
            Ok(GameRequest::DlgAnswer {
                message_id,
                answer,
                requester_id,
            })
        }
        0xc0 => Ok(GameRequest::RequestPledgePower {
            parsed: decode_pledge_power(buf)?,
        }),
        0xc1 => Ok(GameRequest::MacroMake(decode_macro_make(buf)?)),
        0xc2 => Ok(GameRequest::MacroDelete { macro_id: r.read_d()? }),
        0xc7 => Ok(GameRequest::RequestSsqStatus { page: r.read_c()? }),
        0xcd => Ok(GameRequest::ShowMap),
        0xd0 => {
            let sub = r.read_h()?;
            match sub {
                5 => Ok(GameRequest::ExtendedAutoSoulShot {
                    item_id: r.read_d()?,
                    enabled: r.read_d()?,
                }),
                6 => Ok(GameRequest::ExtendedEnchantSkillInfo {
                    skill_id: r.read_d()?,
                    skill_level: r.read_d()?,
                }),
                7 => Ok(GameRequest::ExtendedEnchantSkill {
                    skill_id: r.read_d()?,
                    skill_level: r.read_d()?,
                }),
                _ => Ok(GameRequest::ExtendedOther { sub_opcode: sub }),
            }
        }
        other => Err(RequestDecodeError::UnknownOpcode(other)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::PacketWriter;

    #[test]
    fn decode_fields_and_typed_requests_roundtrip() {
        let mut w = PacketWriter::new(0x04);
        w.write_d(20001).write_d(83400).write_d(148600).write_d(-3400).write_c(1);
        let raw = w.finish(false);
        let f = decode_fields(&raw, "ddddc").unwrap();
        assert_eq!(f.ints, vec![20001, 83400, 148600, -3400, 1]);
        assert!(f.strings.is_empty());
        assert_eq!(
            decode_game_request(&raw).unwrap(),
            GameRequest::Action {
                id: 20001,
                loc_x: 83400,
                loc_y: 148600,
                loc_z: -3400,
                action_id: 1,
            }
        );

        let mut speak = PacketWriter::new(0x38);
        speak.write_s("hello").write_d(2).write_s("TargetChar");
        let speak_raw = speak.finish(false);
        assert_eq!(
            decode_speak(&speak_raw).unwrap(),
            SpeakRequest {
                text: "hello".to_string(),
                kind: 2,
                target: Some("TargetChar".to_string()),
            }
        );

        // Extended skill enchant requests (0xd0:0x06 and 0xd0:0x07).
        for (sub, expected) in [
            (6i16, GameRequest::ExtendedEnchantSkillInfo { skill_id: 1, skill_level: 101 }),
            (7i16, GameRequest::ExtendedEnchantSkill { skill_id: 1, skill_level: 101 }),
        ] {
            let mut ext = PacketWriter::new(0xd0);
            ext.write_h(sub).write_d(1).write_d(101);
            let ext_raw = ext.finish(false);
            assert_eq!(decode_game_request(&ext_raw).unwrap(), expected);
        }

        // Unterminated string returns exact offset.
        let bad = [0x38u8, b'a', 0, b'b', 0];
        assert_eq!(
            decode_speak(&bad),
            Err(RequestDecodeError::Wire(WireError::UnterminatedString { offset: 1 }))
        );
    }

    #[test]
    fn variable_length_decoders_enforce_exact_bounds() {
        // WarehouseDeposit: exact length 5 + 2*8 = 21
        let mut wh = vec![0x31u8];
        wh.extend_from_slice(&2i32.to_le_bytes());
        wh.extend_from_slice(&1001i32.to_le_bytes());
        wh.extend_from_slice(&50i32.to_le_bytes());
        wh.extend_from_slice(&1002i32.to_le_bytes());
        wh.extend_from_slice(&99i32.to_le_bytes());
        assert_eq!(decode_warehouse_lines(&wh), Some(vec![1001, 50, 1002, 99]));
        wh.push(0); // extra trailing byte must reject
        assert_eq!(decode_warehouse_lines(&wh), None);

        // MacroMake roundtrip
        let mut mw = PacketWriter::new(0xc1);
        mw.write_d(0)
            .write_s("Heal")
            .write_s("Self heal")
            .write_s("HL")
            .write_c(3)
            .write_c(1)
            .write_c(1)
            .write_c(3)
            .write_d(1216)
            .write_c(0)
            .write_s("/useskill Self Heal");
        let mraw = mw.finish(false);
        let parsed = decode_macro_make(&mraw).unwrap().unwrap();
        assert_eq!(parsed.name, "Heal");
        assert_eq!(parsed.commands.len(), 1);
        assert_eq!(parsed.commands[0].command, "/useskill Self Heal");

        // ClanWar exact length check
        let mut cw = vec![0x4du8];
        for cu in "Alpha".encode_utf16() {
            cw.extend_from_slice(&cu.to_le_bytes());
        }
        cw.extend_from_slice(&[0, 0]);
        assert_eq!(decode_clan_war_name(&cw).unwrap(), Some("Alpha".to_string()));
        cw.push(0); // trailing garbage rejected
        assert_eq!(decode_clan_war_name(&cw).unwrap(), None);

        // PledgePower action 3 vs action 1
        let mut pp = vec![0xc0u8];
        pp.extend_from_slice(&55i32.to_le_bytes());
        pp.extend_from_slice(&3i32.to_le_bytes());
        assert_eq!(decode_pledge_power(&pp).unwrap(), None); // missing privileges
        pp.extend_from_slice(&0x1ffi32.to_le_bytes());
        assert_eq!(decode_pledge_power(&pp).unwrap(), Some((55, 3, 0x1ff)));

        // SetPledgeCrest outcomes (C4 accepts up to 3072 bytes for BMP/DXT1 DDS crests).
        assert_eq!(
            decode_set_pledge_crest(&[0x53, 0, 0], MAX_SET_PLEDGE_CREST_BYTES),
            SetPledgeCrestOutcome::TruncatedHeader
        );
        let mut bad_sz = vec![0x53u8];
        bad_sz.extend_from_slice(&(MAX_SET_PLEDGE_CREST_BYTES as i32 + 1).to_le_bytes());
        assert_eq!(
            decode_set_pledge_crest(&bad_sz, MAX_SET_PLEDGE_CREST_BYTES),
            SetPledgeCrestOutcome::InvalidSize(MAX_SET_PLEDGE_CREST_BYTES as i32 + 1)
        );
        let mut ok_crest = vec![0x53u8];
        ok_crest.extend_from_slice(&4i32.to_le_bytes());
        ok_crest.extend_from_slice(b"DDS ");
        assert_eq!(
            decode_set_pledge_crest(&ok_crest, MAX_SET_PLEDGE_CREST_BYTES),
            SetPledgeCrestOutcome::Valid {
                length: 4,
                data: b"DDS ".to_vec()
            }
        );
        let max_payload = vec![0x42u8; MAX_SET_PLEDGE_CREST_BYTES];
        let mut max_crest = vec![0x53u8];
        max_crest.extend_from_slice(&(MAX_SET_PLEDGE_CREST_BYTES as i32).to_le_bytes());
        max_crest.extend_from_slice(&max_payload);
        assert_eq!(
            decode_set_pledge_crest(&max_crest, MAX_SET_PLEDGE_CREST_BYTES),
            SetPledgeCrestOutcome::Valid {
                length: MAX_SET_PLEDGE_CREST_BYTES as i32,
                data: max_payload,
            }
        );

        // Purchase & Sell exact length, trailing byte rejection, and 148-slot cap.
        let mut pur = vec![0x1fu8];
        pur.extend_from_slice(&77i32.to_le_bytes());
        pur.extend_from_slice(&148i32.to_le_bytes());
        for i in 0..148i32 {
            pur.extend_from_slice(&(1000 + i).to_le_bytes());
            pur.extend_from_slice(&2i32.to_le_bytes());
        }
        let parsed_pur = decode_purchase(&pur, MAX_INVENTORY_CAPACITY).unwrap().unwrap();
        assert_eq!(parsed_pur.list_id, 77);
        assert_eq!(parsed_pur.items_flat.len(), 296);
        assert_eq!(
            decode_game_request(&pur).unwrap(),
            GameRequest::Purchase(Some(parsed_pur))
        );
        pur.push(0);
        assert_eq!(decode_purchase(&pur, MAX_INVENTORY_CAPACITY).unwrap(), None);
        assert_eq!(decode_game_request(&pur).unwrap(), GameRequest::Purchase(None));

        let mut sell_pkt = vec![0x1eu8];
        sell_pkt.extend_from_slice(&9i32.to_le_bytes());
        sell_pkt.extend_from_slice(&1i32.to_le_bytes());
        sell_pkt.extend_from_slice(&501i32.to_le_bytes());
        sell_pkt.extend_from_slice(&17i32.to_le_bytes());
        sell_pkt.extend_from_slice(&3i32.to_le_bytes());
        assert_eq!(
            decode_sell(&sell_pkt, MAX_INVENTORY_CAPACITY).unwrap(),
            Some(vec![501, 17, 3])
        );
        assert_eq!(
            decode_game_request(&[0x1e, 0, 0]).unwrap(),
            GameRequest::Sell { items_flat: None }
        );
        assert_eq!(
            decode_game_request(&[0x31, 0, 0]).unwrap(),
            GameRequest::WarehouseDeposit { pairs_flat: None }
        );

        let mut f_list = vec![0x9eu8];
        f_list.extend_from_slice(&77i32.to_le_bytes());
        assert_eq!(
            decode_game_request(&f_list).unwrap(),
            GameRequest::RequestPackageSendableItemList { object_id: 77 }
        );
        let mut f_send = vec![0x9fu8];
        f_send.extend_from_slice(&77i32.to_le_bytes());
        f_send.extend_from_slice(&1i32.to_le_bytes());
        f_send.extend_from_slice(&501i32.to_le_bytes());
        f_send.extend_from_slice(&3i32.to_le_bytes());
        assert_eq!(
            decode_game_request(&f_send).unwrap(),
            GameRequest::RequestPackageSend {
                parsed: Some((77, vec![501, 3]))
            }
        );
        let mut f_bad = f_send.clone();
        f_bad.push(0);
        assert_eq!(
            decode_game_request(&f_bad).unwrap(),
            GameRequest::RequestPackageSend { parsed: None }
        );
        assert_eq!(
            decode_game_request(&[0x9f, 1, 0, 0, 0]).unwrap(),
            GameRequest::RequestPackageSend { parsed: None }
        );

        // PrivateStoreListBuy (signed i16 enchant), PrivateStoreSell (2 skipped h), PrivateStoreBuy/ListSell.
        let mut ps_lb = vec![0x91u8];
        ps_lb.extend_from_slice(&1i32.to_le_bytes());
        ps_lb.extend_from_slice(&1864i32.to_le_bytes());
        ps_lb.extend_from_slice(&(-32768i16).to_le_bytes());
        ps_lb.extend_from_slice(&99i16.to_le_bytes());
        ps_lb.extend_from_slice(&4i32.to_le_bytes());
        ps_lb.extend_from_slice(&500i32.to_le_bytes());
        assert_eq!(
            decode_private_store_list_buy_rows(&ps_lb, 1).unwrap(),
            vec![1864, -32768, 4, 500]
        );
        assert_eq!(
            decode_game_request(&ps_lb).unwrap(),
            GameRequest::PrivateStoreListBuy {
                rows_flat: Some(vec![1864, -32768, 4, 500])
            }
        );

        let mut ps_sell = vec![0x96u8];
        ps_sell.extend_from_slice(&88i32.to_le_bytes());
        ps_sell.extend_from_slice(&1i32.to_le_bytes());
        ps_sell.extend_from_slice(&701i32.to_le_bytes());
        ps_sell.extend_from_slice(&129i32.to_le_bytes());
        ps_sell.extend_from_slice(&7i16.to_le_bytes());
        ps_sell.extend_from_slice(&8i16.to_le_bytes());
        ps_sell.extend_from_slice(&2i32.to_le_bytes());
        ps_sell.extend_from_slice(&900i32.to_le_bytes());
        assert_eq!(
            decode_private_store_sell_rows(&ps_sell, 1).unwrap(),
            vec![701, 129, 2, 900]
        );
        assert_eq!(
            decode_game_request(&ps_sell).unwrap(),
            GameRequest::PrivateStoreSell {
                parsed: Some((88, vec![701, 129, 2, 900]))
            }
        );

        let mut ps_buy = vec![0x79u8];
        ps_buy.extend_from_slice(&44i32.to_le_bytes());
        ps_buy.extend_from_slice(&1i32.to_le_bytes());
        ps_buy.extend_from_slice(&301i32.to_le_bytes());
        ps_buy.extend_from_slice(&5i32.to_le_bytes());
        ps_buy.extend_from_slice(&777i32.to_le_bytes());
        assert_eq!(
            decode_private_store_buy_rows(&ps_buy, 1).unwrap(),
            vec![301, 5, 777]
        );
        assert_eq!(
            decode_game_request(&ps_buy).unwrap(),
            GameRequest::PrivateStoreBuy {
                parsed: Some((44, vec![301, 5, 777]))
            }
        );
        let mut ps_ls = ps_buy.clone();
        ps_ls[0] = 0x74;
        ps_ls[1..5].copy_from_slice(&1i32.to_le_bytes());
        assert_eq!(
            decode_game_request(&ps_ls).unwrap(),
            GameRequest::PrivateStoreListSell {
                parsed: Some((true, vec![301, 5, 777]))
            }
        );

        // RecipeShopListSet & PledgeCrest (5B vs 9B) & PetInventory & all 13 no-payload opcodes.
        let mut rsl = vec![0xb2u8];
        rsl.extend_from_slice(&1i32.to_le_bytes());
        rsl.extend_from_slice(&50i32.to_le_bytes());
        rsl.extend_from_slice(&1200i32.to_le_bytes());
        assert_eq!(decode_recipe_shop_list_set(&rsl), Some(vec![50, 1200]));

        let mut pc5 = vec![0x68u8];
        pc5.extend_from_slice(&123i32.to_le_bytes());
        assert_eq!(decode_pledge_crest(&pc5).unwrap(), (123, 0));
        pc5.extend_from_slice(&456i32.to_le_bytes());
        assert_eq!(decode_pledge_crest(&pc5).unwrap(), (123, 456));

        let mut pet_ren = PacketWriter::new(0x89);
        pet_ren.write_s("Wolfy");
        assert_eq!(
            decode_game_request(&pet_ren.finish(false)).unwrap(),
            GameRequest::PetRename {
                name: "Wolfy".to_string()
            }
        );
        assert_eq!(
            decode_game_request(&[0x8a, 5, 0, 0, 0]).unwrap(),
            GameRequest::PetUseItem { object_id: 5 }
        );
        assert_eq!(
            decode_game_request(&[0x8b, 5, 0, 0, 0, 9, 0, 0, 0]).unwrap(),
            GameRequest::PetDepositItem {
                object_id: 5,
                amount: 9
            }
        );
        let mut pet = PacketWriter::new(0x7f);
        pet.write_s("Need help").write_d(3);
        assert_eq!(
            decode_game_request(&pet.finish(false)).unwrap(),
            GameRequest::PetitionSubmit {
                content: "Need help".to_string(),
                kind: 3,
            }
        );
        assert!(decode_game_request(&[0x7f, b'h', 0, 0, 0]).is_err(), "truncated PetitionSubmit");
        assert_eq!(decode_game_request(&[0x80]).unwrap(), GameRequest::PetitionCancel);
        assert_eq!(decode_game_request(&[0x81]).unwrap(), GameRequest::GmList);
        // Vehicle requests (0x5c/0x5d): length-disjoint GetOn/MoveInVehicle and GetOff/StopInVehicle.
        let mut get_on = PacketWriter::new(0x5c);
        get_on.write_d(600_001).write_d(12).write_d(-34).write_d(5);
        assert_eq!(
            decode_game_request(&get_on.finish(false)).unwrap(),
            GameRequest::GetOnVehicle {
                vehicle_id: 600_001,
                loc_x: 12,
                loc_y: -34,
                loc_z: 5,
            }
        );
        let mut mv_veh = PacketWriter::new(0x5c);
        mv_veh
            .write_d(600_001)
            .write_d(50)
            .write_d(-60)
            .write_d(0)
            .write_d(10)
            .write_d(-20)
            .write_d(0);
        assert_eq!(
            decode_game_request(&mv_veh.finish(false)).unwrap(),
            GameRequest::MoveToLocationInVehicle {
                vehicle_id: 600_001,
                dst_x: 50,
                dst_y: -60,
                dst_z: 0,
                orig_x: 10,
                orig_y: -20,
                orig_z: 0,
            }
        );
        let mut get_off = PacketWriter::new(0x5d);
        get_off.write_d(600_001).write_d(-95_000).write_d(150_576).write_d(-3_610);
        assert_eq!(
            decode_game_request(&get_off.finish(false)).unwrap(),
            GameRequest::GetOffVehicle {
                vehicle_id: 600_001,
                loc_x: -95_000,
                loc_y: 150_576,
                loc_z: -3_610,
            }
        );
        let mut raw_get_off = vec![0x5du8];
        raw_get_off.extend_from_slice(&600_001i32.to_le_bytes());
        raw_get_off.extend_from_slice(&(-95_000i32).to_le_bytes());
        raw_get_off.extend_from_slice(&150_576i32.to_le_bytes());
        raw_get_off.extend_from_slice(&(-3_610i32).to_le_bytes());
        assert_eq!(raw_get_off.len(), 17);
        assert_eq!(
            decode_game_request(&raw_get_off).unwrap(),
            GameRequest::GetOffVehicle {
                vehicle_id: 600_001,
                loc_x: -95_000,
                loc_y: 150_576,
                loc_z: -3_610,
            }
        );
        let mut stop_veh_false = PacketWriter::new(0x5d);
        stop_veh_false.write_d(600_001).write_d(50).write_d(-60).write_d(0).write_d(0);
        let stop_false_bytes = stop_veh_false.finish(false);
        assert_eq!(stop_false_bytes.len(), 24);
        assert_eq!(
            decode_game_request(&stop_false_bytes).unwrap(),
            GameRequest::CannotMoveAnymoreInVehicle {
                vehicle_id: 600_001,
                loc_x: 50,
                loc_y: -60,
                loc_z: 0,
                head: 0,
            }
        );
        let mut stop_veh = PacketWriter::new(0x5d);
        stop_veh.write_d(600_001).write_d(50).write_d(-60).write_d(0).write_d(1234);
        assert_eq!(
            decode_game_request(&stop_veh.finish(true)).unwrap(),
            GameRequest::CannotMoveAnymoreInVehicle {
                vehicle_id: 600_001,
                loc_x: 50,
                loc_y: -60,
                loc_z: 0,
                head: 1234,
            }
        );
        let mut raw_stop = vec![0x5du8];
        raw_stop.extend_from_slice(&600_001i32.to_le_bytes());
        raw_stop.extend_from_slice(&50i32.to_le_bytes());
        raw_stop.extend_from_slice(&(-60i32).to_le_bytes());
        raw_stop.extend_from_slice(&0i32.to_le_bytes());
        raw_stop.extend_from_slice(&1234i32.to_le_bytes());
        assert_eq!(raw_stop.len(), 21);
        assert_eq!(
            decode_game_request(&raw_stop).unwrap(),
            GameRequest::CannotMoveAnymoreInVehicle {
                vehicle_id: 600_001,
                loc_x: 50,
                loc_y: -60,
                loc_z: 0,
                head: 1234,
            }
        );
        assert!(decode_game_request(&[0x5c, 1, 2, 3]).is_err());
        assert!(decode_game_request(&[0x5d, 1, 2, 3]).is_err());

        assert_eq!(
            decode_game_request(&[0x8c, 5, 0, 0, 0, 2, 0, 0, 0]).unwrap(),
            GameRequest::PetWithdrawItem {
                object_id: 5,
                amount: 2
            }
        );

        for op in [
            0x4a, 0x4b, 0x57, 0x73, 0x76, 0x80, 0x81, 0x90, 0x93, 0x9d, 0xb0, 0xb3, 0xb4, 0xb7, 0xba, 0xcd,
        ] {
            assert!(
                decode_game_request(&[op]).is_ok(),
                "registered no-payload opcode 0x{op:02x} must decode cleanly"
            );
        }

        // Skill trainer requests (0x6b, 0x6c).
        let mut req_info = PacketWriter::new(0x6b);
        req_info.write_d(70).write_d(1).write_d(0);
        assert_eq!(
            decode_game_request(&req_info.finish(false)).unwrap(),
            GameRequest::RequestAcquireSkillInfo {
                id: 70,
                level: 1,
                skill_type: 0,
            }
        );
        let mut req_acq = PacketWriter::new(0x6c);
        req_acq.write_d(70).write_d(1).write_d(0);
        assert_eq!(
            decode_game_request(&req_acq.finish(false)).unwrap(),
            GameRequest::RequestAcquireSkill {
                id: 70,
                level: 1,
                skill_type: 0,
            }
        );

        // Enchant & Craft single-dword requests (0x58, 0xac, 0xae, 0xaf).
        let mut ench = PacketWriter::new(0x58);
        ench.write_d(4201);
        assert_eq!(
            decode_game_request(&ench.finish(false)).unwrap(),
            GameRequest::EnchantItem { object_id: 4201 }
        );
        let mut book = PacketWriter::new(0xac);
        book.write_d(0);
        assert_eq!(
            decode_game_request(&book.finish(false)).unwrap(),
            GameRequest::RecipeBookOpen { book_type: 0 }
        );
        let mut make_info = PacketWriter::new(0xae);
        make_info.write_d(1);
        assert_eq!(
            decode_game_request(&make_info.finish(false)).unwrap(),
            GameRequest::RecipeItemMakeInfo { recipe_id: 1 }
        );
        let mut make_self = PacketWriter::new(0xaf);
        make_self.write_d(1);
        assert_eq!(
            decode_game_request(&make_self.finish(false)).unwrap(),
            GameRequest::RecipeItemMakeSelf { recipe_id: 1 }
        );
        // RequestAcquireSkill (0x6c) roundtrip + truncation guard.
        let mut acq = PacketWriter::new(0x6c);
        acq.write_d(1011).write_d(1).write_d(0);
        assert_eq!(
            decode_game_request(&acq.finish(false)).unwrap(),
            GameRequest::RequestAcquireSkill { id: 1011, level: 1, skill_type: 0 }
        );
        assert!(decode_game_request(&[0x6c, 1, 0, 0, 0]).is_err());

        // Truncated 0x58/0xac/0xae/0xaf must error cleanly.
        for op in [0x58u8, 0xac, 0xae, 0xaf] {
            assert!(decode_game_request(&[op, 1, 0]).is_err());
        }
    }

    #[test]
    fn alliance_requests_decode_with_c4_opcodes() {
        let mut w = PacketWriter::new(0x82);
        w.write_d(4242);
        assert_eq!(
            decode_game_request(&w.finish(false)).unwrap(),
            GameRequest::RequestJoinAlly { target_id: 4242 }
        );

        let mut w = PacketWriter::new(0x83);
        w.write_d(1);
        assert_eq!(
            decode_game_request(&w.finish(false)).unwrap(),
            GameRequest::RequestAnswerJoinAlly { answer: 1 }
        );

        assert_eq!(
            decode_game_request(&[0x84]).unwrap(),
            GameRequest::RequestWithdrawalAlly
        );

        let mut w = PacketWriter::new(0x85);
        w.write_s("TargetClan");
        assert_eq!(
            decode_game_request(&w.finish(false)).unwrap(),
            GameRequest::RequestOustAlly {
                name: "TargetClan".to_string()
            }
        );

        assert_eq!(
            decode_game_request(&[0x86]).unwrap(),
            GameRequest::RequestDismissAlly
        );

        let mut w = PacketWriter::new(0x87);
        let crest = [7u8, 8, 9, 10];
        w.write_d(4).write_b(&crest);
        assert_eq!(
            decode_game_request(&w.finish(false)).unwrap(),
            GameRequest::RequestSetAllyCrest(SetPledgeCrestOutcome::Valid {
                length: 4,
                data: crest.to_vec()
            })
        );

        let mut w = PacketWriter::new(0x87);
        w.write_d(3073);
        assert_eq!(
            decode_game_request(&w.finish(false)).unwrap(),
            GameRequest::RequestSetAllyCrest(SetPledgeCrestOutcome::InvalidSize(3073))
        );

        let mut w = PacketWriter::new(0x88);
        w.write_d(0x1000_0007);
        assert_eq!(
            decode_game_request(&w.finish(false)).unwrap(),
            GameRequest::RequestAllyCrest {
                crest_id: 0x1000_0007
            }
        );

        assert_eq!(
            decode_game_request(&[0x8e]).unwrap(),
            GameRequest::RequestAllyInfo
        );

        for op in [0x82u8, 0x83, 0x88] {
            assert!(decode_game_request(&[op, 1, 0]).is_err());
        }
        assert!(decode_game_request(&[0x85, 0]).is_err());
    }

    #[test]
    fn trade_and_party_requests_decode_with_c4_opcodes() {
        let mut w = PacketWriter::new(0x15);
        w.write_d(2000802);
        assert_eq!(
            decode_game_request(&w.finish(false)).unwrap(),
            GameRequest::TradeRequest { target_id: 2000802 }
        );

        let mut w = PacketWriter::new(0x16);
        w.write_d(7).write_d(4001).write_d(3);
        assert_eq!(
            decode_game_request(&w.finish(false)).unwrap(),
            GameRequest::AddTradeItem { trade_id: 7, object_id: 4001, count: 3 }
        );

        let mut w = PacketWriter::new(0x17);
        w.write_d(1);
        assert_eq!(
            decode_game_request(&w.finish(false)).unwrap(),
            GameRequest::TradeDone { response: 1 }
        );

        // C4 AnswerTradeRequest is 0x44 (0x40 is unassigned in the C4 client).
        let mut w = PacketWriter::new(0x44);
        w.write_d(1);
        assert_eq!(
            decode_game_request(&w.finish(false)).unwrap(),
            GameRequest::AnswerTradeRequest { response: 1 }
        );
        let mut w = PacketWriter::new(0x44);
        w.write_d(0);
        assert_eq!(
            decode_game_request(&w.finish(false)).unwrap(),
            GameRequest::AnswerTradeRequest { response: 0 }
        );
        assert!(decode_game_request(&[0x44, 1, 0]).is_err(), "truncated AnswerTradeRequest");
        assert_eq!(
            decode_game_request(&[0x40, 1, 0, 0, 0]).unwrap_err(),
            RequestDecodeError::UnknownOpcode(0x40)
        );

        let mut w = PacketWriter::new(0x29);
        w.write_s("HeadlessTwo").write_d(2);
        assert_eq!(
            decode_game_request(&w.finish(false)).unwrap(),
            GameRequest::AskForTeamUp {
                name: "HeadlessTwo".to_string(),
                distribution: 2
            }
        );
        let mut w = PacketWriter::new(0x2a);
        w.write_d(1);
        assert_eq!(
            decode_game_request(&w.finish(false)).unwrap(),
            GameRequest::AnswerForTeamUp { answer: 1 }
        );

        let mut w = PacketWriter::new(0x5e);
        w.write_s("HeadlessTwo");
        assert_eq!(
            decode_game_request(&w.finish(false)).unwrap(),
            GameRequest::FriendInvite {
                name: "HeadlessTwo".to_string()
            }
        );
        let mut w = PacketWriter::new(0x5f);
        w.write_d(1);
        assert_eq!(
            decode_game_request(&w.finish(false)).unwrap(),
            GameRequest::AnswerFriendInvite { response: 1 }
        );
        assert_eq!(decode_game_request(&[0x60]).unwrap(), GameRequest::FriendList);
        let mut w = PacketWriter::new(0x61);
        w.write_s("HeadlessTwo");
        assert_eq!(
            decode_game_request(&w.finish(false)).unwrap(),
            GameRequest::FriendDel {
                name: "HeadlessTwo".to_string()
            }
        );

        let mut w = PacketWriter::new(0xa0);
        w.write_d(0).write_s("Spammer");
        assert_eq!(
            decode_game_request(&w.finish(false)).unwrap(),
            GameRequest::RequestBlock {
                action: Some(BlockRequest::Block {
                    name: "Spammer".to_string()
                })
            }
        );
        let mut w = PacketWriter::new(0xa0);
        w.write_d(1).write_s("Spammer");
        assert_eq!(
            decode_game_request(&w.finish(false)).unwrap(),
            GameRequest::RequestBlock {
                action: Some(BlockRequest::Unblock {
                    name: "Spammer".to_string()
                })
            }
        );
        for (code, expected) in [
            (2, BlockRequest::BlockList),
            (3, BlockRequest::AllBlock),
            (4, BlockRequest::AllUnblock),
        ] {
            let mut w = PacketWriter::new(0xa0);
            w.write_d(code);
            assert_eq!(
                decode_game_request(&w.finish(false)).unwrap(),
                GameRequest::RequestBlock {
                    action: Some(expected)
                }
            );
        }
        assert_eq!(
            decode_game_request(&[0xa0, 99, 0, 0, 0]).unwrap(),
            GameRequest::RequestBlock { action: None }
        );
        assert_eq!(
            decode_game_request(&[0xa0, 0, 0, 0, 0]).unwrap(),
            GameRequest::RequestBlock { action: None }
        );
        assert_eq!(decode_game_request(&[0x2b]).unwrap(), GameRequest::DismissParty);
        let mut w = PacketWriter::new(0x2c);
        w.write_s("HeadlessTwo");
        assert_eq!(
            decode_game_request(&w.finish(false)).unwrap(),
            GameRequest::OustPartyMember { name: "HeadlessTwo".to_string() }
        );
        assert_eq!(
            decode_game_request(&[0x2d]).unwrap(),
            GameRequest::RequestDismissParty
        );
        let mut w_lead = PacketWriter::new(0xee);
        w_lead.write_s("HeadlessLead");
        assert_eq!(
            decode_game_request(&w_lead.finish(false)).unwrap(),
            GameRequest::ChangePartyLeader { name: "HeadlessLead".to_string() }
        );
    }

    #[test]
    fn variable_length_upper_bound_caps() {
        // Purchase 149 rejected (148 accepted is checked in variable_length_decoders_enforce_exact_bounds);
        // Sell exact MAX_INVENTORY_CAPACITY (148) accepted, 149 rejected.
        let mut pur_over = vec![0x1fu8];
        pur_over.extend_from_slice(&77i32.to_le_bytes());
        pur_over.extend_from_slice(&((MAX_INVENTORY_CAPACITY + 1) as i32).to_le_bytes());
        for i in 0..=MAX_INVENTORY_CAPACITY as i32 {
            pur_over.extend_from_slice(&(1000 + i).to_le_bytes());
            pur_over.extend_from_slice(&1i32.to_le_bytes());
        }
        assert_eq!(decode_purchase(&pur_over, MAX_INVENTORY_CAPACITY).unwrap(), None);

        let mut sell_ok = vec![0x1eu8];
        sell_ok.extend_from_slice(&9i32.to_le_bytes());
        sell_ok.extend_from_slice(&(MAX_INVENTORY_CAPACITY as i32).to_le_bytes());
        for i in 0..MAX_INVENTORY_CAPACITY as i32 {
            sell_ok.extend_from_slice(&(500 + i).to_le_bytes());
            sell_ok.extend_from_slice(&(100 + i).to_le_bytes());
            sell_ok.extend_from_slice(&2i32.to_le_bytes());
        }
        let triples = decode_sell(&sell_ok, MAX_INVENTORY_CAPACITY).unwrap().unwrap();
        assert_eq!(triples.len(), MAX_INVENTORY_CAPACITY * 3);
        assert_eq!(&triples[0..3], &[500, 100, 2]);
        assert_eq!(&triples[triples.len() - 3..], &[647, 247, 2]);

        let mut sell_over = vec![0x1eu8];
        sell_over.extend_from_slice(&9i32.to_le_bytes());
        sell_over.extend_from_slice(&((MAX_INVENTORY_CAPACITY + 1) as i32).to_le_bytes());
        for i in 0..=MAX_INVENTORY_CAPACITY as i32 {
            sell_over.extend_from_slice(&(500 + i).to_le_bytes());
            sell_over.extend_from_slice(&(100 + i).to_le_bytes());
            sell_over.extend_from_slice(&2i32.to_le_bytes());
        }
        assert_eq!(decode_sell(&sell_over, MAX_INVENTORY_CAPACITY).unwrap(), None);

        // WarehouseLines & RecipeShopListSet exact 100 accepted, 101 rejected.
        let build_pairs = |opcode: u8, count: usize| {
            let mut b = vec![opcode];
            b.extend_from_slice(&(count as i32).to_le_bytes());
            for i in 0..count as i32 {
                b.extend_from_slice(&(2000 + i).to_le_bytes());
                b.extend_from_slice(&(10 + i).to_le_bytes());
            }
            b
        };
        let wh_ok = decode_warehouse_lines(&build_pairs(0x31, MAX_WAREHOUSE_LINES)).unwrap();
        assert_eq!(wh_ok.len(), MAX_WAREHOUSE_LINES * 2);
        assert_eq!(&wh_ok[0..2], &[2000, 10]);
        assert_eq!(&wh_ok[wh_ok.len() - 2..], &[2099, 109]);
        assert_eq!(decode_warehouse_lines(&build_pairs(0x31, MAX_WAREHOUSE_LINES + 1)), None);

        let rs_ok = decode_recipe_shop_list_set(&build_pairs(0xb2, MAX_RECIPE_SHOP_ENTRIES)).unwrap();
        assert_eq!(rs_ok.len(), MAX_RECIPE_SHOP_ENTRIES * 2);
        assert_eq!(&rs_ok[0..2], &[2000, 10]);
        assert_eq!(&rs_ok[rs_ok.len() - 2..], &[2099, 109]);
        assert_eq!(decode_recipe_shop_list_set(&build_pairs(0xb2, MAX_RECIPE_SHOP_ENTRIES + 1)), None);

        // MacroMake exact 12 commands accepted, 13 rejected, plus header/command truncation.
        let build_macro = |cmd_count: usize| {
            let mut mw = PacketWriter::new(0xc1);
            mw.write_d(42)
                .write_s("Buffs")
                .write_s("Party buffs")
                .write_s("BF")
                .write_c(5)
                .write_c(cmd_count as u8);
            for i in 0..cmd_count {
                mw.write_c(i as u8)
                    .write_c(3)
                    .write_d(1000 + i as i32)
                    .write_c(0)
                    .write_s("/sit");
            }
            mw.finish(false)
        };
        let m_ok = decode_macro_make(&build_macro(MAX_MACRO_COMMANDS)).unwrap().unwrap();
        assert_eq!(m_ok.id, 42);
        assert_eq!(m_ok.name, "Buffs");
        assert_eq!(m_ok.descr, "Party buffs");
        assert_eq!(m_ok.acronym, "BF");
        assert_eq!(m_ok.icon, 5);
        assert_eq!(m_ok.commands.len(), MAX_MACRO_COMMANDS);
        assert_eq!(m_ok.commands[11].entry, 11);
        assert_eq!(m_ok.commands[11].d1, 1011);
        assert_eq!(m_ok.commands[11].command, "/sit");
        assert_eq!(decode_macro_make(&build_macro(MAX_MACRO_COMMANDS + 1)).unwrap(), None);
        // Header truncation (< 13 bytes) and missing icon/count (r.offset() + 2 > buf.len()).
        assert_eq!(decode_macro_make(&[0xc1u8; 12]).unwrap(), None);
        let mut missing_icon_count = vec![0u8; 14];
        missing_icon_count[0] = 0xc1;
        missing_icon_count[5] = b'N';
        assert_eq!(decode_macro_make(&missing_icon_count).unwrap(), None);
        // Command truncation (21-byte packet with count=1; needs 13 + 9 = 22 bytes).
        let mut cmd_truncated = [0u8; 21];
        cmd_truncated[0] = 0xc1;
        cmd_truncated[12] = 1;
        assert_eq!(decode_macro_make(&cmd_truncated).unwrap(), None);

        // ClanWarName exact 16 UTF-16 code units accepted, 17 rejected.
        let build_cw = |units: usize| {
            let mut cw = vec![0x4du8];
            for _ in 0..units {
                cw.extend_from_slice(&(b'A' as u16).to_le_bytes());
            }
            cw.extend_from_slice(&[0, 0]);
            cw
        };
        assert_eq!(
            decode_clan_war_name(&build_cw(MAX_CLAN_WAR_NAME_UTF16)).unwrap(),
            Some("A".repeat(MAX_CLAN_WAR_NAME_UTF16))
        );
        assert_eq!(
            decode_clan_war_name(&build_cw(MAX_CLAN_WAR_NAME_UTF16 + 1)).unwrap(),
            None
        );
    }
}

#[cfg(kani)]
mod proofs {
    use super::*;

    #[kani::proof]
    #[kani::unwind(6)]
    fn decode_game_request_empty_and_unknown() {
        let choice: u8 = kani::any();
        match choice % 6 {
            0 => {
                match decode_game_request(&[]) {
                    Err(RequestDecodeError::Wire(WireError::UnexpectedEof { offset, needed })) => {
                        assert_eq!(offset, 0);
                        assert_eq!(needed, 1);
                    }
                    _ => panic!("empty buffer must return UnexpectedEof(0, 1)"),
                }
                kani::cover!(true, "empty buffer rejected");
            }
            1 => {
                assert!(matches!(decode_game_request(&[0x03]), Ok(GameRequest::EnterWorld)));
                kani::cover!(true, "EnterWorld decoded");
            }
            2 => {
                assert!(matches!(decode_game_request(&[0x2d]), Ok(GameRequest::RequestDismissParty)));
                kani::cover!(true, "RequestDismissParty decoded");
            }
            3 => {
                assert!(matches!(
                    decode_game_request(&[0x04]),
                    Err(RequestDecodeError::Wire(_))
                ));
                kani::cover!(true, "truncated Action rejected");
            }
            4 => {
                match decode_game_request(&[0x40]) {
                    Err(RequestDecodeError::UnknownOpcode(got)) => assert_eq!(got, 0x40),
                    _ => panic!("0x40 must be UnknownOpcode"),
                }
                kani::cover!(true, "unassigned opcode 0x40 rejected");
            }
            _ => {
                match decode_game_request(&[0xff]) {
                    Err(RequestDecodeError::UnknownOpcode(got)) => assert_eq!(got, 0xff),
                    _ => panic!("0xff must be UnknownOpcode"),
                }
                kani::cover!(true, "unknown opcode 0xff rejected");
            }
        }
    }

    #[kani::proof]
    #[kani::unwind(10)]
    fn decode_fields_primitives_and_invalid_spec() {
        let buf: [u8; 8] = kani::any();
        let spec_choice: u8 = kani::any();
        match spec_choice % 4 {
            0 => {
                let f = decode_fields(&buf[..2], "c").expect("valid c field");
                assert_eq!(f.ints, vec![i32::from(buf[1])]);
                assert_eq!(f.end_offset, 2);
                assert!(matches!(
                    decode_fields(&buf[..1], "c"),
                    Err(RequestDecodeError::Wire(_))
                ));
                kani::cover!(true, "spec c decoded");
            }
            1 => {
                let f = decode_fields(&buf[..3], "h").expect("valid h field");
                assert_eq!(
                    f.ints,
                    vec![i32::from(i16::from_le_bytes([buf[1], buf[2]]))]
                );
                assert_eq!(f.end_offset, 3);
                assert!(matches!(
                    decode_fields(&buf[..2], "h"),
                    Err(RequestDecodeError::Wire(_))
                ));
                kani::cover!(true, "spec h decoded");
            }
            2 => {
                let f = decode_fields(&buf[..5], "d").expect("valid d field");
                assert_eq!(
                    f.ints,
                    vec![i32::from_le_bytes([buf[1], buf[2], buf[3], buf[4]])]
                );
                assert_eq!(f.end_offset, 5);
                assert!(matches!(
                    decode_fields(&buf[..4], "d"),
                    Err(RequestDecodeError::Wire(_))
                ));
                kani::cover!(true, "spec d decoded");
            }
            _ => {
                assert_eq!(
                    decode_fields(&buf[..1], "x"),
                    Err(RequestDecodeError::InvalidSpec(b'x'))
                );
                kani::cover!(true, "invalid spec rejected");
            }
        }
    }

    #[kani::proof]
    #[kani::unwind(4)]
    fn decode_ext_opcode_contract() {
        let mut buf: [u8; 11] = [0xd0; 11];
        let tail: [u8; 10] = kani::any();
        buf[1..].copy_from_slice(&tail);
        let sub = i16::from_le_bytes([buf[1], buf[2]]);

        let case_choice: u8 = kani::any();
        match case_choice % 3 {
            0 => {
                let res = decode_game_request(&buf[..2]);
                assert!(matches!(res, Err(RequestDecodeError::Wire(_))));
                kani::cover!(true, "ext header truncated");
            }
            1 => {
                let res = decode_game_request(&buf[..3]);
                if matches!(sub, 5 | 6 | 7) {
                    assert!(matches!(res, Err(RequestDecodeError::Wire(_))));
                    kani::cover!(true, "ext sub=5|6|7 truncated");
                } else {
                    match res {
                        Ok(GameRequest::ExtendedOther { sub_opcode }) => {
                            assert_eq!(sub_opcode, sub);
                        }
                        _ => panic!("ext sub not in 5..=7 must decode ExtendedOther"),
                    }
                    kani::cover!(true, "ext other decoded");
                }
            }
            _ => {
                let res = decode_game_request(&buf[..11]);
                let exp_a = i32::from_le_bytes([buf[3], buf[4], buf[5], buf[6]]);
                let exp_b = i32::from_le_bytes([buf[7], buf[8], buf[9], buf[10]]);
                match sub {
                    5 => {
                        match res {
                            Ok(GameRequest::ExtendedAutoSoulShot { item_id, enabled }) => {
                                assert_eq!(item_id, exp_a);
                                assert_eq!(enabled, exp_b);
                            }
                            _ => panic!("ext sub=5 must decode ExtendedAutoSoulShot"),
                        }
                        kani::cover!(true, "ext sub=5 decoded");
                    }
                    6 => {
                        match res {
                            Ok(GameRequest::ExtendedEnchantSkillInfo { skill_id, skill_level }) => {
                                assert_eq!(skill_id, exp_a);
                                assert_eq!(skill_level, exp_b);
                            }
                            _ => panic!("ext sub=6 must decode ExtendedEnchantSkillInfo"),
                        }
                        kani::cover!(true, "ext sub=6 decoded");
                    }
                    7 => {
                        match res {
                            Ok(GameRequest::ExtendedEnchantSkill { skill_id, skill_level }) => {
                                assert_eq!(skill_id, exp_a);
                                assert_eq!(skill_level, exp_b);
                            }
                            _ => panic!("ext sub=7 must decode ExtendedEnchantSkill"),
                        }
                        kani::cover!(true, "ext sub=7 decoded");
                    }
                    _ => match res {
                        Ok(GameRequest::ExtendedOther { sub_opcode }) => {
                            assert_eq!(sub_opcode, sub);
                        }
                        _ => panic!("ext sub not in 5..=7 must decode ExtendedOther"),
                    },
                }
            }
        }
    }

    #[kani::proof]
    #[kani::unwind(4)]
    fn decode_purchase_exact_bounds() {
        let buf: [u8; 25] = kani::any();
        let len: usize = kani::any();
        kani::assume(len <= buf.len());
        let slice = &buf[..len];

        let max_count: usize = 1;
        let pur = decode_purchase(slice, max_count);
        if len < 9 {
            assert_eq!(pur, Ok(None));
        } else {
            let count_raw = i32::from_le_bytes([slice[5], slice[6], slice[7], slice[8]]);
            if count_raw < 1 || (count_raw as usize) > max_count {
                assert_eq!(pur, Ok(None));
                kani::cover!(count_raw == 0, "purchase count=0 rejected");
                kani::cover!(count_raw == 2 && len == 25, "purchase over max_count rejected");
                kani::cover!(count_raw < 0, "purchase negative count rejected");
            } else {
                let expected = 9 + (count_raw as usize) * 8;
                if len != expected {
                    assert_eq!(pur, Ok(None));
                    kani::cover!(len > expected, "purchase trailing byte rejected");
                } else {
                    let req = pur.unwrap().expect("valid purchase");
                    assert_eq!(
                        req.list_id,
                        i32::from_le_bytes([slice[1], slice[2], slice[3], slice[4]])
                    );
                    assert_eq!(req.items_flat.len(), 2);
                    assert_eq!(
                        req.items_flat[0],
                        i32::from_le_bytes([slice[9], slice[10], slice[11], slice[12]])
                    );
                    assert_eq!(
                        req.items_flat[1],
                        i32::from_le_bytes([slice[13], slice[14], slice[15], slice[16]])
                    );
                    kani::cover!(count_raw == 1, "purchase count=1 decoded");
                }
            }
        }
    }

    #[kani::proof]
    #[kani::unwind(4)]
    fn decode_sell_exact_bounds() {
        let buf: [u8; 33] = kani::any();
        let len: usize = kani::any();
        kani::assume(len <= buf.len());
        let slice = &buf[..len];

        let max_count: usize = 1;
        let sell = decode_sell(slice, max_count);
        if len < 9 {
            assert_eq!(sell, Ok(None));
        } else {
            let count_raw = i32::from_le_bytes([slice[5], slice[6], slice[7], slice[8]]);
            if count_raw < 1 || (count_raw as usize) > max_count {
                assert_eq!(sell, Ok(None));
                kani::cover!(count_raw == 2 && len == 33, "sell over max_count rejected");
            } else {
                let expected = 9 + (count_raw as usize) * 12;
                if len != expected {
                    assert_eq!(sell, Ok(None));
                    kani::cover!(len > expected, "sell trailing byte rejected");
                } else {
                    let triples = sell.unwrap().expect("valid sell");
                    assert_eq!(triples.len(), 3);
                    assert_eq!(
                        triples[0],
                        i32::from_le_bytes([slice[9], slice[10], slice[11], slice[12]])
                    );
                    assert_eq!(
                        triples[1],
                        i32::from_le_bytes([slice[13], slice[14], slice[15], slice[16]])
                    );
                    assert_eq!(
                        triples[2],
                        i32::from_le_bytes([slice[17], slice[18], slice[19], slice[20]])
                    );
                    kani::cover!(count_raw == 1, "sell count=1 decoded");
                }
            }
        }
    }

    #[kani::proof]
    #[kani::unwind(4)]
    fn decode_warehouse_lines_exact_bounds() {
        let buf: [u8; 14] = kani::any();
        let len: usize = kani::any();
        kani::assume(len <= buf.len());
        let slice = &buf[..len];

        let wh = decode_warehouse_lines(slice);
        if len < 5 {
            assert_eq!(wh, None);
        } else {
            let count_raw = i32::from_le_bytes([slice[1], slice[2], slice[3], slice[4]]);
            if count_raw < 0 || (count_raw as usize) > MAX_WAREHOUSE_LINES {
                assert_eq!(wh, None);
            } else {
                let count = count_raw as usize;
                let expected = 5 + count * 8;
                if len != expected {
                    assert_eq!(wh, None);
                    kani::cover!(len > expected, "warehouse trailing rejected");
                } else {
                    let pairs = wh.expect("valid warehouse lines");
                    assert_eq!(pairs.len(), count * 2);
                    if count == 1 {
                        assert_eq!(
                            pairs[0],
                            i32::from_le_bytes([slice[5], slice[6], slice[7], slice[8]])
                        );
                        assert_eq!(
                            pairs[1],
                            i32::from_le_bytes([slice[9], slice[10], slice[11], slice[12]])
                        );
                    }
                    kani::cover!(count == 0, "warehouse count=0 decoded");
                    kani::cover!(count == 1, "warehouse count=1 decoded");
                }
            }
        }
    }

    #[kani::proof]
    #[kani::unwind(4)]
    fn decode_recipe_shop_list_set_exact_bounds() {
        let buf: [u8; 14] = kani::any();
        let len: usize = kani::any();
        kani::assume(len <= buf.len());
        let slice = &buf[..len];

        let rs = decode_recipe_shop_list_set(slice);
        if len < 5 {
            assert_eq!(rs, None);
        } else {
            let count_raw = i32::from_le_bytes([slice[1], slice[2], slice[3], slice[4]]);
            if count_raw < 0 || (count_raw as usize) > MAX_RECIPE_SHOP_ENTRIES {
                assert_eq!(rs, None);
            } else {
                let count = count_raw as usize;
                let expected = 5 + count * 8;
                if len != expected {
                    assert_eq!(rs, None);
                    kani::cover!(len > expected, "recipe shop trailing rejected");
                } else {
                    let pairs = rs.expect("valid recipe shop list");
                    assert_eq!(pairs.len(), count * 2);
                    if count == 1 {
                        assert_eq!(
                            pairs[0],
                            i32::from_le_bytes([slice[5], slice[6], slice[7], slice[8]])
                        );
                        assert_eq!(
                            pairs[1],
                            i32::from_le_bytes([slice[9], slice[10], slice[11], slice[12]])
                        );
                    }
                    kani::cover!(count == 1, "recipe shop count=1 decoded");
                }
            }
        }
    }

    #[kani::proof]
    #[kani::unwind(4)]
    fn decode_private_store_buy_rows_bounds() {
        let buf: [u8; 22] = kani::any();
        let len: usize = kani::any();
        kani::assume(len <= buf.len());
        let slice = &buf[..len];
        let count: usize = kani::any();

        let res = decode_private_store_buy_rows(slice, count);
        match count.checked_mul(12).and_then(|n| n.checked_add(9)) {
            None => {
                assert!(matches!(res, Err(RequestDecodeError::InvalidCount(_))));
                kani::cover!(true, "ps_buy count overflow");
            }
            Some(needed) if len < needed => {
                assert_eq!(
                    res,
                    Err(RequestDecodeError::InvalidLength {
                        expected: needed,
                        actual: len,
                    })
                );
            }
            Some(_) => {
                let rows = res.expect("valid ps_buy rows");
                assert_eq!(rows.len(), count * 3);
                if count == 1 {
                    assert_eq!(
                        rows[0],
                        i32::from_le_bytes([slice[9], slice[10], slice[11], slice[12]])
                    );
                    assert_eq!(
                        rows[1],
                        i32::from_le_bytes([slice[13], slice[14], slice[15], slice[16]])
                    );
                    assert_eq!(
                        rows[2],
                        i32::from_le_bytes([slice[17], slice[18], slice[19], slice[20]])
                    );
                }
                kani::cover!(count == 1, "ps_buy row decoded");
            }
        }
    }

    #[kani::proof]
    #[kani::unwind(4)]
    fn decode_private_store_sell_rows_bounds() {
        let buf: [u8; 30] = kani::any();
        let len: usize = kani::any();
        kani::assume(len <= buf.len());
        let slice = &buf[..len];
        let count: usize = kani::any();

        let res = decode_private_store_sell_rows(slice, count);
        match count.checked_mul(20).and_then(|n| n.checked_add(9)) {
            None => {
                assert!(matches!(res, Err(RequestDecodeError::InvalidCount(_))));
                kani::cover!(true, "ps_sell count overflow");
            }
            Some(needed) if len < needed => {
                assert_eq!(
                    res,
                    Err(RequestDecodeError::InvalidLength {
                        expected: needed,
                        actual: len,
                    })
                );
            }
            Some(_) => {
                let rows = res.expect("valid ps_sell rows");
                assert_eq!(rows.len(), count * 4);
                if count == 1 {
                    assert_eq!(
                        rows[0],
                        i32::from_le_bytes([slice[9], slice[10], slice[11], slice[12]])
                    );
                    assert_eq!(
                        rows[1],
                        i32::from_le_bytes([slice[13], slice[14], slice[15], slice[16]])
                    );
                    // Bytes 17..21 are skipped (_unk1: H, _unk2: H).
                    assert_eq!(
                        rows[2],
                        i32::from_le_bytes([slice[21], slice[22], slice[23], slice[24]])
                    );
                    assert_eq!(
                        rows[3],
                        i32::from_le_bytes([slice[25], slice[26], slice[27], slice[28]])
                    );
                }
                kani::cover!(count == 1, "ps_sell row decoded");
            }
        }
    }

    #[kani::proof]
    #[kani::unwind(4)]
    fn decode_private_store_list_buy_rows_bounds() {
        let buf: [u8; 22] = kani::any();
        let len: usize = kani::any();
        kani::assume(len <= buf.len());
        let slice = &buf[..len];
        let count: usize = kani::any();

        let res = decode_private_store_list_buy_rows(slice, count);
        match count.checked_mul(16).and_then(|n| n.checked_add(5)) {
            None => {
                assert!(matches!(res, Err(RequestDecodeError::InvalidCount(_))));
                kani::cover!(true, "ps_list_buy count overflow");
            }
            Some(needed) if len < needed => {
                assert_eq!(
                    res,
                    Err(RequestDecodeError::InvalidLength {
                        expected: needed,
                        actual: len,
                    })
                );
            }
            Some(_) => {
                let rows = res.expect("valid ps_list_buy rows");
                assert_eq!(rows.len(), count * 4);
                if count == 1 {
                    assert_eq!(
                        rows[0],
                        i32::from_le_bytes([slice[5], slice[6], slice[7], slice[8]])
                    );
                    // Enchant is sign-extended i16; bytes 11..13 are skipped (_unk: H).
                    assert_eq!(
                        rows[1],
                        i32::from(i16::from_le_bytes([slice[9], slice[10]]))
                    );
                    assert_eq!(
                        rows[2],
                        i32::from_le_bytes([slice[13], slice[14], slice[15], slice[16]])
                    );
                    assert_eq!(
                        rows[3],
                        i32::from_le_bytes([slice[17], slice[18], slice[19], slice[20]])
                    );
                    kani::cover!(rows[1] < 0, "ps_list_buy negative i16 enchant sign-extended");
                }
                kani::cover!(count == 1, "ps_list_buy row decoded");
            }
        }
    }

    #[kani::proof]
    #[kani::unwind(4)]
    fn decode_pledge_crest_contract() {
        let buf: [u8; 10] = kani::any();
        let len: usize = kani::any();
        kani::assume(len <= buf.len());
        let slice = &buf[..len];

        let res = decode_pledge_crest(slice);
        if len < 5 {
            assert!(matches!(res, Err(RequestDecodeError::Wire(_))));
        } else if len < 9 {
            let (crest_id, clan_id) = res.unwrap();
            assert_eq!(
                crest_id,
                i32::from_le_bytes([slice[1], slice[2], slice[3], slice[4]])
            );
            assert_eq!(clan_id, 0);
            kani::cover!(true, "pledge crest 5-byte form");
        } else {
            let (crest_id, clan_id) = res.unwrap();
            assert_eq!(
                crest_id,
                i32::from_le_bytes([slice[1], slice[2], slice[3], slice[4]])
            );
            assert_eq!(
                clan_id,
                i32::from_le_bytes([slice[5], slice[6], slice[7], slice[8]])
            );
            kani::cover!(true, "pledge crest 9-byte form");
        }
    }

    #[kani::proof]
    #[kani::unwind(12)]
    fn decode_set_pledge_crest_contract() {
        let buf: [u8; 10] = kani::any();
        let len: usize = kani::any();
        kani::assume(len <= buf.len());
        let slice = &buf[..len];
        let max_bytes: usize = kani::any();

        let out = decode_set_pledge_crest(slice, max_bytes);
        if len < 5 {
            assert_eq!(out, SetPledgeCrestOutcome::TruncatedHeader);
            kani::cover!(true, "crest truncated header");
        } else {
            let length = i32::from_le_bytes([slice[1], slice[2], slice[3], slice[4]]);
            if length < 0 || (length as usize) > max_bytes {
                assert_eq!(out, SetPledgeCrestOutcome::InvalidSize(length));
                kani::cover!(true, "crest invalid size");
            } else if len < 5 + (length as usize) {
                assert_eq!(out, SetPledgeCrestOutcome::TruncatedData(length));
                kani::cover!(true, "crest truncated data");
            } else {
                assert_eq!(
                    out,
                    SetPledgeCrestOutcome::Valid {
                        length,
                        data: slice[5..5 + (length as usize)].to_vec(),
                    }
                );
                kani::cover!(length > 0, "crest valid non-empty");
            }
        }
    }

    #[kani::proof]
    #[kani::unwind(4)]
    fn decode_pledge_power_contract() {
        let buf: [u8; 14] = kani::any();
        let len: usize = kani::any();
        kani::assume(len <= buf.len());
        let slice = &buf[..len];

        let res = decode_pledge_power(slice);
        if len < 9 {
            assert_eq!(res, Ok(None));
        } else {
            let member_id = i32::from_le_bytes([slice[1], slice[2], slice[3], slice[4]]);
            let action = i32::from_le_bytes([slice[5], slice[6], slice[7], slice[8]]);
            if action == 3 {
                if len < 13 {
                    assert_eq!(res, Ok(None));
                    kani::cover!(true, "pledge power action=3 truncated");
                } else {
                    let privs = i32::from_le_bytes([slice[9], slice[10], slice[11], slice[12]]);
                    assert_eq!(res, Ok(Some((member_id, action, privs))));
                    kani::cover!(true, "pledge power action=3 decoded");
                }
            } else {
                assert_eq!(res, Ok(Some((member_id, action, 0))));
                kani::cover!(true, "pledge power non-3 decoded");
            }
        }
    }

    #[kani::proof]
    #[kani::unwind(6)]
    fn decode_speak_contract() {
        let mut buf: [u8; 9] = [0u8; 9];
        let is_tell: bool = kani::any();
        let kind: i32 = if is_tell { 2 } else { 1 };
        let include_target: bool = kani::any();
        buf[0] = 0x38;
        buf[3] = kind as u8;

        let res = if include_target {
            decode_speak(&buf)
        } else {
            decode_speak(&buf[..7])
        };
        if is_tell {
            if include_target {
                let sp = res.expect("tell with empty target");
                assert_eq!(sp.kind, 2);
                assert!(sp.target.as_ref().is_some_and(String::is_empty));
                kani::cover!(true, "speak tell with target");
            } else {
                assert!(matches!(res, Err(RequestDecodeError::Wire(_))));
                kani::cover!(true, "speak tell missing target");
            }
        } else {
            let sp = res.expect("non-tell speak");
            assert_eq!(sp.kind, 1);
            assert!(sp.target.is_none());
            kani::cover!(true, "speak non-tell no target");
        }
    }

    #[kani::proof]
    #[kani::unwind(6)]
    fn decode_clan_war_name_contract() {
        let mut buf: [u8; 6] = [0u8; 6];
        buf[0] = 0x4d;
        buf[1] = b'A';
        let trailing: bool = kani::any();

        let res = if trailing {
            decode_clan_war_name(&buf)
        } else {
            decode_clan_war_name(&buf[..5])
        };
        if trailing {
            assert_eq!(res, Ok(None));
            kani::cover!(true, "clan war trailing rejected");
        } else {
            let name = res.unwrap().expect("valid clan war name");
            assert_eq!(name.as_bytes(), b"A");
            kani::cover!(true, "clan war valid name");
        }
    }

    #[kani::proof]
    #[kani::unwind(8)]
    fn decode_macro_make_contract() {
        // Case 0: short header (< 13 bytes)
        // Case 1: valid 13-byte header with count = 0
        // Case 2: valid 13-byte header with count > MAX_MACRO_COMMANDS (13..=255)
        // Case 3: r.offset() + 2 > buf.len() after non-empty name
        // Case 4: truncated command row (21-byte packet with count=1; needs 13 + 9 = 22 bytes)
        // Case 5: valid 22-byte packet with 1 command row (exercises command loop)
        let mode: u8 = kani::any();
        match mode % 6 {
            0 => {
                let buf = [0xc1u8; 12];
                assert_eq!(decode_macro_make(&buf), Ok(None));
                kani::cover!(true, "macro short header rejected");
            }
            1 => {
                let mut buf = [0u8; 13];
                let id: i32 = kani::any();
                let icon: u8 = kani::any();
                buf[0] = 0xc1;
                buf[1..5].copy_from_slice(&id.to_le_bytes());
                buf[11] = icon;
                buf[12] = 0;
                let req = decode_macro_make(&buf).unwrap().expect("valid empty macro");
                assert_eq!(req.id, id);
                assert!(req.name.is_empty() && req.descr.is_empty() && req.acronym.is_empty());
                assert_eq!(req.icon, icon);
                assert!(req.commands.is_empty());
                kani::cover!(true, "macro count=0 decoded");
            }
            2 => {
                let mut buf = [0u8; 13];
                let count: u8 = kani::any();
                kani::assume(count > MAX_MACRO_COMMANDS as u8);
                buf[0] = 0xc1;
                buf[12] = count;
                assert_eq!(decode_macro_make(&buf), Ok(None));
                kani::cover!(true, "macro count > 12 rejected");
            }
            3 => {
                let mut buf = [0u8; 14];
                buf[0] = 0xc1;
                buf[5] = b'N'; // name="N" (4 bytes), descr="" (2), acronym="" (2) -> offset 13, len 14
                assert_eq!(decode_macro_make(&buf), Ok(None));
                kani::cover!(true, "macro missing icon/count rejected");
            }
            4 => {
                let mut buf = [0u8; 21];
                buf[0] = 0xc1;
                buf[12] = 1; // count = 1, offset = 13, needs 13 + 9 = 22 bytes
                assert_eq!(decode_macro_make(&buf), Ok(None));
                kani::cover!(true, "macro truncated command rejected");
            }
            _ => {
                let mut buf = [0u8; 22];
                let id: i32 = kani::any();
                let entry: u8 = kani::any();
                let cmd_type: u8 = kani::any();
                let d1: i32 = kani::any();
                let d2: u8 = kani::any();
                buf[0] = 0xc1;
                buf[1..5].copy_from_slice(&id.to_le_bytes());
                buf[11] = 3; // icon
                buf[12] = 1; // count = 1
                buf[13] = entry;
                buf[14] = cmd_type;
                buf[15..19].copy_from_slice(&d1.to_le_bytes());
                buf[19] = d2;
                // buf[20..22] = [0, 0] empty command string
                let req = decode_macro_make(&buf).unwrap().expect("valid 1-cmd macro");
                assert_eq!(req.id, id);
                assert_eq!(req.icon, 3);
                assert_eq!(req.commands.len(), 1);
                let cmd = &req.commands[0];
                assert_eq!(cmd.entry, entry);
                assert_eq!(cmd.cmd_type, cmd_type);
                assert_eq!(cmd.d1, d1);
                assert_eq!(cmd.d2, d2);
                assert!(cmd.command.is_empty());
                kani::cover!(true, "macro count=1 decoded");
            }
        }
    }
}
