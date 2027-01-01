//! Giran station service. Quotes are bound to one player, NPC, object and
//! enchant level. Only the confirmation trades the object in SQLite.
use super::npc_dialog::{html_esc, send_npc_html};
use super::*;
use crate::persistence::ItemRecord;
use l2_items_core::paperdoll::is_wearable_kind;
use std::fmt::Write;
use std::time::{Duration, Instant};

pub(super) const NPC: u32 = 90001;
const PREFIX: &str = "crystallization-station";
const PAGE: usize = 6;
const LIFETIME: Duration = Duration::from_secs(120);

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Reward {
    pub skill: i32,
    pub crystal: u32,
    pub gross: i64,
}

/// The station keeps ceil(15%) of EACH item. Never pool a batch first.
pub(super) fn net(gross: i64) -> i64 {
    gross * 85 / 100
}

pub(super) fn quote(data: &LoadedWorldData, item: &ItemRecord) -> Option<Reward> {
    if item.amount != 1
        || item.equipped
        || l2_siege_core::olympiad::is_hero_weapon_id(i64::from(item.self_id))
        || olympiad::is_hero_circlet(item.self_id)
        || olympiad::is_noblesse_tiara(item.self_id)
        || l2_items_core::enchant_rules::is_fishing_rod(item.self_id as i32)
    {
        return None;
    }
    let template = data.static_world.get_item(item.self_id)?;
    let meta = data.static_world.get_item_meta(item.self_id)?;
    if !is_wearable_kind(&meta.kind) {
        return None;
    }
    let (rank, skill, crystal) = items::crystallize_grade_spec(&meta.rank)?;
    let gross = l2_items_core::enchant_rules::crystal_count(
        i32::try_from(template.cristals).ok()?,
        rank,
        meta.kind.starts_with("Weapon."),
        i32::from(item.enchant),
    );
    (gross > 0 && data.item_wire.contains_key(&crystal)).then_some(Reward {
        skill,
        crystal,
        gross: i64::from(gross),
    })
}

pub(super) struct Offer {
    owner: i64,
    npc: u32,
    object: i64,
    item: u32,
    enchant: i16,
    reward: Reward,
    created: Instant,
    token: String,
}

fn eligible(
    data: &LoadedWorldData,
    store: &WorldStore,
    state: &WorldState,
    owner: i64,
    item: &ItemRecord,
) -> Option<Reward> {
    let r = quote(data, item)?;
    if net(r.gross) < 1 || summon::is_pet_control_item_locked(state, store, owner, item.id) {
        return None;
    }
    Some(r)
}

fn confirm(
    data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &WorldState,
    offer: &Offer,
) -> Option<()> {
    let mut db = store.lock().ok()?;
    let row = db
        .load_items(offer.owner)
        .ok()?
        .into_iter()
        .find(|i| i.id == offer.object)?;
    if row.self_id != offer.item
        || row.enchant != offer.enchant
        || eligible(data, &db, state, offer.owner, &row)? != offer.reward
    {
        return None;
    }
    db.crystallize_inventory_item(
        offer.owner,
        row.id,
        row.self_id,
        i32::from(row.enchant),
        offer.reward.crystal,
        &data.item_wire[&offer.reward.crystal].name,
        net(offer.reward.gross),
    )
    .ok()?;
    Some(())
}

fn handle(
    data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn: u64,
    parts: &[&str],
    out: &mut Vec<OutboundCmd>,
) -> Option<()> {
    let pending = state.sessions.get_mut(&conn)?.crystal_offer.take();
    let (owner, npc) = npc_dialog::nearby_item_service(state, conn, NPC)?;
    let mut html = String::from("<html><body>Crystallization Station<br>");
    let mut page = 0;
    match parts {
        [PREFIX] => {}
        [PREFIX, "page", p] => page = p.parse::<usize>().ok()?,
        [PREFIX, "preview", id] => {
            let object = id.parse::<i64>().ok()?;
            let db = store.lock().ok()?;
            let row = db
                .load_items(owner)
                .ok()?
                .into_iter()
                .find(|r| r.id == object)?;
            let reward = eligible(data, &db, state, owner, &row)?;
            drop(db);
            let mut bytes = [0u8; 16];
            getrandom::fill(&mut bytes).ok()?;
            let token = format!("{:032x}", u128::from_le_bytes(bytes));
            write!(html,r#"+{} {}<br><br>Crystals {} {}<br>Service fee (15%, rounded up) {}<br>You receive {} {}<br><br>This will permanently destroy the item.<br><br><a action="bypass -h {PREFIX} apply {token}">Confirm crystallization</a><br><a action="bypass -h {PREFIX}">Back</a></body></html>"#,
                row.enchant,html_esc(&row.name),reward.gross,html_esc(&data.item_wire[&reward.crystal].name),
                reward.gross-net(reward.gross),net(reward.gross),html_esc(&data.item_wire[&reward.crystal].name)).ok()?;
            state.sessions.get_mut(&conn)?.crystal_offer = Some(Box::new(Offer {
                owner,
                npc,
                object,
                item: row.self_id,
                enchant: row.enchant,
                reward,
                created: Instant::now(),
                token,
            }));
            send_npc_html(&mut state.sessions, conn, npc, &html, out);
            return Some(());
        }
        [PREFIX, "apply", token] => {
            let o = pending?;
            if o.owner != owner
                || o.npc != npc
                || o.token != *token
                || o.created.elapsed() > LIFETIME
            {
                return None;
            }
            confirm(data, store, state, &o)?;
            items::refresh_actor_equipment_and_stats(
                data, store, state, conn, true, false, true, out,
            );
            write!(
                html,
                "You received {} {}.<br><br>",
                net(o.reward.gross),
                html_esc(&data.item_wire[&o.reward.crystal].name)
            )
            .ok()?;
        }
        _ => return None,
    }
    html.push_str("Crystallize unequipped D through S-grade gear.<br>No skill is required.<br>The station keeps 15% of the crystals, rounded up.<br><br>");
    let db = store.lock().ok()?;
    let choices = db
        .load_items(owner)
        .ok()?
        .into_iter()
        .filter(|r| eligible(data, &db, state, owner, r).is_some())
        .collect::<Vec<_>>();
    drop(db);
    let pages = choices.len().div_ceil(PAGE).max(1);
    page = page.min(pages - 1);
    if choices.is_empty() {
        html.push_str("You have no eligible unequipped equipment.<br>");
    }
    for item in choices.iter().skip(page * PAGE).take(PAGE) {
        write!(
            html,
            r#"<a action="bypass -h {PREFIX} preview {}">+{} {}</a><br>"#,
            item.id,
            item.enchant,
            html_esc(&item.name)
        )
        .ok()?;
    }
    if page > 0 {
        write!(
            html,
            r#"<a action="bypass -h {PREFIX} page {}">Previous</a><br>"#,
            page - 1
        )
        .ok()?;
    }
    if page + 1 < pages {
        write!(
            html,
            r#"<a action="bypass -h {PREFIX} page {}">Next</a><br>"#,
            page + 1
        )
        .ok()?;
    }
    html.push_str("</body></html>");
    send_npc_html(&mut state.sessions, conn, npc, &html, out);
    Some(())
}

fn reject(state: &mut WorldState, conn: u64, out: &mut Vec<OutboundCmd>) {
    let fail = l2_c4_protocol::game_responses::encode_action_failed();
    queue_send(&mut state.sessions, conn, &fail, out);
}

pub(super) fn open(
    data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn: u64,
    out: &mut Vec<OutboundCmd>,
) {
    if handle(data, store, state, conn, &[PREFIX], out).is_none() {
        reject(state, conn, out);
    }
}
pub(super) fn bypass(
    r: &GameRuntime,
    state: &mut WorldState,
    conn: u64,
    parts: &[&str],
    out: &mut Vec<OutboundCmd>,
) {
    if handle(&r.world_data, &r.store, state, conn, parts, out).is_none() {
        reject(state, conn, out);
    }
}
