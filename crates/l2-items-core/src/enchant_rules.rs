//! Pure-safe C4 enchant rules: crystal yields, target eligibility, and safe thresholds.

pub fn crystal_bonus(grade: &str) -> Option<(i32, i32)> {
    match grade {
        "D" => Some((11, 90)),
        "C" => Some((6, 45)),
        "B" => Some((11, 67)),
        "A" => Some((19, 144)),
        "S" => Some((25, 250)),
        _ => None,
    }
}

pub fn crystal_count(base: i32, grade: &str, is_weapon: bool, enchant_level: i32) -> i32 {
    if base <= 0 {
        return 0;
    }
    let Some((armor_bonus, weapon_bonus)) = crystal_bonus(grade) else {
        return base;
    };
    let level = enchant_level.max(0);
    if level <= 0 {
        return base;
    }
    if is_weapon {
        base + weapon_bonus * if level > 3 { 2 * level - 3 } else { level }
    } else {
        base + armor_bonus * if level > 3 { 3 * level - 6 } else { level }
    }
}

pub fn is_fishing_rod(self_id: i32) -> bool {
    matches!(self_id, 6529..=6534 | 7560)
}

pub fn valid_enchant_target(
    category: Option<&str>,
    scroll_target: Option<&str>,
    item_grade: &str,
    scroll_grade: &str,
    self_id: i32,
    amount: i32,
) -> bool {
    let Some(cat) = category else {
        return false;
    };
    let expected_target = if cat == "weapon" { "weapon" } else { "armor" };
    if scroll_target != Some(expected_target) {
        return false;
    }
    if !item_grade.eq_ignore_ascii_case(scroll_grade) {
        return false;
    }
    if is_fishing_rod(self_id) || (7816..=7831).contains(&self_id) {
        return false;
    }
    amount == 1
}

pub fn is_safe_enchant(category: Option<&str>, slot: i32, level: i32, safe_max: i32, safe_max_full: i32) -> bool {
    if level < safe_max {
        return true;
    }
    category == Some("armor") && slot == 15 && level < safe_max_full
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_c4_crystal_counts_and_safe_thresholds() {
        assert_eq!(crystal_count(100, "B", true, 4), 100 + 67 * 5);
        assert_eq!(crystal_count(50, "A", false, 4), 50 + 19 * 6);
        assert!(is_safe_enchant(Some("armor"), 15, 3, 3, 4));
        assert!(!is_safe_enchant(Some("armor"), 10, 3, 3, 4));
    }
}
