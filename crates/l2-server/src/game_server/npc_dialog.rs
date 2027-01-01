//! NPC Dialog & Bypass Routing Framework (`NpcTalk`, `NpcTalkResponse` / `HtmlLink`).
//!
//! # Bypass Registry for Future Authors
//!
//! Inbound `RequestBypassToServer` (`HtmlLink`, opcode `0x21`) links are split on ASCII
//! space (`' '`) into `parts`. After validating `parts[0]` against `[A-Za-z0-9_-]+`,
//! [`on_html_link`] parses `parts[0]` into [`BypassCommand`] and dispatches via [`BypassCommand::handler`]:
//!
//! ```rust,ignore
//! pub(super) type BypassHandler = fn(
//!     runtime: &GameRuntime,
//!     state: &mut WorldState,
//!     conn_id: u64,
//!     parts: &[&str],
//!     outbound: &mut Vec<OutboundCmd>,
//! );
//! ```
//!
//! To plug a new NPC service (e.g. `warehouse`, `teleporter`, `multisell`, `admin`,
//! `castle-siege`, `seven-signs`) into this framework:
//! 1. Implement `pub(super) fn handle_bypass_<name>(runtime, state, conn_id, parts, outbound)`
//!    in your module (`warehouse.rs`, `teleport.rs`, etc.).
//! 2. Add a variant to [`BypassCommand`] and wire it into `ALL`, `parse`, `as_str`, and `handler` (exhaustive `match`, no wildcard).
//! 3. If your NPCs lead with a custom greeting instead of `data/Html/<selfId>.html`
//!    (e.g. warehouse keepers, gatekeepers, siege heralds, Seven Signs priests),
//!    add a branch in [`on_npc_talk`] before [`show_default_talk`].
//! 4. Clear any per-window session state you add to `ConnSession` at the top of
//!    [`on_npc_talk`] and in `session.rs::despawn_session_actor`.

use std::sync::{Arc, Mutex};

use l2_c4_protocol::game_responses::encode_action_failed;
use l2_c4_protocol::social_responses::encode_npc_html;
use l2_items_core::{multisell, npc_shop_buy_lists};
use l2_quest_core::runtime_rules::{
    decide_npc_dialog_route, NpcClickKind, NpcDialogFacts, NpcDialogRoute,
    PrimaryServiceFlags,
};

use crate::data_loader::LoadedWorldData;
use crate::persistence::WorldStore;

use super::*;

/// Canonical C4 interaction distance for talking to non-attackable NPCs
/// (`l2_hot_combat_core::TALK_RANGE = 150.0`, covering shop/warehouse counters).
pub(super) const TALK_RANGE: f64 = l2_hot_combat_core::TALK_RANGE;

/// Maximum UTF-16 character length accepted for an `NpcHtml` packet (`Response/index.js`).
pub(super) const MAX_NPC_HTML_CHARS: usize = 8192;

const OVERSIZED_HTML_FALLBACK: &str =
    "<html><body>Page is too large. Please reopen this window.</body></html>";

const NOQUEST_FALLBACK_HTML: &str =
    "<html><body>You are either not on a quest that involves this NPC, or you don't meet this NPC's minimum quest requirements.<br></body></html>";

const SERVICE_BYPASS_PREFIXES: &[&str] = &[
    "buy-shop",
    "sell-shop",
    "multisell",
    "warehouse",
    "clan",
    "change-class",
    "skill-learn",
    "subclass",
    "gatekeeper-",
    "diamond-exchange",
    "cruma-tower-teleport",
    "seven-signs-dungeon-teleport",
    "admin-shop",
    "manor",
    "seven-signs",
    "arena",
    "fisherman",
    "boat-buy-ticket",
    "rift",
    "olympiad",
    "castle-",
    "newbie_buff",
    "henna",
    "adventurer",
    "second-profession",
    "pet-exchange",
    "mammon-unseal",
    "weapon-sa",
    "crystallization-station",
    "enchant-skill-list",
];

/// Returns `true` when `html` contains any primary service bypass link.
pub(super) fn html_has_service_bypass(html: &str) -> bool {
    let lower = html.to_ascii_lowercase();
    let mut from = 0;
    while let Some(rel) = lower[from..].find(r#"action="bypass "#) {
        let start = from + rel + r#"action="bypass "#.len();
        let rest = lower[start..].strip_prefix("-h ").unwrap_or(&lower[start..]);
        let cmd = rest
            .split(|c: char| c == '"' || c == ' ')
            .next()
            .unwrap_or("");
        if SERVICE_BYPASS_PREFIXES.iter().any(|p| cmd.starts_with(p)) {
            return true;
        }
        from = start;
    }
    false
}

/// Returns `true` when `npc` represents a merchant/trader service role.
fn is_merchant_npc(kind: &str, title: &str, is_warehouse: bool, is_blacksmith: bool) -> bool {
    if kind == "Merchant" {
        return true;
    }
    if is_warehouse || is_blacksmith {
        return false;
    }
    let tl = title.to_ascii_lowercase();
    tl.contains("trader")
        || tl.contains("grocer")
        || tl.contains("seller")
        || tl.contains("merchant")
        || tl.contains("peddler")
        || tl.contains("pet manager")
}

/// Synthesizes an authentic C4 role-appropriate greeting for NPCs lacking `data/Html/<id>.html`.
fn default_greeting_html(
    npc_self_id: u32,
    npc_name: &str,
    npc_title: &str,
    npc_kind: &str,
    is_merchant: bool,
    is_blacksmith: bool,
    is_guild_master: bool,
) -> String {
    let label = if npc_name.trim().is_empty() {
        "Adventurer"
    } else {
        npc_name.trim()
    };
    let esc_label = html_esc(label);
    let title_prefix = if npc_title.trim().is_empty() {
        String::new()
    } else {
        format!("{} ", html_esc(npc_title.trim()))
    };
    if is_merchant {
        return format!(
            "<html><body>{title_prefix}{esc_label}:<br>Welcome! Look over my wares and let me know what you wish to buy or sell.<br><br>\
             <a action=\"bypass -h buy-shop npc\">Buy</a><br>\
             <a action=\"bypass -h sell-shop\">Sell</a><br></body></html>"
        );
    }
    if is_blacksmith {
        let exch_list = multisell::BLACKSMITH_D_EXCHANGE_LIST_ID;
        let mut body = format!(
            "<html><body>{title_prefix}{esc_label}:<br>Welcome to the forge. Bring me two unequipped +0 swords if you wish to combine them into dual swords.<br><br>\
             <a action=\"bypass -h multisell {npc_self_id}\">Forge Dual Swords</a><br>\
             <a action=\"bypass -h multisell {exch_list}\">Exchange D-grade weapons (keep enchant)</a><br>"
        );
        if is_guild_master {
            body.push_str(
                "<a action=\"bypass -h change-class menu\">Listen to information about class transfer</a><br>\
                 <a action=\"bypass -h enchant-skill-list\">Enchant skills</a><br>\
                 <a action=\"bypass -h clan menu\">Clan</a><br>",
            );
        }
        body.push_str("</body></html>");
        return body;
    }
    if is_guild_master {
        return format!(
            "<html><body>{title_prefix}{esc_label}:<br>Welcome, seeker of strength. I can instruct you on the paths of your profession or assist with clan affairs.<br><br>\
             <a action=\"bypass -h change-class menu\">Listen to information about class transfer</a><br>\
             <a action=\"bypass -h enchant-skill-list\">Enchant Skills</a><br>\
             <a action=\"bypass -h clan menu\">Clan</a><br></body></html>"
        );
    }
    if npc_self_id == 90_002 {
        return format!(
            "<html><body>{title_prefix}{esc_label}:<br>I am surveying the ancient ruins of Giants' Cave. Speak with me if you seek fieldwork.<br><br>\
             <a action=\"bypass -h html {npc_self_id}-quest\">Quest</a><br></body></html>"
        );
    }
    if npc_kind == "Doormen" {
        return format!(
            "<html><body>{title_prefix}{esc_label}:<br>This hall is guarded for its owning clan.<br><br>\
             <a action=\"bypass -h clan-hall list\">View Clan Hall status</a><br></body></html>"
        );
    }
    format!(
        "<html><body>{title_prefix}{esc_label}:<br>What brings you here today?<br></body></html>"
    )
}

/// Currently open NPC dialog context stored on `ConnSession` (`session.activeNpcTalk`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ActiveNpcTalk {
    pub self_id: u32,
    pub object_id: u32,
    pub name: String,
    pub title: String,
}

/// Signature for all bypass command handlers dispatched by [`BypassCommand`].
pub(super) type BypassHandler = fn(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
);

/// Exhaustive registry of NPC bypass command prefixes (`World/Generics/NpcBypasses/*`).
///
/// Adding a new variant forces exhaustive updates across `as_str`, `handler`, and tests
/// with zero wildcard fallbacks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum BypassCommand {
    Html,
    Quest,
    BuyShop,
    SellShop,
    Warehouse,
    CrystallizationStation,
    GiranMammon,
    PackageDeposit,
    PackageWithdraw,
    Multisell,
    GatekeeperTeleport,
    GatekeeperQuest,
    DiamondExchange,
    CrumaTowerTeleport,
    SevenSignsDungeonTeleport,
    AdminSetLevel,
    AdminGiveAdena,
    AdminGiveSp,
    AdminTeleport,
    AdminSpawn,
    AdminTeleportRandom,
    AdminSavedLocations,
    AdminShop,
    AdminShopSearch,
    AdminReload,
    AdminFullBuff,
    AdminRestoreMp,
    AdminGiveItem,
    AdminGiveSet,
    AdminGrantNoblesse,
    AdminSettleOlympiad,
    AdminPetLevel,
    AdminCastleOwner,
    ChangeClass,
    Clan,
    ClanHall,
    CastleSiege,
    CastleChamberlain,
    CastleMassTp,
    Manor,
    SevenSigns,
    Arena,
    Fisherman,
    Rift,
    Olympiad,
    Henna,
    HennaRemove,
    Adventurer,
    AutoClassMaster,
    EnchantSkillList,
    BbsHome,
    BbsFav,
    BbsAddFav,
    BbsLoc,
    BbsClan,
    BbsClanAnnounceWriteForm,
    BbsClanAdmin,
    BbsClanMailWriteForm,
    BbsMemo,
    BbsMail,
    BbsFriends,
    MonRaceBuy,
    Recipe,
    RecipeNpc,
    AdminGmDuty,
    PetitionGm,
    BoatBuyTicket,
    AdminBoat,
    SkillLearn,
    Subclass,
    NewbieBuff,
    #[cfg(feature = "bots")]
    CompanionControl,
    #[cfg(feature = "bots")]
    NativePartyHub,
    #[cfg(feature = "bots")]
    SiegeTactics,
    #[cfg(feature = "bots")]
    NativeParty,
    #[cfg(feature = "bots")]
    NativeFinder,
    #[cfg(feature = "bots")]
    NativeFriends,
    #[cfg(feature = "bots")]
    NativeStatus,
    #[cfg(feature = "bots")]
    BotStatus,
    #[cfg(feature = "bots")]
    BotPath,
    #[cfg(feature = "bots")]
    BotFriends,
    #[cfg(feature = "bots")]
    BotParty,
}

impl BypassCommand {
    #[cfg(test)]
    pub(super) const ALL: &'static [Self] = &[
        Self::Html,
        Self::Quest,
        Self::BuyShop,
        Self::SellShop,
        Self::Warehouse,
        Self::CrystallizationStation,
        Self::GiranMammon,
        Self::PackageDeposit,
        Self::PackageWithdraw,
        Self::Multisell,
        Self::GatekeeperTeleport,
        Self::GatekeeperQuest,
        Self::DiamondExchange,
        Self::CrumaTowerTeleport,
        Self::SevenSignsDungeonTeleport,
        Self::AdminSetLevel,
        Self::AdminGiveAdena,
        Self::AdminGiveSp,
        Self::AdminTeleport,
        Self::AdminSpawn,
        Self::AdminTeleportRandom,
        Self::AdminSavedLocations,
        Self::AdminShop,
        Self::AdminShopSearch,
        Self::AdminReload,
        Self::AdminFullBuff,
        Self::AdminRestoreMp,
        Self::AdminGiveItem,
        Self::AdminGiveSet,
        Self::AdminGrantNoblesse,
        Self::AdminSettleOlympiad,
        Self::AdminPetLevel,
        Self::AdminCastleOwner,
        Self::ChangeClass,
        Self::Clan,
        Self::ClanHall,
        Self::CastleSiege,
        Self::CastleChamberlain,
        Self::CastleMassTp,
        Self::Manor,
        Self::SevenSigns,
        Self::Arena,
        Self::Fisherman,
        Self::Rift,
        Self::Olympiad,
        Self::Henna,
        Self::HennaRemove,
        Self::Adventurer,
        Self::AutoClassMaster,
        Self::EnchantSkillList,
        Self::BbsHome,
        Self::BbsFav,
        Self::BbsAddFav,
        Self::BbsLoc,
        Self::BbsClan,
        Self::BbsClanAnnounceWriteForm,
        Self::BbsClanAdmin,
        Self::BbsClanMailWriteForm,
        Self::BbsMemo,
        Self::BbsMail,
        Self::BbsFriends,
        Self::MonRaceBuy,
        Self::Recipe,
        Self::RecipeNpc,
        Self::AdminGmDuty,
        Self::PetitionGm,
        Self::BoatBuyTicket,
        Self::AdminBoat,
        Self::SkillLearn,
        Self::Subclass,
        Self::NewbieBuff,
        #[cfg(feature = "bots")]
        Self::CompanionControl,
        #[cfg(feature = "bots")]
        Self::NativePartyHub,
        #[cfg(feature = "bots")]
        Self::SiegeTactics,
        #[cfg(feature = "bots")]
        Self::NativeParty,
        #[cfg(feature = "bots")]
        Self::NativeFinder,
        #[cfg(feature = "bots")]
        Self::NativeFriends,
        #[cfg(feature = "bots")]
        Self::NativeStatus,
        #[cfg(feature = "bots")]
        Self::BotStatus,
        #[cfg(feature = "bots")]
        Self::BotPath,
        #[cfg(feature = "bots")]
        Self::BotFriends,
        #[cfg(feature = "bots")]
        Self::BotParty,
    ];

    #[inline]
    pub(super) fn parse(command: &str) -> Option<Self> {
        match command {
            "html" => Some(Self::Html),
            "quest" => Some(Self::Quest),
            "buy-shop" => Some(Self::BuyShop),
            "sell-shop" => Some(Self::SellShop),
            "warehouse" => Some(Self::Warehouse),
            "crystallization-station" => Some(Self::CrystallizationStation),
            "mammon-unseal" => Some(Self::GiranMammon),
            "package_deposit" => Some(Self::PackageDeposit),
            "package_withdraw" => Some(Self::PackageWithdraw),
            "multisell" => Some(Self::Multisell),
            "gatekeeper-teleport" => Some(Self::GatekeeperTeleport),
            "gatekeeper-quest" => Some(Self::GatekeeperQuest),
            "diamond-exchange" => Some(Self::DiamondExchange),
            "cruma-tower-teleport" => Some(Self::CrumaTowerTeleport),
            "seven-signs-dungeon-teleport" => Some(Self::SevenSignsDungeonTeleport),
            "admin-set-level" => Some(Self::AdminSetLevel),
            "admin-give-adena" => Some(Self::AdminGiveAdena),
            "admin-give-sp" => Some(Self::AdminGiveSp),
            "admin-teleport" => Some(Self::AdminTeleport),
            "admin-spawn" => Some(Self::AdminSpawn),
            "admin-teleport-random" => Some(Self::AdminTeleportRandom),
            "admin-saved-locations" => Some(Self::AdminSavedLocations),
            "admin-shop" => Some(Self::AdminShop),
            "admin-shop-search" => Some(Self::AdminShopSearch),
            "admin-reload" => Some(Self::AdminReload),
            "admin-full-buff" => Some(Self::AdminFullBuff),
            "admin-restore-mp" => Some(Self::AdminRestoreMp),
            "admin-give-item" => Some(Self::AdminGiveItem),
            "admin-give-set" => Some(Self::AdminGiveSet),
            "admin-grant-noblesse" => Some(Self::AdminGrantNoblesse),
            "admin-settle-olympiad" => Some(Self::AdminSettleOlympiad),
            "admin-pet-level" => Some(Self::AdminPetLevel),
            "admin-castle-owner" => Some(Self::AdminCastleOwner),
            "change-class" => Some(Self::ChangeClass),
            "clan" => Some(Self::Clan),
            "clan-hall" => Some(Self::ClanHall),
            "castle-siege" => Some(Self::CastleSiege),
            "castle-chamberlain" => Some(Self::CastleChamberlain),
            "castle-mass-tp" => Some(Self::CastleMassTp),
            "manor" => Some(Self::Manor),
            "seven-signs" => Some(Self::SevenSigns),
            "arena" => Some(Self::Arena),
            "fisherman" => Some(Self::Fisherman),
            "rift" => Some(Self::Rift),
            "olympiad" => Some(Self::Olympiad),
            "henna" => Some(Self::Henna),
            "henna-remove" => Some(Self::HennaRemove),
            "adventurer" => Some(Self::Adventurer),
            "auto-class-master" => Some(Self::AutoClassMaster),
            "enchant-skill-list" => Some(Self::EnchantSkillList),
            "_bbshome" => Some(Self::BbsHome),
            "_bbsgetfav" => Some(Self::BbsFav),
            "_bbsaddfav" => Some(Self::BbsAddFav),
            "_bbsloc" => Some(Self::BbsLoc),
            "_bbsclan" => Some(Self::BbsClan),
            "_announcepledgewriteform_" => Some(Self::BbsClanAnnounceWriteForm),
            "_clbbsadmi" => Some(Self::BbsClanAdmin),
            "_mailwritepledgeform_" => Some(Self::BbsClanMailWriteForm),
            "_bbsmemo" => Some(Self::BbsMemo),
            "_bbsmail" => Some(Self::BbsMail),
            "_bbsfriends" => Some(Self::BbsFriends),
            "_mrbu01" => Some(Self::MonRaceBuy),
            "recipe" => Some(Self::Recipe),
            "recipenpc" => Some(Self::RecipeNpc),
            "admin-gm-duty" => Some(Self::AdminGmDuty),
            "petition-gm" => Some(Self::PetitionGm),
            "boat-buy-ticket" => Some(Self::BoatBuyTicket),
            "admin-boat" => Some(Self::AdminBoat),
            "skill-learn" => Some(Self::SkillLearn),
            "subclass" => Some(Self::Subclass),
            "newbie_buff" => Some(Self::NewbieBuff),
            #[cfg(feature = "bots")]
            "companion-control" => Some(Self::CompanionControl),
            #[cfg(feature = "bots")]
            "native-party-hub" => Some(Self::NativePartyHub),
            #[cfg(feature = "bots")]
            "siege-tactics" => Some(Self::SiegeTactics),
            #[cfg(feature = "bots")]
            "native-party" => Some(Self::NativeParty),
            #[cfg(feature = "bots")]
            "native-finder" => Some(Self::NativeFinder),
            #[cfg(feature = "bots")]
            "native-friends" => Some(Self::NativeFriends),
            #[cfg(feature = "bots")]
            "native-status" => Some(Self::NativeStatus),
            #[cfg(feature = "bots")]
            "bot-status" => Some(Self::BotStatus),
            #[cfg(feature = "bots")]
            "bot-path" => Some(Self::BotPath),
            #[cfg(feature = "bots")]
            "bot-friends" => Some(Self::BotFriends),
            #[cfg(feature = "bots")]
            "bot-party" => Some(Self::BotParty),
            _ => None,
        }
    }

    #[inline]
    #[allow(dead_code)]
    pub(super) const fn as_str(self) -> &'static str {
        match self {
            Self::Html => "html",
            Self::Quest => "quest",
            Self::BuyShop => "buy-shop",
            Self::SellShop => "sell-shop",
            Self::Warehouse => "warehouse",
            Self::CrystallizationStation => "crystallization-station",
            Self::GiranMammon => "mammon-unseal",
            Self::PackageDeposit => "package_deposit",
            Self::PackageWithdraw => "package_withdraw",
            Self::Multisell => "multisell",
            Self::GatekeeperTeleport => "gatekeeper-teleport",
            Self::GatekeeperQuest => "gatekeeper-quest",
            Self::DiamondExchange => "diamond-exchange",
            Self::CrumaTowerTeleport => "cruma-tower-teleport",
            Self::SevenSignsDungeonTeleport => "seven-signs-dungeon-teleport",
            Self::AdminSetLevel => "admin-set-level",
            Self::AdminGiveAdena => "admin-give-adena",
            Self::AdminGiveSp => "admin-give-sp",
            Self::AdminTeleport => "admin-teleport",
            Self::AdminSpawn => "admin-spawn",
            Self::AdminTeleportRandom => "admin-teleport-random",
            Self::AdminSavedLocations => "admin-saved-locations",
            Self::AdminShop => "admin-shop",
            Self::AdminShopSearch => "admin-shop-search",
            Self::AdminReload => "admin-reload",
            Self::AdminFullBuff => "admin-full-buff",
            Self::AdminRestoreMp => "admin-restore-mp",
            Self::AdminGiveItem => "admin-give-item",
            Self::AdminGiveSet => "admin-give-set",
            Self::AdminGrantNoblesse => "admin-grant-noblesse",
            Self::AdminSettleOlympiad => "admin-settle-olympiad",
            Self::AdminPetLevel => "admin-pet-level",
            Self::AdminCastleOwner => "admin-castle-owner",
            Self::ChangeClass => "change-class",
            Self::Clan => "clan",
            Self::ClanHall => "clan-hall",
            Self::CastleSiege => "castle-siege",
            Self::CastleChamberlain => "castle-chamberlain",
            Self::CastleMassTp => "castle-mass-tp",
            Self::Manor => "manor",
            Self::SevenSigns => "seven-signs",
            Self::Arena => "arena",
            Self::Fisherman => "fisherman",
            Self::Rift => "rift",
            Self::Olympiad => "olympiad",
            Self::Henna => "henna",
            Self::HennaRemove => "henna-remove",
            Self::Adventurer => "adventurer",
            Self::AutoClassMaster => "auto-class-master",
            Self::EnchantSkillList => "enchant-skill-list",
            Self::BbsHome => "_bbshome",
            Self::BbsFav => "_bbsgetfav",
            Self::BbsAddFav => "_bbsaddfav",
            Self::BbsLoc => "_bbsloc",
            Self::BbsClan => "_bbsclan",
            Self::BbsClanAnnounceWriteForm => "_announcepledgewriteform_",
            Self::BbsClanAdmin => "_clbbsadmi",
            Self::BbsClanMailWriteForm => "_mailwritepledgeform_",
            Self::BbsMemo => "_bbsmemo",
            Self::BbsMail => "_bbsmail",
            Self::BbsFriends => "_bbsfriends",
            Self::MonRaceBuy => "_mrbu01",
            Self::Recipe => "recipe",
            Self::RecipeNpc => "recipenpc",
            Self::AdminGmDuty => "admin-gm-duty",
            Self::PetitionGm => "petition-gm",
            Self::BoatBuyTicket => "boat-buy-ticket",
            Self::AdminBoat => "admin-boat",
            Self::SkillLearn => "skill-learn",
            Self::Subclass => "subclass",
            Self::NewbieBuff => "newbie_buff",
            #[cfg(feature = "bots")]
            Self::CompanionControl => "companion-control",
            #[cfg(feature = "bots")]
            Self::NativePartyHub => "native-party-hub",
            #[cfg(feature = "bots")]
            Self::SiegeTactics => "siege-tactics",
            #[cfg(feature = "bots")]
            Self::NativeParty => "native-party",
            #[cfg(feature = "bots")]
            Self::NativeFinder => "native-finder",
            #[cfg(feature = "bots")]
            Self::NativeFriends => "native-friends",
            #[cfg(feature = "bots")]
            Self::NativeStatus => "native-status",
            #[cfg(feature = "bots")]
            Self::BotStatus => "bot-status",
            #[cfg(feature = "bots")]
            Self::BotPath => "bot-path",
            #[cfg(feature = "bots")]
            Self::BotFriends => "bot-friends",
            #[cfg(feature = "bots")]
            Self::BotParty => "bot-party",
        }
    }

    #[inline]
    pub(super) const fn handler(self) -> BypassHandler {
        match self {
            Self::Html => handle_bypass_html,
            Self::Quest => super::quests::handle_bypass_quest,
            Self::BuyShop => super::shop::handle_bypass_buy_shop,
            Self::SellShop => super::shop::handle_bypass_sell_shop,
            Self::Warehouse => super::warehouse::handle_bypass_warehouse,
            Self::CrystallizationStation => super::crystal_station::bypass,
            Self::GiranMammon => super::giran_mammon::bypass,
            Self::PackageDeposit => super::warehouse::handle_bypass_package_deposit,
            Self::PackageWithdraw => super::warehouse::handle_bypass_package_withdraw,
            Self::Multisell => super::multisell::handle_bypass_multisell,
            Self::GatekeeperTeleport => super::teleport::handle_bypass_gatekeeper_teleport,
            Self::GatekeeperQuest => super::teleport::handle_bypass_gatekeeper_quest,
            Self::DiamondExchange => super::teleport::handle_bypass_diamond_exchange,
            Self::CrumaTowerTeleport => super::teleport::handle_bypass_cruma_tower_teleport,
            Self::SevenSignsDungeonTeleport => {
                super::teleport::handle_bypass_seven_signs_dungeon_teleport
            }
            Self::AdminSetLevel => super::admin::handle_bypass_admin_set_level,
            Self::AdminGiveAdena => super::admin::handle_bypass_admin_give_adena,
            Self::AdminGiveSp => super::admin::handle_bypass_admin_give_sp,
            Self::AdminTeleport => super::admin::handle_bypass_admin_teleport,
            Self::AdminSpawn => super::admin::handle_bypass_admin_spawn,
            Self::AdminTeleportRandom => super::admin::handle_bypass_admin_teleport_random,
            Self::AdminSavedLocations => super::admin::handle_bypass_admin_saved_locations,
            Self::AdminShop => super::admin::handle_bypass_admin_shop,
            Self::AdminShopSearch => super::admin::handle_bypass_admin_shop_search,
            Self::AdminReload => super::admin::handle_bypass_admin_reload,
            Self::AdminFullBuff => super::admin::handle_bypass_admin_full_buff,
            Self::AdminRestoreMp => super::admin::handle_bypass_admin_restore_mp,
            Self::AdminGiveItem => super::admin::handle_bypass_admin_give_item,
            Self::AdminGiveSet => super::admin::handle_bypass_admin_give_set,
            Self::AdminGrantNoblesse => super::admin::handle_bypass_admin_grant_noblesse,
            Self::AdminSettleOlympiad => super::admin::handle_bypass_admin_settle_olympiad,
            Self::AdminPetLevel => super::admin::handle_bypass_admin_pet_level,
            Self::AdminCastleOwner => super::admin::handle_bypass_admin_castle_owner,
            Self::ChangeClass => super::admin::handle_bypass_change_class,
            Self::Clan => super::clan::handle_bypass_clan,
            Self::ClanHall => super::clan_hall::handle_bypass_clan_hall,
            Self::CastleSiege => super::siege::siege_bypass,
            Self::CastleChamberlain => super::siege::chamberlain_bypass,
            Self::CastleMassTp => super::siege::mass_teleporter_bypass,
            Self::Manor => super::manor::handle_bypass_manor,
            Self::SevenSigns => super::seven_signs::seven_signs_bypass,
            Self::Arena => super::arena::handle_bypass_arena,
            Self::Fisherman => super::fishing::handle_bypass_fisherman,
            Self::Rift => super::rift::handle_bypass_rift,
            Self::Olympiad => super::olympiad::handle_bypass_olympiad,
            Self::Henna => handle_bypass_henna_draw,
            Self::HennaRemove => handle_bypass_henna_remove,
            Self::Adventurer => handle_bypass_adventurer,
            Self::AutoClassMaster => super::admin::handle_bypass_auto_class_master,
            Self::EnchantSkillList => super::skill_enchant::handle_bypass_enchant_skill_list,
            Self::BbsHome
            | Self::BbsFav
            | Self::BbsAddFav
            | Self::BbsLoc
            | Self::BbsClan
            | Self::BbsClanAnnounceWriteForm
            | Self::BbsClanAdmin
            | Self::BbsClanMailWriteForm
            | Self::BbsMemo
            | Self::BbsMail
            | Self::BbsFriends => super::client_requests::handle_bypass_bbs,
            Self::MonRaceBuy => super::monrace::handle_bypass_monrace,
            Self::Recipe => super::craft::handle_bypass_recipe,
            Self::RecipeNpc => super::craft::handle_bypass_recipe_npc,
            Self::AdminGmDuty => super::client_requests::handle_bypass_admin_gm_duty,
            Self::PetitionGm => super::client_requests::handle_bypass_petition_gm,
            Self::BoatBuyTicket => super::vehicles::handle_bypass_boat_buy_ticket,
            Self::AdminBoat => super::vehicles::handle_bypass_admin_boat,
            Self::SkillLearn => super::skills_list::handle_bypass_skill_learn,
            Self::Subclass => super::subclass::handle_bypass_subclass,
            Self::NewbieBuff => handle_bypass_newbie_buff,
            #[cfg(feature = "bots")]
            Self::CompanionControl => super::bots::companions::panel::handle,
            #[cfg(feature = "bots")]
            Self::NativePartyHub | Self::SiegeTactics | Self::NativeParty
            | Self::NativeFinder | Self::NativeFriends | Self::NativeStatus
            | Self::BotStatus | Self::BotPath | Self::BotFriends | Self::BotParty => super::party::command::panel::handle,
        }
    }
}

#[inline]
pub(super) fn lookup_bypass(command: &str) -> Option<BypassHandler> {
    BypassCommand::parse(command).map(BypassCommand::handler)
}

/// Proximity and session guards shared by the two Giran item services.
pub(super) fn nearby_item_service(state: &WorldState, conn: u64, service: u32) -> Option<(i64, u32)> {
    let (npc, template) = teleport::has_nearby_talk_npc(state, conn)?;
    if template != service {
        return None;
    }
    let s = state.sessions.get(&conn)?;
    let actor = s.actor.as_ref()?;
    let me = state
        .hot_world
        .get_entity(u32::try_from(actor.char_id).ok()?)?;
    let station = state.hot_world.get_entity(npc)?;
    let dx = f64::from(me.x) - f64::from(station.x);
    let dy = f64::from(me.y) - f64::from(station.y);
    if dx * dx + dy * dy > 200. * 200.
        || (me.z - station.z).abs() > 200.
        || me.flags & FLAG_COMBAT != 0
        || s.combat.active_cast.is_some()
        || s.combat.swing_end_ms > state.wall_clock.now_ms()
        || actor.private_store_type != 0
        || s.active_trade.is_some()
        || s.active_merchant_trade.is_some()
        || s.active_enchant_item.is_some()
        || olympiad::is_olympiad_locked(state, actor.char_id)
    {
        return None;
    }
    Some((actor.char_id, npc))
}

/// Validates a bypass command prefix (`SAFE_BYPASS_COMMAND = /^[A-Za-z0-9_-]+$/`).
#[inline]
pub(super) fn is_safe_bypass_command(command: &str) -> bool {
    !command.is_empty()
        && command
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// Validates an HTML target relative path (`SAFE_HTML_TARGET = /^[A-Za-z0-9_-]+(?:\/[A-Za-z0-9_-]+)*$/`).
#[inline]
pub(super) fn is_safe_html_target(target: &str) -> bool {
    !target.is_empty()
        && target.split('/').all(|seg| {
            !seg.is_empty()
                && seg
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        })
}

/// Escapes HTML special characters mirroring `HtmlKit.esc`.
pub(super) fn html_esc(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(ch),
        }
    }
    out
}

/// Formats `<a action="bypass [-h] ..."><font color="...">label</font></a>` (`HtmlKit.link`).
#[allow(dead_code)]
pub(super) fn html_link(label: &str, command: &str, color: &str, hide: bool) -> String {
    let prefix = if hide { "bypass -h" } else { "bypass" };
    format!(
        r#"<a action="{prefix} {}"><font color="{color}">{}</font></a>"#,
        html_esc(command),
        html_esc(label),
    )
}

/// Replaces `%key%` placeholders in an HTML template from `(key, value)` pairs.
#[allow(dead_code)]
pub(super) fn substitute_placeholders(template: &str, vars: &[(&str, &str)]) -> String {
    let mut out = template.to_string();
    for &(key, val) in vars {
        let token = format!("%{key}%");
        if out.contains(&token) {
            out = out.replace(&token, val);
        }
    }
    out
}

/// Case-insensitive `</body>` replacement helper mirroring `html.replace(/<\/body>/i, ...)`.
pub(super) fn inject_before_body_end(html: &str, fragment_with_closing_body: &str) -> String {
    if let Some(idx) = find_ascii_case_insensitive(html, "</body>") {
        let mut out = String::with_capacity(html.len() + fragment_with_closing_body.len());
        out.push_str(&html[..idx]);
        out.push_str(fragment_with_closing_body);
        out.push_str(&html[idx + "</body>".len()..]);
        out
    } else {
        html.to_string()
    }
}

fn find_ascii_case_insensitive(haystack: &str, needle: &str) -> Option<usize> {
    let h = haystack.as_bytes();
    let n = needle.as_bytes();
    if n.is_empty() || n.len() > h.len() {
        return None;
    }
    for i in 0..=h.len() - n.len() {
        if h[i..i + n.len()].eq_ignore_ascii_case(n) {
            return Some(i);
        }
    }
    None
}

/// Preserves or injects the NPC's `<a action="bypass -h html <npcId>-quest">Quest</a>` link (`NpcTalk.withQuestLink`).
pub(super) fn with_quest_link(html: &str, npc_self_id: u32) -> String {
    let exact = format!(r#"action="bypass -h html {npc_self_id}-quest""#);
    if html.contains(&exact) {
        return html.to_string();
    }
    let replacement = format!(r#"<a action="bypass -h html {npc_self_id}-quest">Quest</a>"#);
    if let Some((start, end)) = find_authored_quest_link(html) {
        let mut out = String::with_capacity(html.len() + replacement.len());
        out.push_str(&html[..start]);
        out.push_str(&replacement);
        out.push_str(&html[end..]);
        return out;
    }
    inject_before_body_end(html, &format!("{replacement}<br>\n</body>"))
}

fn find_authored_quest_link(html: &str) -> Option<(usize, usize)> {
    const PREFIX: &str = r#"<a action="bypass -h html "#;
    const SUFFIX: &str = r#"">Quest</a>"#;
    let lower = html.to_ascii_lowercase();
    let mut search_from = 0;
    while let Some(rel) = lower[search_from..].find(PREFIX) {
        let start = search_from + rel;
        let target_start = start + PREFIX.len();
        if let Some(end_rel) = lower[target_start..].find(SUFFIX) {
            let target = &lower[target_start..target_start + end_rel];
            let is_quest_target = target == "noquest"
                || target
                    .strip_suffix("-quest")
                    .is_some_and(|digits| !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()));
            if is_quest_target {
                return Some((start, target_start + end_rel + SUFFIX.len()));
            }
        }
        search_from = target_start;
    }
    None
}

fn handle_bypass_henna_draw(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    _parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
) {
    super::henna::dispatch_henna_list(runtime, state, conn_id, outbound);
}

const NEWBIE_GUIDE_NPC_IDS: &[u32] = &[
    7009, 7019, 7131, 7400, 7530, 7575, 7598, 7599, 7600, 7601, 7602,
];
const NEWBIE_BUFF_MAX_LEVEL: i32 = 25;

fn handle_bypass_newbie_buff(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((char_id, level, talk)) = state.sessions.get(&conn_id).and_then(|s| {
        if s.phase != ConnPhase::InWorld {
            return None;
        }
        let actor = s.actor.as_ref()?;
        Some((actor.char_id, actor.level, s.active_npc_talk.clone()))
    }) else {
        return;
    };
    let Some(talk) = talk else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    if !NEWBIE_GUIDE_NPC_IDS.contains(&talk.self_id)
        || super::teleport::has_nearby_talk_npc(state, conn_id)
            != Some((talk.object_id, talk.self_id))
        || super::olympiad::is_olympiad_locked(state, char_id)
    {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }
    if super::teleport::refuse_karma_town_service(
        &runtime.world_data,
        state,
        conn_id,
        talk.object_id,
        outbound,
    ) {
        return;
    }
    if level > NEWBIE_BUFF_MAX_LEVEL {
        let speak = l2_c4_protocol::game_responses::encode_speak(
            talk.object_id as i32,
            CHAT_ALL,
            &talk.name,
            "Your level is too high! I can only help adventurers level 25 or lower.",
        );
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &speak, outbound);
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }
    let buff_type = parts.get(1).copied().unwrap_or("");
    let now_ms = state.wall_clock.now_ms();
    if buff_type == "heal" {
        let Some(snap) = state.hot_world.get_entity(char_id as u32) else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };
        let _ = state.hot_world.set_vitals(
            char_id as u32,
            snap.max_hp,
            snap.max_hp,
            snap.max_mp,
            snap.max_mp,
            snap.cp,
            snap.max_cp,
        );
        if let Ok(mut st) = runtime.store.lock()
            && let Some(ch) = st.character_by_id(char_id)
        {
            let _ = st.record_vitals(
                char_id,
                f64::from(snap.max_hp),
                ch.max_hp,
                f64::from(snap.max_mp),
                ch.max_mp,
                f64::from(snap.cp),
                true,
            );
        }
        super::effects::refresh_player_after_effect_change(
            &runtime.world_data,
            &runtime.store,
            state,
            conn_id,
            now_ms,
            true,
            outbound,
        );
        let speak = l2_c4_protocol::game_responses::encode_speak(
            talk.object_id as i32,
            CHAT_ALL,
            &talk.name,
            "Your HP and MP have been fully restored.",
        );
        queue_send(&mut state.sessions, conn_id, &speak, outbound);
        return;
    }
    let (skill_id, skill_level, msg) = match buff_type {
        "windwalk" => (1204u32, 2i32, "Bestowed Wind Walk! May the wind guide your steps."),
        "shield" => (1040u32, 3i32, "Bestowed Shield! May your defenses be unbreakable."),
        "haste" => (1086u32, 2i32, "Bestowed Haste! Strike with the speed of lightning."),
        _ => {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
    };
    let Some(effect) =
        super::admin::build_admin_buff_effect(&runtime.world_data, skill_id, skill_level, now_ms)
    else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    let mut next_seq = state.npc_world.next_effect_seq;
    let effects_json = if let Some(s) = state.sessions.get_mut(&conn_id) {
        let _ = super::effects::apply_to_store(&mut s.effects, &mut next_seq, effect, now_ms);
        s.next_effect_expiry_ms = super::effects::next_expiry_ms(&s.effects);
        super::effects::serialize_effects_json(&s.effects, now_ms)
    } else {
        return;
    };
    state.npc_world.next_effect_seq = next_seq;
    if let Ok(mut st) = runtime.store.lock() {
        let _ = st.save_character_effects(char_id, &effects_json);
    }
    super::effects::refresh_player_after_effect_change(
        &runtime.world_data,
        &runtime.store,
        state,
        conn_id,
        now_ms,
        true,
        outbound,
    );
    let speak = l2_c4_protocol::game_responses::encode_speak(
        talk.object_id as i32,
        CHAT_ALL,
        &talk.name,
        msg,
    );
    queue_send(&mut state.sessions, conn_id, &speak, outbound);
}

fn handle_bypass_henna_remove(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    _parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
) {
    super::henna::dispatch_henna_remove_list(runtime, state, conn_id, outbound);
}

fn handle_bypass_adventurer(
    _runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((char_id, has_trade, talk)) = state.sessions.get(&conn_id).and_then(|s| {
        if s.phase != ConnPhase::InWorld {
            return None;
        }
        let actor = s.actor.as_ref()?;
        Some((actor.char_id, s.active_trade.is_some(), s.active_npc_talk.clone()?))
    }) else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    let is_valid_npc = state
        .npc_world
        .npcs
        .get(&talk.object_id)
        .is_some_and(|npc| !npc.dead && npc.template.kind == "Adventurer");
    if !is_valid_npc
        || has_trade
        || super::teleport::has_nearby_talk_npc(state, conn_id)
            != Some((talk.object_id, talk.self_id))
        || super::olympiad::is_olympiad_locked(state, char_id)
    {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }
    if parts.len() == 2 && parts[1] == "quest-info" {
        super::GameRuntime::send_ex_show_quest_info(state, conn_id, outbound);
        return;
    }
    let mut alive_raids = 0usize;
    for npc in state.npc_world.npcs.values() {
        if !npc.dead && npc.template.raid_boss {
            alive_raids += 1;
        }
    }
    let html = format!(
        "<html><body>Adventurer Guildsman:<br>Welcome, adventurer! Here you can track raid boss activity and find quests suited to your level.<br><br>Active Raid Bosses in the world: <font color=\"LEVEL\">{alive_raids}</font><br><br><a action=\"bypass -h adventurer quest-info\">Quest Information</a></body></html>"
    );
    send_npc_html(&mut state.sessions, conn_id, talk.object_id, &html, outbound);
}

/// Sends `NpcHtml` (0x0f) followed by `ActionFailed` (0x25) to terminate the C4 client interaction.
pub(super) fn send_npc_html(
    sessions: &mut HashMap<u64, ConnSession>,
    conn_id: u64,
    npc_object_id: u32,
    html: &str,
    outbound: &mut Vec<OutboundCmd>,
) {
    let char_count = html.encode_utf16().count();
    let safe_html = if char_count > MAX_NPC_HTML_CHARS {
        OVERSIZED_HTML_FALLBACK
    } else {
        html
    };
    let html_pkt = encode_npc_html(npc_object_id as i32, safe_html);
    let fail_pkt = encode_action_failed();
    queue_send(sessions, conn_id, &html_pkt, outbound);
    queue_send(sessions, conn_id, &fail_pkt, outbound);
}

fn clear_active_windows(session: &mut ConnSession) {
    session.crystal_offer = None;
    session.active_skill_trainer = None;
    session.active_admin_panel = false;
    session.active_npc_shop = None;
    session.active_npc_sell_shop = None;
    session.active_warehouse = None;
    session.active_multisell = None;
    session.viewed_manufacture_crafter = None;
}

/// Opens the greeting / service dialog for a non-attackable NPC (`NpcTalk.js`).
pub(super) fn on_npc_talk(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    npc_object_id: u32,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((npc_self_id, npc_name, npc_title, npc_kind, npc_dead)) = state
        .npc_world
        .npcs
        .get(&npc_object_id)
        .map(|npc| {
            (
                npc.template.self_id,
                npc.template.name.clone(),
                npc.template.title.clone(),
                npc.template.kind.clone(),
                npc.dead,
            )
        })
    else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };

    if npc_dead {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }

    let is_warehouse = super::warehouse::is_warehouse_npc_talk(npc_self_id, &npc_title);

    if let Some(session) = state.sessions.get_mut(&conn_id) {
        if session.phase != ConnPhase::InWorld || session.actor.is_none() {
            return;
        }
        clear_active_windows(session);
        session.active_npc_talk = Some(ActiveNpcTalk {
            self_id: npc_self_id,
            object_id: npc_object_id,
            name: npc_name.clone(),
            title: npc_title.clone(),
        });
    } else {
        return;
    }

    if npc_self_id == super::giran_mammon::NPC {
        super::giran_mammon::open(world_data, store, state, conn_id, outbound);
        return;
    }
    if npc_self_id == super::crystal_station::NPC {
        super::crystal_station::open(world_data, store, state, conn_id, outbound);
        return;
    }

    if super::siege::castle_service_npc_talk(
        world_data,
        store,
        state,
        conn_id,
        npc_object_id,
        npc_self_id,
        outbound,
    ) {
        return;
    }

    if super::seven_signs::seven_signs_npc_talk(
        world_data,
        store,
        state,
        conn_id,
        npc_object_id,
        npc_self_id,
        &npc_name,
        outbound,
    ) {
        return;
    }

    if super::arena::on_npc_talk_arena(state, conn_id, npc_object_id, npc_self_id, outbound) {
        return;
    }

    if super::fishing::on_npc_talk_fisherman(state, conn_id, npc_object_id, npc_self_id, outbound) {
        return;
    }

    if super::vehicles::on_npc_talk_wharf(state, conn_id, npc_object_id, npc_self_id, outbound) {
        return;
    }

    if super::rift::on_npc_talk_rift(state, conn_id, npc_object_id, npc_self_id, outbound) {
        return;
    }
    if super::sepulchers::on_npc_talk_sepulcher(world_data, store, state, conn_id, npc_object_id, npc_self_id, outbound) { return; }

    if super::olympiad::on_npc_talk_olympiad(
        store,
        state,
        conn_id,
        npc_object_id,
        npc_self_id,
        outbound,
    ) {
        return;
    }

    if super::siege::siege_npc_talk(store, state, conn_id, npc_object_id, npc_self_id, outbound) {
        return;
    }

    if super::clan_hall::on_npc_talk_clan_hall(
        world_data,
        store,
        state,
        conn_id,
        npc_object_id,
        npc_self_id,
        outbound,
    ) {
        return;
    }

    if super::manor::on_npc_talk_manor(
        world_data,
        store,
        state,
        conn_id,
        npc_object_id,
        npc_self_id,
        outbound,
    ) {
        return;
    }

    if super::monrace::on_npc_talk_monrace(state, conn_id, npc_object_id, npc_self_id, outbound) {
        return;
    }

    if super::teleport::on_npc_talk_teleport(
        world_data,
        store,
        state,
        conn_id,
        npc_object_id,
        npc_self_id,
        outbound,
    ) {
        return;
    }

    let has_npc_shop = i32::try_from(npc_self_id)
        .is_ok_and(|id| !npc_shop_buy_lists::fetch_for_npc(id).is_empty())
        && !super::shop::is_restricted_shop_blocked(
            world_data,
            store,
            state,
            conn_id,
            npc_self_id,
        );
    let has_multisell = !multisell::fetch_for_npc(npc_self_id).is_empty();
    let is_dual_sword = multisell::is_dual_sword_smith(npc_self_id);
    let is_blacksmith = is_dual_sword || super::multisell::is_blacksmith_npc(&npc_kind, &npc_title);
    let is_merchant = is_merchant_npc(&npc_kind, &npc_title, is_warehouse, is_blacksmith);
    let is_guild_master = super::admin::is_guild_master_npc(&npc_kind, &npc_title);
    let is_temple_priest = super::admin::is_temple_priest(npc_self_id);
    let is_extra_skill_trainer = super::admin::is_extra_skill_trainer(npc_self_id);
    let has_service_html_bypass = world_data
        .html_pages
        .get(&npc_self_id.to_string())
        .is_some_and(|h| html_has_service_bypass(h));
    let has_quest = super::quests::handles_npc(npc_self_id);
    // Only allow DirectTalk to open a quest directly for non-core-service NPCs
    // when the player has an active ("started") quest there; unstarted/ineligible/
    // completed quests remain reachable via the explicit Quest link so players
    // never see false quest refusals on a normal NPC click.
    let has_core_service = has_npc_shop
        || is_merchant
        || has_multisell
        || is_blacksmith
        || is_warehouse
        || has_service_html_bypass
        || is_guild_master
        || is_temple_priest
        || is_extra_skill_trainer;
    let has_quest_dialog = if !has_core_service && has_quest {
        super::quests::has_started_quest_at_npc(store, state, conn_id, npc_self_id)
    } else {
        false
    };
    let service = PrimaryServiceFlags {
        has_npc_shop: has_npc_shop || is_merchant,
        has_multisell: has_multisell || is_blacksmith,
        is_temple_priest: is_temple_priest || is_extra_skill_trainer || is_guild_master,
        is_warehouse,
        has_service_html_bypass,
        is_blacksmith_service: is_blacksmith,
    };
    let route = decide_npc_dialog_route(NpcDialogFacts {
        click: NpcClickKind::DirectTalk,
        service,
        npc_handles_quest: has_quest,
        has_quest_dialog,
    });

    match route {
        NpcDialogRoute::Warehouse { quest_link } => {
            let has_clan = state
                .sessions
                .get(&conn_id)
                .and_then(|s| s.actor.as_ref())
                .is_some_and(|a| a.clan_id > 0);
            let is_freightman = super::warehouse::is_freightman_npc_talk(&npc_title);
            super::warehouse::show_warehouse_talk(
                &mut state.sessions,
                conn_id,
                npc_object_id,
                npc_self_id,
                quest_link,
                has_clan,
                is_freightman,
                outbound,
            );
        }
        NpcDialogRoute::QuestDirect => {
            if !super::quests::on_talk(
                world_data,
                store,
                state,
                conn_id,
                npc_self_id,
                npc_object_id,
                outbound,
            ) {
                show_default_talk(
                    world_data,
                    &mut state.sessions,
                    conn_id,
                    npc_object_id,
                    npc_self_id,
                    &npc_name,
                    &npc_title,
                    &npc_kind,
                    has_quest,
                    has_npc_shop || is_merchant,
                    is_blacksmith,
                    is_guild_master,
                    outbound,
                );
            }
        }
        NpcDialogRoute::DefaultGreeting { quest_link } => {
            show_default_talk(
                world_data,
                &mut state.sessions,
                conn_id,
                npc_object_id,
                npc_self_id,
                &npc_name,
                &npc_title,
                &npc_kind,
                quest_link,
                has_npc_shop || is_merchant,
                is_blacksmith,
                is_guild_master,
                outbound,
            );
        }
        NpcDialogRoute::NoQuestRefusal => {
            // Unreachable for DirectTalk (proven in C4Spec.Proofs.QuestRuntime).
            show_default_talk(
                world_data,
                &mut state.sessions,
                conn_id,
                npc_object_id,
                npc_self_id,
                &npc_name,
                &npc_title,
                &npc_kind,
                has_quest,
                has_npc_shop || is_merchant,
                is_blacksmith,
                is_guild_master,
                outbound,
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn show_default_talk(
    world_data: &LoadedWorldData,
    sessions: &mut HashMap<u64, ConnSession>,
    conn_id: u64,
    npc_object_id: u32,
    npc_self_id: u32,
    npc_name: &str,
    npc_title: &str,
    npc_kind: &str,
    quest_link: bool,
    has_npc_shop: bool,
    is_blacksmith: bool,
    is_guild_master: bool,
    outbound: &mut Vec<OutboundCmd>,
) {
    let key = npc_self_id.to_string();
    let mut html = match world_data.html_pages.get(&key) {
        Some(page) => page.clone(),
        None => default_greeting_html(
            npc_self_id,
            npc_name,
            npc_title,
            npc_kind,
            has_npc_shop,
            is_blacksmith,
            is_guild_master,
        ),
    };

    if has_npc_shop && !html.to_ascii_lowercase().contains("buy-shop") {
        html = inject_before_body_end(
            &html,
            r#"<br><a action="bypass -h buy-shop npc">Buy</a><br><a action="bypass -h sell-shop">Sell</a><br></body>"#,
        );
    }

    if is_blacksmith {
        let lower_html = html.to_ascii_lowercase();
        let dual_link = format!("multisell {npc_self_id}");
        if !lower_html.contains(&dual_link) {
            html = inject_before_body_end(
                &html,
                &format!(
                    r#"<br><a action="bypass -h multisell {npc_self_id}">Forge Dual Swords</a><br>Bring two unequipped +0 swords for the combination.<br></body>"#
                ),
            );
        }
        let exch_list = multisell::BLACKSMITH_D_EXCHANGE_LIST_ID;
        let exch_link = format!("multisell {exch_list}");
        if !html.to_ascii_lowercase().contains(&exch_link) {
            html = inject_before_body_end(
                &html,
                &format!(
                    r#"<br><a action="bypass -h multisell {exch_list}">Exchange D-grade weapons (keep enchant)</a><br></body>"#
                ),
            );
        }
    }

    if is_guild_master && !html.to_ascii_lowercase().contains("change-class") {
        html = inject_before_body_end(
            &html,
            r#"<br><a action="bypass -h change-class menu">Listen to information about class transfer</a><br><a action="bypass -h clan menu">Clan</a><br></body>"#,
        );
    }

    let is_trainer = super::admin::is_skill_trainer_npc(npc_kind, npc_title)
        || super::admin::is_temple_priest(npc_self_id)
        || super::admin::is_extra_skill_trainer(npc_self_id);
    if is_trainer && !html.to_ascii_lowercase().contains("bypass -h skill-learn") {
        html = inject_before_body_end(
            &html,
            r#"<br><a action="bypass -h skill-learn">Learn skills</a><br></body>"#,
        );
    }

    if super::skill_enchant::is_extra_skill_enchant_npc(npc_self_id)
        && !html.to_ascii_lowercase().contains("bypass -h enchant-skill-list")
    {
        html = inject_before_body_end(
            &html,
            r#"<br><a action="bypass -h enchant-skill-list">Enchant skills</a><br></body>"#,
        );
    }

    let is_sub_master = super::admin::is_subclass_master_npc(npc_self_id, npc_kind, npc_title);
    if is_sub_master && !html.to_ascii_lowercase().contains("bypass -h subclass") {
        html = inject_before_body_end(
            &html,
            r#"<br><a action="bypass -h subclass menu">Sub Class</a><br></body>"#,
        );
    }

    if npc_kind == "Adventurer" && !html.to_ascii_lowercase().contains("bypass -h adventurer") {
        html = inject_before_body_end(
            &html,
            r#"<br><a action="bypass -h adventurer">Raid Boss &amp; Quest Information</a><br></body>"#,
        );
    }

    if quest_link {
        html = with_quest_link(&html, npc_self_id);
    }

    send_npc_html(sessions, conn_id, npc_object_id, &html, outbound);
}

fn handle_bypass_html(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(target) = parts.get(1).copied() else {
        return;
    };
    let Some((active_talk, fallback_actor_id)) = state.sessions.get(&conn_id).and_then(|s| {
        let actor = s.actor.as_ref()?;
        Some((s.active_npc_talk.clone(), actor.char_id as u32))
    }) else {
        return;
    };

    if let Some(digits) = target.strip_suffix("-quest") {
        if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) {
            if let Some(talk) = active_talk.as_ref() {
                if digits.parse::<u32>().ok() == Some(talk.self_id) {
                    let has_talk = super::quests::has_talk(
                        &runtime.store,
                        state,
                        conn_id,
                        talk.self_id,
                    );
                    let route = decide_npc_dialog_route(NpcDialogFacts {
                        click: NpcClickKind::QuestLink,
                        service: PrimaryServiceFlags::default(),
                        npc_handles_quest: super::quests::handles_npc(talk.self_id),
                        has_quest_dialog: has_talk,
                    });
                    if matches!(route, NpcDialogRoute::QuestDirect)
                        && super::quests::on_talk(
                            &runtime.world_data,
                            &runtime.store,
                            state,
                            conn_id,
                            talk.self_id,
                            talk.object_id,
                            outbound,
                        )
                    {
                        return;
                    }
                    send_npc_html(
                        &mut state.sessions,
                        conn_id,
                        talk.object_id,
                        NOQUEST_FALLBACK_HTML,
                        outbound,
                    );
                    return;
                }
            }
        }
    }

    if !is_safe_html_target(target) {
        return;
    }

    let Some(html) = super::admin::load_admin_html_live(
        &state.sim.config.data_dir,
        &runtime.world_data,
        target,
    ) else {
        return;
    };
    let dialog_id = active_talk
        .as_ref()
        .map(|t| t.object_id)
        .unwrap_or(fallback_actor_id);
    send_npc_html(&mut state.sessions, conn_id, dialog_id, &html, outbound);
}

impl GameRuntime {
    /// Handles `RequestLinkHtml` (`0x20`): serves safe HTML pages only (never bypasses).
    pub(super) fn on_request_link_html(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        raw_link: &str,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some((active_talk, fallback_actor_id)) = state
            .sessions
            .get(&conn_id)
            .filter(|s| s.phase == ConnPhase::InWorld)
            .and_then(|s| {
                let actor = s.actor.as_ref()?;
                Some((s.active_npc_talk.clone(), actor.char_id as u32))
            })
        else {
            return;
        };
        let trimmed = raw_link.trim();
        let target = trimmed
            .strip_suffix(".html")
            .or_else(|| trimmed.strip_suffix(".htm"))
            .unwrap_or(trimmed);
        if !is_safe_html_target(target) {
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
            return;
        }
        let Some(html) = self.world_data.html_pages.get(target) else {
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
            return;
        };
        let dialog_id = active_talk
            .as_ref()
            .map(|t| t.object_id)
            .unwrap_or(fallback_actor_id);
        send_npc_html(&mut state.sessions, conn_id, dialog_id, html, outbound);
    }

    /// Routes `RequestBypassToServer` (`HtmlLink`, opcode `0x21`) through [`BypassCommand`].
    pub(super) fn on_html_link(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        link: &str,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let is_in_world = state
            .sessions
            .get(&conn_id)
            .is_some_and(|s| s.phase == ConnPhase::InWorld && s.actor.is_some());
        if !is_in_world {
            return;
        }

        let parts: Vec<&str> = link.split(' ').collect();
        let Some(&cmd) = parts.first() else {
            return;
        };
        if cmd.is_empty() || !is_safe_bypass_command(cmd) {
            return;
        }
        if cmd == "sepulcher" {
            super::sepulchers::handle_bypass_sepulcher(self, state, conn_id, &parts, outbound);
            return;
        }

        let Some(handler) = lookup_bypass(cmd) else {
            return;
        };
        handler(self, state, conn_id, &parts, outbound);
    }
}

#[cfg(test)]
mod tests {
    mod station;
    mod giran;
    use super::*;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};
    use l2_c4_protocol::PacketReader;

    static TEST_TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

    struct LocalTempDir {
        path: PathBuf,
    }

    impl LocalTempDir {
        fn new(tag: &str) -> Self {
            let seq = TEST_TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "l2_npc_dialog_test_{tag}_{}_{}",
                std::process::id(),
                seq
            ));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).expect("create temp dir");
            Self { path }
        }
    }

    impl Drop for LocalTempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }

    fn test_runtime_with_real_data() -> (LocalTempDir, GameRuntime, u64, u32) {
        let data_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data = Arc::new(LoadedWorldData::load_from_dir(&data_dir).expect("load data"));
        let temp = LocalTempDir::new("npc_dialog");
        let (mut store, _) = WorldStore::open(&temp.path.join("world.sqlite")).unwrap();
        store.set_world_data(Arc::clone(&world_data));
        store
            .ensure_account("headless_1", "test")
            .expect("create account");
        let store = Arc::new(Mutex::new(store));
        let wall_clock = WallClock::new();
        let start_ms = wall_clock.now_ms();
        let initial_world = WorldState {
            sim: WorldSim::default(),
            sessions: HashMap::new(),
            char_to_conn: HashMap::new(),
            hot_world: HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            aoi_grid: SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            npc_world: NpcWorld::new(start_ms),
            ground_items: GroundItemWorld::new(),
            geodata: geodata::NativeGeodata::new(std::path::PathBuf::new()),
            arena_duel: None,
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
        let runtime = GameRuntime {
            opts: GameServerOptions::default(),
            world_data,
            store,
            admissions: SessionAdmissionBook::new(),
            state: Mutex::new(initial_world),
            tcp: Mutex::new(None),
            tick_stop: (Mutex::new(false), Condvar::new()),
            perf: Default::default(),
        };

        let mut state = runtime.state.lock().unwrap();
        let conn_id = 1u64;
        state
            .sessions
            .insert(conn_id, ConnSession::new([0u8; 8]));

        // Spawn Trader Lector (7001) and place Human Fighter near him.
        let lector_tmpl = Arc::clone(runtime.world_data.npc_templates.get(&7001).expect("Lector"));
        let lector_id = state.npc_world.allocate_id();
        let lector_x = -86385;
        let lector_y = 243267;
        let lector_z = -3717;
        let _ = state.hot_world.upsert_entity(EntitySpec {
            entity_id: lector_id,
            flags: l2_hot_world_core::FLAG_ALIVE | l2_hot_world_core::FLAG_NPC,
            hp: lector_tmpl.max_hp as f32,
            max_hp: lector_tmpl.max_hp as f32,
            mp: lector_tmpl.max_mp as f32,
            max_mp: lector_tmpl.max_mp as f32,
            cp: 0.0,
            max_cp: 0.0,
            hp_regen: 1.0,
            mp_regen: 1.0,
            cp_regen: 0.0,
            x: lector_x as f32,
            y: lector_y as f32,
            z: lector_z as f32,
            move_speed: 80.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        });
        state
            .aoi_grid
            .upsert(lector_id, f64::from(lector_x), f64::from(lector_y));
        state.npc_world.npcs.insert(
            lector_id,
            NpcInstance {
                id: lector_id,
                template: lector_tmpl,
                blueprint: None,
                head: 0,
                dead: false,
                state_run: false,
            show_summon_animation: false,
                state_attack: false,
                combat: None,
                spoil: None,
                sown: None,
                home_x: 0,
                home_y: 0,
                home_z: 0,
            },
        );

        let char_id = {
            let mut st = runtime.store.lock().unwrap();
            let ch = st
                .create_character(NewCharacterSpec {
                    username: "headless_1".to_string(),
                    name: "WireHuman1".to_string(),
                    class_id: 0,
                    race: 0,
                    sex: 0,
                    face: 0,
                    hair: 0,
                    hair_color: 0,
                    level: 5,
                    hp: 80.0,
                    max_hp: 80.0,
                    mp: 30.0,
                    max_mp: 30.0,
                    cp: 32.0,
                    max_cp: 32.0,
                    loc_x: lector_x + 25,
                    loc_y: lector_y,
                    loc_z: lector_z,
                    starter_items: vec![],
                    starter_skills: vec![],
                    starter_shortcuts: vec![],
                })
                .unwrap();
            ch.id
        };
        let (_, view) = {
            let st = runtime.store.lock().unwrap();
            let ch = st.character_by_id(char_id).unwrap();
            build_user_info_and_view(&ch, &runtime.world_data, 0)
        };
        let _ = state.hot_world.upsert_entity(EntitySpec {
            entity_id: char_id as u32,
            flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
            hp: 80.0,
            max_hp: 80.0,
            mp: 30.0,
            max_mp: 30.0,
            cp: 32.0,
            max_cp: 32.0,
            hp_regen: 2.0,
            mp_regen: 1.0,
            cp_regen: 1.0,
            x: (lector_x + 25) as f32,
            y: lector_y as f32,
            z: lector_z as f32,
            move_speed: 115.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        });
        state.char_to_conn.insert(char_id, conn_id);
        let sess = state.sessions.get_mut(&conn_id).unwrap();
        sess.phase = ConnPhase::InWorld;
        sess.username = Some("headless_1".to_string());
        sess.selected_char_id = Some(char_id);
        sess.known_npcs.insert(lector_id);
        sess.actor = Some(view);
        drop(state);
        (temp, runtime, conn_id, lector_id)
    }

    fn extract_packets(outbound: &[OutboundCmd]) -> Vec<Vec<u8>> {
        outbound
            .iter()
            .filter_map(|cmd| match cmd {
                OutboundCmd::Send(_, frame) => unframe_body(frame).ok().map(|b| b.to_vec()),
                _ => None,
            })
            .collect()
    }

    fn decode_npc_html(body: &[u8]) -> (i32, String) {
        assert_eq!(body[0], 0x0f);
        let mut r = PacketReader::new(body);
        let npc_id = r.read_d().unwrap();
        let html = r.read_s().unwrap();
        (npc_id, html)
    }

    #[test]
    fn first_click_selects_and_second_click_opens_npc_html_with_action_failed() {
        let (_temp, runtime, conn_id, lector_id) = test_runtime_with_real_data();
        let mut state = runtime.state.lock().unwrap();

        // First click: DestSelected (0xa6) + StatusUpdate (0x0e), no NpcHtml.
        let mut out1 = Vec::new();
        runtime.on_action(&mut state, conn_id, lector_id as i32, &mut out1);
        let pkts1 = extract_packets(&out1);
        assert_eq!(
            pkts1.iter().map(|p| p[0]).collect::<Vec<_>>(),
            vec![0xa6, 0x0e]
        );
        assert!(state.sessions.get(&conn_id).unwrap().active_npc_talk.is_none());

        // Second click: NpcHtml (0x0f) + ActionFailed (0x25).
        let mut out2 = Vec::new();
        runtime.on_action(&mut state, conn_id, lector_id as i32, &mut out2);
        let pkts2 = extract_packets(&out2);
        assert_eq!(
            pkts2.iter().map(|p| p[0]).collect::<Vec<_>>(),
            vec![0x0f, 0x25]
        );
        let (npc_id, html) = decode_npc_html(&pkts2[0]);
        assert_eq!(npc_id, lector_id as i32);
        assert!(html.contains("Trader Lector:"));
        assert!(html.contains(r#"bypass -h buy-shop npc"#));
        assert_eq!(
            state
                .sessions
                .get(&conn_id)
                .unwrap()
                .active_npc_talk
                .as_ref()
                .unwrap()
                .self_id,
            7001
        );
    }

    #[test]
    fn talk_approach_triggers_npc_html_when_out_of_range() {
        let (_temp, runtime, conn_id, lector_id) = test_runtime_with_real_data();
        let mut state = runtime.state.lock().unwrap();
        let player_id = state
            .sessions
            .get(&conn_id)
            .unwrap()
            .actor
            .as_ref()
            .unwrap()
            .char_id as u32;
        // Move player 200 units away from Lector (outside TALK_RANGE=150 + radii).
        let _ = state
            .hot_world
            .set_position(player_id, -86185.0, 243267.0, -3717.0);

        let mut out1 = Vec::new();
        runtime.on_action(&mut state, conn_id, lector_id as i32, &mut out1);
        let mut out2 = Vec::new();
        runtime.on_action(&mut state, conn_id, lector_id as i32, &mut out2);
        let pkts2 = extract_packets(&out2);
        assert_eq!(pkts2.iter().map(|p| p[0]).collect::<Vec<_>>(), vec![0x60]);
        assert!(state
            .sessions
            .get(&conn_id)
            .unwrap()
            .player_approach
            .is_some_and(|a| a.talk));

        // Step movement until approach completes and dialog opens.
        let mut saw_html = false;
        for step in 1..=96 {
            let _ = state.hot_world.step_movement(1.0 / 32.0, false);
            let mut tick_out = Vec::new();
            tick_combat(
                &runtime.world_data,
                &runtime.store,
                &mut state,
                step * 31,
                &mut tick_out,
            );
            let pkts = extract_packets(&tick_out);
            if pkts.iter().any(|p| p[0] == 0x0f) {
                assert!(pkts.iter().any(|p| p[0] == 0x25));
                saw_html = true;
                break;
            }
        }
        assert!(saw_html, "expected NpcHtml after walking into TALK_RANGE");
    }

    #[test]
    fn dion_counter_merchants_sabrin_and_casey_open_dialog_across_counter() {
        let (_temp, runtime, conn_id, _lector_id) = test_runtime_with_real_data();
        let mut state = runtime.state.lock().unwrap();
        let player_id = state
            .sessions
            .get(&conn_id)
            .unwrap()
            .actor
            .as_ref()
            .unwrap()
            .char_id as u32;

        let spawn_merchant =
            |state: &mut WorldState, self_id: u32, x: i32, y: i32, z: i32| -> u32 {
                let tmpl = Arc::clone(
                    runtime
                        .world_data
                        .npc_templates
                        .get(&self_id)
                        .unwrap_or_else(|| panic!("expected NPC template {self_id}")),
                );
                let oid = state.npc_world.allocate_id();
                let _ = state.hot_world.upsert_entity(EntitySpec {
                    entity_id: oid,
                    flags: l2_hot_world_core::FLAG_ALIVE | l2_hot_world_core::FLAG_NPC,
                    hp: tmpl.max_hp as f32,
                    max_hp: tmpl.max_hp as f32,
                    mp: tmpl.max_mp as f32,
                    max_mp: tmpl.max_mp as f32,
                    cp: 0.0,
                    max_cp: 0.0,
                    hp_regen: 1.0,
                    mp_regen: 1.0,
                    cp_regen: 0.0,
                    x: x as f32,
                    y: y as f32,
                    z: z as f32,
                    move_speed: 80.0,
                    aggro_radius: 0.0,
                    aggro_eligible_at_ms: 0,
                    lod_tier: 0,
                });
                state.aoi_grid.upsert(oid, f64::from(x), f64::from(y));
                state.npc_world.npcs.insert(
                    oid,
                    NpcInstance {
                        id: oid,
                        template: tmpl,
                        blueprint: None,
                        head: 6000,
                        dead: false,
                        state_run: false,
                        show_summon_animation: false,
                        state_attack: false,
                        combat: None,
                        spoil: None,
                        sown: None,
                        home_x: x,
                        home_y: y,
                        home_z: z,
                    },
                );
                oid
            };
        let sabrin_id = spawn_merchant(&mut state, 7060, 17999, 144484, -3046);
        let casey_id = spawn_merchant(&mut state, 7061, 17948, 144560, -3046);
        {
            let sess = state.sessions.get_mut(&conn_id).unwrap();
            sess.known_npcs.insert(sabrin_id);
            sess.known_npcs.insert(casey_id);
        }

        // Exact Dion shop counter-front positions (~68u from Sabrin, ~72u from Casey).
        for (npc_id, expected_name, pos) in [
            (sabrin_id, "Sabrin", (18036.0f32, 144427.0f32, -3048.0f32)),
            (casey_id, "Casey", (18008.0f32, 144600.0f32, -3048.0f32)),
        ] {
            let _ = state.hot_world.set_position(player_id, pos.0, pos.1, pos.2);
            {
                let sess = state.sessions.get_mut(&conn_id).unwrap();
                sess.target_id = None;
                sess.active_npc_talk = None;
                sess.player_approach = None;
            }
            let mut out1 = Vec::new();
            runtime.on_action(&mut state, conn_id, npc_id as i32, &mut out1);
            let mut out2 = Vec::new();
            runtime.on_action(&mut state, conn_id, npc_id as i32, &mut out2);
            let pkts2 = extract_packets(&out2);
            assert_eq!(
                pkts2.iter().map(|p| p[0]).collect::<Vec<_>>(),
                vec![0x0f, 0x25],
                "{expected_name} must open NpcHtml immediately across the Dion shop counter"
            );
            let (_, html) = decode_npc_html(&pkts2[0]);
            assert!(
                html.contains(expected_name),
                "expected {expected_name} in dialog HTML, got: {html}"
            );
        }

        // Positive control: standing 220u away from Sabrin (beyond TALK_RANGE=150 + radii)
        // must NOT open HTML immediately and must initiate approach instead.
        let sabrin_snap = state.hot_world.get_entity(sabrin_id).unwrap();
        let _ = state.hot_world.set_position(
            player_id,
            sabrin_snap.x + 220.0,
            sabrin_snap.y,
            sabrin_snap.z,
        );
        {
            let sess = state.sessions.get_mut(&conn_id).unwrap();
            sess.target_id = None;
            sess.active_npc_talk = None;
            sess.player_approach = None;
        }
        let mut far1 = Vec::new();
        runtime.on_action(&mut state, conn_id, sabrin_id as i32, &mut far1);
        let mut far2 = Vec::new();
        runtime.on_action(&mut state, conn_id, sabrin_id as i32, &mut far2);
        let far_pkts = extract_packets(&far2);
        assert!(
            !far_pkts.iter().any(|p| p[0] == 0x0f),
            "must not open NpcHtml from 220u away before approaching"
        );
        assert!(
            far_pkts.iter().any(|p| p[0] == 0x60)
                && state
                    .sessions
                    .get(&conn_id)
                    .unwrap()
                    .player_approach
                    .is_some_and(|a| a.talk),
            "standing 220u away must emit MoveToPawn (0x60) and set talk approach"
        );
    }

    #[test]
    fn bypass_link_validation_and_html_routing_matches_js_guards() {
        let (_temp, runtime, conn_id, lector_id) = test_runtime_with_real_data();
        let mut state = runtime.state.lock().unwrap();

        // Open Lector talk first so active_npc_talk is set.
        let mut out = Vec::new();
        on_npc_talk(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            conn_id,
            lector_id,
            &mut out,
        );

        // Path traversal and invalid bypass prefixes are rejected silently.
        for bad in [
            "",
            "   ",
            "html ../config/default",
            "html Admin/../7001",
            "html /etc/passwd",
            "../evil cmd",
            "unknown-cmd arg",
        ] {
            let mut bad_out = Vec::new();
            runtime.on_html_link(&mut state, conn_id, bad, &mut bad_out);
            assert!(
                extract_packets(&bad_out).is_empty(),
                "expected no packets for invalid link {bad:?}"
            );
        }

        // Valid relative HTML path succeeds.
        let mut ok_out = Vec::new();
        runtime.on_html_link(&mut state, conn_id, "html Admin/main", &mut ok_out);
        let ok_pkts = extract_packets(&ok_out);
        assert_eq!(
            ok_pkts.iter().map(|p| p[0]).collect::<Vec<_>>(),
            vec![0x0f, 0x25]
        );
        let (_, html) = decode_npc_html(&ok_pkts[0]);
        assert!(html.contains("Admin"));
    }

    #[test]
    fn html_helpers_and_oversized_guard_work() {
        assert_eq!(html_esc(r#"<a "b"&c>"#), "&lt;a &quot;b&quot;&amp;c&gt;");
        assert_eq!(
            substitute_placeholders("Hello %name% (%id%)", &[("name", "Lector"), ("id", "7001")]),
            "Hello Lector (7001)"
        );
        assert!(with_quest_link("<html><body>Hi</body></html>", 7001)
            .contains(r#"<a action="bypass -h html 7001-quest">Quest</a>"#));

        let mut sessions = HashMap::new();
        sessions.insert(1, ConnSession::new([0u8; 8]));
        let mut out = Vec::new();
        let huge = "a".repeat(MAX_NPC_HTML_CHARS + 1);
        send_npc_html(&mut sessions, 1, 77, &huge, &mut out);
        let pkts = extract_packets(&out);
        assert_eq!(pkts.len(), 2);
        let (_, sent) = decode_npc_html(&pkts[0]);
        assert_eq!(sent, OVERSIZED_HTML_FALLBACK);
    }

    #[test]
    fn bypass_command_enum_round_trips_and_rejects_invalid() {
        use std::collections::HashSet;
        let mut seen_names = HashSet::new();
        for &cmd in BypassCommand::ALL {
            let name = cmd.as_str();
            assert!(
                seen_names.insert(name),
                "duplicate BypassCommand string prefix: {name}"
            );
            assert!(
                is_safe_bypass_command(name),
                "BypassCommand prefix failed safe-command check: {name}"
            );
            assert_eq!(
                BypassCommand::parse(name),
                Some(cmd),
                "BypassCommand::parse failed round-trip for {name}"
            );
            let looked_up = lookup_bypass(name).expect("lookup_bypass must return handler");
            assert!(
                std::ptr::fn_addr_eq(looked_up, cmd.handler()),
                "lookup_bypass handler mismatch for {name}"
            );
        }
        assert_eq!(BypassCommand::ALL.len(), 71 + 11 * usize::from(cfg!(feature = "bots")));
        for bad in ["", "unknown", "HTML", "html ", "buy_shop"] {
            assert_eq!(BypassCommand::parse(bad), None, "unexpected match for {bad:?}");
            assert!(lookup_bypass(bad).is_none(), "unexpected handler for {bad:?}");
        }
    }

    fn is_town_service_npc_template(tmpl: &crate::data_loader::NpcTemplate) -> bool {
        if tmpl.is_attackable() || tmpl.raid_boss {
            return false;
        }
        if matches!(
            tmpl.kind.as_str(),
            "Monster"
                | "Boss"
                | "RaidBoss"
                | "GrandBoss"
                | "Minion"
                | "Guard"
                | "Pet"
                | "Summon"
                | "SiegeSummon"
                | "TownPet"
                | "Thing"
                | "Doormen"
                | "Chest"
        ) {
            return false;
        }
        let tl = tmpl.title.to_ascii_lowercase();
        let kl = tmpl.kind.to_ascii_lowercase();
        matches!(
            kl.as_str(),
            "merchant"
                | "warehousekeeper"
                | "warehouse"
                | "blacksmith"
                | "teleporter"
                | "trainer"
                | "villagemaster"
                | "symbolmaker"
                | "manormanager"
                | "olympiadmanager"
                | "fisherman"
                | "petmanager"
                | "sevensignspriest"
        ) || tl.contains("trader")
            || tl.contains("grocer")
            || tl.contains("merchant")
            || tl.contains("seller")
            || tl.contains("peddler")
            || tl.contains("warehouse")
            || tl.contains("freightman")
            || tl.contains("blacksmith")
            || tl.contains("gatekeeper")
            || tl.contains("teleporter")
            || tl.contains("master")
            || tl.contains("magister")
            || tl.contains("priest")
            || tl.contains("prefect")
            || tl.contains("seer")
            || tl.contains("head blacksmith")
            || tl.contains("symbol maker")
            || tl.contains("manor manager")
            || tl.contains("olympiad")
            || tl.contains("pet manager")
            || tl.contains("fishing")
            || tl.contains("adventurer")
            || tl.contains("newbie guide")
            || tl.contains("auction")
            || tl.contains("harbor")
            || tl.contains("wharf")
            || tl.contains("spellbook")
            || tl.contains("blueprint")
            || tl.contains("mineral")
            || tl.contains("magic")
            || tl.contains("armor")
            || tl.contains("weapon")
            || tl.contains("accessory")
            || tl.contains("guild")
    }

    #[test]
    fn exhaustive_town_service_npc_counter_reachability_in_real_geodata() {
        let data_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let geo_dir = data_dir.join("Geodata");
        // data/Geodata is gitignored and absent in CI checkouts; run the full
        // 443-NPC real-.l2j sweep whenever local geodata is present.
        if !geo_dir.join("20_22.l2j").is_file() {
            return;
        }
        let world_data =
            LoadedWorldData::load_from_dir(&data_dir).expect("load real C4 world data");
        let mut geo = geodata::NativeGeodata::new(geo_dir);

        let player_radius = 8.0f64;
        let old_talk_range = 36.0f64;
        let mut seen = HashSet::new();
        let mut scanned = 0usize;
        let mut behind_counter_count = 0usize;
        let mut failed_old_36_count = 0usize;
        let mut sabrin_dist = None;
        let mut casey_dist = None;
        let mut max_passing_dist = 0.0f64;
        let mut max_passing_label = String::new();
        let mut failures: Vec<String> = Vec::new();
        let mut towns_covered = HashSet::new();

        // Reference coordinates for all 14+ C4 towns & starter villages.
        const TOWN_CENTERS: &[(&str, f64, f64)] = &[
            ("Talking Island", -84141.0, 244623.0),
            ("Elven Village", 46934.0, 51467.0),
            ("Dark Elven Village", 9745.0, 15606.0),
            ("Orc Village", -44836.0, -112524.0),
            ("Dwarven Village", 115113.0, -178212.0),
            ("Gludin", -80826.0, 149775.0),
            ("Gludio", -12672.0, 122776.0),
            ("Dion", 15670.0, 142983.0),
            ("Giran", 83400.0, 147943.0),
            ("Heine", 111409.0, 219364.0),
            ("Oren", 82956.0, 53162.0),
            ("Hunters Village", 117110.0, 76883.0),
            ("Aden", 147450.0, 26741.0),
            ("Goddard", 147928.0, -55273.0),
            ("Rune", 43799.0, -47727.0),
        ];

        let all_areas = world_data
            .npc_spawns
            .iter()
            .chain(world_data.seven_signs_npcs.iter())
            .chain(world_data.manor_npcs.iter());

        for area in all_areas {
            for sp in &area.spawns {
                let Some(tmpl) = world_data.npc_templates.get(&sp.self_id) else {
                    continue;
                };
                if !is_town_service_npc_template(tmpl) {
                    continue;
                }
                for coord in &sp.coords {
                    let nx = coord.loc_x;
                    let ny = coord.loc_y;
                    let nz = coord.loc_z;
                    if !world_data
                        .zones
                        .is_in_peace_zone(f64::from(nx), f64::from(ny), Some(nz))
                    {
                        continue;
                    }
                    if !seen.insert((sp.self_id, nx, ny, nz)) {
                        continue;
                    }
                    if !geo.has_region_for(nx, ny) {
                        continue;
                    }
                    scanned += 1;
                    for &(tname, tx, ty) in TOWN_CENTERS {
                        if l2_hot_combat_core::distance_2d(f64::from(nx), f64::from(ny), tx, ty)
                            <= 8_000.0
                        {
                            towns_covered.insert(tname);
                        }
                    }
                    let eff_range = l2_hot_combat_core::effective_range(
                        player_radius,
                        tmpl.radius,
                        TALK_RANGE,
                    );
                    let old_eff_range = l2_hot_combat_core::effective_range(
                        player_radius,
                        tmpl.radius,
                        old_talk_range,
                    );

                    // Find the nearest genuinely player-reachable walkable floor tile by
                    // walking from exterior walkable ring anchors (160..380u out on open
                    // floor) toward the NPC — never teleporting behind closed counters.
                    let mut best_dist = f64::INFINITY;
                    let mut exterior_anchors: Vec<(i32, i32, i32)> = Vec::new();
                    'rings: for &ring_r in &[160.0f64, 220.0, 300.0, 380.0] {
                        for k in 0..24 {
                            let angle = (k as f64) * (std::f64::consts::TAU / 24.0);
                            let ex = nx + (ring_r * angle.cos()).round() as i32;
                            let ey = ny + (ring_r * angle.sin()).round() as i32;
                            if !geo.is_walkable_stand_point_with_z_diff(ex, ey, nz, 128) {
                                continue;
                            }
                            let Some(ez) = geo.floor_z(ex, ey, nz) else {
                                continue;
                            };
                            if ez.abs_diff(nz) > 128 {
                                continue;
                            }
                            if exterior_anchors.len() < 16 && ring_r >= 220.0 {
                                exterior_anchors.push((ex, ey, ez));
                            }
                            let (reached, stop) =
                                geo.walk_straight_end((ex, ey, ez), (nx, ny, nz));
                            let d = if reached {
                                0.0
                            } else if stop.2.abs_diff(nz) <= 128 {
                                l2_hot_combat_core::distance_2d(
                                    f64::from(stop.0),
                                    f64::from(stop.1),
                                    f64::from(nx),
                                    f64::from(ny),
                                )
                            } else {
                                f64::INFINITY
                            };
                            if d < best_dist {
                                best_dist = d;
                            }
                            if best_dist <= 16.0 {
                                break 'rings;
                            }
                        }
                    }

                    // Fallback for L-shaped rooms / doorways: path around corners from an
                    // open exterior anchor (>=220u out) to a walkable tile within eff_range.
                    if best_dist > eff_range {
                        'corner: for &cand_r in &[48.0f64, 80.0, 112.0, 144.0] {
                            if cand_r > eff_range {
                                break;
                            }
                            for k in 0..16 {
                                let angle = (k as f64) * (std::f64::consts::TAU / 16.0);
                                let tx = nx + (cand_r * angle.cos()).round() as i32;
                                let ty = ny + (cand_r * angle.sin()).round() as i32;
                                if !geo.is_walkable_stand_point_with_z_diff(tx, ty, nz, 128) {
                                    continue;
                                }
                                let Some(tz) = geo.floor_z(tx, ty, nz) else {
                                    continue;
                                };
                                if tz.abs_diff(nz) > 128 {
                                    continue;
                                }
                                for &anchor in &exterior_anchors {
                                    if let Some(path) = geo.find_path_with_options(
                                        anchor,
                                        (tx, ty, tz),
                                        800,
                                        32.0,
                                        128.0,
                                    ) {
                                        let Some(&(rx, ry, rz)) = path.last() else {
                                            continue;
                                        };
                                        if rz.abs_diff(nz) > 128 {
                                            continue;
                                        }
                                        let d = l2_hot_combat_core::distance_2d(
                                            f64::from(rx),
                                            f64::from(ry),
                                            f64::from(nx),
                                            f64::from(ny),
                                        );
                                        if d < best_dist {
                                            best_dist = d;
                                        }
                                        if best_dist <= eff_range {
                                            break 'corner;
                                        }
                                    }
                                }
                            }
                        }
                    }

                    if sp.self_id == 7060 {
                        sabrin_dist = Some(best_dist);
                    }
                    if sp.self_id == 7061 {
                        casey_dist = Some(best_dist);
                    }
                    if best_dist > old_eff_range {
                        failed_old_36_count += 1;
                    }
                    if best_dist > eff_range {
                        failures.push(format!(
                            "selfId={} name={:?} kind={} title={:?} pos=({},{},{}) radius={} nearest_walkable_dist={:.1} eff_range={:.1}",
                            sp.self_id,
                            tmpl.name,
                            tmpl.kind,
                            tmpl.title,
                            nx,
                            ny,
                            nz,
                            tmpl.radius,
                            best_dist,
                            eff_range
                        ));
                    } else {
                        if best_dist > 24.0 {
                            behind_counter_count += 1;
                        }
                        if best_dist > max_passing_dist {
                            max_passing_dist = best_dist;
                            max_passing_label = format!(
                                "selfId={} name={:?} pos=({},{},{}) eff_range={:.1}",
                                sp.self_id, tmpl.name, nx, ny, nz, eff_range
                            );
                        }
                    }
                }
            }
        }

        eprintln!(
            "town-service-npc-geodata-audit: scanned={} towns={} behind_counter={} would_fail_old_36={} sabrin={:?} casey={:?} max_passing_dist={:.1} ({}) failures={}",
            scanned,
            towns_covered.len(),
            behind_counter_count,
            failed_old_36_count,
            sabrin_dist,
            casey_dist,
            max_passing_dist,
            max_passing_label,
            failures.len()
        );
        for f in &failures {
            eprintln!("  UNREACHABLE: {f}");
        }
        assert!(
            scanned >= 400,
            "expected exhaustive sweep of >=400 town service NPCs across all 14+ towns, got {scanned}"
        );
        assert!(
            towns_covered.len() >= 14,
            "expected >=14 C4 towns covered, got {} ({:?})",
            towns_covered.len(),
            towns_covered
        );
        // Positive control: old TALK_RANGE=36 must fail on real counter NPCs (incl. Casey 7061).
        assert!(
            failed_old_36_count >= 30,
            "expected >=30 real counter NPCs to fail old TALK_RANGE=36 (positive control), got {failed_old_36_count}"
        );
        assert!(
            sabrin_dist.is_some_and(|d| d <= 165.0),
            "expected Sabrin (7060) reachable within TALK_RANGE=150 + radii, got {sabrin_dist:?}"
        );
        assert!(
            casey_dist.is_some_and(|d| d > 50.0 && d <= 165.0),
            "expected Casey (7061) behind real counter (50..165u), got {casey_dist:?}"
        );
        assert!(
            failures.is_empty(),
            "{} town service NPC(s) unreachable within TALK_RANGE={} + radii:\n{}",
            failures.len(),
            TALK_RANGE,
            failures.join("\n")
        );
    }

    #[test]
    fn extra_skill_trainers_and_castle_warehouse_keepers_work() {
        let (_tmp, runtime, conn_id, _lector_id) = test_runtime_with_real_data();
        let mut state = runtime.state.lock().unwrap();
        let char_id = state
            .sessions
            .get(&conn_id)
            .and_then(|s| s.actor.as_ref().map(|a| a.char_id as u32))
            .expect("actor");
        let (ax, ay, az) = state
            .hot_world
            .get_entity(char_id)
            .map(|s| (s.x as i32, s.y as i32, s.z as i32))
            .expect("actor pos");

        let read_html = |out: &[OutboundCmd]| -> String {
            let pkts = extract_packets(out);
            let body = pkts
                .iter()
                .find(|p| p.first() == Some(&0x0f))
                .expect("expected NpcHtmlMessage");
            decode_npc_html(body).1
        };

        for &id in super::super::admin::EXTRA_SKILL_TRAINER_IDS {
            let tmpl = runtime
                .world_data
                .npc_templates
                .get(&id)
                .unwrap_or_else(|| panic!("missing template {id}"));
            let oid = super::super::teleport::tests::spawn_npc_in_world(
                &runtime.world_data,
                &mut state,
                id,
                ax,
                ay,
                az,
            );
            let mut talk_out = Vec::new();
            on_npc_talk(&runtime.world_data, &runtime.store, &mut state, conn_id, oid, &mut talk_out);
            let html = read_html(&talk_out);
            assert!(
                html.contains("bypass -h skill-learn"),
                "trainer {id} ({}) must expose skill-learn: {html}",
                tmpl.name
            );
            assert!(
                !html.contains("change-class")
                    && !html.contains("clan menu")
                    && !html.contains("subclass"),
                "trainer {id} ({}) must not expose class-transfer/clan/subclass: {html}",
                tmpl.name
            );
            let mut learn_out = Vec::new();
            super::super::skills_list::handle_bypass_skill_learn(
                &runtime,
                &mut state,
                conn_id,
                &["skill-learn"],
                &mut learn_out,
            );
            assert!(
                extract_packets(&learn_out)
                    .iter()
                    .any(|p| p.first() == Some(&0x8a)),
                "trainer {id} ({}) must serve AquireSkillList (0x8a)",
                tmpl.name
            );
        }

        // Negative controls: starting-village blacksmiths that do not teach skills in C4.
        for id in [7283u32, 7307, 7363, 7564] {
            let oid = super::super::teleport::tests::spawn_npc_in_world(
                &runtime.world_data,
                &mut state,
                id,
                ax,
                ay,
                az,
            );
            let mut talk_out = Vec::new();
            on_npc_talk(&runtime.world_data, &runtime.store, &mut state, conn_id, oid, &mut talk_out);
            let html = read_html(&talk_out);
            assert!(
                !html.contains("skill-learn"),
                "non-trainer blacksmith {id} must not expose skill-learn: {html}"
            );
            let mut learn_out = Vec::new();
            super::super::skills_list::handle_bypass_skill_learn(
                &runtime,
                &mut state,
                conn_id,
                &["skill-learn"],
                &mut learn_out,
            );
            assert!(
                extract_packets(&learn_out)
                    .iter()
                    .any(|p| p.first() == Some(&0x25)),
                "non-trainer blacksmith {id} must reject skill-learn with ActionFailed (0x25)"
            );
        }

        // Regression control: a started quest (Q95) on Dark Knight Mordred (8582)
        // must not hijack DirectTalk into QuestDirect and hide skill-learn.
        {
            let session = state.sessions.get_mut(&conn_id).unwrap();
            session.quest_states_loaded = true;
            session.quest_states.push(crate::persistence::CharacterQuestRecord {
                quest_id: 95,
                state: "started".to_string(),
                variables: std::collections::BTreeMap::from([(
                    "cond".to_string(),
                    "1".to_string(),
                )]),
            });
            let mordred_oid = super::super::teleport::tests::spawn_npc_in_world(
                &runtime.world_data,
                &mut state,
                8582,
                ax,
                ay,
                az,
            );
            let mut q95_out = Vec::new();
            on_npc_talk(
                &runtime.world_data,
                &runtime.store,
                &mut state,
                conn_id,
                mordred_oid,
                &mut q95_out,
            );
            let q95_html = read_html(&q95_out);
            assert!(
                q95_html.contains("bypass -h skill-learn")
                    && q95_html.contains("bypass -h html 8582-quest"),
                "8582 with started Q95 must expose both skill-learn and 8582-quest: {q95_html}"
            );
            let session = state.sessions.get_mut(&conn_id).unwrap();
            session.quest_states.retain(|r| r.quest_id != 95);
        }

        // P1-M01 regression control: a Guild Master with a started quest routes to
        // DefaultGreeting { quest_link: true } instead of QuestDirect.
        {
            let gm_route = decide_npc_dialog_route(NpcDialogFacts {
                click: NpcClickKind::DirectTalk,
                service: PrimaryServiceFlags {
                    is_temple_priest: true,
                    ..PrimaryServiceFlags::default()
                },
                npc_handles_quest: true,
                has_quest_dialog: false,
            });
            assert_eq!(gm_route, NpcDialogRoute::DefaultGreeting { quest_link: true });
            let gm_id = runtime
                .world_data
                .npc_templates
                .values()
                .filter(|t| {
                    let is_wh = super::super::warehouse::is_warehouse_npc_talk(t.self_id, &t.title);
                    let is_bs = multisell::is_dual_sword_smith(t.self_id)
                        || super::super::multisell::is_blacksmith_npc(&t.kind, &t.title);
                    !is_wh
                        && !is_bs
                        && !is_merchant_npc(&t.kind, &t.title, is_wh, is_bs)
                        && super::super::admin::is_guild_master_npc(&t.kind, &t.title)
                        && super::super::quests::handles_npc(t.self_id)
                })
                .min_by_key(|t| t.self_id)
                .map(|t| t.self_id);
            let gm_npc_id = gm_id.expect("expected guild master with active quest");
            {
                let gm_oid = super::super::teleport::tests::spawn_npc_in_world(
                    &runtime.world_data,
                    &mut state,
                    gm_npc_id,
                    ax,
                    ay,
                    az,
                );
                let mut gm_out = Vec::new();
                on_npc_talk(
                    &runtime.world_data,
                    &runtime.store,
                    &mut state,
                    conn_id,
                    gm_oid,
                    &mut gm_out,
                );
                let gm_html = read_html(&gm_out);
                assert!(
                    gm_html.contains("bypass -h change-class")
                        || gm_html.contains("bypass -h clan")
                        || gm_html.contains("bypass -h skill-learn"),
                    "guild master {gm_npc_id} must expose core service dialog: {gm_html}"
                );
            }
        }

        // Equip actor with a level-1 clan so clan warehouse bypasses are exercised end-to-end.
        let clan_id = {
            let mut st = runtime.store.lock().unwrap();
            let clan = st.create_clan("CastleWhTest", i64::from(char_id)).unwrap();
            st.set_clan_level(clan.id, 1).unwrap();
            clan.id
        };
        if let Some(a) = state.sessions.get_mut(&conn_id).and_then(|s| s.actor.as_mut()) {
            a.clan_id = clan_id;
            a.clan_privileges = l2_clan_core::lifecycle::CLAN_PRIV_ALL;
        }

        // Castle warehouse keepers expose and serve both Personal and Clan Warehouse bypasses.
        for &id in l2_items_core::eligibility::CASTLE_WAREHOUSE_KEEPER_NPC_IDS {
            let oid = super::super::teleport::tests::spawn_npc_in_world(
                &runtime.world_data,
                &mut state,
                id,
                ax,
                ay,
                az,
            );
            let mut talk_out = Vec::new();
            on_npc_talk(&runtime.world_data, &runtime.store, &mut state, conn_id, oid, &mut talk_out);
            let html = read_html(&talk_out);
            assert!(
                html.contains("bypass -h warehouse deposit")
                    && html.contains("bypass -h warehouse withdraw")
                    && html.contains("bypass -h warehouse clan-deposit")
                    && html.contains("bypass -h warehouse clan-withdraw"),
                "castle warehouse keeper {id} must expose personal and clan warehouse links: {html}"
            );

            for (sub, expected_opcode, expected_type) in [
                ("deposit", 0x41u8, 1i16),
                ("withdraw", 0x42u8, 1i16),
                ("clan-deposit", 0x41u8, 2i16),
                ("clan-withdraw", 0x42u8, 2i16),
            ] {
                let mut wh_out = Vec::new();
                super::super::warehouse::handle_bypass_warehouse(
                    &runtime,
                    &mut state,
                    conn_id,
                    &["warehouse", sub],
                    &mut wh_out,
                );
                let pkts = extract_packets(&wh_out);
                let pkt = pkts
                    .iter()
                    .find(|p| p.first() == Some(&expected_opcode))
                    .unwrap_or_else(|| {
                        panic!("castle keeper {id} warehouse {sub} must emit 0x{expected_opcode:02x}")
                    });
                let mut r = PacketReader::new(pkt);
                assert_eq!(
                    r.read_h().unwrap(),
                    expected_type,
                    "castle keeper {id} warehouse {sub} unexpected warehouse type"
                );
            }
        }

        // Negative control: Arena Cp Booster B (8226) neither exposes nor serves warehouse.
        let oid_8226 = super::super::teleport::tests::spawn_npc_in_world(
            &runtime.world_data,
            &mut state,
            8226,
            ax,
            ay,
            az,
        );
        let mut out_8226 = Vec::new();
        on_npc_talk(&runtime.world_data, &runtime.store, &mut state, conn_id, oid_8226, &mut out_8226);
        let html_8226 = read_html(&out_8226);
        assert!(
            !html_8226.contains("warehouse deposit"),
            "arena cp booster B (8226) must not expose warehouse: {html_8226}"
        );
        for sub in ["deposit", "withdraw", "clan-deposit", "clan-withdraw"] {
            let mut wh_out = Vec::new();
            super::super::warehouse::handle_bypass_warehouse(
                &runtime,
                &mut state,
                conn_id,
                &["warehouse", sub],
                &mut wh_out,
            );
            let pkts = extract_packets(&wh_out);
            assert!(
                pkts.iter().any(|p| p.first() == Some(&0x25))
                    && !pkts.iter().any(|p| matches!(p.first(), Some(0x41 | 0x42))),
                "arena cp booster B (8226) must reject warehouse {sub} with ActionFailed (0x25)"
            );
        }
    }

    #[test]
    fn target_selected_0x29_broadcasts_only_to_nearby_viewers() {
        let (_temp, runtime, conn_id, lector_id) = test_runtime_with_real_data();
        let mut state = runtime.state.lock().unwrap();
        let self_char_id = state.sessions.get(&conn_id).unwrap().actor.as_ref().unwrap().char_id;
        let psnap = state.hot_world.get_entity(self_char_id as u32).unwrap();
        let (px, py, pz) = (psnap.x as i32, psnap.y as i32, psnap.z as i32);

        // Add one nearby viewer and one out-of-range player.
        let near_char_id = 900_001i64;
        let near_conn_id = 2u64;
        let far_char_id = 900_002i64;
        let far_conn_id = 3u64;
        for (cid, conn, known) in [(near_char_id, near_conn_id, true), (far_char_id, far_conn_id, false)] {
            let mut s = ConnSession::new([0u8; 8]);
            s.phase = ConnPhase::InWorld;
            s.username = Some(format!("headless_{conn}"));
            if known {
                s.known_actors.insert(self_char_id);
                state.sessions.get_mut(&conn_id).unwrap().known_actors.insert(cid);
            }
            state.char_to_conn.insert(cid, conn);
            state.sessions.insert(conn, s);
        }

        let mut out = Vec::new();
        runtime.on_action(&mut state, conn_id, lector_id as i32, &mut out);

        let self_pkts: Vec<Vec<u8>> = out
            .iter()
            .filter_map(|cmd| match cmd {
                OutboundCmd::Send(c, bytes) if *c == conn_id => Some(unframe_body(bytes).unwrap().to_vec()),
                _ => None,
            })
            .collect();
        assert_eq!(self_pkts.iter().map(|p| p[0]).collect::<Vec<_>>(), vec![0xa6, 0x0e]);

        let near_pkts: Vec<Vec<u8>> = out
            .iter()
            .filter_map(|cmd| match cmd {
                OutboundCmd::Send(c, bytes) if *c == near_conn_id => Some(unframe_body(bytes).unwrap().to_vec()),
                _ => None,
            })
            .collect();
        assert_eq!(near_pkts.len(), 1);
        let mut r = PacketReader::new(&near_pkts[0]);
        assert_eq!(r.opcode(), Some(0x29));
        assert_eq!(
            (
                r.read_d().unwrap(),
                r.read_d().unwrap(),
                r.read_d().unwrap(),
                r.read_d().unwrap(),
                r.read_d().unwrap(),
            ),
            (self_char_id as i32, lector_id as i32, px, py, pz)
        );

        let far_count = out
            .iter()
            .filter(|cmd| matches!(cmd, OutboundCmd::Send(c, _) if *c == far_conn_id))
            .count();
        assert_eq!(far_count, 0, "out-of-range player must not receive 0x29");
    }

    #[test]
    fn services_bypasses_freight_bbs_monrace_and_recipe_end_to_end() {
        let (_temp, runtime, conn_id, lector_id) = test_runtime_with_real_data();
        let mut state = runtime.state.lock().unwrap();
        let self_char_id = state.sessions.get(&conn_id).unwrap().actor.as_ref().unwrap().char_id;
        let psnap = state.hot_world.get_entity(self_char_id as u32).unwrap();
        let (ax, ay, az) = (psnap.x as i32, psnap.y as i32, psnap.z as i32);

        // Give primary player Adena + create a recipient on the same account and a clan member.
        let (recipient_id, member_id, clan_id) = {
            let mut st = runtime.store.lock().unwrap();
            st.credit_character_adena_atomic(self_char_id, 50_000).unwrap();
            let rec = st
                .create_character(NewCharacterSpec {
                    username: "headless_1".to_string(),
                    name: "FreightAlt1".to_string(),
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
                    loc_x: ax,
                    loc_y: ay,
                    loc_z: az,
                    starter_items: vec![],
                    starter_skills: vec![],
                    starter_shortcuts: vec![],
                })
                .unwrap();
            st.ensure_account("headless_2", "test").unwrap();
            let mem = st
                .create_character(NewCharacterSpec {
                    username: "headless_2".to_string(),
                    name: "ClanMem1".to_string(),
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
                    loc_x: ax,
                    loc_y: ay,
                    loc_z: az,
                    starter_items: vec![],
                    starter_skills: vec![],
                    starter_shortcuts: vec![],
                })
                .unwrap();
            let clan = st.create_clan("BbsTestClan", self_char_id).unwrap();
            st.set_clan_level(clan.id, 1).unwrap();
            st.add_clan_member(mem.id, clan.id, 0).unwrap();
            (rec.id, mem.id, clan.id)
        };
        // Give sender a tradable item to freight (Short Sword self_id=1).
        let sword_db_id = {
            let mut st = runtime.store.lock().unwrap();
            st.add_items_atomic(&[(
                self_char_id,
                crate::persistence::AddItemSpec {
                    self_id: 1,
                    name: "Short Sword".to_string(),
                    amount: 1,
                    enchant: 0,
                    slot: 0,
                    stackable: false,
                },
            )])
            .unwrap();
            st.character_by_id(self_char_id)
                .unwrap()
                .items
                .iter()
                .find(|i| i.self_id == 1)
                .unwrap()
                .id
        };
        if let Some(a) = state.sessions.get_mut(&conn_id).and_then(|s| s.actor.as_mut()) {
            a.clan_id = clan_id;
            a.clan_privileges = l2_clan_core::lifecycle::CLAN_PRIV_ALL;
        }

        // 1. Freight canonical bypasses (`package_deposit` / `package_withdraw`) on a Freightman NPC (7057 Aldo).
        let freight_oid = super::super::teleport::tests::spawn_npc_in_world(
            &runtime.world_data,
            &mut state,
            7057,
            ax,
            ay,
            az,
        );
        let mut out = Vec::new();
        on_npc_talk(&runtime.world_data, &runtime.store, &mut state, conn_id, freight_oid, &mut out);
        out.clear();
        runtime.on_html_link(&mut state, conn_id, "package_deposit", &mut out);
        let dep_pkts = extract_packets(&out);
        assert!(dep_pkts.iter().any(|p| p[0] == 0xc2), "package_deposit must emit PackageToList (0xc2)");
        out.clear();
        runtime.on_request_package_sendable_item_list(&mut state, conn_id, recipient_id as i32, &mut out);
        assert!(extract_packets(&out).iter().any(|p| p[0] == 0xc3), "must emit PackageSendableList (0xc3)");
        out.clear();
        runtime.on_request_package_send(
            &mut state,
            conn_id,
            Some((recipient_id as i32, vec![sword_db_id as i32, 1])),
            &mut out,
        );
        let stored_freight = runtime
            .store
            .lock()
            .unwrap()
            .fetch_freight_items(recipient_id, "headless_1")
            .unwrap();
        assert_eq!(stored_freight.len(), 1);
        assert_eq!(stored_freight[0].self_id, 1);
        out.clear();
        runtime.on_html_link(&mut state, conn_id, "package_withdraw", &mut out);
        assert!(
            extract_packets(&out).iter().any(|p| p[0] == 0x42),
            "package_withdraw must emit WareHouseWithdrawalList (0x42)"
        );
        // Verify recipient actually sees the freighted Short Sword (self_id=1) inside 0x42.
        let rec_conn = 8u64;
        let mut rec_sess = ConnSession::new([0u8; 8]);
        rec_sess.phase = ConnPhase::InWorld;
        rec_sess.username = Some("headless_1".to_string());
        rec_sess.actor = Some(PlayerActorView {
            char_id: recipient_id,
            name: "FreightAlt1".to_string(),
            clan_id: 0,
            ..state.sessions.get(&conn_id).unwrap().actor.as_ref().unwrap().clone()
        });
        rec_sess.active_npc_talk = Some(ActiveNpcTalk {
            self_id: 7057,
            object_id: freight_oid,
            name: "Aldo".to_string(),
            title: "Warehouse Freightman".to_string(),
        });
        let _ = state.hot_world.upsert_entity(EntitySpec {
            entity_id: recipient_id as u32,
            flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
            hp: 80.0,
            max_hp: 80.0,
            mp: 30.0,
            max_mp: 30.0,
            cp: 32.0,
            max_cp: 32.0,
            hp_regen: 1.0,
            mp_regen: 1.0,
            cp_regen: 1.0,
            x: ax as f32,
            y: ay as f32,
            z: az as f32,
            move_speed: 115.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        });
        state.char_to_conn.insert(recipient_id, rec_conn);
        state.sessions.insert(rec_conn, rec_sess);
        out.clear();
        runtime.on_html_link(&mut state, rec_conn, "package_withdraw", &mut out);
        let rec_wh_pkt = extract_packets(&out)
            .into_iter()
            .find(|p| p[0] == 0x42)
            .expect("recipient package_withdraw must emit 0x42");
        let mut whr = PacketReader::new(&rec_wh_pkt);
        assert_eq!(whr.read_h().unwrap(), 4, "freight warehouse type must be 4");
        let _rec_adena = whr.read_d().unwrap();
        assert_eq!(whr.read_h().unwrap(), 1, "expected 1 freighted item");
        let _c1 = whr.read_h().unwrap();
        let _obj_id = whr.read_d().unwrap();
        assert_eq!(whr.read_d().unwrap(), 1, "freighted item self_id must be Short Sword (1)");
        assert_eq!(whr.read_d().unwrap(), 1, "freighted item count must be 1");

        // Negative control: non-freightman (Lector 7001) rejects package_deposit with ActionFailed.
        out.clear();
        on_npc_talk(&runtime.world_data, &runtime.store, &mut state, conn_id, lector_id, &mut out);
        out.clear();
        runtime.on_html_link(&mut state, conn_id, "package_deposit", &mut out);
        assert!(extract_packets(&out).iter().all(|p| p[0] == 0x25));

        // 2. Clan BBS bypasses (`_clbbsadmi`, `_announcepledgewriteform_`, `_mailwritepledgeform_`).
        let read_html = |buf: &[OutboundCmd]| -> String {
            let pkts = extract_packets(buf);
            let msg = pkts.iter().find(|p| p[0] == 0x0f).expect("expected NpcHtml (0x0f)");
            decode_npc_html(msg).1
        };
        let read_bbs_html = |buf: &[OutboundCmd]| -> String {
            let pkts = extract_packets(buf);
            let sb = pkts.iter().find(|p| p[0] == 0x6e).expect("expected ShowBoard (0x6e)");
            let mut r = PacketReader::new(sb);
            let _ = r.read_c().unwrap();
            for _ in 0..8 {
                let _ = r.read_s().unwrap();
            }
            r.read_s().unwrap()
        };
        out.clear();
        runtime.on_html_link(&mut state, conn_id, "_clbbsadmi", &mut out);
        let admin_html = read_bbs_html(&out);
        assert!(admin_html.contains("_announcepledgewriteform_"));
        assert!(admin_html.contains("_mailwritepledgeform_"));

        out.clear();
        runtime.on_html_link(&mut state, conn_id, "_announcepledgewriteform_", &mut out);
        assert!(read_bbs_html(&out).contains("_bbsclan setnotice 1"));

        out.clear();
        runtime.on_html_link(&mut state, conn_id, "_mailwritepledgeform_", &mut out);
        assert!(read_bbs_html(&out).contains("_mailwritepledgeform_ send"));

        out.clear();
        runtime.on_html_link(&mut state, conn_id, "_mailwritepledgeform_ send Raid|Meet at Giran", &mut out);
        assert!(read_bbs_html(&out).contains("Delivered to 1 member(s)"));
        let inbox = runtime.store.lock().unwrap().fetch_bbs_mail_inbox(member_id).unwrap();
        assert_eq!(inbox.len(), 1);
        assert_eq!(inbox[0].title, "Raid");

        // Negative control: full recipient inbox is counted & surfaced (never silently dropped).
        {
            let mut st = runtime.store.lock().unwrap();
            let now_i = state.epoch_now_ms();
            for i in 1..crate::persistence::MAX_BBS_MAIL_INBOX {
                st.send_bbs_mail_atomic(
                    self_char_id,
                    "WireHuman1",
                    "ClanMem1",
                    &format!("Fill{i}"),
                    "Body",
                    now_i,
                )
                .unwrap();
            }
        }
        out.clear();
        runtime.on_html_link(&mut state, conn_id, "_mailwritepledgeform_ send Overflow|Full", &mut out);
        let overflow_html = read_bbs_html(&out);
        assert!(
            overflow_html.contains("Delivered to 0 member(s)") && overflow_html.contains("Skipped: 1 (inbox full)"),
            "expected honest skipped count for full inbox, got: {overflow_html}"
        );

        // Negative control: non-leader clan member rejected with ActionFailed.
        let mem_conn = 9u64;
        let mut mem_sess = ConnSession::new([0u8; 8]);
        mem_sess.phase = ConnPhase::InWorld;
        mem_sess.username = Some("headless_2".to_string());
        mem_sess.actor = Some(PlayerActorView {
            char_id: member_id,
            name: "ClanMem1".to_string(),
            clan_id,
            ..state.sessions.get(&conn_id).unwrap().actor.as_ref().unwrap().clone()
        });
        state.char_to_conn.insert(member_id, mem_conn);
        state.sessions.insert(mem_conn, mem_sess);
        for cmd in ["_clbbsadmi", "_announcepledgewriteform_", "_mailwritepledgeform_"] {
            out.clear();
            runtime.on_html_link(&mut state, mem_conn, cmd, &mut out);
            assert!(
                extract_packets(&out).iter().all(|p| p[0] == 0x25),
                "non-leader must be rejected on {cmd}"
            );
        }

        // 3. Monster Derby Track NPC 7995 + `_mrbu01` bet & payout lifecycle via manual clock + tick_monrace.
        let base_ms = 1_000_000u64;
        state.sim.monrace = super::super::monrace::MonRaceManager::new(42, base_ms);
        state.sim.manual_now_ms = Some(base_ms);
        let rm_oid = super::super::teleport::tests::spawn_npc_in_world(
            &runtime.world_data,
            &mut state,
            7995,
            ax,
            ay,
            az,
        );
        // Place a spectator near the track so we verify 0xdd broadcasts survive bypass-driven phase advance.
        let spec_conn = 10u64;
        let spec_char = 900_010i64;
        let mut spec_sess = ConnSession::new([0u8; 8]);
        spec_sess.phase = ConnPhase::InWorld;
        spec_sess.actor = Some(PlayerActorView {
            char_id: spec_char,
            name: "TrackSpec1".to_string(),
            clan_id: 0,
            ..state.sessions.get(&conn_id).unwrap().actor.as_ref().unwrap().clone()
        });
        let _ = state.hot_world.upsert_entity(EntitySpec {
            entity_id: spec_char as u32,
            flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
            hp: 80.0,
            max_hp: 80.0,
            mp: 30.0,
            max_mp: 30.0,
            cp: 32.0,
            max_cp: 32.0,
            hp_regen: 1.0,
            mp_regen: 1.0,
            cp_regen: 1.0,
            x: 12_661.0,
            y: 183_400.0,
            z: -3_560.0,
            move_speed: 115.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        });
        state.char_to_conn.insert(spec_char, spec_conn);
        state.sessions.insert(spec_conn, spec_sess);
        let read_adena_from_items_list = |pkts: &[Vec<u8>]| -> i64 {
            let il = pkts.iter().find(|p| p[0] == 0x1b).expect("expected ItemsList (0x1b)");
            let mut r = PacketReader::new(il);
            let _popup = r.read_h().unwrap();
            let count = r.read_h().unwrap().max(0) as usize;
            let mut total = 0i64;
            for _ in 0..count {
                let _c1 = r.read_h().unwrap();
                let _obj = r.read_d().unwrap();
                let item_id = r.read_d().unwrap();
                let amt = r.read_d().unwrap();
                let _c2 = r.read_h().unwrap();
                let _ct1 = r.read_h().unwrap();
                let _eq = r.read_h().unwrap();
                let _bp = r.read_d().unwrap();
                let _ench = r.read_h().unwrap();
                let _ct2 = r.read_h().unwrap();
                if item_id == 57 {
                    total += i64::from(amt);
                }
            }
            total
        };
        let decode_monrace_phase = |cmds: &[OutboundCmd], target_conn: u64| -> Option<(i32, i32)> {
            cmds.iter().find_map(|c| match c {
                OutboundCmd::Send(cid, b) if *cid == target_conn => {
                    let body = unframe_body(b).ok()?;
                    if body.first().copied() != Some(0xdd) {
                        return None;
                    }
                    let mut r = PacketReader::new(&body);
                    Some((r.read_d().ok()?, r.read_d().ok()?))
                }
                _ => None,
            })
        };
        out.clear();
        super::super::monrace::tick_monrace(&mut state, base_ms, &mut out);
        assert_eq!(
            decode_monrace_phase(&out, 10),
            Some((0, 0)),
            "initial tick_monrace must send Betting 0xdd (0,0) to nearby spectator"
        );
        // Same phase repeat tick emits no duplicate 0xdd.
        out.clear();
        super::super::monrace::tick_monrace(&mut state, base_ms + 1_000, &mut out);
        assert_eq!(decode_monrace_phase(&out, 10), None, "duplicate 0xdd must not emit in same phase");

        out.clear();
        on_npc_talk(&runtime.world_data, &runtime.store, &mut state, conn_id, rm_oid, &mut out);
        let rm_html = read_html(&out);
        assert!(rm_html.contains("Race Manager:"));
        assert!(rm_html.contains("_mrbu01 bet"));

        let win_lane = state.sim.monrace.winner_lane;
        let adena_before_bet = runtime
            .store
            .lock()
            .unwrap()
            .character_by_id(self_char_id)
            .unwrap()
            .items
            .iter()
            .filter(|i| i.self_id == 57)
            .map(|i| i.amount)
            .sum::<i64>();
        out.clear();
        runtime.on_html_link(&mut state, conn_id, &format!("_mrbu01 bet {win_lane} 1000"), &mut out);
        assert!(read_html(&out).contains("Purchased ticket #1"));
        let bet_pkts = extract_packets(&out);
        assert!(
            bet_pkts.iter().any(|p| p[0] == 0x04),
            "bet must refresh client UserInfo (0x04)"
        );
        let adena_after_bet = runtime
            .store
            .lock()
            .unwrap()
            .character_by_id(self_char_id)
            .unwrap()
            .items
            .iter()
            .filter(|i| i.self_id == 57)
            .map(|i| i.amount)
            .sum::<i64>();
        assert_eq!(adena_after_bet, adena_before_bet - 1000);
        assert_eq!(read_adena_from_items_list(&bet_pkts), adena_after_bet);

        // Negative control: invalid lane rejected without charging Adena.
        out.clear();
        runtime.on_html_link(&mut state, conn_id, "_mrbu01 bet 9 1000", &mut out);
        assert!(read_html(&out).contains("Bet rejected"));

        // Advance clock cleanly to Finished (540s Betting + 60s Closed + 20s Running = 620s).
        let finished_ms = base_ms + 620_000;
        state.sim.manual_now_ms = Some(finished_ms);
        // Click _mrbu01 claim FIRST so it calls advance_to before tick_monrace runs!
        out.clear();
        runtime.on_html_link(&mut state, conn_id, "_mrbu01 claim 1", &mut out);
        assert!(read_html(&out).contains("paid 700 Adena"));
        let claim_pkts = extract_packets(&out);
        assert!(
            claim_pkts.iter().any(|p| p[0] == 0x04),
            "claim must refresh client UserInfo (0x04)"
        );
        // Now verify tick_monrace STILL broadcasts the Finished 0xdd frame (2,2) to spectator 10!
        out.clear();
        super::super::monrace::tick_monrace(&mut state, finished_ms, &mut out);
        assert_eq!(
            decode_monrace_phase(&out, 10),
            Some((2, 2)),
            "tick_monrace must still broadcast Finished 0xdd (2,2) when _mrbu01 advanced the phase earlier"
        );
        let adena_after_claim = runtime
            .store
            .lock()
            .unwrap()
            .character_by_id(self_char_id)
            .unwrap()
            .items
            .iter()
            .filter(|i| i.self_id == 57)
            .map(|i| i.amount)
            .sum::<i64>();
        assert_eq!(adena_after_claim, adena_after_bet + 700);
        assert_eq!(read_adena_from_items_list(&claim_pkts), adena_after_claim);
        // Double-claim rejected.
        out.clear();
        runtime.on_html_link(&mut state, conn_id, "_mrbu01 claim 1", &mut out);
        assert!(read_html(&out).contains("cannot be claimed"));

        // Negative controls: dead player and vertically out-of-range player (dz > TALK_RANGE) cannot use `_mrbu01`.
        let set_player_state = |st: &mut WorldState, flags: u32, z: f32| {
            let _ = st.hot_world.upsert_entity(EntitySpec {
                entity_id: self_char_id as u32,
                flags,
                hp: 80.0, max_hp: 80.0, mp: 30.0, max_mp: 30.0, cp: 32.0, max_cp: 32.0,
                hp_regen: 1.0, mp_regen: 1.0, cp_regen: 1.0,
                x: ax as f32, y: ay as f32, z,
                move_speed: 115.0, aggro_radius: 0.0, aggro_eligible_at_ms: 0, lod_tier: 0,
            });
        };
        set_player_state(&mut state, FLAG_REAL_PLAYER, az as f32);
        out.clear();
        runtime.on_html_link(&mut state, conn_id, "_mrbu01 odds", &mut out);
        assert!(extract_packets(&out).iter().all(|p| p[0] == 0x25), "dead player must be rejected on _mrbu01");

        set_player_state(&mut state, FLAG_ALIVE | FLAG_REAL_PLAYER, (az + 300) as f32);
        out.clear();
        runtime.on_html_link(&mut state, conn_id, "_mrbu01 odds", &mut out);
        assert!(extract_packets(&out).iter().all(|p| p[0] == 0x25), "elevated player (dz > TALK_RANGE) must be rejected on _mrbu01");

        // Restore alive in-range player state for recipe tests.
        set_player_state(&mut state, FLAG_ALIVE | FLAG_REAL_PLAYER, az as f32);

        // 4. `recipe` and `recipenpc` bypasses (grant real skills 172 & 1320 + recipe 1, assert exact opcodes).
        {
            let mut st = runtime.store.lock().unwrap();
            st.upsert_skills(
                self_char_id,
                &[
                    NewSkillSpec {
                        self_id: 172,
                        name: "Create Item".to_string(),
                        passive: true,
                        level: 1,
                    },
                    NewSkillSpec {
                        self_id: 1320,
                        name: "Create Common Item".to_string(),
                        passive: true,
                        level: 1,
                    },
                ],
            )
            .unwrap();
            st.set_character_recipe(self_char_id, 1, "dwarven").unwrap();
        }
        if let Some(sess) = state.sessions.get_mut(&conn_id) {
            sess.known_skills.insert(172, (1, true));
            sess.known_skills.insert(1320, (1, true));
            sess.dwarven_recipes.push(1);
        }
        out.clear();
        runtime.on_html_link(&mut state, conn_id, "recipenpc list 0", &mut out);
        let rlist_html = read_html(&out);
        assert!(rlist_html.contains("NPC Recipe Catalog"));
        assert!(rlist_html.contains("bypass -h recipenpc 1"));
        out.clear();
        runtime.on_html_link(&mut state, conn_id, "recipenpc 1", &mut out);
        assert!(read_html(&out).contains("Recipe #1"));
        out.clear();
        runtime.on_html_link(&mut state, conn_id, "recipe dwarven", &mut out);
        let dw_book = extract_packets(&out)
            .into_iter()
            .find(|p| p[0] == 0xd6)
            .expect("recipe dwarven must emit RecipeBookItemList (0xd6)");
        assert_eq!(PacketReader::new(&dw_book).read_d().unwrap(), 0, "dwarven book flag must be 0");
        out.clear();
        runtime.on_html_link(&mut state, conn_id, "recipe common", &mut out);
        let cm_book = extract_packets(&out)
            .into_iter()
            .find(|p| p[0] == 0xd6)
            .expect("recipe common must emit RecipeBookItemList (0xd6)");
        assert_eq!(PacketReader::new(&cm_book).read_d().unwrap(), 1, "common book flag must be 1");
        out.clear();
        runtime.on_html_link(&mut state, conn_id, "recipe 1", &mut out);
        let mk_info = extract_packets(&out)
            .into_iter()
            .find(|p| p[0] == 0xd7)
            .expect("recipe 1 must emit RecipeItemMakeInfo (0xd7)");
        assert_eq!(PacketReader::new(&mk_info).read_d().unwrap(), 1, "RecipeItemMakeInfo id must be 1");
    }

    fn spawn_test_npc(
        world_data: &LoadedWorldData,
        state: &mut WorldState,
        self_id: u32,
        x: i32,
        y: i32,
        z: i32,
    ) -> (u32, String) {
        let tmpl = Arc::clone(
            world_data
                .npc_templates
                .get(&self_id)
                .unwrap_or_else(|| panic!("missing NPC template {self_id}")),
        );
        let name = tmpl.name.clone();
        let oid = state.npc_world.allocate_id();
        let _ = state.hot_world.upsert_entity(EntitySpec {
            entity_id: oid,
            flags: l2_hot_world_core::FLAG_ALIVE | l2_hot_world_core::FLAG_NPC,
            hp: tmpl.max_hp as f32,
            max_hp: tmpl.max_hp as f32,
            mp: tmpl.max_mp as f32,
            max_mp: tmpl.max_mp as f32,
            cp: 0.0,
            max_cp: 0.0,
            hp_regen: 1.0,
            mp_regen: 1.0,
            cp_regen: 0.0,
            x: x as f32,
            y: y as f32,
            z: z as f32,
            move_speed: 80.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        });
        state.aoi_grid.upsert(oid, f64::from(x), f64::from(y));
        state.npc_world.npcs.insert(
            oid,
            NpcInstance {
                id: oid,
                template: tmpl,
                blueprint: None,
                head: 0,
                dead: false,
                state_run: false,
                show_summon_animation: false,
                state_attack: false,
                combat: None,
                spoil: None,
                sown: None,
                home_x: x,
                home_y: y,
                home_z: z,
            },
        );
        (oid, name)
    }

    #[test]
    fn adventurer_bypass_enforces_guards_and_uses_na_label() {
        let (_temp, runtime, conn_id, lector_id) = test_runtime_with_real_data();
        let mut state = runtime.state.lock().unwrap();
        let player_id = state.sessions[&conn_id].actor.as_ref().unwrap().char_id as u32;
        let (ax, ay, az) = (144_604_i32, -57_124_i32, -2_976_i32);
        let (adv_oid, _) = spawn_test_npc(&runtime.world_data, &mut state, 8833, ax, ay, az);
        let lector_snap = state.hot_world.get_entity(lector_id).unwrap();

        let call_adv = |st: &mut WorldState| -> Vec<Vec<u8>> {
            let mut out = Vec::new();
            runtime.on_html_link(st, conn_id, "adventurer", &mut out);
            extract_packets(&out)
        };
        let only_action_failed = |pkts: &[Vec<u8>]| {
            pkts.len() == 1 && pkts[0][0] == 0x25
        };

        // Negative 1: no active talk session.
        assert!(only_action_failed(&call_adv(&mut state)));

        // Negative 2: non-Adventurer NPC (Trader Lector) even when adjacent and talking.
        let _ = state.hot_world.set_position(player_id, lector_snap.x, lector_snap.y, lector_snap.z);
        state.sessions.get_mut(&conn_id).unwrap().active_npc_talk = Some(ActiveNpcTalk {
            self_id: 7001,
            object_id: lector_id,
            name: "Lector".to_string(),
            title: String::new(),
        });
        assert!(only_action_failed(&call_adv(&mut state)), "non-Adventurer NPC must be rejected");

        // Negative 3: Adventurer Guildsman out of talk range.
        state.sessions.get_mut(&conn_id).unwrap().active_npc_talk = Some(ActiveNpcTalk {
            self_id: 8833,
            object_id: adv_oid,
            name: "Adventurer Guildsman".to_string(),
            title: String::new(),
        });
        let _ = state.hot_world.set_position(player_id, (ax + 500) as f32, ay as f32, az as f32);
        assert!(only_action_failed(&call_adv(&mut state)), "remote Adventurer must be rejected");

        // Move adjacent to Adventurer Guildsman 8833.
        let _ = state.hot_world.set_position(player_id, ax as f32, ay as f32, az as f32);

        // Negative 4: dead Adventurer NPC.
        state.npc_world.npcs.get_mut(&adv_oid).unwrap().dead = true;
        assert!(only_action_failed(&call_adv(&mut state)), "dead Adventurer must be rejected");
        state.npc_world.npcs.get_mut(&adv_oid).unwrap().dead = false;

        // Negative 5: dead player.
        let prev_flags = state.hot_world.get_entity(player_id).unwrap().flags;
        let _ = state.hot_world.set_flags(player_id, prev_flags & !l2_hot_world_core::FLAG_ALIVE);
        assert!(only_action_failed(&call_adv(&mut state)), "dead player must be rejected");
        let _ = state.hot_world.set_flags(player_id, prev_flags | l2_hot_world_core::FLAG_ALIVE);

        // Negative 6: active trade open.
        state.sessions.get_mut(&conn_id).unwrap().active_trade = Some(super::super::trade::ActiveTrade {
            partner_char_id: 9999,
            items: Vec::new(),
            confirmed: false,
        });
        assert!(only_action_failed(&call_adv(&mut state)), "player in trade must be rejected");
        state.sessions.get_mut(&conn_id).unwrap().active_trade = None;

        // Negative 7: Olympiad-locked (spectator).
        state.sim.olympiad.spectators.insert(
            i64::from(player_id),
            super::super::olympiad::OlympiadSpectator {
                match_id: Some(1),
                stadium_idx: 0,
                return_pos: (147_472, -55_232, -2_728, 0),
                observation_mode: true,
            },
        );
        assert!(only_action_failed(&call_adv(&mut state)), "olympiad-locked player must be rejected");
        let call_quest_info = |st: &mut WorldState| -> Vec<Vec<u8>> {
            let mut out = Vec::new();
            runtime.on_html_link(st, conn_id, "adventurer quest-info", &mut out);
            extract_packets(&out)
        };
        assert!(only_action_failed(&call_quest_info(&mut state)), "olympiad-locked quest-info must be rejected");
        state.sim.olympiad.spectators.remove(&i64::from(player_id));

        // Positive control: alive player adjacent to alive Adventurer Guildsman 8833.
        let ok_pkts = call_adv(&mut state);
        assert_eq!(ok_pkts.iter().map(|p| p[0]).collect::<Vec<_>>(), vec![0x0f, 0x25]);
        let (oid, html) = decode_npc_html(&ok_pkts[0]);
        assert_eq!(oid, adv_oid as i32);
        assert!(html.contains("Adventurer Guildsman:"), "expected NA label, got: {html}");
        assert!(html.contains(r#"bypass -h adventurer quest-info"#), "expected ExShowQuestInfo link, got: {html}");
        assert!(!html.contains("Adventure Guild Member"));

        // Positive control: quest-info emits ExShowQuestInfo (0xfe:0x0019, ch, 8B padded).
        let qi_pkts = call_quest_info(&mut state);
        assert_eq!(qi_pkts.len(), 1);
        assert_eq!(qi_pkts[0].len(), 8);
        assert_eq!(&qi_pkts[0][..3], &[0xfe, 0x19, 0x00]);
        assert!(qi_pkts[0][3..].iter().all(|&b| b == 0));

        // Negative control for quest-info: trailing args do not trigger ExShowQuestInfo.
        let mut extra_out = Vec::new();
        runtime.on_html_link(&mut state, conn_id, "adventurer quest-info extra", &mut extra_out);
        let extra_pkts = extract_packets(&extra_out);
        assert_eq!(extra_pkts.iter().map(|p| p[0]).collect::<Vec<_>>(), vec![0x0f, 0x25]);

        // Negative control for quest-info: non-Adventurer talk session rejected.
        state.sessions.get_mut(&conn_id).unwrap().active_npc_talk = Some(ActiveNpcTalk {
            self_id: 7001,
            object_id: lector_id,
            name: "Lector".to_string(),
            title: String::new(),
        });
        assert!(only_action_failed(&call_quest_info(&mut state)), "non-Adventurer quest-info must be rejected");
    }

    #[test]
    fn newbie_buff_level_25_cutoff_and_npc_speaker_attribution() {
        let (_temp, runtime, conn_id, _lector_id) = test_runtime_with_real_data();
        let mut state = runtime.state.lock().unwrap();
        let player_id = state.sessions[&conn_id].actor.as_ref().unwrap().char_id as u32;
        let (nx, ny, nz) = (-84_000_i32, 244_000_i32, -3_720_i32);
        let (npc_oid, npc_name) = spawn_test_npc(&runtime.world_data, &mut state, 7009, nx, ny, nz);
        let _ = state.hot_world.set_position(player_id, nx as f32, ny as f32, nz as f32);
        state.sessions.get_mut(&conn_id).unwrap().active_npc_talk = Some(ActiveNpcTalk {
            self_id: 7009,
            object_id: npc_oid,
            name: npc_name.clone(),
            title: String::new(),
        });
        let read_say2 = |pkt: &[u8]| -> (i32, i32, String, String) {
            let mut r = PacketReader::new(pkt);
            (r.read_d().unwrap(), r.read_d().unwrap(), r.read_s().unwrap(), r.read_s().unwrap())
        };

        // Positive control: level 25 succeeds and speaks as the NPC.
        state.sessions.get_mut(&conn_id).unwrap().actor.as_mut().unwrap().level = 25;
        let mut ok_out = Vec::new();
        runtime.on_html_link(&mut state, conn_id, "newbie_buff windwalk", &mut ok_out);
        let ok_say = extract_packets(&ok_out)
            .into_iter()
            .find(|p| p[0] == 0x4a)
            .expect("newbie_buff windwalk must emit Say2 (0x4a)");
        let (speaker_id, channel, speaker_name, text) = read_say2(&ok_say);
        assert_eq!(speaker_id, npc_oid as i32);
        assert_eq!(channel, CHAT_ALL);
        assert_eq!(speaker_name, npc_name);
        assert!(text.contains("Wind Walk"), "unexpected text: {text}");

        // Negative control: level 26 is rejected with "level 25 or lower" spoken by the NPC.
        state.sessions.get_mut(&conn_id).unwrap().actor.as_mut().unwrap().level = 26;
        let mut hi_out = Vec::new();
        runtime.on_html_link(&mut state, conn_id, "newbie_buff windwalk", &mut hi_out);
        let hi_pkts = extract_packets(&hi_out);
        assert_eq!(hi_pkts.iter().map(|p| p[0]).collect::<Vec<_>>(), vec![0x4a, 0x25]);
        let (speaker_id, channel, speaker_name, text) = read_say2(&hi_pkts[0]);
        assert_eq!(speaker_id, npc_oid as i32);
        assert_eq!(channel, CHAT_ALL);
        assert_eq!(speaker_name, npc_name);
        assert!(text.contains("level 25 or lower") && !text.contains("under level 25"), "bad cutoff text: {text}");
    }

    #[test]
    fn admin_html_pages_fit_utf16le_limit_and_preserve_mainland_routes() {
        let html_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/Html");
        let admin_dir = html_root.join("Admin");
        let mut count = 0usize;
        for entry in std::fs::read_dir(&admin_dir).expect("read data/Html/Admin") {
            let path = entry.expect("dir entry").path();
            if path.extension().and_then(|s| s.to_str()) != Some("html") {
                continue;
            }
            count += 1;
            let text = std::fs::read_to_string(&path).expect("read admin html");
            let byte_len = text.encode_utf16().count() * 2;
            assert!(
                byte_len <= 8192,
                "{} exceeds 8192 UTF-16LE bytes ({byte_len})",
                path.display()
            );
            // Every internal `bypass -h html Admin/...` link must resolve to an existing .html page.
            let mut rest = text.as_str();
            let needle = "bypass -h html ";
            while let Some(idx) = rest.find(needle) {
                rest = &rest[idx + needle.len()..];
                let end = rest.find('"').unwrap_or(rest.len());
                let target = &rest[..end];
                assert!(
                    html_root.join(format!("{target}.html")).is_file(),
                    "broken html link {target:?} in {}",
                    path.display()
                );
                rest = &rest[end..];
            }
        }
        assert!(count >= 25, "expected Admin html pages to be checked, got {count}");

        let west = std::fs::read_to_string(admin_dir.join("teleport-mainland-west.html")).unwrap();
        let east = std::fs::read_to_string(admin_dir.join("teleport-mainland-east.html")).unwrap();
        let combined = format!("{west}\n{east}");
        let expected_coords = [
            "-80826 149775 -3045", "-89199 149962 -3590", "-94841 147430 -2675",
            "-56742 140569 -2630", "-66931 120296 -3656", "-53838 179285 -4642",
            "-90562 108182 -3553", "-12672 122776 -3118", "-20043 137688 -3898",
            "-56235 106668 -3758", "-26111 173692 -4154", "-23403 186599 -4319",
            "-16730 209417 -3665", "15664 142979 -2707", "15795 142347 -2680",
            "51055 141959 -2870", "17192 114178 -3441", "17736 114808 -11696",
            "17692 112284 -6585", "17835 170271 -3509", "46897 111567 -2070",
            "83400 147943 -3406", "47114 187152 -3487", "70000 126636 -3805",
            "86275 131264 -3658", "122551 137994 -3235", "122881 110792 -3727",
            "131355 114451 -3719", "154623 121134 -3809", "173826 115333 -7709",
            "42006 208234 -3756", "117110 76883 -2697", "105846 109762 -3170",
            "104413 33734 -3795", "124113 59232 -4583", "150477 85907 -2755",
            "165584 85997 -2340", "82960 53177 -1497", "87448 61460 -3664",
            "87252 85514 -3056", "85343 16267 -3640", "62425 30856 -3788",
            "54216 23826 -5380", "70833 6426 -3643", "114649 11115 -5128",
            "146785 25813 -2008", "172136 20325 -3326", "185395 20359 -3270",
            "150086 46733 -3412", "174528 52683 -4371", "146828 -12859 -4455",
            "114172 -18034 -1875", "109699 -7908 -2808", "111455 219400 -3546",
            "82192 226128 -3656", "87691 162835 -3520", "113708 178387 -3232",
        ];
        for coords in expected_coords {
            assert!(
                combined.contains(&format!("bypass admin-teleport {coords}")),
                "missing mainland teleport route {coords}"
            );
        }
        let idx = std::fs::read_to_string(admin_dir.join("teleport-mainland.html")).unwrap();
        assert!(idx.contains("Admin/teleport-mainland-west"));
        assert!(idx.contains("Admin/teleport-mainland-east"));
    }

    #[test]
    fn request_link_html_serves_safe_page_and_blocks_traversal() {
        let (_dir, runtime) = super::super::clan::tests::setup_clan_runtime("link_html");
        let mut state = runtime.state.lock().unwrap();
        let _id = super::super::clan::tests::spawn_clan_player(&runtime, &mut state, 1, "headless_lh1", "LinkUser", 20);
        let ops = |cmds: &[OutboundCmd]| -> Vec<u8> {
            cmds.iter()
                .filter_map(|c| match c {
                    OutboundCmd::Send(1, f) => l2_c4_protocol::unframe_body(f).ok().and_then(|b| b.first().copied()),
                    _ => None,
                })
                .collect()
        };

        // Positive control: builtin "noquest" HTML resolves with .htm suffix stripped
        // (send_npc_html emits NpcHtml 0x0f with exact body followed by ActionFailed 0x25).
        let mut out = Vec::new();
        runtime.on_request_link_html(&mut state, 1, "noquest.htm", &mut out);
        assert_eq!(ops(&out), vec![0x0f, 0x25]);
        let html_body = out
            .iter()
            .find_map(|c| match c {
                OutboundCmd::Send(1, f) => {
                    l2_c4_protocol::unframe_body(f).ok().filter(|b| b.first() == Some(&0x0f)).map(|b| b.to_vec())
                }
                _ => None,
            })
            .expect("0x0f NpcHtmlMessage");
        let mut r = l2_c4_protocol::PacketReader::new(&html_body);
        assert_eq!(r.read_d().unwrap(), state.sessions[&1].actor.as_ref().unwrap().char_id as i32);
        let html = r.read_s().unwrap();
        assert!(html.contains("not on a quest"), "expected noquest HTML body, got: {html}");

        // Negative controls: path traversal / bypass / missing page emit ActionFailed (0x25).
        for bad in ["../secret.htm", "bypass admin-level 80", "does_not_exist.html"] {
            out.clear();
            runtime.on_request_link_html(&mut state, 1, bad, &mut out);
            assert_eq!(ops(&out), vec![0x25], "expected ActionFailed for {bad:?}");
        }
    }
}
