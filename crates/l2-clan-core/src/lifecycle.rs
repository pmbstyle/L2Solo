//! Pure-safe C4 player clan lifecycle, privilege, title/crest, cooldown, and level-up rules (D6).
//!
//! Single source of truth for both `crates/l2-server/src/game_server/clan.rs` and
//! `l2-c4-conformance`. Zero external dependencies (`#![forbid(unsafe_code)]`).

use crate::rules::{member_limit, normalize_name, validate_clan_name};

/// `ClanRules.CP_*` privilege bits.
pub const CLAN_PRIV_JOIN: i32 = 1;
pub const CLAN_PRIV_GIVE_TITLE: i32 = 2;
pub const CLAN_PRIV_VIEW_WAREHOUSE: i32 = 4;
pub const CLAN_PRIV_MANAGE_CREST: i32 = 8;
pub const CLAN_PRIV_CH_OPEN_DOOR: i32 = 16;
pub const CLAN_PRIV_CS_OPEN_DOOR: i32 = 128;
pub const CLAN_PRIV_CS_OTHER_RIGHTS: i32 = 256;
pub const CLAN_PRIV_CS_DISMISS: i32 = 512;
pub const CLAN_PRIV_CL_CLAN_WAR: i32 = 1024;
pub const CLAN_PRIV_ALL: i32 = 2047;

/// Minimum character level to create a clan.
pub const CLAN_CREATE_MIN_LEVEL: i32 = 10;
/// Minimum clan level to assign member titles.
pub const CLAN_TITLE_MIN_LEVEL: i32 = 3;
/// Minimum clan level to upload a non-empty clan crest.
pub const CLAN_CREST_MIN_LEVEL: i32 = 3;
/// Maximum clan title length in UTF-16 code units.
pub const MAX_CLAN_TITLE_UTF16: usize = 32;
/// Maximum clan and alliance crest payload size in bytes (C4 accepts BMP or DXT1 DDS up to 3072 bytes).
pub const MAX_CLAN_CREST_BYTES: usize = 3072;
/// C4 player clan leave/oust join-and-create cooldown (5 days, pre-C5).
pub const CLAN_JOIN_COOLDOWN_MS: i64 = 5 * 86_400_000;
/// C4 clan-side invite lockout when a leader ousts a member (5 days, pre-C5).
pub const CLAN_CHAR_PENALTY_MS: i64 = 5 * 86_400_000;
/// C4 pending clan dissolution window (7 days).
pub const CLAN_DISSOLVE_PENDING_MS: i64 = 7 * 86_400_000;
/// C4 leader clan-creation cooldown after initiating dissolution (10 days).
pub const CLAN_CREATE_PENALTY_MS: i64 = 10 * 86_400_000;
/// Maximum player-path C4 clan level.
pub const CLAN_MAX_LEVEL: i32 = 5;

/// C4 `RelationChanged` clan-war declaration bit (`0x10000`).
pub const CLAN_WAR_RELATION_1SIDED: u32 = 0x10000;
/// C4 `RelationChanged` mutual clan-war bit (`0x08000`).
pub const CLAN_WAR_RELATION_MUTUAL: u32 = 0x08000;
/// Non-declaration clan-war bit (`0x04000`, must remain unset for war declarations).
pub const CLAN_WAR_RELATION_NON_DECL: u32 = 0x04000;

/// Result of clan creation eligibility and name validation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClanCreationCheck {
    pub ok: bool,
    pub code: Option<&'static str>,
    pub name: Option<String>,
    pub level: i32,
    pub privileges: i32,
    pub join_expiry: i64,
    pub create_expiry: i64,
}

/// Checks C4 clan creation requirements in canonical order.
pub fn check_clan_creation(
    level: i32,
    clan_id: i64,
    raw_name: &str,
    now: i64,
    join_expiry: i64,
    create_expiry: i64,
    name_exists: bool,
) -> ClanCreationCheck {
    let fail = |code: &'static str, name: Option<String>| ClanCreationCheck {
        ok: false,
        code: Some(code),
        name,
        level: 0,
        privileges: 0,
        join_expiry: 0,
        create_expiry: 0,
    };
    if clan_id != 0 {
        return fail("already_in_clan", None);
    }
    if level < CLAN_CREATE_MIN_LEVEL {
        return fail("level_too_low", None);
    }
    if join_expiry > now {
        return fail("join_cooldown", None);
    }
    if create_expiry > now {
        return fail("create_cooldown", None);
    }
    let name = match validate_clan_name(raw_name) {
        Ok(valid) => valid,
        Err(code) => return fail(code, Some(normalize_name(raw_name).to_string())),
    };
    if name_exists {
        return fail("name_exists", None);
    }
    ClanCreationCheck {
        ok: true,
        code: None,
        name: Some(name),
        level: 0,
        privileges: CLAN_PRIV_ALL,
        join_expiry: 0,
        create_expiry: 0,
    }
}

/// Checks ordered C4 clan invite preconditions.
#[allow(clippy::too_many_arguments)]
pub fn check_clan_invite(
    in_clan: bool,
    privileges: i32,
    target_exists: bool,
    target_self: bool,
    clan_invite_penalty: i64,
    target_clan_id: i64,
    target_join_expiry: i64,
    member_count: i64,
    clan_level: i32,
    now: i64,
) -> Result<(), &'static str> {
    if !in_clan {
        return Err("no_clan");
    }
    if (privileges & CLAN_PRIV_JOIN) != CLAN_PRIV_JOIN {
        return Err("no_privilege");
    }
    if !target_exists || target_self {
        return Err("invalid_target");
    }
    if clan_invite_penalty > now {
        return Err("clan_invite_cooldown");
    }
    if target_clan_id != 0 {
        return Err("target_has_clan");
    }
    if target_join_expiry > now {
        return Err("target_join_cooldown");
    }
    if member_count >= i64::from(member_limit(f64::from(clan_level))) {
        return Err("clan_full");
    }
    Ok(())
}

/// Post-acceptance initial member state for a newly joined clan member.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClanInviteAcceptOutcome {
    pub applied: bool,
    pub privileges: i32,
    pub join_expiry: i64,
    pub create_expiry: i64,
}

/// Checks C4 clan invite acceptance preconditions and returns initial member state.
#[allow(clippy::too_many_arguments)]
pub fn check_clan_invite_acceptance(
    answer: i32,
    invite_valid: bool,
    target_still_clanless: bool,
    inviter_still_in_clan: bool,
    inviter_privileges: i32,
    target_join_expiry: i64,
    member_count: i64,
    clan_level: i32,
    now: i64,
) -> Result<ClanInviteAcceptOutcome, &'static str> {
    if answer != 1 {
        return Err("declined");
    }
    if !invite_valid {
        return Err("missing_invite");
    }
    if !target_still_clanless {
        return Err("target_has_clan");
    }
    if !inviter_still_in_clan {
        return Err("no_clan");
    }
    if (inviter_privileges & CLAN_PRIV_JOIN) != CLAN_PRIV_JOIN {
        return Err("no_privilege");
    }
    if target_join_expiry > now {
        return Err("target_join_cooldown");
    }
    if member_count >= i64::from(member_limit(f64::from(clan_level))) {
        return Err("clan_full");
    }
    Ok(ClanInviteAcceptOutcome {
        applied: true,
        privileges: 0,
        join_expiry: 0,
        create_expiry: 0,
    })
}

/// Computed clan leave/oust join cooldown state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClanCooldownState {
    pub join_expiry: i64,
    pub remaining_ms: i64,
    pub can_join: bool,
    pub can_create: bool,
    pub remaining_text: Option<String>,
}

/// Computes the 5-day C4 join/create cooldown remaining state from `removed_at` and `now`.
pub fn clan_join_cooldown(removed_at: i64, now: i64) -> ClanCooldownState {
    let join_expiry = removed_at.saturating_add(CLAN_JOIN_COOLDOWN_MS);
    let remaining_ms = join_expiry.saturating_sub(now).max(0);
    let active = remaining_ms > 0;
    let remaining_text = if active {
        let total_minutes = remaining_ms.saturating_add(59_999) / 60_000;
        let hours = total_minutes / 60;
        let minutes = total_minutes % 60;
        Some(format!("{hours}h {minutes}m"))
    } else {
        None
    };
    ClanCooldownState {
        join_expiry,
        remaining_ms,
        can_join: !active,
        can_create: !active,
        remaining_text,
    }
}

/// Returns the clan-side invite lockout expiry (`now + 5d`) after a leader ousts a member.
#[inline]
pub fn clan_oust_penalty_expiry(now: i64) -> i64 {
    now.saturating_add(CLAN_CHAR_PENALTY_MS)
}

/// Returns `(dissolving_expiry, leader_create_expiry)` = `(now + 7d, now + 10d)` for C4 clan dissolution.
#[inline]
pub fn clan_dissolve_expiries(now: i64) -> (i64, i64) {
    (
        now.saturating_add(CLAN_DISSOLVE_PENDING_MS),
        now.saturating_add(CLAN_CREATE_PENALTY_MS),
    )
}

/// Returns the alliance-level invite lockout expiry (`now_ms + 24h`) after ousting a clan.
#[inline]
pub fn alliance_oust_penalty_expiry(now_ms: i64) -> i64 {
    now_ms.saturating_add(ALLIANCE_OUST_DISMISS_PENALTY_HOURS * 3_600_000)
}

/// Post-exit cleared member state for leave/oust.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClanExitOutcome {
    pub clan_id: i64,
    pub privileges: i32,
    pub title: &'static str,
    pub join_expiry: i64,
}

/// Checks C4 clan leave or oust eligibility; returns cleared member fields and `join_expiry`.
pub fn check_clan_exit(
    action: &str,
    in_clan: bool,
    is_leader: bool,
    actor_is_leader: bool,
    target_self: bool,
    target_exists: bool,
    now: i64,
) -> Result<ClanExitOutcome, &'static str> {
    if !in_clan {
        return Err("no_clan");
    }
    match action {
        "leave" => {
            if is_leader {
                return Err("leader_cannot_leave");
            }
            Ok(ClanExitOutcome {
                clan_id: 0,
                privileges: 0,
                title: "",
                join_expiry: now.saturating_add(CLAN_JOIN_COOLDOWN_MS),
            })
        }
        "oust" => {
            if !actor_is_leader {
                return Err("not_authorized");
            }
            if target_self || is_leader {
                return Err("leader_cannot_leave");
            }
            if !target_exists {
                return Err("not_member");
            }
            Ok(ClanExitOutcome {
                clan_id: 0,
                privileges: 0,
                title: "",
                join_expiry: now.saturating_add(CLAN_JOIN_COOLDOWN_MS),
            })
        }
        _ => Err("invalid_action"),
    }
}

/// C4 clan dissolution schedule and post-finalization contract.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClanDissolveOutcome {
    pub ok: bool,
    pub code: Option<&'static str>,
    pub dissolving_expiry: i64,
    pub member_clan_id: i64,
    pub member_privileges: i32,
    pub member_title: &'static str,
    pub member_join_expiry: i64,
    pub member_create_expiry: i64,
    pub name_reusable: bool,
}

/// Checks C4 clan dissolution eligibility (including rejecting already-pending dissolution).
pub fn check_clan_dissolve(
    in_clan: bool,
    is_leader: bool,
    hall_owned_or_bid: bool,
    already_dissolving: bool,
) -> Result<(), &'static str> {
    if !in_clan {
        return Err("no_clan");
    }
    if !is_leader {
        return Err("not_leader");
    }
    if hall_owned_or_bid {
        return Err("clan_hall_owned_or_bid");
    }
    if already_dissolving {
        return Err("already_dissolving");
    }
    Ok(())
}

/// Checks C4 clan leadership transfer preconditions in canonical order.
#[allow(clippy::too_many_arguments)]
pub fn check_clan_leader_transfer(
    in_clan: bool,
    is_leader: bool,
    dissolving: bool,
    active_siege: bool,
    target_name: &str,
    target_self: bool,
    target_in_clan: bool,
) -> Result<(), &'static str> {
    if !in_clan {
        return Err("no_clan");
    }
    if !is_leader {
        return Err("not_leader");
    }
    if dissolving {
        return Err("clan_dissolving");
    }
    if active_siege {
        return Err("active_siege");
    }
    if target_name.trim().is_empty() {
        return Err("invalid_target");
    }
    if target_self {
        return Err("self_transfer");
    }
    if !target_in_clan {
        return Err("target_not_member");
    }
    Ok(())
}

/// Checks whether a pending 7-day clan dissolution may be cancelled before expiry.
pub fn check_clan_cancel_dissolve(
    in_clan: bool,
    is_leader: bool,
    dissolving_expiry: i64,
    now_ms: i64,
) -> Result<(), &'static str> {
    if !in_clan {
        return Err("no_clan");
    }
    if !is_leader {
        return Err("not_leader");
    }
    if dissolving_expiry <= 0 {
        return Err("not_dissolving");
    }
    if dissolving_expiry <= now_ms {
        return Err("dissolve_expired");
    }
    Ok(())
}

/// Evaluates C4 clan dissolution eligibility, 7-day pending dissolve expiry,
/// 10-day leader `clanCreateExpiryTime` cooldown (preserved across finalization),
/// and post-finalization member/name reset contract.
pub fn evaluate_clan_dissolve(
    in_clan: bool,
    is_leader: bool,
    hall_owned_or_bid: bool,
    already_dissolving: bool,
    now_ms: i64,
) -> ClanDissolveOutcome {
    match check_clan_dissolve(in_clan, is_leader, hall_owned_or_bid, already_dissolving) {
        Ok(()) => {
            let (dissolving_expiry, create_expiry) = clan_dissolve_expiries(now_ms);
            ClanDissolveOutcome {
                ok: true,
                code: None,
                dissolving_expiry,
                member_clan_id: 0,
                member_privileges: 0,
                member_title: "",
                member_join_expiry: 0,
                member_create_expiry: create_expiry,
                name_reusable: true,
            }
        }
        Err(code) => ClanDissolveOutcome {
            ok: false,
            code: Some(code),
            dissolving_expiry: 0,
            member_clan_id: 0,
            member_privileges: 0,
            member_title: "",
            member_join_expiry: 0,
            member_create_expiry: 0,
            name_reusable: false,
        },
    }
}

/// Validates setting a clan member's privilege mask (masks raw integer with `CLAN_PRIV_ALL`).
pub fn check_set_clan_privileges(
    is_leader: bool,
    actor_in_clan: bool,
    target_self: bool,
    target_in_clan: bool,
    raw: f64,
) -> Result<i32, &'static str> {
    if !actor_in_clan {
        return Err("no_clan");
    }
    if !is_leader {
        return Err("not_authorized");
    }
    if target_self {
        return Err("cannot_change_self");
    }
    if !target_in_clan {
        return Err("not_member");
    }
    if !raw.is_finite() || raw.fract() != 0.0 || raw < 0.0 || raw > f64::from(i32::MAX) {
        return Err("invalid_privileges");
    }
    Ok((raw as i32) & CLAN_PRIV_ALL)
}

/// Checks C4 clan title assignment eligibility and UTF-16 length limit.
pub fn check_set_clan_title(
    in_clan: bool,
    privileges: i32,
    clan_level: i32,
    target_in_clan: bool,
    title: &str,
) -> Result<(), &'static str> {
    if !in_clan {
        return Err("no_clan");
    }
    if (privileges & CLAN_PRIV_GIVE_TITLE) != CLAN_PRIV_GIVE_TITLE {
        return Err("no_privilege");
    }
    if title.encode_utf16().count() > MAX_CLAN_TITLE_UTF16 {
        return Err("title_too_long");
    }
    if clan_level < CLAN_TITLE_MIN_LEVEL {
        return Err("level_too_low");
    }
    if !target_in_clan {
        return Err("not_member");
    }
    Ok(())
}

/// C4 cleared crest id (`clan.title_and_crest`).
pub const CLAN_CREST_CLEARED_ID: i32 = 0;

/// C4 crest ids live in the client's high random range so the local `Crest.utx`
/// cache cannot alias another crest (`0x1000_0000..=0x7fff_ffff`).
pub const MIN_CLAN_CREST_ID: i32 = 0x1000_0000;
pub const MAX_CLAN_CREST_ID: i32 = i32::MAX;
pub const CLAN_CREST_ID_SPAN: u64 = 0x7000_0000;

/// Maps a 64-bit seed into the C4 high crest-id range (`0x1000_0000..=0x7fff_ffff`).
#[inline]
pub fn clan_crest_id_from_seed(seed: u64) -> i32 {
    let offset = seed % CLAN_CREST_ID_SPAN;
    (u64::from(MIN_CLAN_CREST_ID as u32) + offset) as i32
}

/// Returns whether `id` falls within the C4 high random crest-id range.
#[inline]
pub fn is_high_range_crest_id(id: i32) -> bool {
    (MIN_CLAN_CREST_ID..=MAX_CLAN_CREST_ID).contains(&id)
}

/// Checks C4 clan crest upload/clear eligibility. Returns `true` when `length == 0` (clear/delete).
pub fn check_set_clan_crest(
    in_clan: bool,
    privileges: i32,
    dissolving: bool,
    clan_level: i32,
    length: usize,
) -> Result<bool, &'static str> {
    if !in_clan {
        return Err("no_clan");
    }
    if (privileges & CLAN_PRIV_MANAGE_CREST) != CLAN_PRIV_MANAGE_CREST {
        return Err("no_privilege");
    }
    if dissolving {
        return Err("clan_dissolving");
    }
    if length > MAX_CLAN_CREST_BYTES {
        return Err("crest_too_large");
    }
    if length == 0 {
        return Ok(true);
    }
    if clan_level < CLAN_CREST_MIN_LEVEL {
        return Err("level_too_low");
    }
    Ok(false)
}

/// C4 player clan level-up cost table entry (levels 0..=4 -> 1..=5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClanLevelRequirement {
    pub next_level: i32,
    pub sp: i64,
    pub adena: i64,
    pub item_id: Option<u32>,
    pub cap: i32,
}

/// Returns the C4 clan level-up requirement for `current_level` (`0..=4`), or `None` at cap.
pub fn clan_level_requirement(current_level: i32) -> Option<ClanLevelRequirement> {
    match current_level {
        0 => Some(ClanLevelRequirement {
            next_level: 1,
            sp: 30_000,
            adena: 650_000,
            item_id: None,
            cap: CLAN_MAX_LEVEL,
        }),
        1 => Some(ClanLevelRequirement {
            next_level: 2,
            sp: 150_000,
            adena: 2_500_000,
            item_id: None,
            cap: CLAN_MAX_LEVEL,
        }),
        2 => Some(ClanLevelRequirement {
            next_level: 3,
            sp: 500_000,
            adena: 0,
            item_id: Some(1419),
            cap: CLAN_MAX_LEVEL,
        }),
        3 => Some(ClanLevelRequirement {
            next_level: 4,
            sp: 1_400_000,
            adena: 0,
            item_id: Some(3874),
            cap: CLAN_MAX_LEVEL,
        }),
        4 => Some(ClanLevelRequirement {
            next_level: 5,
            sp: 3_500_000,
            adena: 0,
            item_id: Some(3870),
            cap: CLAN_MAX_LEVEL,
        }),
        _ => None,
    }
}

/// Result of a validated C4 clan level-up attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClanLevelUpOutcome {
    pub next_level: i32,
    pub sp_after: i64,
    pub adena_after: i64,
    pub consumed_item_id: Option<u32>,
}

/// Evaluates a C4 clan level-up attempt atomically against SP, adena, and proof item.
pub fn check_clan_level_up(
    level: i32,
    is_leader: bool,
    dissolving: bool,
    sp: i64,
    adena: i64,
    proof_item_id: Option<u32>,
) -> Result<ClanLevelUpOutcome, &'static str> {
    if !is_leader {
        return Err("not_leader");
    }
    if dissolving {
        return Err("clan_dissolving");
    }
    if level < 0 {
        return Err("invalid_level");
    }
    let Some(req) = clan_level_requirement(level) else {
        return Err("max_level");
    };
    if sp < req.sp {
        return Err("insufficient_sp");
    }
    if adena < req.adena {
        return Err("insufficient_adena");
    }
    if let Some(needed) = req.item_id {
        if proof_item_id != Some(needed) {
            return Err("missing_proof_item");
        }
    }
    Ok(ClanLevelUpOutcome {
        next_level: req.next_level,
        sp_after: sp - req.sp,
        adena_after: adena - req.adena,
        consumed_item_id: req.item_id,
    })
}

/// Pure C4 `RelationChanged` bits for clan war declarations (`outgoing`, `incoming`).
/// Returns `(bits, auto_attackable, non_declaration_bit_set)`.
#[inline]
pub fn clan_war_relation_bits(outgoing: bool, incoming: bool) -> (u32, bool, bool) {
    let bits = if outgoing && incoming {
        CLAN_WAR_RELATION_MUTUAL | CLAN_WAR_RELATION_1SIDED
    } else if outgoing {
        CLAN_WAR_RELATION_1SIDED
    } else {
        0
    };
    let auto_attackable = outgoing;
    let non_decl_set = (bits & CLAN_WAR_RELATION_NON_DECL) != 0;
    (bits, auto_attackable, non_decl_set)
}

/// Pure alliance identity and castle-clan membership evaluation (`alliance.identity_and_relations`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AllianceIdentityOutcome {
    pub same_alliance_refuses_war: bool,
    pub member_clan_is_castle_clan: bool,
    pub ally_id: i64,
    pub ally_name: String,
    pub ally_crest_id: i64,
}

/// Canonical display fields for alliance identity (`alliance.identity_and_relations`).
pub const ALLIANCE_IDENTITY_FIELDS: [&str; 3] = ["allyId", "allyName", "allyCrestId"];

pub fn evaluate_alliance_identity(
    ally_id: i64,
    ally_name: &str,
    ally_crest_id: i64,
    target_ally_id: i64,
    member_clan_id: i64,
    castle_owner_clan_id: i64,
    alliance_clans: &[i64],
) -> AllianceIdentityOutcome {
    let same_alliance_refuses_war = ally_id > 0 && ally_id == target_ally_id;
    let member_clan_is_castle_clan = member_clan_id > 0
        && castle_owner_clan_id > 0
        && (member_clan_id == castle_owner_clan_id
            || (ally_id > 0
                && alliance_clans.contains(&member_clan_id)
                && alliance_clans.contains(&castle_owner_clan_id)));
    AllianceIdentityOutcome {
        same_alliance_refuses_war,
        member_clan_is_castle_clan,
        ally_id,
        ally_name: ally_name.to_string(),
        ally_crest_id,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evaluate_clan_dissolve_returns_reset_contract_only_when_allowed() {
        let now = 1_000i64;
        let ok = evaluate_clan_dissolve(true, true, false, false, now);
        assert!(ok.ok);
        assert_eq!(ok.code, None);
        assert_eq!(ok.dissolving_expiry, now + CLAN_DISSOLVE_PENDING_MS);
        assert_eq!(ok.member_clan_id, 0);
        assert_eq!(ok.member_privileges, 0);
        assert_eq!(ok.member_title, "");
        assert_eq!(ok.member_join_expiry, 0);
        assert_eq!(ok.member_create_expiry, now + CLAN_CREATE_PENALTY_MS);
        assert!(ok.name_reusable);

        for (in_clan, is_leader, hall, pending, code) in [
            (false, false, false, false, "no_clan"),
            (true, false, false, false, "not_leader"),
            (true, true, true, false, "clan_hall_owned_or_bid"),
            (true, true, false, true, "already_dissolving"),
        ] {
            let err = evaluate_clan_dissolve(in_clan, is_leader, hall, pending, now);
            assert!(!err.ok);
            assert_eq!(err.code, Some(code));
            assert_eq!(err.dissolving_expiry, 0);
            assert_eq!(err.member_create_expiry, 0);
            assert!(!err.name_reusable);
        }
    }

    #[test]
    fn check_clan_cancel_dissolve_enforces_leader_pending_and_expiry_bounds() {
        let now = 1_000_000i64;
        assert_eq!(check_clan_cancel_dissolve(false, false, now + 1, now), Err("no_clan"));
        assert_eq!(check_clan_cancel_dissolve(true, false, now + 1, now), Err("not_leader"));
        assert_eq!(check_clan_cancel_dissolve(true, true, 0, now), Err("not_dissolving"));
        assert_eq!(check_clan_cancel_dissolve(true, true, -1, now), Err("not_dissolving"));
        assert_eq!(check_clan_cancel_dissolve(true, true, now, now), Err("dissolve_expired"));
        assert_eq!(check_clan_cancel_dissolve(true, true, now - 1, now), Err("dissolve_expired"));
        assert_eq!(check_clan_cancel_dissolve(true, true, now + 1, now), Ok(()));
    }

    #[test]
    fn check_clan_leader_transfer_validates_preconditions_in_order() {
        assert_eq!(
            check_clan_leader_transfer(false, false, false, false, "NewLead", false, true),
            Err("no_clan")
        );
        assert_eq!(
            check_clan_leader_transfer(true, false, false, false, "NewLead", false, true),
            Err("not_leader")
        );
        assert_eq!(
            check_clan_leader_transfer(true, true, true, false, "NewLead", false, true),
            Err("clan_dissolving")
        );
        assert_eq!(
            check_clan_leader_transfer(true, true, false, true, "NewLead", false, true),
            Err("active_siege")
        );
        assert_eq!(
            check_clan_leader_transfer(true, true, false, false, "", false, true),
            Err("invalid_target")
        );
        assert_eq!(
            check_clan_leader_transfer(true, true, false, false, "   ", false, true),
            Err("invalid_target")
        );
        assert_eq!(
            check_clan_leader_transfer(true, true, false, false, "OldLead", true, true),
            Err("self_transfer")
        );
        assert_eq!(
            check_clan_leader_transfer(true, true, false, false, "Outsider", false, false),
            Err("target_not_member")
        );
        assert_eq!(
            check_clan_leader_transfer(true, true, false, false, "NewLead", false, true),
            Ok(())
        );
    }

    #[test]
    fn clan_lifecycle_gates_and_cooldowns_match_c4() {
        let ok = check_clan_creation(10, 0, "  Alpha01  ", 1000, 0, 0, false);
        assert!(ok.ok);
        assert_eq!(ok.name.as_deref(), Some("Alpha01"));
        assert_eq!(ok.privileges, CLAN_PRIV_ALL);
        assert_eq!(
            check_clan_creation(9, 0, "Alpha01", 1000, 0, 0, false).code,
            Some("level_too_low")
        );
        assert_eq!(
            check_clan_invite(true, CLAN_PRIV_JOIN, true, false, 0, 0, 101, 10, 0, 100),
            Err("target_join_cooldown")
        );
        assert_eq!(
            check_clan_invite(true, CLAN_PRIV_JOIN, true, false, 0, 0, 0, 9, 0, 100),
            Ok(())
        );
        assert_eq!(
            check_clan_invite_acceptance(1, true, true, true, CLAN_PRIV_JOIN, 0, 5, 0, 100),
            Ok(ClanInviteAcceptOutcome {
                applied: true,
                privileges: 0,
                join_expiry: 0,
                create_expiry: 0,
            })
        );
        assert_eq!(
            check_clan_invite_acceptance(0, true, true, true, CLAN_PRIV_JOIN, 0, 5, 0, 100),
            Err("declined")
        );
        assert_eq!(
            check_clan_level_up(-1, true, false, 100_000, 1_000_000, None),
            Err("invalid_level")
        );
        let cd = clan_join_cooldown(1000, 5 * 86_400_000 + 999);
        assert_eq!(cd.remaining_ms, 1);
        assert_eq!(cd.remaining_text.as_deref(), Some("0h 1m"));
        assert!(!cd.can_join);
        assert!(clan_join_cooldown(1000, 5 * 86_400_000 + 1000).can_join);
        assert_eq!(clan_oust_penalty_expiry(1000), 1000 + 5 * 86_400_000);
        assert_eq!(
            clan_dissolve_expiries(1000),
            (1000 + 7 * 86_400_000, 1000 + 10 * 86_400_000)
        );
        assert_eq!(alliance_oust_penalty_expiry(1000), 1000 + 24 * 3_600_000);
        assert_eq!(check_set_clan_privileges(true, true, false, true, 4095.0), Ok(CLAN_PRIV_ALL));
        assert_eq!(check_set_clan_privileges(true, true, false, true, 1.5), Err("invalid_privileges"));
        assert_eq!(check_set_clan_crest(true, CLAN_PRIV_MANAGE_CREST, false, 0, 0), Ok(true));
        assert_eq!(check_set_clan_crest(true, CLAN_PRIV_MANAGE_CREST, false, 2, 100), Err("level_too_low"));
        assert_eq!(check_set_clan_crest(true, CLAN_PRIV_MANAGE_CREST, false, 3, 256), Ok(false));
        assert_eq!(check_set_clan_crest(true, CLAN_PRIV_MANAGE_CREST, false, 3, 512), Ok(false));
        assert_eq!(check_set_clan_crest(true, CLAN_PRIV_MANAGE_CREST, false, 3, 1024), Ok(false));
        assert_eq!(check_set_clan_crest(true, CLAN_PRIV_MANAGE_CREST, false, 3, 3072), Ok(false));
        assert_eq!(
            check_set_clan_crest(true, CLAN_PRIV_MANAGE_CREST, false, 3, 3073),
            Err("crest_too_large")
        );
        assert_eq!(
            check_set_clan_crest(true, CLAN_PRIV_MANAGE_CREST, false, 5, 4096),
            Err("crest_too_large")
        );
        assert_eq!(
            check_set_clan_crest(true, CLAN_PRIV_MANAGE_CREST, true, 5, 512),
            Err("clan_dissolving")
        );
        assert_eq!(
            check_clan_level_up(2, true, false, 500_000, 0, Some(1419)).unwrap().next_level,
            3
        );
        assert_eq!(
            check_clan_level_up(2, true, false, 500_000, 0, Some(3874)),
            Err("missing_proof_item")
        );
        assert_eq!(clan_war_relation_bits(false, true), (0, false, false));
        assert_eq!(clan_war_relation_bits(true, false), (0x10000, true, false));
        assert_eq!(clan_war_relation_bits(true, true), (0x18000, true, false));
    }

    #[test]
    fn alliance_management_caps_levels_and_cooldowns() {
        assert!(evaluate_alliance_formation(12, MAX_ALLIANCE_CLANS, Some(5), None).form_ok);
        let cap13 = evaluate_alliance_formation(13, MAX_ALLIANCE_CLANS, Some(5), None);
        assert!(!cap13.form_ok);
        assert_eq!(cap13.reason, Some("cap_exceeded"));
        let lv4 = evaluate_alliance_formation(2, MAX_ALLIANCE_CLANS, Some(4), None);
        assert!(!lv4.form_ok && !lv4.creation_level_ok);
        assert_eq!(lv4.reason, Some("clan_level"));
        let c1 = evaluate_alliance_formation(12, MAX_ALLIANCE_CLANS, None, Some(ALLIANCE_LIMIT_C1));
        assert!(!c1.form_ok);
        assert_eq!(c1.reason, Some("cap_exceeded"));
        assert_eq!(evaluate_alliance_cooldowns(10, 24), (true, true));
        assert_eq!(evaluate_alliance_cooldowns(9, 23), (false, false));
    }
}

/// C4 alliance capacity and timer constants (`alliance.management`).
pub const MAX_ALLIANCE_CLANS: usize = 12;
pub const ALLIANCE_CREATION_MIN_CLAN_LEVEL: i32 = 5;
pub const ALLIANCE_CREATE_AFTER_DISSOLVE_DAYS: i64 = 10;
pub const ALLIANCE_OUST_DISMISS_PENALTY_HOURS: i64 = 24;
pub const ALLIANCE_LIMIT_C1: usize = 5;
pub const ALLIANCE_LIMIT_C5PLUS: usize = 3;

/// Outcome of evaluating an alliance formation request (`alliance.management`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AllianceFormationOutcome {
    pub form_ok: bool,
    pub member_count: usize,
    pub creation_level_ok: bool,
    pub reason: Option<&'static str>,
    pub max_alliance_clans: usize,
}

/// Evaluates alliance formation clan-level and member-cap rules (`alliance.management`).
#[inline]
pub fn evaluate_alliance_formation(
    member_count: usize,
    max_clans: usize,
    creation_clan_level: Option<i32>,
    chronicle_limit: Option<usize>,
) -> AllianceFormationOutcome {
    let cap = chronicle_limit.map_or(max_clans, |cl| max_clans.min(cl));
    let creation_level_ok =
        creation_clan_level.map_or(true, |lv| lv >= ALLIANCE_CREATION_MIN_CLAN_LEVEL);
    if !creation_level_ok {
        return AllianceFormationOutcome {
            form_ok: false,
            member_count,
            creation_level_ok: false,
            reason: Some("clan_level"),
            max_alliance_clans: max_clans,
        };
    }
    if member_count > cap {
        return AllianceFormationOutcome {
            form_ok: false,
            member_count,
            creation_level_ok: true,
            reason: Some("cap_exceeded"),
            max_alliance_clans: max_clans,
        };
    }
    AllianceFormationOutcome {
        form_ok: true,
        member_count,
        creation_level_ok: true,
        reason: None,
        max_alliance_clans: max_clans,
    }
}

/// Evaluates whether a clan member may withdraw unreserved items from the clan warehouse.
/// Both the clan leader and any member holding `CLAN_PRIV_VIEW_WAREHOUSE` (`0x04`) are allowed.
#[inline]
pub const fn can_withdraw_clan_warehouse(is_leader: bool, privileges: i32) -> bool {
    is_leader || (privileges & CLAN_PRIV_VIEW_WAREHOUSE) == CLAN_PRIV_VIEW_WAREHOUSE
}

/// Evaluates dissolve/oust alliance cooldown gates (`alliance.management`).
/// Returns `(create_after_dissolve_ok, oust_dismiss_penalty_ok)`.
#[inline]
pub fn evaluate_alliance_cooldowns(days_since_dissolve: i64, hours_since_oust: i64) -> (bool, bool) {
    (
        days_since_dissolve >= ALLIANCE_CREATE_AFTER_DISSOLVE_DAYS,
        hours_since_oust >= ALLIANCE_OUST_DISMISS_PENALTY_HOURS,
    )
}

#[cfg(test)]
mod crest_id_tests {
    use super::*;

    #[test]
    fn clan_warehouse_withdraw_allows_leader_or_view_warehouse_privilege() {
        assert!(can_withdraw_clan_warehouse(true, 0));
        assert!(can_withdraw_clan_warehouse(false, CLAN_PRIV_VIEW_WAREHOUSE));
        assert!(can_withdraw_clan_warehouse(false, CLAN_PRIV_ALL));
        assert!(!can_withdraw_clan_warehouse(false, 0));
        assert!(!can_withdraw_clan_warehouse(
            false,
            CLAN_PRIV_JOIN | CLAN_PRIV_GIVE_TITLE | CLAN_PRIV_MANAGE_CREST
        ));
    }

    #[test]
    fn crest_id_mapping_stays_in_high_range_and_cleared_is_zero() {
        assert_eq!(CLAN_CREST_CLEARED_ID, 0);
        assert!(!is_high_range_crest_id(CLAN_CREST_CLEARED_ID));
        assert!(!is_high_range_crest_id(MIN_CLAN_CREST_ID - 1));
        assert_eq!(clan_crest_id_from_seed(0), MIN_CLAN_CREST_ID);
        assert_eq!(
            clan_crest_id_from_seed(CLAN_CREST_ID_SPAN - 1),
            MAX_CLAN_CREST_ID
        );
        for seed in [0u64, 1, 12_345, CLAN_CREST_ID_SPAN, u64::MAX] {
            assert!(is_high_range_crest_id(clan_crest_id_from_seed(seed)));
        }
    }
}
