use super::*;

#[test]
fn sixty_sources_match_js_across_every_c4_class_and_explicit_plan() {
    #[derive(serde::Deserialize)]
    struct Reference {
        sources: Vec<u32>,
        groups: Vec<Vec<u32>>,
        classes: Vec<(u32, String, usize)>,
    }
    let reference: Reference = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/bot-unseal.json"
    )))
    .unwrap();
    assert_eq!(reference.classes.len(), 89);
    assert_eq!(reference.sources.len(), 60);
    let mut explicit = 0;
    for (class, role, line) in reference.classes {
        let style = equip_compat::profile_for(&role, Some(class.into())).armor_style;
        let expected = &reference.groups[line];
        assert_eq!(expected.len(), reference.sources.len());
        assert_eq!(product(57, style, Some(5711)), None);
        for (&source, &want) in reference.sources.iter().zip(expected) {
            assert_eq!(
                product(source, style, None),
                Some(want),
                "{class}, {source}"
            );
            assert_eq!(product(source, style, Some(57)), Some(want));
            for recipe in options(source) {
                assert_eq!(
                    product(source, style, Some(recipe.product_id)),
                    Some(recipe.product_id)
                );
                explicit += 1;
            }
        }
    }
    assert_eq!(explicit, 8188);
}
