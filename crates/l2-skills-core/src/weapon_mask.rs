//! L2WeaponType bitmask helpers for C4 `weaponsAllowed` skill conditions.

pub const TWO_HANDED_SLOT: i32 = 14;
pub const SHIELD_MASK: i32 = 1_048_576;

pub fn mask_for_kind(kind: &str) -> i32 {
    match kind {
        "Weapon.Sword" => 4,
        "Weapon.Blunt" => 8,
        "Weapon.Knife" => 16,
        "Weapon.Bow" => 32,
        "Weapon.Pole" => 64,
        "Weapon.Fist" => 256,
        "Weapon.Dual" => 512,
        "Weapon.DualFist" => 1024,
        "Weapon.GreatSword" => 2048,
        "Weapon.BigBlunt" => 16384,
        _ => 0,
    }
}

pub fn weapon_type(kind: &str, slot: Option<i32>) -> String {
    if kind == "Weapon.Blunt" && slot == Some(TWO_HANDED_SLOT) {
        "Weapon.BigBlunt".to_string()
    } else {
        kind.to_string()
    }
}

pub fn compute_weapon_mask(kind: &str, slot: Option<i32>, has_shield: bool) -> i32 {
    let resolved_kind = weapon_type(kind, slot);
    let base = mask_for_kind(&resolved_kind);
    if has_shield {
        base | SHIELD_MASK
    } else {
        base
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_two_handed_blunt_and_shield_masks() {
        assert_eq!(weapon_type("Weapon.Blunt", Some(14)), "Weapon.BigBlunt");
        assert_eq!(weapon_type("Weapon.Blunt", Some(7)), "Weapon.Blunt");
        assert_eq!(compute_weapon_mask("Weapon.Dual", Some(14), false), 512);
        assert_eq!(
            compute_weapon_mask("Weapon.Sword", Some(7), true),
            4 | SHIELD_MASK
        );
    }
}
