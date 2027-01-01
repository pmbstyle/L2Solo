use super::*;

#[test]
fn a_corrupt_native_row_cannot_keep_the_shop_budget_locked() {
    let mut p = serde_json::Map::new();
    p.insert(
        "kitRates".into(),
        json!([1463, 0.001, 2, 1061, 1, 0.001, -1, 0.25, 0]),
    );
    p.insert("nativeKit".into(),json!({"class":1,"level":30,"party":false,"target":48,"use":[10,1],"prices":[1000,10,-1,60,750,10]}));
    assert!(Plan::restore(&mut p).is_none());
}
