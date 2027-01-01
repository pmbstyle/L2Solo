//! Optional parity oracle over the actual map. The normal test suite has
//! no Node or JS checkout dependency. Set L2SOLO_BOT_JS to the reference root.
use super::*;
use serde_json::json;
use std::process::{Command, Stdio};

pub(super) fn compare(world: &LoadedWorldData, spots: &[BotSpot]) {
    let Some(root) = std::env::var_os("L2SOLO_BOT_JS") else {
        return;
    };
    let areas = &world.areas;
    let (inputs, _, _) = spawn_inputs(world, areas);
    let rooms: Vec<_> = grid(&inputs)
        .spots
        .into_iter()
        .map(|cell| {
            cell.record_indices
                .iter()
                .map(|&index| {
                    let p = &inputs[index as usize];
                    let id = p.self_id as u32;
                    let clan = world.npc_clans.get(&id);
                    json!([
                        id,
                        p.x,
                        p.y,
                        p.z,
                        world.npc_templates[&id].hostile,
                        clan.map_or("", |c| c.clan_name.trim()),
                        clan.map_or(0., |c| c.help_radius)
                    ])
                })
                .collect::<Vec<_>>()
        })
        .collect();
    let mut groups: Vec<_> = world
        .minion_groups
        .iter()
        .map(|(&boss, rows)| {
            (
                boss,
                rows.iter()
                    .map(|r| json!({"minionId":r.minion_id,"min":r.min,"max":r.max}))
                    .collect::<Vec<_>>(),
            )
        })
        .collect();
    groups.sort_unstable_by_key(|row| row.0);
    let expected: Vec<_> = spots
        .iter()
        .map(|s| {
            let h = &s.habitat;
            let rows = h.pulls.as_ref().map_or(&[(1., 1.)][..], |p| &p.weights);
            (
                h.field,
                s.npc_id,
                h.pulls.as_ref().map_or(1., |p| p.mean),
                rows,
            )
        })
        .collect();
    let script = std::path::PathBuf::from(
        std::env::var_os("L2SOLO_BOT_REFERENCE_DIR")
            .expect("set L2SOLO_BOT_REFERENCE_DIR to the external bot lab scripts directory"),
    )
    .join("bot-pull-reference.js");
    let mut node = Command::new("node")
        .arg(script)
        .arg(root)
        .stdin(Stdio::piped())
        .spawn()
        .expect("start Node reference runner");
    let data = json!({"rooms":rooms,"groups":groups,"expected":expected});
    let sent = serde_json::to_writer(
        std::io::BufWriter::new(node.stdin.take().expect("reference runner has piped stdin")),
        &data,
    );
    let status = node.wait().expect("wait for Node reference runner");
    sent.expect("send reference inputs");
    assert!(status.success(), "JS pull reference returned {status}");
}
