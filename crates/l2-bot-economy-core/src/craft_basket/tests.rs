use super::*;

fn book() -> Catalog {
    let mut c = Catalog::default();
    for (id, output, units, inputs) in [
        (
            1,
            900,
            1,
            vec![(200, 2), (201, 1), (300, 3), (1458, 4), (1459, 5)],
        ),
        (2, 200, 3, vec![(100, 4), (301, 2)]),
        (3, 201, 1, vec![(200, 1), (100, 4), (300, 2)]),
    ] {
        c.recipes.insert(
            id,
            Recipe {
                id,
                output,
                units,
                inputs,
            },
        );
        if id != 1 {
            c.components.insert(output, id);
        }
    }
    c
}
fn stock(id: u32) -> Stock {
    match id {
        100 => Stock {
            bag: 1,
            warehouse: 2,
            advertised: Some((5, 4)),
            ..Default::default()
        },
        301 => Stock {
            npc: Some(1),
            advertised: Some((1, 5)),
            ..Default::default()
        },
        300 => Stock {
            bag: 1,
            advertised: Some((1, 1)),
            npc: Some(2),
            ..Default::default()
        },
        1458 => Stock {
            bag: 1,
            ..Default::default()
        },
        _ => Stock::default(),
    }
}
#[test]
fn repeated_inputs_share_stock_and_unused_output_without_double_counting() {
    let c = book();
    let plan = c.price(1, 100, stock, |id| Some(i64::from(id))).unwrap();
    assert_eq!(plan.price, 6 + 20 + 2 + 1 + 6);
    assert_eq!(plan.crystals, [3, 5]);
    assert_eq!(plan.withdraw, BTreeMap::from([(100, 2)]));
    assert_eq!(plan.buy, BTreeMap::from([(100, 5), (300, 1)]));
    assert_eq!(plan.shop, BTreeMap::from([(301, 2), (300, 3)]));
    assert_eq!(
        plan.make
            .iter()
            .map(|w| (w.recipe, w.batches))
            .collect::<Vec<_>>(),
        vec![(2, 1), (3, 1), (1, 1)]
    );
    assert!(
        c.price(1, plan.price - 1, stock, |id| Some(i64::from(id)))
            .is_none()
    );
}
#[test]
fn insufficient_stock_unknown_fees_and_cycles_stop_the_whole_order() {
    let mut c = book();
    assert!(
        c.price(1, 100, stock, |id| (id != 3).then_some(2))
            .is_none()
    );
    assert!(
        c.price(
            1,
            100,
            |id| if id == 100 {
                Stock::default()
            } else {
                stock(id)
            },
            |_| Some(2)
        )
        .is_none()
    );
    c.recipes.get_mut(&2).unwrap().inputs.push((201, 1));
    assert!(c.price(1, 100, stock, |_| Some(1)).is_none());
}
#[test]
fn a_finished_component_can_skip_its_workshop_and_raw_purchases() {
    let c = book();
    let order = c
        .price(
            1,
            2,
            |id| Stock {
                bag: if id == 200 { 2 } else { 100 },
                ..Default::default()
            },
            |id| (id == 1).then_some(2),
        )
        .unwrap();
    assert_eq!(order.make.len(), 1);
    assert!(order.buy.is_empty() && order.shop.is_empty() && order.withdraw.is_empty());
    assert_eq!(order.crystals, [0; 2]);
}
#[test]
fn hostile_or_broken_recipe_counts_cannot_wrap_or_force_unbounded_expansion() {
    let mut c = book();
    c.recipes.get_mut(&1).unwrap().inputs[0].1 = i64::MAX;
    assert!(c.price(1, i64::MAX, stock, |_| Some(0)).is_none());
    c.recipes.get_mut(&1).unwrap().inputs[0].1 = 500_000;
    assert!(c.price(1, i64::MAX, stock, |_| Some(i64::MAX)).is_none());
    c.recipes.get_mut(&1).unwrap().inputs[0].1 = 0;
    assert!(c.price(1, i64::MAX, stock, |_| Some(-1)).is_none());
}
