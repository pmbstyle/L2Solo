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
/// All 16 formerly disabled C4 quests (`Q11–Q19`, `Q31–Q33`, `Q35`, `Q37–Q39`) now have full NPC
/// templates and world spawns loaded in `data/Npcs/` and are active.
pub const DISABLED_QUEST_REASONS: &[(i32, &str)] = &[];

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
        assert!(DISABLED_QUEST_REASONS.is_empty());
        for qid in [11, 12, 13, 14, 15, 16, 17, 18, 19, 31, 32, 33, 34, 35, 37, 38, 39] {
            assert!(
                disabled_reason(qid).is_none(),
                "C4 quest Q{qid} must be enabled"
            );
        }
        let tools = equipment_tools_for_active(&[104, 999, 403]);
        assert_eq!(tools, vec![748, 1181, 1182]);
    }
}
