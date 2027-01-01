//! Earlier clients publish their distribution even with all windows closed.
use super::*;
use std::fmt::Write;
pub(super) fn handle(
    rt: &GameRuntime,
    state: &mut WorldState,
    who: Owner,
    parts: &[&str],
    out: &mut Vec<OutboundCmd>,
) {
    let conn = who.conn;
    let h = &mut state.sessions.get_mut(&conn).expect("active connection has a session").party_hub;
    let mut opening = false;
    match parts {
        [_, "distribution", v @ ("0" | "1" | "2" | "3" | "4")] => {
            h.distribution = v.parse().unwrap_or(0);
            let dist = h.distribution;
            if let Some(main) = who.main(state) {
                let g = state.sim.parties.groups.get_mut(&main).expect("main party is registered");
                g.roster.set_distribution(dist);
                sync_loot(state, main);
                refresh_all_windows(state, main, out)
            }
            return;
        }
        [_, "open", v @ ("1" | "2" | "3")] => {
            h.actor = who.id;
            h.page = None;
            h.version = 0;
            h.legacy = v.parse().unwrap_or_default();
            opening = true;
        }
        [_, "open", "0"] => return open(rt, state, who, 0, "party", out),
        _ if h.legacy == 0 || h.actor != who.id => return,
        [_, "close"] => {
            h.legacy = 0;
            return;
        }
        [_, "refresh"] => (),
        [_, "action", args @ ..] => {
            if control::player(state, conn).is_ok() {
                let _ = actions::orders(rt, state, who, "main", args, out);
            }
        }
        [_, "member", id, op] => {
            if let Ok(id) = id.parse()
                && control::player(state, conn).is_ok()
            {
                let _ = actions::member(rt, state, who, id, op, out);
            }
        }
        _ => return,
    }
    let version = state.sessions[&conn].party_hub.legacy;
    let mut v = Snapshot {
        scope: "main".into(),
        ..Default::default()
    };
    render::settings(state, who, &mut v);
    render::members(rt, state, who, &mut v);
    let movement = if v.movement == "hold" {
        "hold"
    } else {
        "follow"
    };
    let mut text = format!(
        "L2SOLO_PARTY_V{version}\nstate\t{}\t{}\t{}\t{}\t{}",
        v.combat,
        movement,
        v.pull,
        v.rows.len(),
        opening as u8
    );
    if version >= 2 {
        let _ = write!(text, "\t{}", v.loot as u8);
    }
    let l = &state.sim.living;
    for row in v.rows {
        let stance = if row.count > 0 {
            "pulling"
        } else if row.selected {
            "hold"
        } else {
            "follow"
        };
        let role = &l.bots[l.by_id[&row.id]].role;
        let _ = write!(
            text,
            "\nmember\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
            row.id,
            wire::field(&row.name, 32),
            row.level,
            wire::field(&row.detail, 40),
            wire::field(role, 16),
            stance,
            stance,
            wire::field(&row.note, 64),
            (row.actions & wire::PULL != 0) as u8
        );
        if version == 3 {
            let _ = write!(text, "\t{}", row.class_id.unwrap_or(-1));
        }
    }
    queue_send(
        &mut state.sessions,
        conn,
        &l2_c4_protocol::social_responses::encode_npc_html(who.id as i32, &text),
        out,
    )
}
