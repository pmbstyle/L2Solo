//! Name and reverse drop indexes shared by all model-enabled actors.
//! Build once, outside the tick. Never enumerate spawn or reward tables
//! from a dialogue callback. Only materialize the requested six rows.
use super::*;
use std::collections::BTreeMap;
const SIZE: usize = js::KNOWLEDGE_PAGE_SIZE;
#[derive(Default)]
struct Names(Vec<(u32, Box<str>)>);
impl Names {
    fn new<'a>(rows: impl Iterator<Item = (u32, &'a str)>) -> Self {
        let mut data: Vec<_> = rows
            .map(|(id, n)| (id, n.to_lowercase().into_boxed_str()))
            .collect();
        data.sort_unstable_by_key(|(id, _)| *id);
        Self(data)
    }
    fn search(&self, q: &str, page: u16) -> (Vec<u32>, usize) {
        let q = q.trim().to_lowercase();
        let id = q.parse().ok();
        let start = offset(page);
        let mut out = Vec::new();
        let mut count = 0;
        for &(k, ref name) in &self.0 {
            if Some(k) == id || name.contains(&q) {
                if count >= start && out.len() < SIZE {
                    out.push(k);
                }
                count += 1;
            }
        }
        (out, count)
    }
    fn exact(&self, q: &str) -> Option<u32> {
        let q = q.trim().to_lowercase();
        if q.is_empty() {
            return None;
        }
        if let Ok(id) = q.parse::<u32>() {
            return Some(id);
        }
        let mut ids = self.0.iter().filter(|(_, n)| **n == q).map(|r| r.0);
        let id = ids.next()?;
        ids.next().is_none().then_some(id)
    }
}
fn offset(page: u16) -> usize {
    usize::from(page.saturating_sub(1)) * SIZE
}
fn page_of(rows: Vec<Value>, total: usize, page: u16) -> Value {
    json!({"total":total,"page":page,"hasMore":offset(page)+SIZE<total,"rows":rows})
}
#[derive(Clone, Copy)]
struct Source {
    npc: u32,
    spoil: bool,
    min: u32,
    max: u32,
}

#[derive(Default)]
pub(in crate::game_server::bots) struct Catalog {
    items: Names,
    npcs: Names,
    skills: Names,
    sources: HashMap<u32, Vec<Source>>,
    sites: HashMap<u32, Vec<[i32; 3]>>,
    recipes: BTreeMap<i32, Vec<i32>>,
}
impl Catalog {
    pub(in crate::game_server::bots) fn build(w: &LoadedWorldData) -> Self {
        let mut result = Self {
            items: Names::new(w.item_wire.iter().map(|(&id, i)| (id, i.name.as_str()))),
            npcs: Names::new(w.npc_templates.iter().map(|(&id, i)| (id, i.name.as_str()))),
            skills: Names::new(w.skill_defs.iter().map(|(&id, i)| (id, i.name.as_str()))),
            ..Self::default()
        };
        for &(npc, _) in &result.npcs.0 {
            let Some(r) = w.static_world.get_reward(npc) else {
                continue;
            };
            for (spoil, groups) in [(false, &r.rewards), (true, &r.spoils)] {
                for group in groups {
                    if group.stream_overall <= 0. {
                        continue;
                    }
                    for item in &group.items {
                        if item.chance > 0. && item.max > 0 {
                            result
                                .sources
                                .entry(item.item_id)
                                .or_default()
                                .push(Source {
                                    npc,
                                    spoil,
                                    min: item.min,
                                    max: item.max,
                                });
                        }
                    }
                }
            }
        }
        for area in &w.npc_spawns {
            for spawn in &area.spawns {
                let sites = result.sites.entry(spawn.self_id).or_default();
                if sites.len() >= 3 {
                    continue;
                }
                let p = spawn
                    .coords
                    .first()
                    .map(|p| [p.loc_x, p.loc_y, p.loc_z])
                    .or_else(|| area.bounds.first().map(|p| [p.loc_x, p.loc_y, p.min_z]));
                if let Some(point) = p
                    && !sites.contains(&point)
                {
                    sites.push(point);
                }
            }
        }
        for r in w.recipes_by_id.values() {
            result
                .recipes
                .entry(r.product_id)
                .or_default()
                .push(r.recipe_id);
        }
        for ids in result.recipes.values_mut() {
            ids.sort_unstable()
        }
        result
    }

    fn list(&self, w: &LoadedWorldData, topic: &str, q: &str, page: u16) -> Value {
        let names = match topic {
            "npcs" => &self.npcs,
            "skills" => &self.skills,
            _ => &self.items,
        };
        let (ids, count) = names.search(q, page);
        let rows = ids
            .into_iter()
            .filter_map(|id| match topic {
                "npcs" => w
                    .npc_templates
                    .get(&id)
                    .map(|n| json!({"id":id,"name":n.name,"level":n.level})),
                "skills" => w
                    .skill_defs
                    .get(&id)
                    .map(|s| json!({"id":id,"name":s.name})),
                _ => w.item_wire.get(&id).map(|i| json!({"id":id,"name":i.name})),
            })
            .collect();
        page_of(rows, count, page)
    }

    pub(super) fn lookup(&self, w: &LoadedWorldData, d: &Decision) -> Value {
        let topic = if d.action == "find_item_sources" {
            "item_sources"
        } else {
            d.topic.as_str()
        };
        let id = d.entity_id;
        let query = &d.query;
        let page = d.page;
        let missing = || json!({"ok":false,"reason":"no_matching_entry"});
        match topic{
            "items"|"npcs"|"skills"=>self.list(w,topic,query,page),
            "item"=>w.item_wire.get(&id).map(|i|json!({"id":id,"name":i.name,"stackable":i.stackable,"basePrice":i.price,"weight":i.mass})).unwrap_or_else(missing),
            "npc"=>w.npc_templates.get(&id).map(|n|json!({"id":id,"name":n.name,"level":n.level,"title":n.title,"raid":n.raid_boss,
                "possibleSpawns":self.sites.get(&id)})).unwrap_or_else(missing),
            "skill"=>w.skill_defs.get(&id).map(|s|json!({"id":id,"name":s.name,"passive":s.passive,"magic":s.spell,"range":s.distance,"hitTime":s.hit_time,"reuse":s.reuse})).unwrap_or_else(missing),
            "recipes"=>{
                let ids=self.recipes.get(&(id as i32)).map(Vec::as_slice).unwrap_or_default();
                let rows=ids.iter().skip(offset(page)).take(SIZE).filter_map(|id|w.recipes_by_id.get(id))
                    .map(|r|json!({"recipeId":r.recipe_id,"scrollId":r.recipe_item_id,"level":r.level,"successRate":r.success_rate})).collect();
                page_of(rows,ids.len(),page)
            }
            "recipe"=>w.recipes_by_id.get(&(id as i32)).map(|r|{
                let materials=r.materials.iter().skip(offset(page)).take(SIZE).map(|m|json!({"id":m.self_id,
                    "name":w.item_wire.get(&(m.self_id as u32)).map(|i|&i.name),"amount":m.amount})).collect();
                json!({"id":r.recipe_id,"scrollId":r.recipe_item_id,"productId":r.product_id,"count":r.product_count,
                    "successRate":r.success_rate,"mpCost":r.mp_cost,"materials":page_of(materials,r.materials.len(),page)})
            }).unwrap_or_else(missing),
            "item_sources"=>{
                let Some(item)=(id>0).then_some(id).or_else(||self.items.exact(query)) else{
                    return json!({"ok":false,"reason":"select_exact_item","matches":self.list(w,"items",query,page)})
                };
                let Some(i)=w.item_wire.get(&item)else{return missing()};
                let sources=self.sources.get(&item).map(Vec::as_slice).unwrap_or_default();
                let rows=sources.iter().skip(offset(page)).take(SIZE).filter_map(|s|{
                    let n=w.npc_templates.get(&s.npc)?;
                    Some(json!({"npcId":s.npc,"name":n.name,"level":n.level,"method":if s.spoil{"spoil"}else{"drop"},
                        "min":s.min,"max":s.max,"possibleSpawn":self.sites.get(&s.npc).and_then(|v|v.first())}))
                }).collect();
                json!({"id":item,"name":i.name,"sources":page_of(rows,sources.len(),page)})
            }
            _=>missing(),
        }
    }
}
