//! Central quest registry metadata (temporary equipment tools & disabled quest reasons).

/// Temporary equipment items supplied and reclaimed by native quests.
/// Worker-safe passive metadata used by `ItemAcquisitionCatalog` without loading quest handlers.
pub const EQUIPMENT_TOOLS_BY_QUEST: &[(i32, &[i32])] = &[
    (104, &[748]),
    (401, &[1142]),
    (403, &[1181, 1182]),
    (407, &[1213]),
    (212, &[3027]),
    (224, &[3028]),
    (229, &[3029]),
    (218, &[3026]),
];

/// Disabled C4 quests whose required NPC/spawn templates are currently absent from the datapack.
pub const DISABLED_QUEST_REASONS: &[(i32, &str)] = &[
    (11, "Required NPC templates are absent: 8296, 8256, 8371"),
    (12, "Required NPC templates are absent: 8296, 8258, 8378"),
    (13, "Required NPC templates are absent: 8274, 8539"),
    (14, "Required NPC templates are absent: 8263, 8538"),
    (15, "Required NPC templates are absent: 8302, 8517, 8518"),
    (16, "Required NPC templates are absent: 8517, 8512-8516"),
    (17, "Required NPC templates are absent: 8517, 8508-8511"),
    (18, "Required NPC templates are absent: 8314, 8315, 8555"),
    (19, "Required NPC templates are absent: 8302, 8537"),
    (31, "Required NPC templates are absent: 8555, 8661-8665"),
    (
        32,
        "Required NPC template 8706 is absent and kill target 135 has no world spawn",
    ),
    (33, "Required NPC template 8520 is absent"),
    (35, "Required kill target 135 has no world spawn"),
    (37, "Required NPC templates are absent: 8520, 8521, 8627"),
    (38, "Required NPC templates are absent: 1100, 1101"),
    (39, "Required NPC template 925 is absent"),
];

pub fn disabled_reason(quest_id: i32) -> Option<&'static str> {
    DISABLED_QUEST_REASONS
        .iter()
        .find(|&&(id, _)| id == quest_id)
        .map(|&(_, reason)| reason)
}

/// Returns all temporary equipment item IDs owned by active quests in `active_quest_ids` order.
pub fn equipment_tools_for_active(active_quest_ids: &[i32]) -> Vec<i32> {
    let mut out = Vec::new();
    for &qid in active_quest_ids {
        if let Some(&(_, items)) = EQUIPMENT_TOOLS_BY_QUEST.iter().find(|&&(id, _)| id == qid) {
            out.extend_from_slice(items);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disabled_and_equipment_tools_lookup() {
        assert!(disabled_reason(11).is_some());
        assert!(disabled_reason(34).is_none());
        let tools = equipment_tools_for_active(&[104, 999, 403]);
        assert_eq!(tools, vec![748, 1181, 1182]);
    }
}
