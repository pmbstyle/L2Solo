#![forbid(unsafe_code)]

//! C4 conformance vectors for the public pure helper module `l2_server::warehouse_limits`.
//!
//! `warehouse.capacity` and the pure limit/table portion of `store.limits_and_restrictions`
//! are implemented in `crates/l2-server/src/warehouse_limits.rs` (a public module). These
//! tests execute the committed oracle vectors against that public API so the conformance
//! bridge can classify those rules as vector-executable via existing-test coverage.
//!
//! Not executed here (still unexecuted in the conformance bridge, kept visible in mapping/handoff):
//! - the 36 `limit-*` edge vectors with JavaScript input coercion (`level` 8.5 / "4" / null);
//! - the 27 `store.limits_and_restrictions` runtime shapes (`title-*`, `rows-*`, `sell-*`, `buy-*`)
//!   whose eligibility/ordering logic lives in private l2-server runtime modules (`private_store.rs`, `shop.rs`).
//! Expected values are read from the oracle vectors and never recomputed from the implementation.

use std::fs;
use std::path::PathBuf;

use l2_server::warehouse_limits::{
    effective_personal_warehouse_capacity, ex_storage_max_count, inventory_withdraw_fits,
    legacy_player_warehouse_slots_valid, personal_warehouse_capacity, private_buy_limit,
    private_sell_limit, warehouse_deposit_fits, DWARF_RACE, EXPAND_TRADE_SKILL_ID,
};
use serde_json::Value;

fn vectors_file(name: &str) -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../verification/c4/oracle-vectors")
        .join(name);
    let raw = fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    serde_json::from_str(&raw).unwrap_or_else(|e| panic!("parse {}: {e}", path.display()))
}

fn num(value: &Value, key: &str) -> i64 {
    value
        .get(key)
        .and_then(Value::as_i64)
        .unwrap_or_else(|| panic!("missing integer {key} in {value}"))
}

fn i32_of(value: &Value, key: &str) -> i32 {
    i32::try_from(num(value, key)).unwrap_or_else(|_| panic!("{key} out of i32 range"))
}

fn bool_of(value: &Value, key: &str) -> bool {
    value
        .get(key)
        .and_then(Value::as_bool)
        .unwrap_or_else(|| panic!("missing bool {key} in {value}"))
}

fn optional_u16(value: &Value, key: &str) -> Option<u16> {
    match value.get(key) {
        None | Some(Value::Null) => None,
        Some(v) => Some(u16::try_from(v.as_i64().expect("integer legacy slots")).expect("u16 legacy slots")),
    }
}

#[test]
fn warehouse_capacity_vectors_match_server_pure_limits() {
    let root = vectors_file("warehouse-capacity.json");
    let vectors = root
        .get("vectors")
        .and_then(Value::as_array)
        .expect("vectors array");
    let mut checked = 0usize;
    for vector in vectors {
        if vector.get("ruleId").and_then(Value::as_str) != Some("warehouse.capacity") {
            continue;
        }
        let id = vector.get("id").and_then(Value::as_str).expect("vector id");
        let inputs = vector.get("inputs").expect("inputs");
        let expected = vector.get("expected").expect("expected");
        let prefix = id.split('-').next().expect("id prefix");
        checked += 1;
        match prefix {
            "capacity" | "max" | "player" => {
                let race = i32_of(inputs, "race");
                let level = i32_of(inputs, "skillLevel");
                assert_eq!(
                    personal_warehouse_capacity(race, level) as i64,
                    num(expected, "capacity"),
                    "{id}: capacity"
                );
                if expected.get("maxCapacityNoDwarf").is_some() {
                    assert_eq!(
                        personal_warehouse_capacity(0, 8) as i64,
                        num(expected, "maxCapacityNoDwarf"),
                        "{id}: maxCapacityNoDwarf"
                    );
                }
                if expected.get("maxCapacityDwarf").is_some() {
                    assert_eq!(
                        personal_warehouse_capacity(DWARF_RACE, 8) as i64,
                        num(expected, "maxCapacityDwarf"),
                        "{id}: maxCapacityDwarf"
                    );
                }
                // `preCutoverJsPlayerDefault` (300) is reference policy metadata with no Rust output;
                // the C4 pure capacity (`capacity`) is asserted above.
            }
            "legacy" => {
                let race = i32_of(inputs, "race");
                let level = i32_of(inputs, "skillLevel");
                let legacy = u16::try_from(num(inputs, "legacyPlayerWarehouseSlots")).expect("legacy u16");
                assert_eq!(
                    effective_personal_warehouse_capacity(race, level, Some(legacy)) as i64,
                    num(expected, "capacity"),
                    "{id}: legacy capacity"
                );
                assert_eq!(
                    legacy_player_warehouse_slots_valid(legacy),
                    bool_of(expected, "legacyValid"),
                    "{id}: legacyValid"
                );
            }
            "exstorage" => {
                let race = i32_of(inputs, "race");
                let legacy = optional_u16(inputs, "legacyPlayerWarehouseSlots");
                let actual = ex_storage_max_count(
                    race,
                    i32_of(inputs, "expandInventory"),
                    i32_of(inputs, "expandTrade"),
                    i32_of(inputs, "expandStorage"),
                    i32_of(inputs, "expandDwarvenCraft"),
                    i32_of(inputs, "expandCommonCraft"),
                    legacy,
                );
                for (key, actual_value) in [
                    ("inventory", i64::from(actual.inventory)),
                    ("warehouse", i64::from(actual.warehouse)),
                    ("clanWarehouse", i64::from(actual.clan_warehouse)),
                    ("privateSell", i64::from(actual.private_sell)),
                    ("privateBuy", i64::from(actual.private_buy)),
                    ("dwarfRecipe", i64::from(actual.dwarf_recipe)),
                    ("commonRecipe", i64::from(actual.common_recipe)),
                ] {
                    assert_eq!(actual_value, num(expected, key), "{id}: {key}");
                }
            }
            "deposit" => {
                let fits = warehouse_deposit_fits(
                    usize::try_from(num(inputs, "capacity")).expect("capacity"),
                    usize::try_from(num(inputs, "occupied")).expect("occupied"),
                    usize::try_from(num(inputs, "newSlots")).expect("newSlots"),
                );
                assert_eq!(fits, bool_of(expected, "fits"), "{id}: fits");
            }
            "withdraw" => {
                let fits = inventory_withdraw_fits(
                    usize::try_from(num(inputs, "capacity")).expect("capacity"),
                    usize::try_from(num(inputs, "occupied")).expect("occupied"),
                    usize::try_from(num(inputs, "newSlots")).expect("newSlots"),
                );
                assert_eq!(fits, bool_of(expected, "fits"), "{id}: fits");
            }
            other => panic!("{id}: unknown warehouse.capacity vector shape {other}"),
        }
    }
    assert_eq!(checked, 48, "warehouse.capacity executed vector count");
}

#[test]
fn store_limit_vectors_match_server_pure_limits() {
    let root = vectors_file("store.json");
    let vectors = root
        .get("vectors")
        .and_then(Value::as_array)
        .expect("vectors array");
    let mut executed = 0usize;
    let mut skipped = 0usize;
    for vector in vectors {
        if vector.get("ruleId").and_then(Value::as_str) != Some("store.limits_and_restrictions") {
            continue;
        }
        let id = vector.get("id").and_then(Value::as_str).expect("vector id");
        let inputs = vector.get("inputs").expect("inputs");
        let expected = vector.get("expected").expect("expected");
        let prefix = id.split('-').next().expect("id prefix");
        match prefix {
            "limit" => {
                // JavaScript coercion edges (8.5 / "4" / null) are reference input-normalization
                // shapes; the Rust pure limit functions take i32 and are not the coercion layer.
                let Some(level) = inputs.get("level").and_then(Value::as_i64) else {
                    skipped += 1;
                    continue;
                };
                executed += 1;
                let race = i32_of(inputs, "race");
                let limit = match i32_of(inputs, "type") {
                    1 => private_sell_limit(race, i32::try_from(level).expect("level i32")),
                    3 => private_buy_limit(race, i32::try_from(level).expect("level i32")),
                    other => panic!("{id}: unknown store type {other}"),
                };
                assert_eq!(i64::from(limit), num(expected, "limit"), "{id}: limit");
            }
            "max" => {
                executed += 1;
                assert_eq!(
                    i64::from(private_sell_limit(DWARF_RACE, 8)),
                    num(expected, "maxSell"),
                    "{id}: maxSell"
                );
                assert_eq!(
                    i64::from(private_buy_limit(DWARF_RACE, 8)),
                    num(expected, "maxBuy"),
                    "{id}: maxBuy"
                );
                assert_eq!(
                    i64::from(EXPAND_TRADE_SKILL_ID),
                    num(expected, "expandTradeSkillId"),
                    "{id}: expandTradeSkillId"
                );
            }
            "title" | "rows" | "sell" | "buy" => {
                // Runtime eligibility/ordering shapes (private `private_store.rs` / `shop.rs`);
                // tracked as unexecuted in mapping (`oracleVectorsExecutable` 73 of 136) and handoff.
                skipped += 1;
            }
            other => panic!("{id}: unknown store.limits_and_restrictions vector shape {other}"),
        }
    }
    assert_eq!(executed, 73, "store pure-limit executed vector count");
    assert_eq!(skipped, 63, "store runtime/coercion skipped vector count");
}
