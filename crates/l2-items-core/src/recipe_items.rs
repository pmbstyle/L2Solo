//! Pure-safe C4 recipe CSV parser.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecipeItemAmount {
    pub self_id: i32,
    pub amount: i32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RecipeEntry {
    pub recipe_type: &'static str,
    pub recipe_id: i32,
    pub recipe_item_id: i32,
    pub level: i32,
    pub materials: Vec<RecipeItemAmount>,
    pub product_id: i32,
    pub product_count: i32,
    pub npc_fee: Vec<RecipeItemAmount>,
    pub mp_cost: i32,
    pub success_rate: i32,
}

fn parse_item_list(value: &str) -> Vec<RecipeItemAmount> {
    let mut items = Vec::new();
    let bytes = value.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'[' {
            let start = i + 1;
            if let Some(open_paren_rel) = value[start..].find('(') {
                let open_paren = start + open_paren_rel;
                let id_str = &value[start..open_paren];
                if let Some(close_paren_rel) = value[open_paren + 1..].find(')') {
                    let close_paren = open_paren + 1 + close_paren_rel;
                    if close_paren + 1 < bytes.len() && bytes[close_paren + 1] == b']' {
                        let amt_str = &value[open_paren + 1..close_paren];
                        if !id_str.is_empty()
                            && id_str.bytes().all(|b| b.is_ascii_digit())
                            && !amt_str.is_empty()
                            && amt_str.bytes().all(|b| b.is_ascii_digit())
                        {
                            if let (Ok(self_id), Ok(amount)) =
                                (id_str.parse::<i32>(), amt_str.parse::<i32>())
                            {
                                items.push(RecipeItemAmount { self_id, amount });
                                i = close_paren + 2;
                                continue;
                            }
                        }
                    }
                }
            }
        }
        i += 1;
    }
    items
}

fn parse_num(s: &str) -> i32 {
    let t = s.trim();
    if t.is_empty() {
        0
    } else {
        t.parse::<f64>().unwrap_or(0.0) as i32
    }
}

pub fn parse_recipes_csv(content: &str) -> Vec<RecipeEntry> {
    let mut out = Vec::new();
    for raw_line in content.lines() {
        let trimmed = raw_line.trim();
        let parts: Vec<&str> = trimmed.split(';').collect();
        if parts.len() < 11 || parts[0].is_empty() {
            continue;
        }
        let recipe_type = if parts[0] == "dwarven" {
            "dwarven"
        } else {
            "common"
        };
        out.push(RecipeEntry {
            recipe_type,
            recipe_id: parse_num(parts[2]),
            recipe_item_id: parse_num(parts[3]),
            level: parse_num(parts[4]),
            materials: parse_item_list(parts[5]),
            product_id: parse_num(parts[6]),
            product_count: parse_num(parts[7]),
            npc_fee: parse_item_list(parts[8]),
            mp_cost: parse_num(parts[9]),
            success_rate: parse_num(parts[10]),
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_recipe_line_and_item_lists() {
        let csv = "dwarven;mk_broad_sword;1;1786;1;[1864(2)],[1869(4)];2;1;[57(100)];30;100\n";
        let rows = parse_recipes_csv(csv);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].recipe_type, "dwarven");
        assert_eq!(rows[0].recipe_id, 1);
        assert_eq!(rows[0].materials.len(), 2);
        assert_eq!(rows[0].npc_fee[0].amount, 100);
    }
}
