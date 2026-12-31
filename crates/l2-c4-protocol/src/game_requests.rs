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
pub const MAX_MANOR_ROWS: usize = 256;
pub const MAX_PREVIEW_ITEMS: usize = 64;
pub const MAX_PETITION_VOTES: usize = 50;
pub const MAX_SET_PLEDGE_EMBLEM_BYTES: usize = 3072;
const MIN_MAKE_MACRO_BYTES: usize = 13;
const MIN_MACRO_COMMAND_BYTES: usize = 9;
const MAX_CLAN_WAR_NAME_UTF16: usize = 16;
const WRITE_HTML_RAW_PREFIXES: [&str; 3] = ["_mail", "_friend", "_announce"];
const WRITE_HTML_MAX_TARGET_UTF16: usize = 99;
const WRITE_HTML_MAX_SHORT_FIELD_UTF16: usize = 19;
const WRITE_HTML_MAX_TITLE_UTF16: usize = 127;
const WRITE_HTML_MAX_BODY_UTF16: usize = 3000;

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

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WriteHtmlPayload {
    /// Raw trailing packet bytes forwarded verbatim for `_mail`, `_friend`, or `_announce` targets.
    RawTail(Vec<u8>),
    /// Five NUL-terminated UTF-16LE strings (`SSSSS`) parsed for all other targets,
    /// bounded to C4 wire buffer limits (`19`, `19`, `127`, `3000`, `19` UTF-16 code units).
    Fields([String; 5]),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WriteHtmlRequest {
    pub target: String,
    pub payload: WriteHtmlPayload,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuySeedRequest {
    pub manor_id: i32,
    pub entries: Vec<(i32, i32)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuyPreviewRequest {
    pub unknown: i32,
    pub list_id: i32,
    pub item_ids: Vec<i32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PetitionVoteRequest {
    pub votes: Vec<i32>,
    pub comment: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManorCropSaleEntry {
    pub object_id: i32,
    pub item_id: i32,
    pub manor_id: i32,
    pub count: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManorSetSeedEntry {
    pub seed_id: i32,
    pub sales: i32,
    pub price: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManorSetCropEntry {
    pub crop_id: i32,
    pub sales: i32,
    pub price: i32,
    pub crop_type: u8,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SetPledgeEmblemOutcome {
    Empty,
    TooLarge { size: usize },
    Valid(Vec<u8>),
}

fn truncate_utf16_units(s: String, max_units: usize) -> String {
    if s.encode_utf16().count() <= max_units {
        return s;
    }
    let units: Vec<u16> = s.encode_utf16().take(max_units).collect();
    String::from_utf16_lossy(&units)
}

/// Decodes `WriteHtml` (`0x22`): `S(target)` (up to 99 UTF-16 code units), followed by raw
/// trailing bytes when `target` begins with `_mail`, `_friend`, or `_announce` (case-sensitive
/// UTF-16 prefix match), or `SSSSS` (`19`, `19`, `127`, `3000`, `19` UTF-16 code-unit caps,
/// clamping field 3 to 3000 rather than rejecting) for all other targets.
pub fn decode_write_html(buf: &[u8]) -> Result<WriteHtmlRequest, RequestDecodeError> {
    let mut r = PacketReader::new_from_offset(buf, 1);
    let target = truncate_utf16_units(r.read_s()?, WRITE_HTML_MAX_TARGET_UTF16);
    let payload = if WRITE_HTML_RAW_PREFIXES
        .iter()
        .any(|prefix| target.starts_with(prefix))
    {
        WriteHtmlPayload::RawTail(r.read_b(r.remaining())?.to_vec())
    } else {
        let fields = [
            truncate_utf16_units(r.read_s()?, WRITE_HTML_MAX_SHORT_FIELD_UTF16),
            truncate_utf16_units(r.read_s()?, WRITE_HTML_MAX_SHORT_FIELD_UTF16),
            truncate_utf16_units(r.read_s()?, WRITE_HTML_MAX_TITLE_UTF16),
            truncate_utf16_units(r.read_s()?, WRITE_HTML_MAX_BODY_UTF16),
            truncate_utf16_units(r.read_s()?, WRITE_HTML_MAX_SHORT_FIELD_UTF16),
        ];
        WriteHtmlPayload::Fields(fields)
    };
    Ok(WriteHtmlRequest { target, payload })
}

/// Decodes `RequestBuySeed` (`0xc4`): `dd(manor_id, count)` + `count * dd(seed_id, amount)`.
pub fn decode_buy_seed(buf: &[u8]) -> Result<BuySeedRequest, RequestDecodeError> {
    let mut r = PacketReader::new_from_offset(buf, 1);
    let manor_id = r.read_d()?;
    let count_raw = r.read_d()?;
    if count_raw < 0 || (count_raw as usize) > MAX_MANOR_ROWS {
        return Err(RequestDecodeError::InvalidCount(count_raw));
    }
    let count = count_raw as usize;
    let needed = count
        .checked_mul(8)
        .ok_or(RequestDecodeError::InvalidCount(count_raw))?;
    if r.remaining() < needed {
        return Err(RequestDecodeError::InvalidLength {
            expected: r.offset().saturating_add(needed),
            actual: buf.len(),
        });
    }
    let mut entries = Vec::with_capacity(count);
    for _ in 0..count {
        entries.push((r.read_d()?, r.read_d()?));
    }
    Ok(BuySeedRequest { manor_id, entries })
}

/// Decodes `BuyPreview` (`0xc6`): `ddd(unknown, list_id, count)` + `count * d(item_id)`.
pub fn decode_buy_preview(buf: &[u8]) -> Result<BuyPreviewRequest, RequestDecodeError> {
    let mut r = PacketReader::new_from_offset(buf, 1);
    let unknown = r.read_d()?;
    let list_id = r.read_d()?;
    let count_raw = r.read_d()?;
    if count_raw < 0 || (count_raw as usize) > MAX_PREVIEW_ITEMS {
        return Err(RequestDecodeError::InvalidCount(count_raw));
    }
    let count = count_raw as usize;
    let needed = count
        .checked_mul(4)
        .ok_or(RequestDecodeError::InvalidCount(count_raw))?;
    if r.remaining() < needed {
        return Err(RequestDecodeError::InvalidLength {
            expected: r.offset().saturating_add(needed),
            actual: buf.len(),
        });
    }
    let mut item_ids = Vec::with_capacity(count);
    for _ in 0..count {
        item_ids.push(r.read_d()?);
    }
    Ok(BuyPreviewRequest {
        unknown,
        list_id,
        item_ids,
    })
}

/// Decodes `RequestPetitionVote` (`0xc8`): `d(count)` + `count * d(vote)` + `S(comment)`.
pub fn decode_petition_vote(buf: &[u8]) -> Result<PetitionVoteRequest, RequestDecodeError> {
    let mut r = PacketReader::new_from_offset(buf, 1);
    let count_raw = r.read_d()?;
    if count_raw < 0 || (count_raw as usize) > MAX_PETITION_VOTES {
        return Err(RequestDecodeError::InvalidCount(count_raw));
    }
    let count = count_raw as usize;
    let needed = count
        .checked_mul(4)
        .ok_or(RequestDecodeError::InvalidCount(count_raw))?;
    if r.remaining() < needed {
        return Err(RequestDecodeError::InvalidLength {
            expected: r.offset().saturating_add(needed),
            actual: buf.len(),
        });
    }
    let mut votes = Vec::with_capacity(count);
    for _ in 0..count {
        votes.push(r.read_d()?);
    }
    let comment = if r.remaining() == 0 {
        String::new()
    } else {
        r.read_s()?
    };
    Ok(PetitionVoteRequest { votes, comment })
}

/// Decodes `RequestExProcureCropList` (`0xd0:0x0009`): `d(count)` + `count * dddd`.
pub fn decode_manor_procure_crop_list(
    r: &mut PacketReader<'_>,
) -> Result<Vec<ManorCropSaleEntry>, RequestDecodeError> {
    let count_raw = r.read_d()?;
    if count_raw < 0 || (count_raw as usize) > MAX_MANOR_ROWS {
        return Err(RequestDecodeError::InvalidCount(count_raw));
    }
    let count = count_raw as usize;
    let needed = count
        .checked_mul(16)
        .ok_or(RequestDecodeError::InvalidCount(count_raw))?;
    if r.remaining() < needed {
        return Err(RequestDecodeError::InvalidLength {
            expected: r.offset().saturating_add(needed),
            actual: r.offset().saturating_add(r.remaining()),
        });
    }
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        out.push(ManorCropSaleEntry {
            object_id: r.read_d()?,
            item_id: r.read_d()?,
            manor_id: r.read_d()?,
            count: r.read_d()?,
        });
    }
    Ok(out)
}

/// Decodes `RequestExSetSeed` (`0xd0:0x000a`): `dd(manor_id, count)` + `count * ddd`.
pub fn decode_manor_set_seed(
    r: &mut PacketReader<'_>,
) -> Result<(i32, Vec<ManorSetSeedEntry>), RequestDecodeError> {
    let manor_id = r.read_d()?;
    let count_raw = r.read_d()?;
    if count_raw < 0 || (count_raw as usize) > MAX_MANOR_ROWS {
        return Err(RequestDecodeError::InvalidCount(count_raw));
    }
    let count = count_raw as usize;
    let needed = count
        .checked_mul(12)
        .ok_or(RequestDecodeError::InvalidCount(count_raw))?;
    if r.remaining() < needed {
        return Err(RequestDecodeError::InvalidLength {
            expected: r.offset().saturating_add(needed),
            actual: r.offset().saturating_add(r.remaining()),
        });
    }
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        out.push(ManorSetSeedEntry {
            seed_id: r.read_d()?,
            sales: r.read_d()?,
            price: r.read_d()?,
        });
    }
    Ok((manor_id, out))
}

/// Decodes `RequestExSetCrop` (`0xd0:0x000b`): `dd(manor_id, count)` + `count * dddc`.
pub fn decode_manor_set_crop(
    r: &mut PacketReader<'_>,
) -> Result<(i32, Vec<ManorSetCropEntry>), RequestDecodeError> {
    let manor_id = r.read_d()?;
    let count_raw = r.read_d()?;
    if count_raw < 0 || (count_raw as usize) > MAX_MANOR_ROWS {
        return Err(RequestDecodeError::InvalidCount(count_raw));
    }
    let count = count_raw as usize;
    let needed = count
        .checked_mul(13)
        .ok_or(RequestDecodeError::InvalidCount(count_raw))?;
    if r.remaining() < needed {
        return Err(RequestDecodeError::InvalidLength {
            expected: r.offset().saturating_add(needed),
            actual: r.offset().saturating_add(r.remaining()),
        });
    }
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        out.push(ManorSetCropEntry {
            crop_id: r.read_d()?,
            sales: r.read_d()?,
            price: r.read_d()?,
            crop_type: r.read_c()?,
        });
    }
    Ok((manor_id, out))
}

/// Decodes `RequestExSetPledgeEmblem` (`0xd0:0x0011`): `d(length)` + raw bytes (capped at 3072 B).
pub fn decode_set_pledge_emblem(
    r: &mut PacketReader<'_>,
    max_bytes: usize,
) -> Result<SetPledgeEmblemOutcome, RequestDecodeError> {
    let size_raw = r.read_d()?;
    if size_raw <= 0 {
        return Ok(SetPledgeEmblemOutcome::Empty);
    }
    let size = size_raw as usize;
    if size > max_bytes {
        return Ok(SetPledgeEmblemOutcome::TooLarge { size });
    }
    let bytes = r.read_b(size)?.to_vec();
    Ok(SetPledgeEmblemOutcome::Valid(bytes))
}

/// Canonical typed pure-Rust representation of L2 C4 inbound GameServer requests.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GameRequest {
    ProtocolVersion { protocol: i32 },
    /// C4 client opcode `0x01` (`MoveToLocation`: `ddddddd`).
    MoveToLocation { dst_x: i32, dst_y: i32, dst_z: i32, src_x: i32, src_y: i32, src_z: i32, move_type: i32 },
    /// C4 client opcode `0x02` (`Say`: `S`).
    Say { text: String },
    EnterWorld,
    Action { id: i32, loc_x: i32, loc_y: i32, loc_z: i32, action_id: u8 },
    /// C4 client opcode `0x08` (`LoginPacket`: `Sddddd` / `Sdddd` — username, play keys, login keys, optional language).
    AuthLogin {
        username: String,
        key2: i32,
        key1: i32,
        login_key1: i32,
        login_key2: i32,
        language: i32,
    },
    Logout,
    Attack { id: i32, loc_x: i32, loc_y: i32, loc_z: i32, action_id: u8 },
    CreateNewChar { name: String, race: i32, sex: i32, class_id: i32, hair: i32, hair_color: i32, face: i32 },
    CharDelete { slot: i32 },
    CharSelected { slot: i32 },
    EnterCharCreation,
    ItemsList,
    /// C4 client opcode `0x10` (`EquipItem`: `dd`).
    EquipItem { object_id: i32, unknown: i32 },
    UnequipItem { slot: i32 },
    DropItem { id: i32, count: i32, loc_x: i32, loc_y: i32, loc_z: i32 },
    /// C4 client opcode `0x13` (`GetItem`: `dd`).
    GetItem { object_id: i32, unknown: i32 },
    /// C4 client opcode `0x14` (`UseItem`: `dd`).
    UseItem { id: i32, ctrl: i32 },
    TradeRequest { target_id: i32 },
    AddTradeItem { trade_id: i32, object_id: i32, count: i32 },
    TradeDone { response: i32 },
    /// C4 client opcode `0x44` (trade request answer; `1` accepts, `0`/`-1` declines).
    AnswerTradeRequest { response: i32 },
    SocialAction { action_id: i32 },
    /// C4 client opcode `0x1c` (`ChangeMoveType`: `d`).
    ChangeMoveType { move_type: i32 },
    ChangeWaitType { wait_type: i32 },
    Sell { items_flat: Option<Vec<i32>> },
    Purchase(Option<PurchaseRequest>),
    /// C4 client opcode `0x20` (`RequestLinkHtml`: `S`).
    RequestLinkHtml { link: String },
    HtmlLink { link: String },
    /// C4 client opcode `0x22` (`WriteHtml`: `S` + raw tail for `_mail`/`_friend`/`_announce`, else `SSSSS`).
    WriteHtml(WriteHtmlRequest),
    /// C4 client opcode `0x23` (`CreatePledge`: `S`).
    CreatePledge { name: String },
    RequestJoinPledge { target_id: i32 },
    RequestAnswerJoinPledge { answer: i32 },
    RequestWithdrawalPledge,
    RequestOustPledgeMember { name: String },
    /// C4 client opcode `0x28` (`DismissPledge`).
    DismissPledge,
    AskForTeamUp { name: String, distribution: i32 },
    AnswerForTeamUp { answer: i32 },
    DismissParty,
    /// C4 client opcode `0x2d` (party leader dismisses/disbands the party).
    RequestDismissParty,
    OustPartyMember { name: String },
    /// C4 client opcode `0x2e` (`MagicSkillList`: `ddd`).
    MagicSkillList { skill_id: i32, skill_level: i32, unknown: i32 },
    /// C4 client extended opcode `0xd0:0x0001` (`ReplyOustFromPartyRoom`: `d`).
    ExOustFromPartyRoom { member_id: i32 },
    /// C4 client extended opcode `0xd0:0x0002` (`ReplyDismissPartyRoom`).
    ExDismissPartyRoom,
    /// C4 client extended opcode `0xd0:0x0003` (`ReplyWithdrawPartyRoom`: `d`).
    ExWithdrawPartyRoom { room_id: i32 },
    /// C4 client extended opcode `0xd0:0x0004` (`ReplyHandOverPartyMaster`: party leader transfers leadership).
    ChangePartyLeader { name: String },
    /// C4 client extended opcode `0xd0:0x0008` (`RequestManorList`).
    ExRequestManorList,
    /// C4 client extended opcode `0xd0:0x0009` (`ProcureCropList`).
    ExProcureCropList { entries: Vec<ManorCropSaleEntry> },
    /// C4 client extended opcode `0xd0:0x000a` (`SetSeed`).
    ExSetSeed { manor_id: i32, entries: Vec<ManorSetSeedEntry> },
    /// C4 client extended opcode `0xd0:0x000b` (`SetCrop`).
    ExSetCrop { manor_id: i32, entries: Vec<ManorSetCropEntry> },
    /// C4 client extended opcode `0xd0:0x000c` (`WriteHeroWords`: `S`).
    ExWriteHeroWords { words: String },
    /// C4 client extended opcode `0xd0:0x000d` (`AskJoinMPCC`: `S`).
    ExAskJoinMpcc { name: String },
    /// C4 client extended opcode `0xd0:0x000e` (`AcceptJoinMPCC`: `d`).
    ExAcceptJoinMpcc { answer: i32 },
    /// C4 client extended opcode `0xd0:0x000f` (`OustFromMPCC`: `S`).
    ExOustFromMpcc { name: String },
    /// C4 client extended opcode `0xd0:0x0010` (`PledgeEmblem`: `d`).
    ExRequestPledgeEmblem { crest_id: i32 },
    /// C4 client extended opcode `0xd0:0x0011` (`SetPledgeEmblem`: `d` + bytes).
    ExSetPledgeEmblem(SetPledgeEmblemOutcome),
    /// C4 client extended opcode `0xd0:0x0012` (`OlympiadObserverEnd`).
    ExOlympiadObserverEnd,
    /// C4 client extended opcode `0xd0:0x0013` (`OlympiadMatchList`).
    ExOlympiadMatchList,
    SkillUse { skill_id: i32, ctrl: i32, shift: u8 },
    Appeared,
    WarehouseDeposit { pairs_flat: Option<Vec<i32>> },
    WarehouseWithdraw { pairs_flat: Option<Vec<i32>> },
    /// C4 client opcode `0x9e` (`RequestPackageSendableItemList`).
    RequestPackageSendableItemList { object_id: i32 },
    /// C4 client opcode `0x9f` (`RequestPackageSend`).
    RequestPackageSend { parsed: Option<(i32, Vec<i32>)> },
    AddShortcut { kind: i32, slot: i32, id: i32, unknown: i32 },
    /// C4 client opcode `0x34` (`ShortCutUse`).
    ShortCutUse,
    RemoveShortcut { slot: i32 },
    StopMove { loc_x: i32, loc_y: i32, loc_z: i32, head: i32 },
    DestCancel { unselect_mode: i16 },
    Speak(SpeakRequest),
    /// C4 client opcode `0x3a` (`SetPartyMemberListOpen`).
    SetPartyMemberListOpen,
    /// C4 client opcode `0x3b` (`SetPartyMemberListClose`).
    SetPartyMemberListClose,
    RequestPledgeMemberList,
    /// C4 client opcode `0x3d` (`ShowPledgeMemberListClose`).
    ShowPledgeMemberListClose,
    /// C4 client opcode `0x3e` (`MagicList`).
    MagicList,
    SkillsList,
    /// C4 client opcode `0x40` (`ShowPledgeInfo`).
    ShowPledgeInfo,
    /// C4 client opcode `0x41` (`MoveWithDelta`: `ddd`).
    MoveWithDelta { dx: i32, dy: i32, dz: i32 },
    ActionUse { action_id: i32, ctrl: i32, shift: u8 },
    Restart,
    /// C4 client opcode `0x47` (`RequestSiegeInfo`).
    RequestSiegeInfo,
    ValidatePosition { loc_x: i32, loc_y: i32, loc_z: i32, head: i32, vehicle_id: i32 },
    /// C4 client opcode `0x49` (`SekCostume`).
    SekCostume,
    StartRotating,
    FinishRotating,
    /// C4 client opcode `0x4c` (`MoveToLocationBack`: `dddddd`).
    MoveBackwardToLocation { dst_x: i32, dst_y: i32, dst_z: i32, src_x: i32, src_y: i32, src_z: i32 },
    ClanWarDeclare { name: Option<String> },
    /// C4 client opcode `0x4e` (`ReplyStartPledgeWar`).
    ReplyStartPledgeWar,
    ClanWarWithdraw { name: Option<String> },
    /// C4 client opcode `0x50` (`ReplyStopPledgeWar`).
    ReplyStopPledgeWar,
    /// C4 client opcode `0x51` (`SurrenderPledgeWar`).
    SurrenderPledgeWar,
    /// C4 client opcode `0x52` (`ReplySurrenderPledgeWar`).
    ReplySurrenderPledgeWar,
    RequestSetPledgeCrest(SetPledgeCrestOutcome),
    /// C4 client opcode `0x54` (`TestPledgeCrest`).
    TestPledgeCrest,
    RequestGiveNickName { name: String, title: String },
    /// C4 client opcode `0x56` (`TransferPledgePower`).
    TransferPledgePower,
    ShowBoard,
    EnchantItem { object_id: i32 },
    TrashItem { id: i32, count: i32 },
    /// C4 client opcode `0x5a` (`TargetUserFromMenu`: `S`).
    TargetUserFromMenu { name: String },
    /// C4 client opcode `0x5b` (`SysCmd2`).
    SysCmd2,
    /// C4 `0x42` boarding request (17B: opcode + `vehicle_id, loc_x, loc_y, loc_z`).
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
    /// C4 `0x43` disembark request (17B: opcode + `vehicle_id, loc_x, loc_y, loc_z`).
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
    /// C4 client opcode `0x62` (`RestoreCharacter`: `d`).
    RestoreCharacter { slot: i32 },
    QuestList,
    QuestAbort { quest_id: i32 },
    /// C4 client opcode `0x65` (`DestroyQuest`).
    DestroyQuest,
    RequestPledgeInfo { clan_id: i32 },
    /// C4 client opcode `0x67` (`PledgeExtendedInfo`: `S`).
    PledgeExtendedInfo { name: String },
    RequestPledgeCrest { crest_id: i32, clan_id: i32 },
    /// C4 client opcode `0x69` (`SurrenderPersonally`).
    SurrenderPersonally,
    /// C4 client opcode `0x6a` (`Ride`: `dd`).
    RequestRide { type_id: i32, mount_id: i32 },
    RequestAcquireSkillInfo { id: i32, level: i32, skill_type: i32 },
    RequestAcquireSkill { id: i32, level: i32, skill_type: i32 },
    RestartPoint { location: i32 },
    /// C4 client opcode `0x6e` (`GmCommand`: `Sdd`).
    RequestGmCommand { target: String, command: i32, unknown: i32 },
    /// C4 client opcode `0x6f` (`ListPartyWaiting`: `ddd`).
    ListPartyWaiting { page: i32, min_level: i32, max_level: i32 },
    /// C4 client opcode `0x70` (`ReplyManagePartyRoom`: `dddddS`).
    ManagePartyRoom {
        room_id: i32,
        max_members: i32,
        min_level: i32,
        max_level: i32,
        loot_distribution: i32,
        title: String,
    },
    /// C4 client opcode `0x71` (`ReplyJoinPartyRoom`: `dd`).
    JoinPartyRoom { room_id: i32, unknown: i32 },
    CrystallizeItem { object_id: i32, count: i32 },
    PrivateStoreManageSell,
    PrivateStoreListSell { parsed: Option<(bool, Vec<i32>)> },
    /// C4 client opcode `0x75` (`PrivateStoreManageCancel`).
    PrivateStoreManageCancel,
    PrivateStoreQuitSell,
    PrivateStoreTitle { store_type: u8, title: String },
    /// C4 client opcode `0x78` (`PrivateStoreListReq`).
    PrivateStoreListReq,
    PrivateStoreBuy { parsed: Option<(i32, Vec<i32>)> },
    /// C4 client opcode `0x7a` (`ReviveReply`).
    ReviveReply,
    /// C4 client opcode `0x7b` (`TutorialLinkHtml`: `S`).
    TutorialLinkHtml { link: String },
    /// C4 client opcode `0x7c` (`TutorialPassCmdToServer`: `S`).
    TutorialPassCmdToServer { command: String },
    /// C4 client opcode `0x7d` (`TutorialQuestionMarkPressed`: `d`).
    TutorialQuestionMarkPressed { number: i32 },
    /// C4 client opcode `0x7e` (`TutorialClientEvent`: `d`).
    TutorialClientEvent { event_id: i32 },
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
    /// C4 client opcode `0x8c` (`PetWithdrawItem`: `ddd`).
    PetWithdrawItem { object_id: i32, amount: i32, unknown: i32 },
    /// C4 client opcode `0x8d` (`DropItemFromPet`).
    DropItemFromPet,
    /// C4 client opcode `0x8f` (`PetGetItem`: `d`).
    PetGetItem { object_id: i32 },
    PrivateStoreManageBuy,
    PrivateStoreListBuy { rows_flat: Option<Vec<i32>> },
    /// C4 client opcode `0x92` (`PrivateStoreBuyManageCancel`).
    PrivateStoreBuyManageCancel,
    PrivateStoreQuitBuy,
    /// C4 client opcode `0x95` (`PrivateStoreBuyListReq`).
    PrivateStoreBuyListReq,
    PrivateStoreSell { parsed: Option<(i32, Vec<i32>)> },
    /// C4 client opcode `0x97` (`TimeCheck`).
    TimeCheck,
    /// C4 client opcode `0x98` (`StartAllianceWar`).
    StartAllianceWar,
    /// C4 client opcode `0x99` (`ReplyStartAllianceWar`).
    ReplyStartAllianceWar,
    /// C4 client opcode `0x9a` (`StopAllianceWar`).
    StopAllianceWar,
    /// C4 client opcode `0x9b` (`ReplyStopAllianceWar`).
    ReplyStopAllianceWar,
    /// C4 client opcode `0x9c` (`SurrenderAllianceWar`).
    SurrenderAllianceWar,
    RequestSkillCoolTime,
    RequestBlock { action: Option<BlockRequest> },
    /// C4 client opcode `0xa1` (`RequestCastleSiegeInfo`: `d`).
    RequestCastleSiegeInfo { castle_id: i32 },
    /// C4 client opcode `0xa2` (`RequestCastleSiegeAttackerList`: `d`).
    RequestCastleSiegeAttackerList { castle_id: i32 },
    /// C4 client opcode `0xa3` (`RequestCastleSiegeDefenderList`: `d`).
    RequestCastleSiegeDefenderList { castle_id: i32 },
    /// C4 client opcode `0xa4` (`RequestJoinCastleSiege`: `ddd`).
    RequestJoinCastleSiege { castle_id: i32, is_attacker: i32, is_joining: i32 },
    /// C4 client opcode `0xa5` (`RequestConfirmCastleSiegeWaitingList`: `ddd`).
    RequestConfirmCastleSiegeWaitingList { castle_id: i32, clan_id: i32, ok: i32 },
    /// C4 client opcode `0xa6` (`RequestSetCastleSiegeTime`: `dd`).
    RequestSetCastleSiegeTime { castle_id: i32, time_sec: i32 },
    /// C4 client opcode `0xa8` (`RequestNetPing`: `ddd`).
    RequestNetPing { ping_id: i32, unk1: i32, unk2: i32 },
    /// C4 client opcode `0xa9` (`RequestRemainTime`).
    RequestRemainTime,
    UserCommand { command: i32 },
    /// C4 client opcode `0xab` (`SnoopQuit`: `d`).
    SnoopQuit { snoop_id: i32 },
    MultiSellChoose { list_id: i32, entry_id: i32, amount: i32 },
    RecipeBookOpen { book_type: i32 },
    /// C4 client opcode `0xad` (`RequestRecipeBookItemDelete`: `d`).
    RequestRecipeBookItemDelete { recipe_id: i32 },
    RecipeItemMakeInfo { recipe_id: i32 },
    RecipeItemMakeSelf { recipe_id: i32 },
    RecipeShopManageList,
    RecipeShopMessageSet { title: String },
    RecipeShopListSet { pairs_flat: Option<Vec<i32>> },
    RecipeShopManageQuit,
    RecipeShopManageCancel,
    RecipeShopMakeInfo { crafter_id: i32, recipe_id: i32 },
    RecipeShopMakeItem { crafter_id: i32, recipe_id: i32, unknown: i32 },
    /// C4 client opcode `0xb7` (`RequestRecipeShopSellList`: `d(crafter_id)`).
    RecipeShopManagePrev { crafter_id: i32 },
    /// C4 client opcode `0xb8` (`ObserverEnd`).
    ObserverEnd,
    Recommend { target_id: i32 },
    HennaList,
    HennaItemInfo { symbol_id: i32 },
    HennaEquip { symbol_id: i32 },
    HennaRemoveList,
    HennaItemRemoveInfo { symbol_id: i32 },
    HennaRemove { symbol_id: i32 },
    /// C4 client opcode `0xc3` (`RequestSellProcure`, deprecated).
    RequestSellProcureDeprecated,
    /// C4 client opcode `0xc4` (`RequestBuySeed`).
    RequestBuySeed(BuySeedRequest),
    /// C4 client opcode `0xc5` (`DlgAnswer` / `ConfirmDialog`: `dd`).
    DlgAnswer { message_id: i32, answer: i32 },
    /// C4 client opcode `0xc6` (`BuyPreview`).
    BuyPreview(BuyPreviewRequest),
    RequestPledgePower { parsed: Option<(i32, i32, i32)> },
    MacroMake(Option<MacroMakeRequest>),
    MacroDelete { macro_id: i32 },
    RequestSsqStatus { page: u8 },
    /// C4 client opcode `0xc8` (`RequestPetitionVote`).
    RequestPetitionVote(PetitionVoteRequest),
    /// C4 client opcode `0xc9` (`RequestPledgeWarInfo`).
    RequestPledgeWarInfo,
    /// C4 client opcode `0xca` (`ReplyGameGuardInfo`: `dddd`).
    ReplyGameGuardInfo { d0: i32, d1: i32, d2: i32, d3: i32 },
    /// C4 client opcode `0xcb` (`ReplyL2FriendList`).
    ReplyL2FriendList,
    /// C4 client opcode `0xcc` (`L2FriendSay`: `SS`).
    L2FriendSay { message: String, target: String },
    ShowMap,
    /// C4 client opcode `0xce` (`MsnChatLog`: `SSd`).
    MsnChatLog { text: String, target: String, kind: i32 },
    /// C4 client opcode `0xcf` (`Reload`).
    Reload,
    ExtendedAutoSoulShot { item_id: i32, enabled: i32 },
    RequestExEnchantSkillInfo { skill_id: i32, skill_level: i32 },
    RequestExEnchantSkill { skill_id: i32, skill_level: i32 },
    ExtendedOther { sub_opcode: i16 },
}

impl GameRequest {
    /// Returns a static, allocation-free label for hot-path opcode profiling.
    pub const fn perf_label(&self) -> &'static str {
        match self {
            Self::ProtocolVersion { .. } => "ProtocolVersion",
            Self::MoveToLocation { .. } => "MoveToLocation",
            Self::Say { .. } => "Say",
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
            Self::EquipItem { .. } => "EquipItem",
            Self::UnequipItem { .. } => "UnequipItem",
            Self::DropItem { .. } => "DropItem",
            Self::GetItem { .. } => "GetItem",
            Self::UseItem { .. } => "UseItem",
            Self::TradeRequest { .. } => "TradeRequest",
            Self::AddTradeItem { .. } => "AddTradeItem",
            Self::TradeDone { .. } => "TradeDone",
            Self::AnswerTradeRequest { .. } => "AnswerTradeRequest",
            Self::SocialAction { .. } => "SocialAction",
            Self::ChangeMoveType { .. } => "ChangeMoveType",
            Self::ChangeWaitType { .. } => "ChangeWaitType",
            Self::Sell { .. } => "Sell",
            Self::Purchase(_) => "Purchase",
            Self::RequestLinkHtml { .. } => "RequestLinkHtml",
            Self::HtmlLink { .. } => "HtmlLink",
            Self::WriteHtml(_) => "WriteHtml",
            Self::CreatePledge { .. } => "CreatePledge",
            Self::RequestJoinPledge { .. } => "RequestJoinPledge",
            Self::RequestAnswerJoinPledge { .. } => "RequestAnswerJoinPledge",
            Self::RequestWithdrawalPledge => "RequestWithdrawalPledge",
            Self::RequestOustPledgeMember { .. } => "RequestOustPledgeMember",
            Self::DismissPledge => "DismissPledge",
            Self::AskForTeamUp { .. } => "AskForTeamUp",
            Self::AnswerForTeamUp { .. } => "AnswerForTeamUp",
            Self::DismissParty => "DismissParty",
            Self::RequestDismissParty => "RequestDismissParty",
            Self::OustPartyMember { .. } => "OustPartyMember",
            Self::MagicSkillList { .. } => "MagicSkillList",
            Self::ExOustFromPartyRoom { .. } => "ExOustFromPartyRoom",
            Self::ExDismissPartyRoom => "ExDismissPartyRoom",
            Self::ExWithdrawPartyRoom { .. } => "ExWithdrawPartyRoom",
            Self::ChangePartyLeader { .. } => "ChangePartyLeader",
            Self::ExRequestManorList => "ExRequestManorList",
            Self::ExProcureCropList { .. } => "ExProcureCropList",
            Self::ExSetSeed { .. } => "ExSetSeed",
            Self::ExSetCrop { .. } => "ExSetCrop",
            Self::ExWriteHeroWords { .. } => "ExWriteHeroWords",
            Self::ExAskJoinMpcc { .. } => "ExAskJoinMpcc",
            Self::ExAcceptJoinMpcc { .. } => "ExAcceptJoinMpcc",
            Self::ExOustFromMpcc { .. } => "ExOustFromMpcc",
            Self::ExRequestPledgeEmblem { .. } => "ExRequestPledgeEmblem",
            Self::ExSetPledgeEmblem(_) => "ExSetPledgeEmblem",
            Self::ExOlympiadObserverEnd => "ExOlympiadObserverEnd",
            Self::ExOlympiadMatchList => "ExOlympiadMatchList",
            Self::SkillUse { .. } => "SkillUse",
            Self::Appeared => "Appeared",
            Self::WarehouseDeposit { .. } => "WarehouseDeposit",
            Self::WarehouseWithdraw { .. } => "WarehouseWithdraw",
            Self::RequestPackageSendableItemList { .. } => "RequestPackageSendableItemList",
            Self::RequestPackageSend { .. } => "RequestPackageSend",
            Self::AddShortcut { .. } => "AddShortcut",
            Self::ShortCutUse => "ShortCutUse",
            Self::RemoveShortcut { .. } => "RemoveShortcut",
            Self::StopMove { .. } => "StopMove",
            Self::DestCancel { .. } => "DestCancel",
            Self::Speak(_) => "Speak",
            Self::SetPartyMemberListOpen => "SetPartyMemberListOpen",
            Self::SetPartyMemberListClose => "SetPartyMemberListClose",
            Self::RequestPledgeMemberList => "RequestPledgeMemberList",
            Self::ShowPledgeMemberListClose => "ShowPledgeMemberListClose",
            Self::MagicList => "MagicList",
            Self::SkillsList => "SkillsList",
            Self::ShowPledgeInfo => "ShowPledgeInfo",
            Self::MoveWithDelta { .. } => "MoveWithDelta",
            Self::ActionUse { .. } => "ActionUse",
            Self::Restart => "Restart",
            Self::RequestSiegeInfo => "RequestSiegeInfo",
            Self::ValidatePosition { .. } => "ValidatePosition",
            Self::SekCostume => "SekCostume",
            Self::StartRotating => "StartRotating",
            Self::FinishRotating => "FinishRotating",
            Self::MoveBackwardToLocation { .. } => "MoveBackwardToLocation",
            Self::ClanWarDeclare { .. } => "ClanWarDeclare",
            Self::ReplyStartPledgeWar => "ReplyStartPledgeWar",
            Self::ClanWarWithdraw { .. } => "ClanWarWithdraw",
            Self::ReplyStopPledgeWar => "ReplyStopPledgeWar",
            Self::SurrenderPledgeWar => "SurrenderPledgeWar",
            Self::ReplySurrenderPledgeWar => "ReplySurrenderPledgeWar",
            Self::RequestSetPledgeCrest(_) => "RequestSetPledgeCrest",
            Self::TestPledgeCrest => "TestPledgeCrest",
            Self::RequestGiveNickName { .. } => "RequestGiveNickName",
            Self::TransferPledgePower => "TransferPledgePower",
            Self::ShowBoard => "ShowBoard",
            Self::EnchantItem { .. } => "EnchantItem",
            Self::TrashItem { .. } => "TrashItem",
            Self::TargetUserFromMenu { .. } => "TargetUserFromMenu",
            Self::SysCmd2 => "SysCmd2",
            Self::GetOnVehicle { .. } => "GetOnVehicle",
            Self::MoveToLocationInVehicle { .. } => "MoveToLocationInVehicle",
            Self::GetOffVehicle { .. } => "GetOffVehicle",
            Self::CannotMoveAnymoreInVehicle { .. } => "CannotMoveAnymoreInVehicle",
            Self::FriendInvite { .. } => "FriendInvite",
            Self::AnswerFriendInvite { .. } => "AnswerFriendInvite",
            Self::FriendList => "FriendList",
            Self::FriendDel { .. } => "FriendDel",
            Self::RestoreCharacter { .. } => "RestoreCharacter",
            Self::QuestList => "QuestList",
            Self::QuestAbort { .. } => "QuestAbort",
            Self::DestroyQuest => "DestroyQuest",
            Self::RequestPledgeInfo { .. } => "RequestPledgeInfo",
            Self::PledgeExtendedInfo { .. } => "PledgeExtendedInfo",
            Self::RequestPledgeCrest { .. } => "RequestPledgeCrest",
            Self::SurrenderPersonally => "SurrenderPersonally",
            Self::RequestRide { .. } => "RequestRide",
            Self::RequestAcquireSkillInfo { .. } => "RequestAcquireSkillInfo",
            Self::RequestAcquireSkill { .. } => "RequestAcquireSkill",
            Self::RestartPoint { .. } => "RestartPoint",
            Self::RequestGmCommand { .. } => "RequestGmCommand",
            Self::ListPartyWaiting { .. } => "ListPartyWaiting",
            Self::ManagePartyRoom { .. } => "ManagePartyRoom",
            Self::JoinPartyRoom { .. } => "JoinPartyRoom",
            Self::CrystallizeItem { .. } => "CrystallizeItem",
            Self::PrivateStoreManageSell => "PrivateStoreManageSell",
            Self::PrivateStoreListSell { .. } => "PrivateStoreListSell",
            Self::PrivateStoreManageCancel => "PrivateStoreManageCancel",
            Self::PrivateStoreQuitSell => "PrivateStoreQuitSell",
            Self::PrivateStoreTitle { .. } => "PrivateStoreTitle",
            Self::PrivateStoreListReq => "PrivateStoreListReq",
            Self::PrivateStoreBuy { .. } => "PrivateStoreBuy",
            Self::ReviveReply => "ReviveReply",
            Self::TutorialLinkHtml { .. } => "TutorialLinkHtml",
            Self::TutorialPassCmdToServer { .. } => "TutorialPassCmdToServer",
            Self::TutorialQuestionMarkPressed { .. } => "TutorialQuestionMarkPressed",
            Self::TutorialClientEvent { .. } => "TutorialClientEvent",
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
            Self::DropItemFromPet => "DropItemFromPet",
            Self::PetGetItem { .. } => "PetGetItem",
            Self::PrivateStoreManageBuy => "PrivateStoreManageBuy",
            Self::PrivateStoreListBuy { .. } => "PrivateStoreListBuy",
            Self::PrivateStoreBuyManageCancel => "PrivateStoreBuyManageCancel",
            Self::PrivateStoreQuitBuy => "PrivateStoreQuitBuy",
            Self::PrivateStoreBuyListReq => "PrivateStoreBuyListReq",
            Self::PrivateStoreSell { .. } => "PrivateStoreSell",
            Self::TimeCheck => "TimeCheck",
            Self::StartAllianceWar => "StartAllianceWar",
            Self::ReplyStartAllianceWar => "ReplyStartAllianceWar",
            Self::StopAllianceWar => "StopAllianceWar",
            Self::ReplyStopAllianceWar => "ReplyStopAllianceWar",
            Self::SurrenderAllianceWar => "SurrenderAllianceWar",
            Self::RequestSkillCoolTime => "RequestSkillCoolTime",
            Self::RequestBlock { .. } => "RequestBlock",
            Self::RequestCastleSiegeInfo { .. } => "RequestCastleSiegeInfo",
            Self::RequestCastleSiegeAttackerList { .. } => "RequestCastleSiegeAttackerList",
            Self::RequestCastleSiegeDefenderList { .. } => "RequestCastleSiegeDefenderList",
            Self::RequestJoinCastleSiege { .. } => "RequestJoinCastleSiege",
            Self::RequestConfirmCastleSiegeWaitingList { .. } => "RequestConfirmCastleSiegeWaitingList",
            Self::RequestSetCastleSiegeTime { .. } => "RequestSetCastleSiegeTime",
            Self::RequestNetPing { .. } => "RequestNetPing",
            Self::RequestRemainTime => "RequestRemainTime",
            Self::UserCommand { .. } => "UserCommand",
            Self::SnoopQuit { .. } => "SnoopQuit",
            Self::MultiSellChoose { .. } => "MultiSellChoose",
            Self::RecipeBookOpen { .. } => "RecipeBookOpen",
            Self::RequestRecipeBookItemDelete { .. } => "RequestRecipeBookItemDelete",
            Self::RecipeItemMakeInfo { .. } => "RecipeItemMakeInfo",
            Self::RecipeItemMakeSelf { .. } => "RecipeItemMakeSelf",
            Self::RecipeShopManageList => "RecipeShopManageList",
            Self::RecipeShopMessageSet { .. } => "RecipeShopMessageSet",
            Self::RecipeShopListSet { .. } => "RecipeShopListSet",
            Self::RecipeShopManageQuit => "RecipeShopManageQuit",
            Self::RecipeShopManageCancel => "RecipeShopManageCancel",
            Self::RecipeShopMakeInfo { .. } => "RecipeShopMakeInfo",
            Self::RecipeShopMakeItem { .. } => "RecipeShopMakeItem",
            Self::RecipeShopManagePrev { .. } => "RecipeShopManagePrev",
            Self::ObserverEnd => "ObserverEnd",
            Self::Recommend { .. } => "Recommend",
            Self::HennaList => "HennaList",
            Self::HennaItemInfo { .. } => "HennaItemInfo",
            Self::HennaEquip { .. } => "HennaEquip",
            Self::HennaRemoveList => "HennaRemoveList",
            Self::HennaItemRemoveInfo { .. } => "HennaItemRemoveInfo",
            Self::HennaRemove { .. } => "HennaRemove",
            Self::RequestSellProcureDeprecated => "RequestSellProcureDeprecated",
            Self::RequestBuySeed(_) => "RequestBuySeed",
            Self::DlgAnswer { .. } => "DlgAnswer",
            Self::BuyPreview(_) => "BuyPreview",
            Self::RequestPledgePower { .. } => "RequestPledgePower",
            Self::MacroMake(_) => "MacroMake",
            Self::MacroDelete { .. } => "MacroDelete",
            Self::RequestSsqStatus { .. } => "RequestSsqStatus",
            Self::RequestPetitionVote(_) => "RequestPetitionVote",
            Self::RequestPledgeWarInfo => "RequestPledgeWarInfo",
            Self::ReplyGameGuardInfo { .. } => "ReplyGameGuardInfo",
            Self::ReplyL2FriendList => "ReplyL2FriendList",
            Self::L2FriendSay { .. } => "L2FriendSay",
            Self::ShowMap => "ShowMap",
            Self::MsnChatLog { .. } => "MsnChatLog",
            Self::Reload => "Reload",
            Self::ExtendedAutoSoulShot { .. } => "ExtendedAutoSoulShot",
            Self::RequestExEnchantSkillInfo { .. } => "RequestExEnchantSkillInfo",
            Self::RequestExEnchantSkill { .. } => "RequestExEnchantSkill",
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
            move_type: r.read_d()?,
        }),
        0x02 => Ok(GameRequest::Say { text: r.read_s()? }),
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
            login_key1: r.read_d()?,
            login_key2: r.read_d()?,
            language: if r.remaining() >= 4 { r.read_d()? } else { 0 },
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
        0x10 => Ok(GameRequest::EquipItem {
            object_id: r.read_d()?,
            unknown: r.read_d()?,
        }),
        0x11 => Ok(GameRequest::UnequipItem { slot: r.read_d()? }),
        0x12 => Ok(GameRequest::DropItem {
            id: r.read_d()?,
            count: r.read_d()?,
            loc_x: r.read_d()?,
            loc_y: r.read_d()?,
            loc_z: r.read_d()?,
        }),
        0x13 => Ok(GameRequest::GetItem {
            object_id: r.read_d()?,
            unknown: r.read_d()?,
        }),
        0x14 => Ok(GameRequest::UseItem {
            id: r.read_d()?,
            ctrl: r.read_d()?,
        }),
        0x15 => Ok(GameRequest::TradeRequest { target_id: r.read_d()? }),
        0x16 => Ok(GameRequest::AddTradeItem {
            trade_id: r.read_d()?,
            object_id: r.read_d()?,
            count: r.read_d()?,
        }),
        0x17 => Ok(GameRequest::TradeDone { response: r.read_d()? }),
        0x1b => Ok(GameRequest::SocialAction { action_id: r.read_d()? }),
        0x1c => Ok(GameRequest::ChangeMoveType { move_type: r.read_d()? }),
        0x1d => Ok(GameRequest::ChangeWaitType { wait_type: r.read_d()? }),
        0x1e => Ok(GameRequest::Sell {
            items_flat: decode_sell(buf, MAX_INVENTORY_CAPACITY)?,
        }),
        0x1f => Ok(GameRequest::Purchase(decode_purchase(
            buf,
            MAX_INVENTORY_CAPACITY,
        )?)),
        0x20 => Ok(GameRequest::RequestLinkHtml { link: r.read_s()? }),
        0x21 => Ok(GameRequest::HtmlLink { link: r.read_s()? }),
        0x22 => Ok(GameRequest::WriteHtml(decode_write_html(buf)?)),
        0x23 => Ok(GameRequest::CreatePledge { name: r.read_s()? }),
        0x24 => Ok(GameRequest::RequestJoinPledge { target_id: r.read_d()? }),
        0x25 => Ok(GameRequest::RequestAnswerJoinPledge { answer: r.read_d()? }),
        0x26 => Ok(GameRequest::RequestWithdrawalPledge),
        0x27 => Ok(GameRequest::RequestOustPledgeMember { name: r.read_s()? }),
        0x28 => Ok(GameRequest::DismissPledge),
        0x29 => Ok(GameRequest::AskForTeamUp {
            name: r.read_s()?,
            distribution: r.read_d()?,
        }),
        0x2a => Ok(GameRequest::AnswerForTeamUp { answer: r.read_d()? }),
        0x2b => Ok(GameRequest::DismissParty),
        0x2c => Ok(GameRequest::OustPartyMember { name: r.read_s()? }),
        0x2d => Ok(GameRequest::RequestDismissParty),
        0x2e => Ok(GameRequest::MagicSkillList {
            skill_id: r.read_d()?,
            skill_level: r.read_d()?,
            unknown: r.read_d()?,
        }),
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
        0x34 => Ok(GameRequest::ShortCutUse),
        0x35 => Ok(GameRequest::RemoveShortcut { slot: r.read_d()? }),
        0x36 => Ok(GameRequest::StopMove {
            loc_x: r.read_d()?,
            loc_y: r.read_d()?,
            loc_z: r.read_d()?,
            head: r.read_d()?,
        }),
        0x37 => Ok(GameRequest::DestCancel { unselect_mode: r.read_h()? }),
        0x38 => Ok(GameRequest::Speak(decode_speak(buf)?)),
        0x3a => Ok(GameRequest::SetPartyMemberListOpen),
        0x3b => Ok(GameRequest::SetPartyMemberListClose),
        0x3c => Ok(GameRequest::RequestPledgeMemberList),
        0x3d => Ok(GameRequest::ShowPledgeMemberListClose),
        0x3e => Ok(GameRequest::MagicList),
        0x3f => Ok(GameRequest::SkillsList),
        0x40 => Ok(GameRequest::ShowPledgeInfo),
        0x41 => Ok(GameRequest::MoveWithDelta {
            dx: r.read_d()?,
            dy: r.read_d()?,
            dz: r.read_d()?,
        }),
        0x42 => Ok(GameRequest::GetOnVehicle {
            vehicle_id: r.read_d()?,
            loc_x: r.read_d()?,
            loc_y: r.read_d()?,
            loc_z: r.read_d()?,
        }),
        0x43 => Ok(GameRequest::GetOffVehicle {
            vehicle_id: r.read_d()?,
            loc_x: r.read_d()?,
            loc_y: r.read_d()?,
            loc_z: r.read_d()?,
        }),
        0x44 => Ok(GameRequest::AnswerTradeRequest { response: r.read_d()? }),
        0x45 => Ok(GameRequest::ActionUse {
            action_id: r.read_d()?,
            ctrl: r.read_d()?,
            shift: r.read_c()?,
        }),
        0x46 => Ok(GameRequest::Restart),
        0x47 => Ok(GameRequest::RequestSiegeInfo),
        0x48 => Ok(GameRequest::ValidatePosition {
            loc_x: r.read_d()?,
            loc_y: r.read_d()?,
            loc_z: r.read_d()?,
            head: r.read_d()?,
            vehicle_id: r.read_d()?,
        }),
        0x49 => Ok(GameRequest::SekCostume),
        0x4a => Ok(GameRequest::StartRotating),
        0x4b => Ok(GameRequest::FinishRotating),
        0x4c => Ok(GameRequest::MoveBackwardToLocation {
            dst_x: r.read_d()?,
            dst_y: r.read_d()?,
            dst_z: r.read_d()?,
            src_x: r.read_d()?,
            src_y: r.read_d()?,
            src_z: r.read_d()?,
        }),
        0x4d => Ok(GameRequest::ClanWarDeclare {
            name: decode_clan_war_name(buf)?,
        }),
        0x4e => Ok(GameRequest::ReplyStartPledgeWar),
        0x4f => Ok(GameRequest::ClanWarWithdraw {
            name: decode_clan_war_name(buf)?,
        }),
        0x50 => Ok(GameRequest::ReplyStopPledgeWar),
        0x51 => Ok(GameRequest::SurrenderPledgeWar),
        0x52 => Ok(GameRequest::ReplySurrenderPledgeWar),
        0x53 => Ok(GameRequest::RequestSetPledgeCrest(decode_set_pledge_crest(
            buf,
            MAX_SET_PLEDGE_CREST_BYTES,
        ))),
        0x54 => Ok(GameRequest::TestPledgeCrest),
        0x55 => Ok(GameRequest::RequestGiveNickName {
            name: r.read_s()?,
            title: r.read_s()?,
        }),
        0x56 => Ok(GameRequest::TransferPledgePower),
        0x57 => Ok(GameRequest::ShowBoard),
        0x58 => Ok(GameRequest::EnchantItem { object_id: r.read_d()? }),
        0x59 => Ok(GameRequest::TrashItem {
            id: r.read_d()?,
            count: r.read_d()?,
        }),
        0x5a => Ok(GameRequest::TargetUserFromMenu { name: r.read_s()? }),
        0x5b => Ok(GameRequest::SysCmd2),
        0x5c => Ok(GameRequest::MoveToLocationInVehicle {
            vehicle_id: r.read_d()?,
            dst_x: r.read_d()?,
            dst_y: r.read_d()?,
            dst_z: r.read_d()?,
            orig_x: r.read_d()?,
            orig_y: r.read_d()?,
            orig_z: r.read_d()?,
        }),
        0x5d => Ok(GameRequest::CannotMoveAnymoreInVehicle {
            vehicle_id: r.read_d()?,
            loc_x: r.read_d()?,
            loc_y: r.read_d()?,
            loc_z: r.read_d()?,
            head: r.read_d()?,
        }),
        0x5e => Ok(GameRequest::FriendInvite { name: r.read_s()? }),
        0x5f => Ok(GameRequest::AnswerFriendInvite { response: r.read_d()? }),
        0x60 => Ok(GameRequest::FriendList),
        0x61 => Ok(GameRequest::FriendDel { name: r.read_s()? }),
        0x62 => Ok(GameRequest::RestoreCharacter { slot: r.read_d()? }),
        0x63 => Ok(GameRequest::QuestList),
        0x64 => Ok(GameRequest::QuestAbort { quest_id: r.read_d()? }),
        0x65 => Ok(GameRequest::DestroyQuest),
        0x66 => Ok(GameRequest::RequestPledgeInfo { clan_id: r.read_d()? }),
        0x67 => Ok(GameRequest::PledgeExtendedInfo { name: r.read_s()? }),
        0x68 => {
            let (crest_id, clan_id) = decode_pledge_crest(buf)?;
            Ok(GameRequest::RequestPledgeCrest { crest_id, clan_id })
        }
        0x69 => Ok(GameRequest::SurrenderPersonally),
        0x6a => Ok(GameRequest::RequestRide {
            type_id: r.read_d()?,
            mount_id: r.read_d()?,
        }),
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
        0x6e => Ok(GameRequest::RequestGmCommand {
            target: r.read_s()?,
            command: r.read_d()?,
            unknown: r.read_d()?,
        }),
        0x6f => Ok(GameRequest::ListPartyWaiting {
            page: r.read_d()?,
            min_level: r.read_d()?,
            max_level: r.read_d()?,
        }),
        0x70 => Ok(GameRequest::ManagePartyRoom {
            room_id: r.read_d()?,
            max_members: r.read_d()?,
            min_level: r.read_d()?,
            max_level: r.read_d()?,
            loot_distribution: r.read_d()?,
            title: r.read_s()?,
        }),
        0x71 => Ok(GameRequest::JoinPartyRoom {
            room_id: r.read_d()?,
            unknown: r.read_d()?,
        }),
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
        0x75 => Ok(GameRequest::PrivateStoreManageCancel),
        0x76 => Ok(GameRequest::PrivateStoreQuitSell),
        0x77 => Ok(GameRequest::PrivateStoreTitle {
            store_type: 1,
            title: r.read_s()?,
        }),
        0x78 => Ok(GameRequest::PrivateStoreListReq),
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
        0x7a => Ok(GameRequest::ReviveReply),
        0x7b => Ok(GameRequest::TutorialLinkHtml { link: r.read_s()? }),
        0x7c => Ok(GameRequest::TutorialPassCmdToServer { command: r.read_s()? }),
        0x7d => Ok(GameRequest::TutorialQuestionMarkPressed { number: r.read_d()? }),
        0x7e => Ok(GameRequest::TutorialClientEvent { event_id: r.read_d()? }),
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
            unknown: r.read_d()?,
        }),
        0x8d => Ok(GameRequest::DropItemFromPet),
        0x8f => Ok(GameRequest::PetGetItem { object_id: r.read_d()? }),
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
        0x92 => Ok(GameRequest::PrivateStoreBuyManageCancel),
        0x93 => Ok(GameRequest::PrivateStoreQuitBuy),
        0x94 => Ok(GameRequest::PrivateStoreTitle {
            store_type: 3,
            title: r.read_s()?,
        }),
        0x95 => Ok(GameRequest::PrivateStoreBuyListReq),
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
        0x97 => Ok(GameRequest::TimeCheck),
        0x98 => Ok(GameRequest::StartAllianceWar),
        0x99 => Ok(GameRequest::ReplyStartAllianceWar),
        0x9a => Ok(GameRequest::StopAllianceWar),
        0x9b => Ok(GameRequest::ReplyStopAllianceWar),
        0x9c => Ok(GameRequest::SurrenderAllianceWar),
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
        0xa1 => Ok(GameRequest::RequestCastleSiegeInfo { castle_id: r.read_d()? }),
        0xa2 => Ok(GameRequest::RequestCastleSiegeAttackerList { castle_id: r.read_d()? }),
        0xa3 => Ok(GameRequest::RequestCastleSiegeDefenderList { castle_id: r.read_d()? }),
        0xa4 => Ok(GameRequest::RequestJoinCastleSiege {
            castle_id: r.read_d()?,
            is_attacker: r.read_d()?,
            is_joining: r.read_d()?,
        }),
        0xa5 => Ok(GameRequest::RequestConfirmCastleSiegeWaitingList {
            castle_id: r.read_d()?,
            clan_id: r.read_d()?,
            ok: r.read_d()?,
        }),
        0xa6 => Ok(GameRequest::RequestSetCastleSiegeTime {
            castle_id: r.read_d()?,
            time_sec: r.read_d()?,
        }),
        0xa7 => Ok(GameRequest::MultiSellChoose {
            list_id: r.read_d()?,
            entry_id: r.read_d()?,
            amount: r.read_d()?,
        }),
        0xa8 => Ok(GameRequest::RequestNetPing {
            ping_id: r.read_d()?,
            unk1: r.read_d()?,
            unk2: r.read_d()?,
        }),
        0xa9 => Ok(GameRequest::RequestRemainTime),
        0xaa => Ok(GameRequest::UserCommand { command: r.read_d()? }),
        0xab => Ok(GameRequest::SnoopQuit { snoop_id: r.read_d()? }),
        0xac => Ok(GameRequest::RecipeBookOpen { book_type: r.read_d()? }),
        0xad => Ok(GameRequest::RequestRecipeBookItemDelete { recipe_id: r.read_d()? }),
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
        0xb7 => Ok(GameRequest::RecipeShopManagePrev {
            crafter_id: r.read_d()?,
        }),
        0xb8 => Ok(GameRequest::ObserverEnd),
        0xb9 => Ok(GameRequest::Recommend { target_id: r.read_d()? }),
        0xba => Ok(GameRequest::HennaList),
        0xbb => Ok(GameRequest::HennaItemInfo { symbol_id: r.read_d()? }),
        0xbc => Ok(GameRequest::HennaEquip { symbol_id: r.read_d()? }),
        0xbd => Ok(GameRequest::HennaRemoveList),
        0xbe => Ok(GameRequest::HennaItemRemoveInfo { symbol_id: r.read_d()? }),
        0xbf => Ok(GameRequest::HennaRemove { symbol_id: r.read_d()? }),
        0xc3 => Ok(GameRequest::RequestSellProcureDeprecated),
        0xc4 => Ok(GameRequest::RequestBuySeed(decode_buy_seed(buf)?)),
        0xc5 => Ok(GameRequest::DlgAnswer {
            message_id: r.read_d()?,
            answer: r.read_d()?,
        }),
        0xc6 => Ok(GameRequest::BuyPreview(decode_buy_preview(buf)?)),
        0xc0 => Ok(GameRequest::RequestPledgePower {
            parsed: decode_pledge_power(buf)?,
        }),
        0xc1 => Ok(GameRequest::MacroMake(decode_macro_make(buf)?)),
        0xc2 => Ok(GameRequest::MacroDelete { macro_id: r.read_d()? }),
        0xc7 => Ok(GameRequest::RequestSsqStatus { page: r.read_c()? }),
        0xc8 => Ok(GameRequest::RequestPetitionVote(decode_petition_vote(buf)?)),
        0xc9 => Ok(GameRequest::RequestPledgeWarInfo),
        0xca => Ok(GameRequest::ReplyGameGuardInfo {
            d0: r.read_d()?,
            d1: r.read_d()?,
            d2: r.read_d()?,
            d3: r.read_d()?,
        }),
        0xcb => Ok(GameRequest::ReplyL2FriendList),
        0xcc => Ok(GameRequest::L2FriendSay {
            message: r.read_s()?,
            target: r.read_s()?,
        }),
        0xcd => Ok(GameRequest::ShowMap),
        0xce => Ok(GameRequest::MsnChatLog {
            text: r.read_s()?,
            target: r.read_s()?,
            kind: r.read_d()?,
        }),
        0xcf => Ok(GameRequest::Reload),
        0xd0 => {
            let sub = r.read_h()?;
            match sub {
                0x0001 => Ok(GameRequest::ExOustFromPartyRoom {
                    member_id: r.read_d()?,
                }),
                0x0002 => Ok(GameRequest::ExDismissPartyRoom),
                0x0003 => Ok(GameRequest::ExWithdrawPartyRoom {
                    room_id: r.read_d()?,
                }),
                0x0004 => Ok(GameRequest::ChangePartyLeader { name: r.read_s()? }),
                0x0005 => Ok(GameRequest::ExtendedAutoSoulShot {
                    item_id: r.read_d()?,
                    enabled: r.read_d()?,
                }),
                0x0006 => Ok(GameRequest::RequestExEnchantSkillInfo {
                    skill_id: r.read_d()?,
                    skill_level: r.read_d()?,
                }),
                0x0007 => Ok(GameRequest::RequestExEnchantSkill {
                    skill_id: r.read_d()?,
                    skill_level: r.read_d()?,
                }),
                0x0008 => Ok(GameRequest::ExRequestManorList),
                0x0009 => Ok(GameRequest::ExProcureCropList {
                    entries: decode_manor_procure_crop_list(&mut r)?,
                }),
                0x000a => {
                    let (manor_id, entries) = decode_manor_set_seed(&mut r)?;
                    Ok(GameRequest::ExSetSeed { manor_id, entries })
                }
                0x000b => {
                    let (manor_id, entries) = decode_manor_set_crop(&mut r)?;
                    Ok(GameRequest::ExSetCrop { manor_id, entries })
                }
                0x000c => Ok(GameRequest::ExWriteHeroWords { words: r.read_s()? }),
                0x000d => Ok(GameRequest::ExAskJoinMpcc { name: r.read_s()? }),
                0x000e => Ok(GameRequest::ExAcceptJoinMpcc { answer: r.read_d()? }),
                0x000f => Ok(GameRequest::ExOustFromMpcc { name: r.read_s()? }),
                0x0010 => Ok(GameRequest::ExRequestPledgeEmblem {
                    crest_id: r.read_d()?,
                }),
                0x0011 => Ok(GameRequest::ExSetPledgeEmblem(decode_set_pledge_emblem(
                    &mut r,
                    MAX_SET_PLEDGE_EMBLEM_BYTES,
                )?)),
                0x0012 => Ok(GameRequest::ExOlympiadObserverEnd),
                0x0013 => Ok(GameRequest::ExOlympiadMatchList),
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
            (6i16, GameRequest::RequestExEnchantSkillInfo { skill_id: 1, skill_level: 101 }),
            (7i16, GameRequest::RequestExEnchantSkill { skill_id: 1, skill_level: 101 }),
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
        // Vehicle requests: GetOn=0x42 (dddd), GetOff=0x43 (dddd),
        // MoveToLocationInVehicle=0x5c (ddddddd), CannotMoveAnymoreInVehicle=0x5d (ddddd).
        let mut get_on = PacketWriter::new(0x42);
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
        // Short 17B payloads on 0x5c/0x5d must NOT fall back to boarding/disembark.
        let mut short_5c = vec![0x5cu8];
        for v in [600_001i32, 12, -34, 5] {
            short_5c.extend_from_slice(&v.to_le_bytes());
        }
        assert_eq!(short_5c.len(), 17);
        assert!(decode_game_request(&short_5c).is_err());

        let mut get_off = PacketWriter::new(0x43);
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
        let mut raw_get_off = vec![0x43u8];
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
        let mut short_5d = vec![0x5du8];
        for v in [600_001i32, -95_000, 150_576, -3_610] {
            short_5d.extend_from_slice(&v.to_le_bytes());
        }
        assert_eq!(short_5d.len(), 17);
        assert!(decode_game_request(&short_5d).is_err());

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
        assert!(decode_game_request(&[0x42, 1, 2, 3]).is_err());
        assert!(decode_game_request(&[0x43, 1, 2, 3]).is_err());
        assert!(decode_game_request(&[0x5c, 1, 2, 3]).is_err());
        assert!(decode_game_request(&[0x5d, 1, 2, 3]).is_err());

        assert_eq!(
            decode_game_request(&[0x8c, 5, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0]).unwrap(),
            GameRequest::PetWithdrawItem {
                object_id: 5,
                amount: 2,
                unknown: 0,
            }
        );
        assert!(decode_game_request(&[0x8c, 5, 0, 0, 0, 2, 0, 0, 0]).is_err());

        for op in [
            0x4a, 0x4b, 0x57, 0x73, 0x76, 0x80, 0x81, 0x90, 0x93, 0x9d, 0xb0, 0xb3, 0xb4, 0xba, 0xcd,
        ] {
            assert!(
                decode_game_request(&[op]).is_ok(),
                "registered no-payload opcode 0x{op:02x} must decode cleanly"
            );
        }

        // AuthLogin (0x08): canonical Sddddd and Sdddd (optional language omitted); shorter Sdd/Sddd rejected.
        let mut auth = PacketWriter::new(0x08);
        auth.write_s("headless_1")
            .write_d(22)
            .write_d(11)
            .write_d(33)
            .write_d(44)
            .write_d(1);
        assert_eq!(
            decode_game_request(&auth.finish(false)).unwrap(),
            GameRequest::AuthLogin {
                username: "headless_1".to_string(),
                key2: 22,
                key1: 11,
                login_key1: 33,
                login_key2: 44,
                language: 1,
            }
        );
        let mut auth_sdddd = PacketWriter::new(0x08);
        auth_sdddd
            .write_s("headless_1")
            .write_d(22)
            .write_d(11)
            .write_d(33)
            .write_d(44);
        assert_eq!(
            decode_game_request(&auth_sdddd.finish(false)).unwrap(),
            GameRequest::AuthLogin {
                username: "headless_1".to_string(),
                key2: 22,
                key1: 11,
                login_key1: 33,
                login_key2: 44,
                language: 0,
            }
        );
        let mut auth_sdd = PacketWriter::new(0x08);
        auth_sdd.write_s("headless_1").write_d(22).write_d(11);
        assert!(decode_game_request(&auth_sdd.finish(false)).is_err());
        let mut auth_sddd = PacketWriter::new(0x08);
        auth_sddd
            .write_s("headless_1")
            .write_d(22)
            .write_d(11)
            .write_d(33);
        assert!(decode_game_request(&auth_sddd.finish(false)).is_err());

        // RequestRecipeShopSellList (0xb7): reads crafter_id (d); empty body rejected.
        let mut sell_list = PacketWriter::new(0xb7);
        sell_list.write_d(54321);
        assert_eq!(
            decode_game_request(&sell_list.finish(false)).unwrap(),
            GameRequest::RecipeShopManagePrev { crafter_id: 54321 }
        );
        assert!(decode_game_request(&[0xb7]).is_err());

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
            decode_game_request(&[0xf0, 1, 0, 0, 0]).unwrap_err(),
            RequestDecodeError::UnknownOpcode(0xf0)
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
        let mut w_lead = PacketWriter::new(0xd0);
        w_lead.write_h(0x0004).write_s("HeadlessLead");
        assert_eq!(
            decode_game_request(&w_lead.finish(false)).unwrap(),
            GameRequest::ChangePartyLeader { name: "HeadlessLead".to_string() }
        );
        // Raw C->S 0xee is non-C4 and must be rejected as UnknownOpcode(0xee).
        let mut w_legacy_lead = PacketWriter::new(0xee);
        w_legacy_lead.write_s("HeadlessLead");
        assert_eq!(
            decode_game_request(&w_legacy_lead.finish(false)),
            Err(RequestDecodeError::UnknownOpcode(0xee))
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

    #[test]
    fn c4_656_fixed_mismatches_and_new_c2s_and_ex_roundtrip_and_bounds() {
        // 0x01 MoveToLocation: 7 dwords (ddddddd), 6 dwords rejected.
        let mut mv = PacketWriter::new(0x01);
        for v in [10, 20, 30, 40, 50, 60, 1] {
            mv.write_d(v);
        }
        let mv_raw = mv.finish(false);
        assert_eq!(
            decode_game_request(&mv_raw).unwrap(),
            GameRequest::MoveToLocation {
                dst_x: 10,
                dst_y: 20,
                dst_z: 30,
                src_x: 40,
                src_y: 50,
                src_z: 60,
                move_type: 1,
            }
        );
        assert!(decode_game_request(&mv_raw[..25]).is_err());

        // 0x14 UseItem: 2 dwords (dd), 1 dword rejected.
        let mut ui = PacketWriter::new(0x14);
        ui.write_d(777).write_d(1);
        let ui_raw = ui.finish(false);
        assert_eq!(
            decode_game_request(&ui_raw).unwrap(),
            GameRequest::UseItem { id: 777, ctrl: 1 }
        );
        assert!(decode_game_request(&ui_raw[..5]).is_err());

        // 0xc5 DlgAnswer: 2 dwords (dd), 1 dword rejected.
        let mut da = PacketWriter::new(0xc5);
        da.write_d(1510).write_d(1);
        let da_raw = da.finish(false);
        assert_eq!(
            decode_game_request(&da_raw).unwrap(),
            GameRequest::DlgAnswer {
                message_id: 1510,
                answer: 1,
            }
        );
        assert!(decode_game_request(&da_raw[..5]).is_err());

        // Variable-length C->S helpers: valid + negative controls.
        let mut wh = PacketWriter::new(0x22);
        wh.write_s("_mail").write_b(&[0xff, 0x01, 0x00, 0xab, 0xcd]);
        let wh_raw = wh.finish(false);
        assert_eq!(
            decode_game_request(&wh_raw).unwrap(),
            GameRequest::WriteHtml(WriteHtmlRequest {
                target: "_mail".to_string(),
                payload: WriteHtmlPayload::RawTail(wh_raw[13..].to_vec()),
            })
        );
        let mut wh_plain = PacketWriter::new(0x22);
        wh_plain
            .write_s("bbs_home")
            .write_s("a")
            .write_s("b")
            .write_s("c")
            .write_s("d")
            .write_s("e");
        assert_eq!(
            decode_game_request(&wh_plain.finish(false)).unwrap(),
            GameRequest::WriteHtml(WriteHtmlRequest {
                target: "bbs_home".to_string(),
                payload: WriteHtmlPayload::Fields([
                    "a".to_string(),
                    "b".to_string(),
                    "c".to_string(),
                    "d".to_string(),
                    "e".to_string(),
                ]),
            })
        );
        // Truncated non-prefixed `SSSSS` body must fail rather than returning partial fields.
        let mut wh_trunc = vec![0x22u8];
        for ch in "bbs_home\0".encode_utf16() {
            wh_trunc.extend_from_slice(&ch.to_le_bytes());
        }
        assert!(decode_game_request(&wh_trunc).is_err());
        let mut bs = PacketWriter::new(0xc4);
        bs.write_d(1).write_d(1).write_d(5001).write_d(10);
        assert_eq!(
            decode_game_request(&bs.finish(false)).unwrap(),
            GameRequest::RequestBuySeed(BuySeedRequest {
                manor_id: 1,
                entries: vec![(5001, 10)],
            })
        );
        let mut bs_bad = PacketWriter::new(0xc4);
        bs_bad.write_d(1).write_d(2).write_d(5001);
        assert!(decode_game_request(&bs_bad.finish(false)).is_err());

        let mut bp = PacketWriter::new(0xc6);
        bp.write_d(0).write_d(12).write_d(2).write_d(100).write_d(200);
        assert_eq!(
            decode_game_request(&bp.finish(false)).unwrap(),
            GameRequest::BuyPreview(BuyPreviewRequest {
                unknown: 0,
                list_id: 12,
                item_ids: vec![100, 200],
            })
        );
        let mut bp_bad = PacketWriter::new(0xc6);
        bp_bad.write_d(0).write_d(12).write_d(MAX_PREVIEW_ITEMS as i32 + 1);
        assert!(decode_game_request(&bp_bad.finish(false)).is_err());

        let mut pv = PacketWriter::new(0xc8);
        pv.write_d(2).write_d(1).write_d(3).write_s("ok");
        assert_eq!(
            decode_game_request(&pv.finish(false)).unwrap(),
            GameRequest::RequestPetitionVote(PetitionVoteRequest {
                votes: vec![1, 3],
                comment: "ok".to_string(),
            })
        );
        let mut pv_bad = PacketWriter::new(0xc8);
        pv_bad.write_d(MAX_PETITION_VOTES as i32 + 1);
        assert!(decode_game_request(&pv_bad.finish(false)).is_err());

        // All 36 new empty C->S opcodes must decode to their exact variant.
        let empty_expected: &[(u8, GameRequest)] = &[
            (0x28, GameRequest::DismissPledge),
            (0x34, GameRequest::ShortCutUse),
            (0x3a, GameRequest::SetPartyMemberListOpen),
            (0x3b, GameRequest::SetPartyMemberListClose),
            (0x3d, GameRequest::ShowPledgeMemberListClose),
            (0x3e, GameRequest::MagicList),
            (0x40, GameRequest::ShowPledgeInfo),
            (0x47, GameRequest::RequestSiegeInfo),
            (0x49, GameRequest::SekCostume),
            (0x4e, GameRequest::ReplyStartPledgeWar),
            (0x50, GameRequest::ReplyStopPledgeWar),
            (0x51, GameRequest::SurrenderPledgeWar),
            (0x52, GameRequest::ReplySurrenderPledgeWar),
            (0x54, GameRequest::TestPledgeCrest),
            (0x56, GameRequest::TransferPledgePower),
            (0x5b, GameRequest::SysCmd2),
            (0x65, GameRequest::DestroyQuest),
            (0x69, GameRequest::SurrenderPersonally),
            (0x75, GameRequest::PrivateStoreManageCancel),
            (0x78, GameRequest::PrivateStoreListReq),
            (0x7a, GameRequest::ReviveReply),
            (0x8d, GameRequest::DropItemFromPet),
            (0x92, GameRequest::PrivateStoreBuyManageCancel),
            (0x95, GameRequest::PrivateStoreBuyListReq),
            (0x97, GameRequest::TimeCheck),
            (0x98, GameRequest::StartAllianceWar),
            (0x99, GameRequest::ReplyStartAllianceWar),
            (0x9a, GameRequest::StopAllianceWar),
            (0x9b, GameRequest::ReplyStopAllianceWar),
            (0x9c, GameRequest::SurrenderAllianceWar),
            (0xa9, GameRequest::RequestRemainTime),
            (0xb8, GameRequest::ObserverEnd),
            (0xc3, GameRequest::RequestSellProcureDeprecated),
            (0xc9, GameRequest::RequestPledgeWarInfo),
            (0xcb, GameRequest::ReplyL2FriendList),
            (0xcf, GameRequest::Reload),
        ];
        for (op, expected) in empty_expected {
            assert_eq!(
                decode_game_request(&[*op]).unwrap(),
                *expected,
                "empty C->S opcode 0x{op:02x} variant mismatch"
            );
        }

        // All remaining fixed-layout new C->S opcodes with exact variant & field checks.
        let mut say = PacketWriter::new(0x02);
        say.write_s("hi");
        assert_eq!(decode_game_request(&say.finish(false)).unwrap(), GameRequest::Say { text: "hi".to_string() });
        let mut eq = PacketWriter::new(0x10);
        eq.write_d(50).write_d(1);
        assert_eq!(decode_game_request(&eq.finish(false)).unwrap(), GameRequest::EquipItem { object_id: 50, unknown: 1 });
        let mut gi = PacketWriter::new(0x13);
        gi.write_d(60).write_d(2);
        assert_eq!(decode_game_request(&gi.finish(false)).unwrap(), GameRequest::GetItem { object_id: 60, unknown: 2 });
        let mut cmt = PacketWriter::new(0x1c);
        cmt.write_d(1);
        assert_eq!(decode_game_request(&cmt.finish(false)).unwrap(), GameRequest::ChangeMoveType { move_type: 1 });
        let mut rlh = PacketWriter::new(0x20);
        rlh.write_s("help.htm");
        assert_eq!(decode_game_request(&rlh.finish(false)).unwrap(), GameRequest::RequestLinkHtml { link: "help.htm".to_string() });
        let mut cp = PacketWriter::new(0x23);
        cp.write_s("ClanA");
        assert_eq!(decode_game_request(&cp.finish(false)).unwrap(), GameRequest::CreatePledge { name: "ClanA".to_string() });
        let mut msl = PacketWriter::new(0x2e);
        msl.write_d(101).write_d(3).write_d(0);
        assert_eq!(decode_game_request(&msl.finish(false)).unwrap(), GameRequest::MagicSkillList { skill_id: 101, skill_level: 3, unknown: 0 });
        let mut mwd = PacketWriter::new(0x41);
        mwd.write_d(1).write_d(2).write_d(3);
        assert_eq!(decode_game_request(&mwd.finish(false)).unwrap(), GameRequest::MoveWithDelta { dx: 1, dy: 2, dz: 3 });
        let mut mbl = PacketWriter::new(0x4c);
        for v in [1, 2, 3, 4, 5, 6] {
            mbl.write_d(v);
        }
        assert_eq!(
            decode_game_request(&mbl.finish(false)).unwrap(),
            GameRequest::MoveBackwardToLocation { dst_x: 1, dst_y: 2, dst_z: 3, src_x: 4, src_y: 5, src_z: 6 }
        );
        let mut tufm = PacketWriter::new(0x5a);
        tufm.write_s("Bob");
        assert_eq!(decode_game_request(&tufm.finish(false)).unwrap(), GameRequest::TargetUserFromMenu { name: "Bob".to_string() });
        let mut rc = PacketWriter::new(0x62);
        rc.write_d(2);
        assert_eq!(decode_game_request(&rc.finish(false)).unwrap(), GameRequest::RestoreCharacter { slot: 2 });
        let mut pei = PacketWriter::new(0x67);
        pei.write_s("ClanX");
        assert_eq!(decode_game_request(&pei.finish(false)).unwrap(), GameRequest::PledgeExtendedInfo { name: "ClanX".to_string() });
        let mut ride = PacketWriter::new(0x6a);
        ride.write_d(1).write_d(12526);
        assert_eq!(decode_game_request(&ride.finish(false)).unwrap(), GameRequest::RequestRide { type_id: 1, mount_id: 12526 });
        let mut lpw = PacketWriter::new(0x6f);
        lpw.write_d(1).write_d(20).write_d(40);
        assert_eq!(decode_game_request(&lpw.finish(false)).unwrap(), GameRequest::ListPartyWaiting { page: 1, min_level: 20, max_level: 40 });
        let mut jpr = PacketWriter::new(0x71);
        jpr.write_d(7).write_d(0);
        assert_eq!(decode_game_request(&jpr.finish(false)).unwrap(), GameRequest::JoinPartyRoom { room_id: 7, unknown: 0 });
        let mut tlh = PacketWriter::new(0x7b);
        tlh.write_s("tut.htm");
        assert_eq!(decode_game_request(&tlh.finish(false)).unwrap(), GameRequest::TutorialLinkHtml { link: "tut.htm".to_string() });
        let mut tpc = PacketWriter::new(0x7c);
        tpc.write_s("menu_select");
        assert_eq!(decode_game_request(&tpc.finish(false)).unwrap(), GameRequest::TutorialPassCmdToServer { command: "menu_select".to_string() });
        let mut tqm = PacketWriter::new(0x7d);
        tqm.write_d(5);
        assert_eq!(decode_game_request(&tqm.finish(false)).unwrap(), GameRequest::TutorialQuestionMarkPressed { number: 5 });
        let mut tce = PacketWriter::new(0x7e);
        tce.write_d(8);
        assert_eq!(decode_game_request(&tce.finish(false)).unwrap(), GameRequest::TutorialClientEvent { event_id: 8 });
        let mut pgi = PacketWriter::new(0x8f);
        pgi.write_d(900);
        assert_eq!(decode_game_request(&pgi.finish(false)).unwrap(), GameRequest::PetGetItem { object_id: 900 });
        let mut csi = PacketWriter::new(0xa1);
        csi.write_d(1);
        assert_eq!(decode_game_request(&csi.finish(false)).unwrap(), GameRequest::RequestCastleSiegeInfo { castle_id: 1 });
        let mut csa = PacketWriter::new(0xa2);
        csa.write_d(2);
        assert_eq!(decode_game_request(&csa.finish(false)).unwrap(), GameRequest::RequestCastleSiegeAttackerList { castle_id: 2 });
        let mut csd = PacketWriter::new(0xa3);
        csd.write_d(3);
        assert_eq!(decode_game_request(&csd.finish(false)).unwrap(), GameRequest::RequestCastleSiegeDefenderList { castle_id: 3 });
        let mut jcs = PacketWriter::new(0xa4);
        jcs.write_d(1).write_d(1).write_d(0);
        assert_eq!(decode_game_request(&jcs.finish(false)).unwrap(), GameRequest::RequestJoinCastleSiege { castle_id: 1, is_attacker: 1, is_joining: 0 });
        let mut csw = PacketWriter::new(0xa5);
        csw.write_d(1).write_d(55).write_d(1);
        assert_eq!(decode_game_request(&csw.finish(false)).unwrap(), GameRequest::RequestConfirmCastleSiegeWaitingList { castle_id: 1, clan_id: 55, ok: 1 });
        let mut sst = PacketWriter::new(0xa6);
        sst.write_d(1).write_d(12345);
        assert_eq!(decode_game_request(&sst.finish(false)).unwrap(), GameRequest::RequestSetCastleSiegeTime { castle_id: 1, time_sec: 12345 });
        let mut np = PacketWriter::new(0xa8);
        np.write_d(11).write_d(22).write_d(33);
        assert_eq!(decode_game_request(&np.finish(false)).unwrap(), GameRequest::RequestNetPing { ping_id: 11, unk1: 22, unk2: 33 });
        let mut sq = PacketWriter::new(0xab);
        sq.write_d(44);
        assert_eq!(decode_game_request(&sq.finish(false)).unwrap(), GameRequest::SnoopQuit { snoop_id: 44 });
        let mut rbd = PacketWriter::new(0xad);
        rbd.write_d(77);
        assert_eq!(decode_game_request(&rbd.finish(false)).unwrap(), GameRequest::RequestRecipeBookItemDelete { recipe_id: 77 });
        assert!(decode_game_request(&[0x4c, 1, 2, 3, 4]).is_err());

        // Sample fixed-layout new C->S opcodes + truncation check.
        let mut mpr = PacketWriter::new(0x70);
        mpr.write_d(1).write_d(9).write_d(20).write_d(40).write_d(0).write_s("Party");
        let mpr_raw = mpr.finish(false);
        assert_eq!(
            decode_game_request(&mpr_raw).unwrap(),
            GameRequest::ManagePartyRoom {
                room_id: 1,
                max_members: 9,
                min_level: 20,
                max_level: 40,
                loot_distribution: 0,
                title: "Party".to_string(),
            }
        );
        assert!(decode_game_request(&mpr_raw[..10]).is_err());

        let mut gmc = PacketWriter::new(0x6e);
        gmc.write_s("PlayerOne").write_d(1).write_d(2);
        assert_eq!(
            decode_game_request(&gmc.finish(false)).unwrap(),
            GameRequest::RequestGmCommand {
                target: "PlayerOne".to_string(),
                command: 1,
                unknown: 2,
            }
        );
        let mut gg = PacketWriter::new(0xca);
        gg.write_d(1).write_d(2).write_d(3).write_d(4);
        assert_eq!(
            decode_game_request(&gg.finish(false)).unwrap(),
            GameRequest::ReplyGameGuardInfo { d0: 1, d1: 2, d2: 3, d3: 4 }
        );
        let mut fs = PacketWriter::new(0xcc);
        fs.write_s("hi").write_s("Bob");
        assert_eq!(
            decode_game_request(&fs.finish(false)).unwrap(),
            GameRequest::L2FriendSay {
                message: "hi".to_string(),
                target: "Bob".to_string(),
            }
        );
        let mut msn = PacketWriter::new(0xce);
        msn.write_s("t").write_s("u").write_d(3);
        assert_eq!(
            decode_game_request(&msn.finish(false)).unwrap(),
            GameRequest::MsnChatLog {
                text: "t".to_string(),
                target: "u".to_string(),
                kind: 3,
            }
        );

        // All 15 newly added 0xd0 extended C->S sub-opcodes (0x01..0x03, 0x08..0x13) with exact assertions.
        let mk_ex = |sub: u16, fill: fn(&mut PacketWriter)| {
            let mut w = PacketWriter::new(0xd0);
            w.write_h(sub as i16);
            fill(&mut w);
            w.finish(false)
        };
        let ex_cases: Vec<(u16, Vec<u8>, GameRequest)> = vec![
            (0x0001, mk_ex(0x0001, |w| { w.write_d(42); }), GameRequest::ExOustFromPartyRoom { member_id: 42 }),
            (0x0002, mk_ex(0x0002, |_| {}), GameRequest::ExDismissPartyRoom),
            (0x0003, mk_ex(0x0003, |w| { w.write_d(7); }), GameRequest::ExWithdrawPartyRoom { room_id: 7 }),
            (0x0008, mk_ex(0x0008, |_| {}), GameRequest::ExRequestManorList),
            (
                0x0009,
                mk_ex(0x0009, |w| { w.write_d(1).write_d(10).write_d(20).write_d(1).write_d(3); }),
                GameRequest::ExProcureCropList { entries: vec![ManorCropSaleEntry { object_id: 10, item_id: 20, manor_id: 1, count: 3 }] },
            ),
            (
                0x000a,
                mk_ex(0x000a, |w| { w.write_d(1).write_d(1).write_d(500).write_d(10).write_d(100); }),
                GameRequest::ExSetSeed { manor_id: 1, entries: vec![ManorSetSeedEntry { seed_id: 500, sales: 10, price: 100 }] },
            ),
            (
                0x000b,
                mk_ex(0x000b, |w| { w.write_d(1).write_d(1).write_d(600).write_d(5).write_d(200).write_c(1); }),
                GameRequest::ExSetCrop { manor_id: 1, entries: vec![ManorSetCropEntry { crop_id: 600, sales: 5, price: 200, crop_type: 1 }] },
            ),
            (0x000c, mk_ex(0x000c, |w| { w.write_s("Hero!"); }), GameRequest::ExWriteHeroWords { words: "Hero!".to_string() }),
            (0x000d, mk_ex(0x000d, |w| { w.write_s("Lead"); }), GameRequest::ExAskJoinMpcc { name: "Lead".to_string() }),
            (0x000e, mk_ex(0x000e, |w| { w.write_d(1); }), GameRequest::ExAcceptJoinMpcc { answer: 1 }),
            (0x000f, mk_ex(0x000f, |w| { w.write_s("Mem"); }), GameRequest::ExOustFromMpcc { name: "Mem".to_string() }),
            (0x0010, mk_ex(0x0010, |w| { w.write_d(99); }), GameRequest::ExRequestPledgeEmblem { crest_id: 99 }),
            (
                0x0011,
                mk_ex(0x0011, |w| { w.write_d(4).write_b(&[1, 2, 3, 4]); }),
                GameRequest::ExSetPledgeEmblem(SetPledgeEmblemOutcome::Valid(vec![1, 2, 3, 4])),
            ),
            (0x0012, mk_ex(0x0012, |_| {}), GameRequest::ExOlympiadObserverEnd),
            (0x0013, mk_ex(0x0013, |_| {}), GameRequest::ExOlympiadMatchList),
        ];
        for (sub, pkt, expected) in ex_cases {
            assert_eq!(
                decode_game_request(&pkt).unwrap(),
                expected,
                "0xd0:0x{sub:04x} decoded mismatch"
            );
        }
        // Negative controls for variable-length 0xd0 handlers (raw unpadded frames).
        assert!(decode_game_request(&[0xd0, 0x11, 0x00, 4, 0, 0, 0, 1, 2]).is_err());
        let mut big_emb = Vec::with_capacity(7);
        big_emb.extend_from_slice(&[0xd0, 0x11, 0x00]);
        big_emb.extend_from_slice(&(MAX_SET_PLEDGE_EMBLEM_BYTES as i32 + 1).to_le_bytes());
        assert_eq!(
            decode_game_request(&big_emb).unwrap(),
            GameRequest::ExSetPledgeEmblem(SetPledgeEmblemOutcome::TooLarge {
                size: MAX_SET_PLEDGE_EMBLEM_BYTES + 1,
            })
        );
        assert!(decode_game_request(&[0xd0, 0x09, 0x00, 2, 0, 0, 0, 1, 0, 0, 0]).is_err());
        assert!(decode_game_request(&[0xd0, 0x0a, 0x00, 1, 0, 0, 0, 1, 0, 0, 0, 5, 0, 0, 0]).is_err());
        assert!(
            decode_game_request(&[
                0xd0, 0x0b, 0x00, 1, 0, 0, 0, 1, 0, 0, 0, 6, 0, 0, 0, 5, 0, 0, 0, 2, 0, 0, 0
            ])
            .is_err()
        );
    }

    #[test]
    fn decode_write_html_prefixes_fields_bounds_and_truncation() {
        let raw_packet = |target: &str, tail: &[u8]| -> Vec<u8> {
            let mut buf = vec![0x22u8];
            for cu in target.encode_utf16() {
                buf.extend_from_slice(&cu.to_le_bytes());
            }
            buf.extend_from_slice(&[0u8, 0u8]);
            buf.extend_from_slice(tail);
            buf
        };
        let fields_packet = |target: &str, fields: [&str; 5], extra: &[u8]| -> Vec<u8> {
            let mut buf = vec![0x22u8];
            for cu in target.encode_utf16() {
                buf.extend_from_slice(&cu.to_le_bytes());
            }
            buf.extend_from_slice(&[0u8, 0u8]);
            for field in fields {
                for cu in field.encode_utf16() {
                    buf.extend_from_slice(&cu.to_le_bytes());
                }
                buf.extend_from_slice(&[0u8, 0u8]);
            }
            buf.extend_from_slice(extra);
            buf
        };

        // 1. Raw-tail prefixes: exact and extended forms, arbitrary odd/non-UTF-16 tail bytes, and empty tail.
        let binary_tail = [0xff, 0x00, 0xab, 0xcd, 0x80];
        for target in [
            "_mail",
            "_mailx",
            "_mailsearch_0_",
            "_friend",
            "_friendblockadd_",
            "_announce",
            "_announcepledgewrite_1_0_",
        ] {
            let pkt = raw_packet(target, &binary_tail);
            let decoded = decode_game_request(&pkt).expect("raw-tail WriteHtml must decode");
            assert_eq!(decoded.perf_label(), "WriteHtml");
            assert_eq!(
                decoded,
                GameRequest::WriteHtml(WriteHtmlRequest {
                    target: target.to_string(),
                    payload: WriteHtmlPayload::RawTail(binary_tail.to_vec()),
                })
            );

            let empty_pkt = raw_packet(target, &[]);
            assert_eq!(
                decode_write_html(&empty_pkt).unwrap(),
                WriteHtmlRequest {
                    target: target.to_string(),
                    payload: WriteHtmlPayload::RawTail(Vec::new()),
                }
            );
        }

        // Long prefixed target (> 99 UTF-16 code units) still matches prefix, clamps target to 99,
        // and forwards the exact tail immediately after the full wire NUL terminator.
        let long_mail_target = format!("_mail{}", "z".repeat(120));
        let long_mail_pkt = raw_packet(&long_mail_target, &binary_tail);
        assert_eq!(
            decode_write_html(&long_mail_pkt).unwrap(),
            WriteHtmlRequest {
                target: format!("_mail{}", "z".repeat(94)),
                payload: WriteHtmlPayload::RawTail(binary_tail.to_vec()),
            }
        );

        // 2. Non-matching prefixes, shortened prefixes, and case mismatches take the `SSSSS` branch.
        for target in [
            "bbs_home", "1", "6", "7", "_mai", "_frien", "_announc", "_Mail", "_MAIL", "_Friend",
            "_Announce",
        ] {
            let pkt = fields_packet(target, ["12", "0", "Title's_1", "Body'_text", "kw"], &[0, 0]);
            assert_eq!(
                decode_write_html(&pkt).unwrap(),
                WriteHtmlRequest {
                    target: target.to_string(),
                    payload: WriteHtmlPayload::Fields([
                        "12".to_string(),
                        "0".to_string(),
                        "Title's_1".to_string(),
                        "Body'_text".to_string(),
                        "kw".to_string(),
                    ]),
                }
            );
        }

        // Empty strings for all 5 fields succeed.
        let empty_fields_pkt = fields_packet("1", ["", "", "", "", ""], &[]);
        assert_eq!(
            decode_write_html(&empty_fields_pkt).unwrap(),
            WriteHtmlRequest {
                target: "1".to_string(),
                payload: WriteHtmlPayload::Fields([
                    String::new(),
                    String::new(),
                    String::new(),
                    String::new(),
                    String::new(),
                ]),
            }
        );

        // 3. Exact C4 UTF-16 code-unit buffer bounds: target=99, f0/f1/f4=19, f2=127, f3=3000 (clamped, not rejected).
        let exact_19 = "a".repeat(19);
        let over_19 = "b".repeat(25);
        let exact_127 = "c".repeat(127);
        let over_127 = "d".repeat(140);
        let exact_3000 = "e".repeat(3000);
        let over_3000 = "f".repeat(3001);
        let huge_8200 = "g".repeat(8200);

        let exact_pkt = fields_packet(
            "6",
            [&exact_19, &exact_19, &exact_127, &exact_3000, &exact_19],
            &[],
        );
        assert_eq!(
            decode_write_html(&exact_pkt).unwrap().payload,
            WriteHtmlPayload::Fields([
                exact_19.clone(),
                exact_19.clone(),
                exact_127.clone(),
                exact_3000.clone(),
                exact_19.clone(),
            ])
        );

        let clamped_pkt = fields_packet(
            &"t".repeat(120),
            [&over_19, &over_19, &over_127, &over_3000, &over_19],
            &[],
        );
        let clamped_req = decode_write_html(&clamped_pkt).unwrap();
        assert_eq!(clamped_req.target, "t".repeat(99));
        assert_eq!(
            clamped_req.payload,
            WriteHtmlPayload::Fields([
                "b".repeat(19),
                "b".repeat(19),
                "d".repeat(127),
                "f".repeat(3000),
                "b".repeat(19),
            ])
        );

        let huge_pkt = fields_packet("1", ["0", "0", "t", &huge_8200, ""], &[]);
        assert_eq!(
            decode_write_html(&huge_pkt).unwrap().payload,
            WriteHtmlPayload::Fields([
                "0".to_string(),
                "0".to_string(),
                "t".to_string(),
                "g".repeat(3000),
                String::new(),
            ])
        );

        // Non-BMP surrogate pair straddling unit 3000 truncates safely without panic.
        let split_surrogate = format!("{}😀", "h".repeat(2999));
        let surr_pkt = fields_packet("1", ["0", "0", "t", &split_surrogate, ""], &[]);
        match decode_write_html(&surr_pkt).unwrap().payload {
            WriteHtmlPayload::Fields(fields) => {
                assert_eq!(fields[3].encode_utf16().count(), 3000);
                assert!(fields[3].starts_with(&"h".repeat(2999)));
                assert!(fields[3].ends_with('\u{FFFD}'));
            }
            other => panic!("expected Fields payload, got {other:?}"),
        }

        // 4. Truncated frames must fail cleanly.
        assert!(decode_write_html(&[]).is_err());
        assert!(decode_write_html(&[0x22]).is_err());
        for unterminated in ["_mail", "_friend", "_announce", "bbs_home"] {
            let mut buf = vec![0x22u8];
            for cu in unterminated.encode_utf16() {
                buf.extend_from_slice(&cu.to_le_bytes());
            }
            assert!(
                decode_write_html(&buf).is_err(),
                "unterminated {unterminated} must fail"
            );
        }
        // 0..=4 complete strings after non-prefixed target must all fail.
        for count in 0..=4 {
            let mut buf = vec![0x22u8];
            for cu in "bbs\0".encode_utf16() {
                buf.extend_from_slice(&cu.to_le_bytes());
            }
            for _ in 0..count {
                buf.extend_from_slice(&[b'x', 0x00, 0x00, 0x00]);
            }
            assert!(
                decode_write_html(&buf).is_err(),
                "only {count} strings must fail"
            );
        }
        // 5th string missing terminator must fail.
        let mut partial_fifth = vec![0x22u8];
        for cu in "bbs\0".encode_utf16() {
            partial_fifth.extend_from_slice(&cu.to_le_bytes());
        }
        for _ in 0..4 {
            partial_fifth.extend_from_slice(&[b'x', 0x00, 0x00, 0x00]);
        }
        partial_fifth.extend_from_slice(&[b'y', 0x00]);
        assert!(decode_write_html(&partial_fifth).is_err());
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
                match decode_game_request(&[0xf0]) {
                    Err(RequestDecodeError::UnknownOpcode(got)) => assert_eq!(got, 0xf0),
                    _ => panic!("0xf0 must be UnknownOpcode"),
                }
                kani::cover!(true, "unassigned opcode 0xf0 rejected");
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

    impl<'a> PacketReader<'a> {
        fn stub_unterminated_read_s(&mut self) -> Result<String, WireError> {
            assert_eq!(self.offset(), 3);
            assert!(self.remaining() <= 8);
            Err(WireError::UnterminatedString {
                offset: self.offset(),
            })
        }
    }

    // Fixed-size equivalents valid for `buf.len() == 11` so CBMC avoids symbolic `RawVec`
    // allocations in unrelated `0xd0` arms inside `decode_ext_opcode_contract`.
    fn stub_manor_procure_small(
        r: &mut PacketReader<'_>,
    ) -> Result<Vec<ManorCropSaleEntry>, RequestDecodeError> {
        let count_raw = r.read_d()?;
        if count_raw < 0 || (count_raw as usize) > MAX_MANOR_ROWS {
            return Err(RequestDecodeError::InvalidCount(count_raw));
        }
        let count = count_raw as usize;
        if count == 0 {
            return Ok(Vec::new());
        }
        let needed = count
            .checked_mul(16)
            .ok_or(RequestDecodeError::InvalidCount(count_raw))?;
        if r.remaining() < needed {
            return Err(RequestDecodeError::InvalidLength {
                expected: r.offset().saturating_add(needed),
                actual: r.offset().saturating_add(r.remaining()),
            });
        }
        unreachable!("stub_manor_procure_small requires r.remaining() < 16");
    }

    fn stub_manor_set_seed_small(
        r: &mut PacketReader<'_>,
    ) -> Result<(i32, Vec<ManorSetSeedEntry>), RequestDecodeError> {
        let manor_id = r.read_d()?;
        let count_raw = r.read_d()?;
        if count_raw < 0 || (count_raw as usize) > MAX_MANOR_ROWS {
            return Err(RequestDecodeError::InvalidCount(count_raw));
        }
        let count = count_raw as usize;
        if count == 0 {
            return Ok((manor_id, Vec::new()));
        }
        let needed = count
            .checked_mul(12)
            .ok_or(RequestDecodeError::InvalidCount(count_raw))?;
        if r.remaining() < needed {
            return Err(RequestDecodeError::InvalidLength {
                expected: r.offset().saturating_add(needed),
                actual: r.offset().saturating_add(r.remaining()),
            });
        }
        unreachable!("stub_manor_set_seed_small requires r.remaining() < 12");
    }

    fn stub_manor_set_crop_small(
        r: &mut PacketReader<'_>,
    ) -> Result<(i32, Vec<ManorSetCropEntry>), RequestDecodeError> {
        let manor_id = r.read_d()?;
        let count_raw = r.read_d()?;
        if count_raw < 0 || (count_raw as usize) > MAX_MANOR_ROWS {
            return Err(RequestDecodeError::InvalidCount(count_raw));
        }
        let count = count_raw as usize;
        if count == 0 {
            return Ok((manor_id, Vec::new()));
        }
        let needed = count
            .checked_mul(13)
            .ok_or(RequestDecodeError::InvalidCount(count_raw))?;
        if r.remaining() < needed {
            return Err(RequestDecodeError::InvalidLength {
                expected: r.offset().saturating_add(needed),
                actual: r.offset().saturating_add(r.remaining()),
            });
        }
        unreachable!("stub_manor_set_crop_small requires r.remaining() < 13");
    }

    fn stub_set_pledge_emblem_small(
        r: &mut PacketReader<'_>,
        max_bytes: usize,
    ) -> Result<SetPledgeEmblemOutcome, RequestDecodeError> {
        let size_raw = r.read_d()?;
        if size_raw <= 0 {
            return Ok(SetPledgeEmblemOutcome::Empty);
        }
        let size = size_raw as usize;
        if size > max_bytes {
            return Ok(SetPledgeEmblemOutcome::TooLarge { size });
        }
        let bytes = r.read_b(size)?;
        let out = match size {
            1 => vec![bytes[0]],
            2 => vec![bytes[0], bytes[1]],
            3 => vec![bytes[0], bytes[1], bytes[2]],
            4 => vec![bytes[0], bytes[1], bytes[2], bytes[3]],
            _ => unreachable!("stub_set_pledge_emblem_small requires r.remaining() <= 4"),
        };
        Ok(SetPledgeEmblemOutcome::Valid(out))
    }

    #[kani::proof]
    #[kani::unwind(4)]
    fn decode_ext_opcode_truncated_header() {
        let b1: u8 = kani::any();
        let buf = [0xd0u8, b1];
        assert!(matches!(
            decode_game_request(&buf),
            Err(RequestDecodeError::Wire(_))
        ));
        kani::cover!(true, "ext header truncated");
    }

    #[kani::proof]
    #[kani::unwind(4)]
    #[kani::stub(PacketReader::read_s, PacketReader::stub_unterminated_read_s)]
    #[kani::stub(decode_manor_procure_crop_list, stub_manor_procure_small)]
    #[kani::stub(decode_manor_set_seed, stub_manor_set_seed_small)]
    #[kani::stub(decode_manor_set_crop, stub_manor_set_crop_small)]
    #[kani::stub(decode_set_pledge_emblem, stub_set_pledge_emblem_small)]
    fn decode_ext_opcode_sub_only() {
        let b1: u8 = kani::any();
        let b2: u8 = kani::any();
        let buf = [0xd0u8, b1, b2];
        let sub = i16::from_le_bytes([b1, b2]);
        let res = decode_game_request(&buf);
        match sub {
            2 => {
                assert!(matches!(res, Ok(GameRequest::ExDismissPartyRoom)));
                kani::cover!(true, "ext sub=2 empty decoded");
            }
            8 => {
                assert!(matches!(res, Ok(GameRequest::ExRequestManorList)));
                kani::cover!(true, "ext sub=8 empty decoded");
            }
            18 => {
                assert!(matches!(res, Ok(GameRequest::ExOlympiadObserverEnd)));
                kani::cover!(true, "ext sub=18 empty decoded");
            }
            19 => {
                assert!(matches!(res, Ok(GameRequest::ExOlympiadMatchList)));
                kani::cover!(true, "ext sub=19 empty decoded");
            }
            1 | 3..=7 | 9..=17 => {
                assert!(matches!(res, Err(RequestDecodeError::Wire(_))));
                kani::cover!(true, "ext sub payload truncated");
            }
            _ => match res {
                Ok(GameRequest::ExtendedOther { sub_opcode }) => {
                    assert_eq!(sub_opcode, sub);
                }
                _ => panic!("ext sub outside 1..=19 must decode ExtendedOther"),
            },
        }
    }

    #[kani::proof]
    #[kani::unwind(6)]
    #[kani::stub(PacketReader::read_s, PacketReader::stub_unterminated_read_s)]
    #[kani::stub(decode_manor_procure_crop_list, stub_manor_procure_small)]
    #[kani::stub(decode_manor_set_seed, stub_manor_set_seed_small)]
    #[kani::stub(decode_manor_set_crop, stub_manor_set_crop_small)]
    #[kani::stub(decode_set_pledge_emblem, stub_set_pledge_emblem_small)]
    fn decode_ext_opcode_contract() {
        let mut buf: [u8; 11] = [0xd0; 11];
        let tail: [u8; 10] = kani::any();
        buf[1..].copy_from_slice(&tail);
        let sub = i16::from_le_bytes([buf[1], buf[2]]);

        if matches!(sub, 4 | 12 | 13 | 15) {
            // Exclude terminated symbolic buffers so `stub_unterminated_read_s` matches `read_s`.
            let has_nul = (buf[3] == 0 && buf[4] == 0)
                || (buf[5] == 0 && buf[6] == 0)
                || (buf[7] == 0 && buf[8] == 0)
                || (buf[9] == 0 && buf[10] == 0);
            kani::assume(!has_nul);
        }
        // Fixed length `11` avoids symbolic slice-length fan-out across `PacketReader::take`.
        let res = decode_game_request(&buf);
        let exp_a = i32::from_le_bytes([buf[3], buf[4], buf[5], buf[6]]);
        let exp_b = i32::from_le_bytes([buf[7], buf[8], buf[9], buf[10]]);
        match sub {
            1 => {
                assert!(matches!(res, Ok(GameRequest::ExOustFromPartyRoom { member_id }) if member_id == exp_a));
            }
            2 => {
                assert!(matches!(res, Ok(GameRequest::ExDismissPartyRoom)));
            }
            3 => {
                assert!(matches!(res, Ok(GameRequest::ExWithdrawPartyRoom { room_id }) if room_id == exp_a));
            }
            4 | 12 | 13 | 15 => {
                assert!(matches!(
                    res,
                    Err(RequestDecodeError::Wire(WireError::UnterminatedString { offset: 3 }))
                ));
                kani::cover!(true, "ext string sub unterminated");
            }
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
                    Ok(GameRequest::RequestExEnchantSkillInfo { skill_id, skill_level }) => {
                        assert_eq!(skill_id, exp_a);
                        assert_eq!(skill_level, exp_b);
                    }
                    _ => panic!("ext sub=6 must decode RequestExEnchantSkillInfo"),
                }
            }
            7 => {
                match res {
                    Ok(GameRequest::RequestExEnchantSkill { skill_id, skill_level }) => {
                        assert_eq!(skill_id, exp_a);
                        assert_eq!(skill_level, exp_b);
                    }
                    _ => panic!("ext sub=7 must decode RequestExEnchantSkill"),
                }
            }
            8 => {
                assert!(matches!(res, Ok(GameRequest::ExRequestManorList)));
            }
            9 => {
                if exp_a < 0 || (exp_a as usize) > MAX_MANOR_ROWS {
                    assert!(matches!(res, Err(RequestDecodeError::InvalidCount(_))));
                } else if exp_a == 0 {
                    assert!(matches!(res, Ok(GameRequest::ExProcureCropList { entries }) if entries.is_empty()));
                } else {
                    assert!(matches!(res, Err(RequestDecodeError::InvalidLength { .. })));
                }
            }
            10 => {
                if exp_b < 0 || (exp_b as usize) > MAX_MANOR_ROWS {
                    assert!(matches!(res, Err(RequestDecodeError::InvalidCount(_))));
                } else if exp_b == 0 {
                    assert!(matches!(res, Ok(GameRequest::ExSetSeed { manor_id, entries }) if manor_id == exp_a && entries.is_empty()));
                } else {
                    assert!(matches!(res, Err(RequestDecodeError::InvalidLength { .. })));
                }
            }
            11 => {
                if exp_b < 0 || (exp_b as usize) > MAX_MANOR_ROWS {
                    assert!(matches!(res, Err(RequestDecodeError::InvalidCount(_))));
                } else if exp_b == 0 {
                    assert!(matches!(res, Ok(GameRequest::ExSetCrop { manor_id, entries }) if manor_id == exp_a && entries.is_empty()));
                } else {
                    assert!(matches!(res, Err(RequestDecodeError::InvalidLength { .. })));
                }
            }
            17 => {
                if exp_a <= 0 {
                    assert!(matches!(res, Ok(GameRequest::ExSetPledgeEmblem(SetPledgeEmblemOutcome::Empty))));
                } else if (exp_a as usize) > MAX_SET_PLEDGE_EMBLEM_BYTES {
                    assert!(matches!(
                        res,
                        Ok(GameRequest::ExSetPledgeEmblem(SetPledgeEmblemOutcome::TooLarge {
                            size,
                        })) if size == exp_a as usize
                    ));
                } else if exp_a <= 4 {
                    assert!(matches!(
                        res,
                        Ok(GameRequest::ExSetPledgeEmblem(SetPledgeEmblemOutcome::Valid(ref bytes)))
                            if bytes.as_slice() == &buf[7..7 + exp_a as usize]
                    ));
                } else {
                    assert!(matches!(res, Err(RequestDecodeError::Wire(_))));
                }
            }
            14 => {
                assert!(matches!(res, Ok(GameRequest::ExAcceptJoinMpcc { answer }) if answer == exp_a));
            }
            16 => {
                assert!(matches!(res, Ok(GameRequest::ExRequestPledgeEmblem { crest_id }) if crest_id == exp_a));
            }
            18 => {
                assert!(matches!(res, Ok(GameRequest::ExOlympiadObserverEnd)));
            }
            19 => {
                assert!(matches!(res, Ok(GameRequest::ExOlympiadMatchList)));
            }
            _ => match res {
                Ok(GameRequest::ExtendedOther { sub_opcode }) => {
                    assert_eq!(sub_opcode, sub);
                }
                _ => panic!("ext sub outside 1..=19 must decode ExtendedOther"),
            },
        }
    }

    #[kani::proof]
    #[kani::unwind(4)]
    fn decode_manor_procure_crop_list_contract() {
        let choice: u8 = kani::any();
        match choice % 5 {
            0 => {
                let count_raw: i32 = kani::any();
                kani::assume(count_raw < 0);
                let buf = count_raw.to_le_bytes();
                let mut r = PacketReader::new_from_offset(&buf, 0);
                assert!(matches!(
                    decode_manor_procure_crop_list(&mut r),
                    Err(RequestDecodeError::InvalidCount(c)) if c == count_raw
                ));
            }
            1 => {
                let count_raw: i32 = kani::any();
                kani::assume(count_raw > MAX_MANOR_ROWS as i32);
                let buf = count_raw.to_le_bytes();
                let mut r = PacketReader::new_from_offset(&buf, 0);
                assert!(matches!(
                    decode_manor_procure_crop_list(&mut r),
                    Err(RequestDecodeError::InvalidCount(c)) if c == count_raw
                ));
            }
            2 => {
                let buf = 0i32.to_le_bytes();
                let mut r = PacketReader::new_from_offset(&buf, 0);
                assert!(matches!(
                    decode_manor_procure_crop_list(&mut r),
                    Ok(entries) if entries.is_empty()
                ));
            }
            3 => {
                let mut buf = [0u8; 20];
                buf[0..4].copy_from_slice(&1i32.to_le_bytes());
                let tail: [u8; 16] = kani::any();
                buf[4..20].copy_from_slice(&tail);
                let mut r = PacketReader::new_from_offset(&buf, 0);
                let entries = decode_manor_procure_crop_list(&mut r).expect("1 valid row");
                assert_eq!(entries.len(), 1);
                assert_eq!(entries[0].object_id, i32::from_le_bytes([tail[0], tail[1], tail[2], tail[3]]));
                assert_eq!(entries[0].item_id, i32::from_le_bytes([tail[4], tail[5], tail[6], tail[7]]));
                assert_eq!(entries[0].manor_id, i32::from_le_bytes([tail[8], tail[9], tail[10], tail[11]]));
                assert_eq!(entries[0].count, i32::from_le_bytes([tail[12], tail[13], tail[14], tail[15]]));
                assert_eq!(r.remaining(), 0);
                kani::cover!(true, "procure 1 valid row");
            }
            _ => {
                let mut buf = [0u8; 19];
                buf[0..4].copy_from_slice(&1i32.to_le_bytes());
                let mut r = PacketReader::new_from_offset(&buf, 0);
                assert!(matches!(
                    decode_manor_procure_crop_list(&mut r),
                    Err(RequestDecodeError::InvalidLength { expected: 20, actual: 19 })
                ));
            }
        }
    }

    #[kani::proof]
    #[kani::unwind(4)]
    fn decode_manor_set_seed_contract() {
        let choice: u8 = kani::any();
        let manor_id: i32 = kani::any();
        match choice % 5 {
            0 => {
                let count_raw: i32 = kani::any();
                kani::assume(count_raw < 0);
                let mut buf = [0u8; 8];
                buf[0..4].copy_from_slice(&manor_id.to_le_bytes());
                buf[4..8].copy_from_slice(&count_raw.to_le_bytes());
                let mut r = PacketReader::new_from_offset(&buf, 0);
                assert!(matches!(
                    decode_manor_set_seed(&mut r),
                    Err(RequestDecodeError::InvalidCount(c)) if c == count_raw
                ));
            }
            1 => {
                let count_raw: i32 = kani::any();
                kani::assume(count_raw > MAX_MANOR_ROWS as i32);
                let mut buf = [0u8; 8];
                buf[0..4].copy_from_slice(&manor_id.to_le_bytes());
                buf[4..8].copy_from_slice(&count_raw.to_le_bytes());
                let mut r = PacketReader::new_from_offset(&buf, 0);
                assert!(matches!(
                    decode_manor_set_seed(&mut r),
                    Err(RequestDecodeError::InvalidCount(c)) if c == count_raw
                ));
            }
            2 => {
                let mut buf = [0u8; 8];
                buf[0..4].copy_from_slice(&manor_id.to_le_bytes());
                let mut r = PacketReader::new_from_offset(&buf, 0);
                assert!(matches!(
                    decode_manor_set_seed(&mut r),
                    Ok((m, entries)) if m == manor_id && entries.is_empty()
                ));
            }
            3 => {
                let mut buf = [0u8; 20];
                buf[0..4].copy_from_slice(&manor_id.to_le_bytes());
                buf[4..8].copy_from_slice(&1i32.to_le_bytes());
                let tail: [u8; 12] = kani::any();
                buf[8..20].copy_from_slice(&tail);
                let mut r = PacketReader::new_from_offset(&buf, 0);
                let (m, entries) = decode_manor_set_seed(&mut r).expect("1 valid seed row");
                assert_eq!(m, manor_id);
                assert_eq!(entries.len(), 1);
                assert_eq!(entries[0].seed_id, i32::from_le_bytes([tail[0], tail[1], tail[2], tail[3]]));
                assert_eq!(entries[0].sales, i32::from_le_bytes([tail[4], tail[5], tail[6], tail[7]]));
                assert_eq!(entries[0].price, i32::from_le_bytes([tail[8], tail[9], tail[10], tail[11]]));
                assert_eq!(r.remaining(), 0);
                kani::cover!(true, "set_seed 1 valid row");
            }
            _ => {
                let mut buf = [0u8; 19];
                buf[0..4].copy_from_slice(&manor_id.to_le_bytes());
                buf[4..8].copy_from_slice(&1i32.to_le_bytes());
                let mut r = PacketReader::new_from_offset(&buf, 0);
                assert!(matches!(
                    decode_manor_set_seed(&mut r),
                    Err(RequestDecodeError::InvalidLength { expected: 20, actual: 19 })
                ));
            }
        }
    }

    #[kani::proof]
    #[kani::unwind(4)]
    fn decode_manor_set_crop_contract() {
        let choice: u8 = kani::any();
        let manor_id: i32 = kani::any();
        match choice % 5 {
            0 => {
                let count_raw: i32 = kani::any();
                kani::assume(count_raw < 0);
                let mut buf = [0u8; 8];
                buf[0..4].copy_from_slice(&manor_id.to_le_bytes());
                buf[4..8].copy_from_slice(&count_raw.to_le_bytes());
                let mut r = PacketReader::new_from_offset(&buf, 0);
                assert!(matches!(
                    decode_manor_set_crop(&mut r),
                    Err(RequestDecodeError::InvalidCount(c)) if c == count_raw
                ));
            }
            1 => {
                let count_raw: i32 = kani::any();
                kani::assume(count_raw > MAX_MANOR_ROWS as i32);
                let mut buf = [0u8; 8];
                buf[0..4].copy_from_slice(&manor_id.to_le_bytes());
                buf[4..8].copy_from_slice(&count_raw.to_le_bytes());
                let mut r = PacketReader::new_from_offset(&buf, 0);
                assert!(matches!(
                    decode_manor_set_crop(&mut r),
                    Err(RequestDecodeError::InvalidCount(c)) if c == count_raw
                ));
            }
            2 => {
                let mut buf = [0u8; 8];
                buf[0..4].copy_from_slice(&manor_id.to_le_bytes());
                let mut r = PacketReader::new_from_offset(&buf, 0);
                assert!(matches!(
                    decode_manor_set_crop(&mut r),
                    Ok((m, entries)) if m == manor_id && entries.is_empty()
                ));
            }
            3 => {
                let mut buf = [0u8; 21];
                buf[0..4].copy_from_slice(&manor_id.to_le_bytes());
                buf[4..8].copy_from_slice(&1i32.to_le_bytes());
                let tail: [u8; 13] = kani::any();
                buf[8..21].copy_from_slice(&tail);
                let mut r = PacketReader::new_from_offset(&buf, 0);
                let (m, entries) = decode_manor_set_crop(&mut r).expect("1 valid crop row");
                assert_eq!(m, manor_id);
                assert_eq!(entries.len(), 1);
                assert_eq!(entries[0].crop_id, i32::from_le_bytes([tail[0], tail[1], tail[2], tail[3]]));
                assert_eq!(entries[0].sales, i32::from_le_bytes([tail[4], tail[5], tail[6], tail[7]]));
                assert_eq!(entries[0].price, i32::from_le_bytes([tail[8], tail[9], tail[10], tail[11]]));
                assert_eq!(entries[0].crop_type, tail[12]);
                assert_eq!(r.remaining(), 0);
                kani::cover!(true, "set_crop 1 valid row");
            }
            _ => {
                let mut buf = [0u8; 20];
                buf[0..4].copy_from_slice(&manor_id.to_le_bytes());
                buf[4..8].copy_from_slice(&1i32.to_le_bytes());
                let mut r = PacketReader::new_from_offset(&buf, 0);
                assert!(matches!(
                    decode_manor_set_crop(&mut r),
                    Err(RequestDecodeError::InvalidLength { expected: 21, actual: 20 })
                ));
            }
        }
    }

    #[kani::proof]
    #[kani::unwind(6)]
    fn decode_set_pledge_emblem_contract() {
        let choice: u8 = kani::any();
        match choice % 6 {
            0 => {
                let size_raw: i32 = kani::any();
                kani::assume(size_raw <= 0);
                let buf = size_raw.to_le_bytes();
                let mut r = PacketReader::new_from_offset(&buf, 0);
                assert!(matches!(
                    decode_set_pledge_emblem(&mut r, MAX_SET_PLEDGE_EMBLEM_BYTES),
                    Ok(SetPledgeEmblemOutcome::Empty)
                ));
            }
            1 => {
                let size_raw: i32 = kani::any();
                kani::assume(size_raw > MAX_SET_PLEDGE_EMBLEM_BYTES as i32);
                let buf = size_raw.to_le_bytes();
                let mut r = PacketReader::new_from_offset(&buf, 0);
                assert!(matches!(
                    decode_set_pledge_emblem(&mut r, MAX_SET_PLEDGE_EMBLEM_BYTES),
                    Ok(SetPledgeEmblemOutcome::TooLarge { size }) if size == size_raw as usize
                ));
            }
            2 => {
                let buf = (MAX_SET_PLEDGE_EMBLEM_BYTES as i32).to_le_bytes();
                let mut r = PacketReader::new_from_offset(&buf, 0);
                assert!(matches!(
                    decode_set_pledge_emblem(&mut r, MAX_SET_PLEDGE_EMBLEM_BYTES),
                    Err(RequestDecodeError::Wire(WireError::UnexpectedEof {
                        offset: 4,
                        needed,
                    })) if needed == MAX_SET_PLEDGE_EMBLEM_BYTES
                ));
            }
            3 => {
                let mut buf = [0u8; 8];
                buf[0..4].copy_from_slice(&4i32.to_le_bytes());
                let payload: [u8; 4] = kani::any();
                buf[4..8].copy_from_slice(&payload);
                let mut r = PacketReader::new_from_offset(&buf, 0);
                match decode_set_pledge_emblem(&mut r, MAX_SET_PLEDGE_EMBLEM_BYTES) {
                    Ok(SetPledgeEmblemOutcome::Valid(bytes)) => {
                        assert_eq!(bytes.as_slice(), &payload);
                    }
                    _ => panic!("4-byte emblem must decode Valid"),
                }
                assert_eq!(r.remaining(), 0);
                kani::cover!(true, "set_pledge_emblem 4 valid bytes");
            }
            4 => {
                let mut buf = [0u8; 7];
                buf[0..4].copy_from_slice(&4i32.to_le_bytes());
                let mut r = PacketReader::new_from_offset(&buf, 0);
                assert!(matches!(
                    decode_set_pledge_emblem(&mut r, MAX_SET_PLEDGE_EMBLEM_BYTES),
                    Err(RequestDecodeError::Wire(WireError::UnexpectedEof {
                        offset: 4,
                        needed: 4,
                    }))
                ));
            }
            _ => {
                let buf = 5i32.to_le_bytes();
                let mut r = PacketReader::new_from_offset(&buf, 0);
                assert!(matches!(
                    decode_set_pledge_emblem(&mut r, 4),
                    Ok(SetPledgeEmblemOutcome::TooLarge { size: 5 })
                ));
            }
        }
    }

    #[kani::proof]
    #[kani::unwind(6)]
    fn decode_ext_change_party_leader_terminated() {
        let lead_buf = [0xd0u8, 0x04, 0x00, b'A', 0x00, b'b', 0x00, 0x00, 0x00];
        match decode_game_request(&lead_buf) {
            Ok(GameRequest::ChangePartyLeader { name }) => {
                assert_eq!(name.as_bytes(), b"Ab");
            }
            _ => panic!("concrete ext sub=4 must decode ChangePartyLeader"),
        }
        kani::cover!(true, "ext sub=4 decoded");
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
