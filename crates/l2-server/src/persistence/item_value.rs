//! The Observer values each equipped object at its C4 template price.
//! Stack size and enchantment neither multiply that price nor turn it into
//! spendable Adena. Capture this once while building a view or combat kit.
use super::ItemRecord;
use crate::data_loader::LoadedWorldData;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct InventoryValue {
    pub adena: i64,
    pub equipment: i64,
}

impl InventoryValue {
    pub fn of(world: &LoadedWorldData, items: &[ItemRecord]) -> Self {
        let mut adena = 0i64;
        let mut equipment = 0.;
        for item in items {
            if item.equipped {
                if let Some(t) = world.static_world.get_item(item.self_id) {
                    equipment += t.price.max(0.);
                }
            } else if item.self_id == 57 && item.amount > 0 {
                adena = adena.saturating_add(item.amount);
            }
        }
        Self {
            adena,
            equipment: equipment.round() as i64,
        }
    }
}
