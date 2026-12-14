//! Pure-safe C4 utility item handler lookup table.

/// Sorted `(item_id, handler)` pairs.
pub const UTILITY_ITEMS: &[(i32, &str)] = &[
    (1665, "WorldMap"),
    (1863, "WorldMap"),
    (4393, "Calculator"),
    (4625, "RollingDice"),
    (4626, "RollingDice"),
    (4627, "RollingDice"),
    (4628, "RollingDice"),
    (5555, "SpecialXMas"),
    (5588, "Book"),
    (5707, "SevenSignsRecord"),
    (6317, "Book"),
    (7063, "Book"),
    (7064, "Book"),
    (7065, "Book"),
    (7066, "Book"),
    (7082, "Book"),
    (7083, "Book"),
    (7084, "Book"),
    (7085, "Book"),
    (7086, "Book"),
    (7087, "Book"),
    (7088, "Book"),
    (7089, "Book"),
    (7090, "Book"),
    (7091, "Book"),
    (7092, "Book"),
    (7093, "Book"),
    (7094, "Book"),
    (7095, "Book"),
    (7096, "Book"),
    (7097, "Book"),
    (7098, "Book"),
    (7099, "Book"),
    (7100, "Book"),
    (7101, "Book"),
    (7102, "Book"),
    (7103, "Book"),
    (7104, "Book"),
    (7105, "Book"),
    (7106, "Book"),
    (7107, "Book"),
    (7108, "Book"),
    (7109, "Book"),
    (7110, "Book"),
    (7111, "Book"),
    (7112, "Book"),
    (7561, "Book"),
];

pub fn resolve_utility_item(self_id: i32) -> Option<&'static str> {
    UTILITY_ITEMS
        .binary_search_by_key(&self_id, |&(id, _)| id)
        .ok()
        .map(|idx| UTILITY_ITEMS[idx].1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_utility_handlers() {
        assert_eq!(resolve_utility_item(1665), Some("WorldMap"));
        assert_eq!(resolve_utility_item(4625), Some("RollingDice"));
        assert_eq!(resolve_utility_item(7561), Some("Book"));
        assert_eq!(resolve_utility_item(999999), None);
    }
}
