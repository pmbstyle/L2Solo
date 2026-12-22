//! Pure-safe market town selection policy matching `MarketTownPolicy.js`.
//!
//! Routes merchants and crafters from the five starter villages (No-Grade) to
//! mainland market towns as they progress into D-grade (Gludio 15% / Dion 85%,
//! plus station-trader towns) and C-grade+ (Giran).

use crate::merchant_stock::grade_for_level;
use crate::price_anchor::Grade;

/// Percentage of D-grade sellers assigned to Gludio instead of Dion.
pub const GLUDIO_D_GRADE_SHARE_PERCENT: u64 = 15;

/// Town reserved for bots carrying karma (`Karma.TOWN_NAME`).
pub const KARMA_TOWN_NAME: &str = "Floran Village";

/// Five starter villages and their captured `ShopPlaces.PLAZAS[name].travelCenter` coordinates.
pub const NO_GRADE_MARKETS: [(&str, f64, f64); 5] = [
    ("Talking Island", -84_700.0, 244_200.0),
    ("Elven Village", 46_600.0, 49_700.0),
    ("Dark Elven Village", 12_700.0, 16_600.0),
    ("Orc Village", -44_600.0, -112_400.0),
    ("Dwarven Village", 115_440.0, -178_580.0),
];

/// Mainland market town names accepted for D-grade+ traders and crafters.
pub const MAINLAND_MARKETS: [&str; 11] = [
    "Giran",
    "Dion",
    "Gludio",
    "Gludin",
    "Oren",
    "Hunter's Village",
    "Heine",
    "Aden",
    "Goddard",
    "Rune",
    "Floran Village",
];

/// Returns `true` if `town` is one of the five No-Grade starter villages.
#[inline]
pub fn is_starter_village(town: &str) -> bool {
    NO_GRADE_MARKETS.iter().any(|&(name, _, _)| name == town)
}

/// Returns `true` if `town` is a mainland market town.
#[inline]
pub fn is_mainland_market(town: &str) -> bool {
    MAINLAND_MARKETS.contains(&town)
}

/// Returns the starter village nearest `(loc_x, loc_y)`, or `None` for
/// non-finite coordinates or the origin `(0, 0)`.
pub fn nearest_no_grade_market(loc_x: f64, loc_y: f64) -> Option<&'static str> {
    if !loc_x.is_finite() || !loc_y.is_finite() || (loc_x == 0.0 && loc_y == 0.0) {
        return None;
    }
    let mut best: Option<(&'static str, f64)> = None;
    for &(name, mx, my) in &NO_GRADE_MARKETS {
        let dx = loc_x - mx;
        let dy = loc_y - my;
        let d2 = dx * dx + dy * dy;
        if !d2.is_finite() {
            continue;
        }
        if best.is_none_or(|(_, best_d2)| d2 < best_d2) {
            best = Some((name, d2));
        }
    }
    best.map(|(name, _)| name)
}

/// Deterministic D-grade hub split matching `MarketTownPolicy.dGradeMarketFor`:
/// 15% Gludio, 85% Dion based on `abs(character_id) % 100`.
#[inline]
pub fn d_grade_market_for(character_id: i64) -> &'static str {
    let bucket = character_id.unsigned_abs() % 100;
    if bucket < GLUDIO_D_GRADE_SHARE_PERCENT {
        "Gludio"
    } else {
        "Dion"
    }
}

/// Resolves the target market town for a bot selling items of `grades`,
/// matching `MarketTownPolicy.targetTownForItems`.
pub fn target_town_for_grades(
    character_id: i64,
    karma: i32,
    store_town: Option<&str>,
    grades: &[Grade],
    origin_xy: Option<(f64, f64)>,
) -> String {
    if karma > 0 {
        return KARMA_TOWN_NAME.to_string();
    }
    if let Some(held) = store_town.filter(|t| !t.is_empty()) {
        return held.to_string();
    }
    let has_higher = grades
        .iter()
        .any(|g| matches!(g, Grade::C | Grade::B | Grade::A | Grade::S));
    let has_d = grades.contains(&Grade::D);
    let only_no_grade = !grades.is_empty() && grades.iter().all(|g| *g == Grade::None);
    if only_no_grade {
        if let Some((ox, oy)) = origin_xy {
            if let Some(nearest) = nearest_no_grade_market(ox, oy) {
                return nearest.to_string();
            }
        }
        return "Giran".to_string();
    }
    if !has_higher && has_d {
        return d_grade_market_for(character_id).to_string();
    }
    "Giran".to_string()
}

/// Convenience wrapper selecting the target market town from a bot's level grade.
pub fn target_town_for_bot(
    character_id: i64,
    level: i32,
    karma: i32,
    store_town: Option<&str>,
    origin_xy: Option<(f64, f64)>,
) -> String {
    let grade = grade_for_level(f64::from(level.max(1)));
    target_town_for_grades(character_id, karma, store_town, &[grade], origin_xy)
}

/// Returns `true` when `town` is already valid for the bot's grade tier so
/// seated merchants and crafters do not oscillate unnecessarily between hubs.
pub fn town_matches_grade_tier(
    town: &str,
    level: i32,
    karma: i32,
    store_town: Option<&str>,
) -> bool {
    if karma > 0 {
        return town == KARMA_TOWN_NAME || town.eq_ignore_ascii_case("floran_village");
    }
    if let Some(held) = store_town.filter(|t| !t.is_empty()) {
        return town == held;
    }
    match grade_for_level(f64::from(level.max(1))) {
        Grade::None => is_starter_village(town),
        Grade::D => is_mainland_market(town) && town != KARMA_TOWN_NAME,
        Grade::C | Grade::B | Grade::A | Grade::S => {
            is_mainland_market(town) && town != KARMA_TOWN_NAME && !matches!(town, "Gludio" | "Dion")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nearest_no_grade_market_covers_all_five_starter_villages() {
        for &(expected, x, y) in &NO_GRADE_MARKETS {
            assert_eq!(nearest_no_grade_market(x + 250.0, y - 180.0), Some(expected));
            assert!(is_starter_village(expected));
        }
        assert!(!is_starter_village("Giran"));
        assert!(!is_starter_village("Dion"));
        // Negative controls: origin and non-finite coords return None.
        assert_eq!(nearest_no_grade_market(0.0, 0.0), None);
        assert_eq!(nearest_no_grade_market(f64::NAN, 100.0), None);
        assert_eq!(nearest_no_grade_market(100.0, f64::INFINITY), None);
        assert_eq!(nearest_no_grade_market(1e200, 1e200), None);
    }

    #[test]
    fn d_grade_split_is_exact_15_gludio_85_dion() {
        let mut gludio = 0usize;
        let mut dion = 0usize;
        for id in 0..100i64 {
            match d_grade_market_for(id) {
                "Gludio" => gludio += 1,
                "Dion" => dion += 1,
                other => panic!("unexpected D-grade market: {other}"),
            }
        }
        assert_eq!(gludio, 15);
        assert_eq!(dion, 85);
        assert_eq!(d_grade_market_for(-14), "Gludio");
        assert_eq!(d_grade_market_for(-15), "Dion");
    }

    #[test]
    fn target_town_respects_karma_store_town_and_grade_priority() {
        assert_eq!(
            target_town_for_grades(1, 10, Some("Giran"), &[Grade::C], None),
            "Floran Village"
        );
        assert_eq!(
            target_town_for_grades(1, 0, Some("Oren"), &[Grade::None], Some((-84_700.0, 244_200.0))),
            "Oren"
        );
        assert_eq!(
            target_town_for_grades(1, 0, None, &[Grade::None], Some((46_600.0, 49_700.0))),
            "Elven Village"
        );
        assert_eq!(
            target_town_for_grades(1, 0, None, &[Grade::None], Some((0.0, 0.0))),
            "Giran"
        );
        assert_eq!(
            target_town_for_grades(10, 0, None, &[Grade::None, Grade::D], None),
            "Gludio"
        );
        assert_eq!(
            target_town_for_grades(20, 0, None, &[Grade::None, Grade::D], None),
            "Dion"
        );
        assert_eq!(
            target_town_for_grades(10, 0, None, &[Grade::D, Grade::C], None),
            "Giran"
        );
        assert_eq!(
            target_town_for_grades(10, 0, None, &[Grade::A], None),
            "Giran"
        );
        assert_eq!(target_town_for_grades(10, 0, None, &[], None), "Giran");
        assert_eq!(
            target_town_for_grades(10, 0, Some(""), &[Grade::C], None),
            "Giran"
        );
    }

    #[test]
    fn target_town_for_bot_and_tier_match_prevent_oscillation() {
        assert_eq!(
            target_town_for_bot(5, 10, 0, None, Some((115_440.0, -178_580.0))),
            "Dwarven Village"
        );
        assert_eq!(target_town_for_bot(5, 25, 0, None, None), "Gludio");
        assert_eq!(target_town_for_bot(25, 25, 0, None, None), "Dion");
        assert_eq!(target_town_for_bot(25, 40, 0, None, None), "Giran");
        assert_eq!(target_town_for_bot(25, 55, 0, None, None), "Giran");

        assert!(town_matches_grade_tier("Talking Island", 10, 0, None));
        assert!(!town_matches_grade_tier("Talking Island", 20, 0, None));
        assert!(town_matches_grade_tier("Dion", 25, 0, None));
        assert!(town_matches_grade_tier("Gludio", 25, 0, None));
        assert!(!town_matches_grade_tier("Dion", 40, 0, None));
        assert!(!town_matches_grade_tier("Gludio", 40, 0, None));
        assert!(town_matches_grade_tier("Giran", 40, 0, None));
        assert!(town_matches_grade_tier("Oren", 45, 0, None));
        assert!(town_matches_grade_tier("Dion", 45, 0, Some("Dion")));
        assert!(!town_matches_grade_tier("Giran", 45, 0, Some("Dion")));
        assert!(!town_matches_grade_tier("Dwarven Village", 45, 0, None));
        assert!(town_matches_grade_tier("Floran Village", 45, 10, None));
        assert!(town_matches_grade_tier("floran_village", 45, 10, None));
        assert!(!town_matches_grade_tier("Floran Village", 45, 0, None));
        assert!(!town_matches_grade_tier("Giran", 45, 10, None));
    }
}
