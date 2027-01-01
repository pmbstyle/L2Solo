//! Permanent town service, distinct from the roaming Seven Signs NPC.
//! The custom template uses the same C4 model with a different server id.
use super::npc_dialog::{html_esc, send_npc_html};
use super::*;
use crate::persistence::giran_mammon::{Exchange, options};
use std::fmt::Write;

pub(super) const NPC: u32 = 90003;
const PREFIX: &str = "mammon-unseal";
const PAGE: usize = 8;

fn handle(
    w: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    s: &mut WorldState,
    conn: u64,
    parts: &[&str],
    out: &mut Vec<OutboundCmd>,
) -> Option<()> {
    let (owner, npc) = npc_dialog::nearby_item_service(s, conn, NPC)?;
    let mut page = 0;
    let mut message = String::new();
    match parts {
        [PREFIX] => {}
        [PREFIX, "page", p] => page = p.parse::<usize>().ok()?,
        [PREFIX, "exchange", id, product] => {
            let obj = id.parse::<i64>().ok()?;
            let product = product.parse::<u32>().ok()?;
            {
                let mut db = store.lock().ok()?;
                let row = db
                    .load_items(owner)
                    .ok()?
                    .into_iter()
                    .find(|r| r.id == obj && !r.equipped)?;
                if summon::is_pet_control_item_locked(s, &db, owner, obj) {
                    return None;
                }
                let exchange = Exchange::prepare(w, &row, product)?;
                db.unseal_in_giran(owner, exchange).ok()?;
            }
            items::refresh_actor_equipment_and_stats(w, store, s, conn, true, false, true, out)?;
            write!(
                message,
                "Unsealed {}.<br>",
                html_esc(&w.item_wire.get(&product)?.name)
            )
            .ok()?;
        }
        _ => return None,
    }
    let mut html = format!(
        "<html><body>Blacksmith of Mammon<br>Unsealing is free. Enchantment is preserved.<br>Unequip an item before unsealing it.<br>{message}"
    );
    let db = store.lock().ok()?;
    let rows = db.load_items(owner).ok()?;
    let mut choices = Vec::new();
    for item in rows
        .iter()
        .filter(|r| !r.equipped && r.amount == 1 && !options(r.self_id).is_empty())
    {
        if summon::is_pet_control_item_locked(s, &db, owner, item.id) {
            continue;
        }
        for recipe in options(item.self_id) {
            let id = recipe.product_id;
            if Exchange::prepare(w, item, id).is_some() {
                choices.push((item.id, item.enchant, id))
            }
        }
    }
    drop(db);
    let pages = choices.len().div_ceil(PAGE).max(1);
    page = page.min(pages - 1);
    if choices.is_empty() {
        html.push_str("You have no unequipped sealed equipment.<br>");
    }
    for &(obj, ench, target) in choices.iter().skip(page * PAGE).take(PAGE) {
        write!(
            html,
            r#"<a action="bypass -h {PREFIX} exchange {obj} {target}">+{ench} {}</a><br>"#,
            html_esc(&w.item_wire[&target].name)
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
    send_npc_html(&mut s.sessions, conn, npc, &html, out);
    Some(())
}

fn reject(s: &mut WorldState, conn: u64, out: &mut Vec<OutboundCmd>) {
    queue_send(
        &mut s.sessions,
        conn,
        &l2_c4_protocol::game_responses::encode_action_failed(),
        out,
    );
}
pub(super) fn open(
    w: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    s: &mut WorldState,
    conn: u64,
    out: &mut Vec<OutboundCmd>,
) {
    if handle(w, store, s, conn, &[PREFIX], out).is_none() {
        reject(s, conn, out)
    }
}
pub(super) fn bypass(
    rt: &GameRuntime,
    s: &mut WorldState,
    conn: u64,
    parts: &[&str],
    out: &mut Vec<OutboundCmd>,
) {
    if handle(&rt.world_data, &rt.store, s, conn, parts, out).is_none() {
        reject(s, conn, out)
    }
}
