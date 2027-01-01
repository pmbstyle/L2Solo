//! Consume each physical unit at most once across branches. A recipe
//! scroll used as an ingredient and a scroll used to teach the dwarf are
//! separate costs. Only the latter is paid once across repeated batches.
use super::*;
use crate::persistence::bot_clans::tasks::craft::materials;
use std::collections::{BTreeMap, HashSet};

#[derive(Default)]
pub(super) struct Demand {
    pub inputs: BTreeMap<u32, i64>,
    pub components: HashSet<u32>,
    pub next: Option<Provider>,
    remaining: HashMap<u32, i64>,
    learning: HashSet<i32>,
    path: HashSet<i32>,
}
impl Demand {
    pub(super) fn for_provider(
        book: &Book<'_>,
        provider: Provider,
        stock: &HashMap<u32, i64>,
    ) -> Self {
        let mut d = Demand {
            remaining: stock.clone(),
            ..Default::default()
        };
        d.visit(book, provider, 1, stock);
        d
    }
    pub(super) fn shortages(&self, stock: &HashMap<u32, i64>) -> bool {
        self.inputs
            .iter()
            .any(|(id, n)| !self.components.contains(id) && stock.get(id).unwrap_or(&0) < n)
    }
    fn visit(&mut self, book: &Book<'_>, p: Provider, batches: i64, stock: &HashMap<u32, i64>) {
        let r = book.recipe(p);
        if !self.path.insert(r.recipe_id) {
            return;
        }
        let learn = !p.known && self.learning.insert(r.recipe_id);
        let inputs = materials(r, learn, batches);
        let ready = materials(r, !p.known, 1)
            .iter()
            .all(|(id, n)| stock.get(id).unwrap_or(&0) >= n);
        if ready && self.next.is_none() {
            self.next = Some(p);
        }
        for (id, amount) in inputs {
            let total = self.inputs.entry(id).or_default();
            *total = total.saturating_add(amount);
            let owned = self.remaining.entry(id).or_default();
            let used = amount.min(*owned);
            *owned -= used;
            let missing = amount - used;
            if let Some(child) = book.provider(id)
                && !self.path.contains(&child.recipe)
            {
                self.components.insert(id);
                if missing > 0 {
                    let size = i64::from(book.recipe(child).product_count).max(1);
                    self.visit(book, child, 1 + (missing - 1) / size, stock);
                }
            }
        }
        self.path.remove(&r.recipe_id);
    }
}
