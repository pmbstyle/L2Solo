//! Pure-safe C4 extractable items CSV parser and drop-group roller.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExtractableItemAmount {
    pub self_id: i32,
    pub amount: i32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ExtractableProductGroup {
    pub single: Option<ExtractableItemAmount>,
    pub items: Vec<ExtractableItemAmount>,
    pub chance: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ExtractableEntry {
    pub self_id: i32,
    pub products: Vec<ExtractableProductGroup>,
}

fn parse_product_group(value: &str) -> Option<ExtractableProductGroup> {
    let mut parts = Vec::new();
    for part in value.split(',') {
        let trimmed = part.trim();
        let num = if trimmed.is_empty() {
            0.0
        } else {
            trimmed.parse::<f64>().ok()?
        };
        if !num.is_finite() {
            return None;
        }
        parts.push(num);
    }
    if parts.len() < 3 {
        return None;
    }
    let chance = *parts.last()?;
    let item_parts = &parts[..parts.len() - 1];
    let mut items = Vec::new();
    for pair in item_parts.chunks(2) {
        if pair.len() == 2 {
            items.push(ExtractableItemAmount {
                self_id: pair[0] as i32,
                amount: pair[1] as i32,
            });
        }
    }
    if items.len() == 1 {
        Some(ExtractableProductGroup {
            single: Some(items[0]),
            items: Vec::new(),
            chance,
        })
    } else {
        Some(ExtractableProductGroup {
            single: None,
            items,
            chance,
        })
    }
}

pub fn parse_extractable_csv(content: &str) -> Vec<ExtractableEntry> {
    let mut out = Vec::new();
    for raw_line in content.lines() {
        let clean = raw_line.trim();
        if clean.is_empty() || clean.starts_with('#') {
            continue;
        }
        let mut parts = clean.split(';');
        let Some(first) = parts.next() else {
            continue;
        };
        let Ok(self_id_f) = first.trim().parse::<f64>() else {
            continue;
        };
        if !self_id_f.is_finite() {
            continue;
        }
        let products: Vec<ExtractableProductGroup> =
            parts.filter_map(parse_product_group).collect();
        let full_chance: f64 = products.iter().map(|p| p.chance).sum();
        if full_chance > 100.0 {
            continue;
        }
        out.push(ExtractableEntry {
            self_id: self_id_f as i32,
            products,
        });
    }
    out
}

pub fn roll_products(products: &[ExtractableProductGroup], rng_val: f64) -> Vec<ExtractableItemAmount> {
    let roll = (rng_val * 100.0).floor();
    let mut chance_from = 0.0;
    for group in products {
        let chance = group.chance;
        if roll >= chance_from && roll <= chance_from + chance {
            if let Some(single) = group.single {
                if single.self_id > 0 && single.amount > 0 {
                    return vec![single];
                }
                return Vec::new();
            }
            return group
                .items
                .iter()
                .copied()
                .filter(|item| item.self_id > 0 && item.amount > 0)
                .collect();
        }
        chance_from += chance;
    }
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_csv_and_rolls_matching_group() {
        let csv = "# comment\n8534;57,100,40;1835,10,60\n";
        let entries = parse_extractable_csv(csv);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].self_id, 8534);
        assert_eq!(
            roll_products(&entries[0].products, 0.2),
            vec![ExtractableItemAmount {
                self_id: 57,
                amount: 100
            }]
        );
    }
}
