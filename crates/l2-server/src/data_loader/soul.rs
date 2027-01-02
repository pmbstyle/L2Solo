//! Shared C4 quest 350 and weapon exchange tables. Keep the source order
//! of the alternatives: equal-gain abilities use the first listed recipe.
use super::*;
use l2_items_core::soul_crystals::{Color, Crystal, Recipient, Source};

#[derive(Debug, Clone, Default)]
pub struct Catalog {
    pub crystals: HashMap<u32, Crystal>,
    pub sources: HashMap<u32, Source>,
    pub blacksmiths: Vec<u32>,
    pub installs: HashMap<String, Install>,
    pub weapons: HashMap<u32, Vec<String>>,
}

#[derive(Debug, Clone)]
pub struct Install {
    pub source: u32,
    pub product: u32,
    pub crystal: u32,
    pub gem: u32,
    pub units: i64,
    pub tax_base: i64,
}

fn metadata(row: &JsonValue) -> Option<Crystal> {
    let color = match row.get("color")?.as_str()? {
        "red" => Color::Red,
        "blue" => Color::Blue,
        "green" => Color::Green,
        _ => return None,
    };
    let stage = u8::try_from(row.get("stage")?.as_u32()?).ok()?;
    let next = row.get("nextId").and_then(JsonValue::as_u32);
    if row.get("brokenId")?.as_u32()? != color.broken()
        || stage > 13
        || next.is_none() != (stage == 13)
    {
        return None;
    }
    Some(Crystal { color, stage, next })
}

fn source(npc: u32, row: &JsonValue) -> Option<Source> {
    let cap = u8::try_from(row.get("maxStage")?.as_u32()?).ok()?;
    let recipients = match row.get("absorbType")?.as_str()? {
        "LAST_HIT" => Recipient::LastHit,
        "FULL_PARTY" => Recipient::FullParty,
        "PARTY_ONE_RANDOM" => Recipient::OneRandom,
        _ => return None,
    };
    (npc > 0 && (1..=13).contains(&cap)).then_some(Source {
        npc,
        cap,
        recipients,
    })
}

impl Catalog {
    pub fn load(root: &Path) -> Result<Self, DataLoadError> {
        let mut catalog = Self::default();
        let path = root.join("Items/soul_crystals.json");
        if !path.is_file() {
            return Ok(catalog);
        }
        let invalid = || DataLoadError::InvalidSchema {
            path: path.clone(),
            message: "invalid crystal or absorption source".into(),
        };
        let data = read_json_file(&path)?;
        for (key, row) in data
            .get("crystals")
            .and_then(JsonValue::as_object)
            .ok_or_else(invalid)?
        {
            let id = key.parse::<u32>().map_err(|_| invalid())?;
            let entry = metadata(row).ok_or_else(invalid)?;
            if id == 0 || (entry.stage == 0 && id != entry.color.starter()) {
                return Err(invalid());
            }
            catalog.crystals.insert(id, entry);
        }
        for c in catalog.crystals.values() {
            if let Some(id) = c.next
                && catalog
                    .crystals
                    .get(&id)
                    .is_none_or(|x| x.color != c.color || x.stage != c.stage + 1)
            {
                return Err(invalid());
            }
        }
        for (key, row) in data
            .get("npcs")
            .and_then(JsonValue::as_object)
            .ok_or_else(invalid)?
        {
            let id = key.parse::<u32>().map_err(|_| invalid())?;
            catalog
                .sources
                .insert(id, source(id, row).ok_or_else(invalid)?);
        }
        let path = root.join("Items/weapon_sa_exchanges.json");
        if !path.is_file() {
            return Ok(catalog);
        }
        let data = read_json_file(&path)?;
        let invalid = || DataLoadError::InvalidSchema {
            path: path.clone(),
            message: "invalid C4 blacksmith exchange".into(),
        };
        for raw in data
            .get("blacksmiths")
            .and_then(JsonValue::as_array)
            .ok_or_else(invalid)?
        {
            catalog
                .blacksmiths
                .push(raw.as_u32().filter(|v| *v > 0).ok_or_else(invalid)?);
        }
        for row in data
            .get("recipes")
            .and_then(JsonValue::as_array)
            .ok_or_else(invalid)?
        {
            if row.get("operation").and_then(JsonValue::as_str) != Some("install")
                || row.get("station").and_then(JsonValue::as_str) != Some("blacksmith")
            {
                continue;
            }
            let id = row
                .get("id")
                .and_then(JsonValue::as_str)
                .ok_or_else(invalid)?;
            let r = catalog.parse_install(row).ok_or_else(invalid)?;
            if id.is_empty() || catalog.installs.contains_key(id) {
                return Err(invalid());
            }
            catalog.weapons.entry(r.source).or_default().push(id.into());
            catalog.installs.insert(id.into(), r);
        }
        Ok(catalog)
    }

    fn parse_install(&self, row: &JsonValue) -> Option<Install> {
        let source = row.get("sourceId")?.as_u32()?;
        let product = row.get("productId")?.as_u32()?;
        let tax_base = row.get("taxBase")?.as_i64()?;
        if source == 0 || product == 0 || source == product || tax_base < 0 {
            return None;
        }
        let mut gem = None;
        let mut crystal = None;
        for cost in row.get("costs")?.as_array()? {
            let id = cost.get("selfId")?.as_u32()?;
            let amount = cost.get("amount")?.as_i64()?;
            match id {
                2131 | 2132 if amount > 0 && gem.is_none() => gem = Some((id, amount)),
                _ if amount == 1 && crystal.is_none() && self.crystals.contains_key(&id) => {
                    crystal = Some(id)
                }
                _ => return None,
            }
        }
        let (gem, units) = gem?;
        Some(Install {
            source,
            product,
            crystal: crystal?,
            gem,
            units,
            tax_base,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn c4_chain_and_blacksmith_costs_use_the_sourced_ids() {
        let d = Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data")).unwrap();
        assert_eq!(
            (d.crystals.len(), d.sources.len(), d.installs.len()),
            (42, 110, 243)
        );
        for c in [Color::Blue, Color::Green, Color::Red] {
            let mut id = c.starter();
            for k in 0..=13 {
                let row = d.crystals[&id];
                assert_eq!((row.color, row.stage), (c, k));
                if k < 13 {
                    id = row.next.unwrap();
                } else {
                    assert_eq!(row.next, None);
                }
            }
        }
        let r = &d.installs[&d.weapons[&281][0]];
        assert_eq!(
            (r.source, r.product, r.crystal, r.gem, r.units, r.tax_base),
            (281, 4810, 4634, 2131, 97, 291000)
        );
        assert!(d.blacksmiths.contains(&7300));
    }
}
