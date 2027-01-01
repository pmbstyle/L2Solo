//! Shared C4 WorldAreaCatalog. Surface and underground actors can share
//! X/Y. Compile the three-dimensional Seven Signs bounds once with the spawns.
use super::NpcSpawnArea;

const SEVEN: [(&str, &str); 14] = [
    ("necropolis_of_sacrifice", "NecropolisOfSacrifice"),
    ("necropolis_of_pilgrims", "NecropolisOfThePilgrims"),
    ("necropolis_of_worshipers", "NecropolisOfWorship"),
    ("necropolis_of_patriots", "NecropolisOfThePatriots"),
    ("necropolis_of_ascetics", "NecropolisOfDevotion"),
    ("necropolis_of_martyrs", "NecropolisOfMartyrdom"),
    ("necropolis_of_saints", "NecropolisOfTheSaints"),
    ("necropolis_of_the_disciples", "NecropolisOfTheDisciples"),
    ("catacomb_of_the_heretics", "CatacombOfTheHeretic"),
    ("catacomb_of_the_branded", "CatacombOfTheBranded"),
    ("catacomb_of_the_apostate", "CatacombOfTheApostate"),
    ("catacomb_of_the_witch", "CatacombOfTheWitch"),
    ("catacomb_of_dark_omen", "CatacombOfDarkOmens"),
    (
        "catacomb_of_the_forbidden_path",
        "CatacombOfTheForbiddenPath",
    ),
];

#[derive(Clone, Copy, Debug)]
struct Bounds {
    lo: [i32; 3],
    hi: [i32; 3],
}
impl Default for Bounds {
    fn default() -> Self {
        Self {
            lo: [i32::MAX; 3],
            hi: [i32::MIN; 3],
        }
    }
}
impl Bounds {
    fn include(&mut self, x: i32, y: i32, z1: i32, z2: i32) {
        for (i, (lo, hi)) in [(x, x), (y, y), (z1, z2)].into_iter().enumerate() {
            let margin = if i == 2 { 256 } else { 300 };
            self.lo[i] = self.lo[i].min(lo.saturating_sub(margin));
            self.hi[i] = self.hi[i].max(hi.saturating_add(margin));
        }
    }
    fn has(&self, point: [i32; 3]) -> bool {
        (0..3).all(|i| self.lo[i] <= point[i] && point[i] <= self.hi[i])
    }
}
#[derive(Debug, Default)]
pub(crate) struct Areas([Bounds; 14]);
impl Areas {
    pub(crate) fn build(groups: &[NpcSpawnArea]) -> Self {
        let mut areas = Self::default();
        for group in groups {
            let Some((file, _)) = group
                .self_id
                .strip_prefix("mobius:Catacombs/")
                .and_then(|id| id.split_once('#'))
            else {
                continue;
            };
            let Some(i) = SEVEN.iter().position(|(_, f)| *f == file) else {
                continue;
            };
            let bounds = &mut areas.0[i];
            for p in &group.bounds {
                bounds.include(p.loc_x, p.loc_y, p.min_z, p.max_z);
            }
            for p in group.spawns.iter().flat_map(|s| &s.coords) {
                bounds.include(p.loc_x, p.loc_y, p.loc_z, p.loc_z);
            }
        }
        // Since C4 #627 the SSQ populations are event-scoped. Keep the
        // physical rooms identifiable even while their spawns are absent.
        // Extrema of bounds and fixed spawns by Catacombs file in
        // c4_mobius_monsters.json at #626, in SEVEN order, without margins.
        const ROOMS: [([i32; 3], [i32; 3]); 14] = [
            ([-52220, 209793, -5132], [-41175, 220736, -4922]), // NecropolisOfSacrifice
            ([44919, 112901, -5455], [55887, 123864, -5274]), // NecropolisOfThePilgrims
            ([111283, 173648, -5480], [122227, 184698, -5269]), // NecropolisOfWorship
            ([-21693, 77059, -5214], [-10770, 88001, -5009]), // NecropolisOfThePatriots
            ([-52257, 78774, -4789], [-41307, 89722, -4621]), // NecropolisOfDevotion
            ([118332, 132449, -4876], [129251, 137766, -4660]), // NecropolisOfMartyrdom
            ([83104, 208836, -5484], [94051, 219860, -5268]), // NecropolisOfTheSaints
            ([172299, -17960, -4940], [183340, -6932, -4712]), // NecropolisOfTheDisciples
            ([43173, 143718, -5407], [53906, 154461, -5375]), // CatacombOfTheHeretic
            ([46264, 169978, -5022], [57202, 180934, -4842]), // CatacombOfTheBranded
            ([77878, 78163, -5151], [88574, 88893, -5128]), // CatacombOfTheApostate
            ([140432, 79313, -5476], [151400, 90309, -5264]), // CatacombOfTheWitch
            ([-19420, 13160, -4944], [-8404, 24136, -4728]), // CatacombOfDarkOmens
            ([114130, 84309, -6567], [124778, 89392, -6544]), // CatacombOfTheForbiddenPath
        ];
        for (bounds, (lo, hi)) in areas.0.iter_mut().zip(ROOMS) {
            if bounds.lo[0] > bounds.hi[0] {
                bounds.include(lo[0], lo[1], lo[2], hi[2]);
                bounds.include(hi[0], hi[1], lo[2], hi[2]);
            }
        }
        areas
    }
    pub(crate) fn resolve(&self, x: i32, y: i32, z: i32) -> Option<&'static str> {
        match (x, y, z) {
            (10800..=24650, 107200..=121050, -12352..=-6320) => Some("cruma_tower"),
            (111700..=117500, 12900..=18950, -4000..=8250) => Some("tower_of_insolence"),
            (125700..=155250, 106500..=122400, -5800..=-3300) => Some("antharas_lair"),
            _ if (x >> 15, y >> 15) == (1, 7) && z < -3790 => Some("elven_ruins"),
            (172500..=188700, -187300..=-171900, _)
                if (x >> 15, y >> 15) == (5, -6) && (y >= -182000 || z < -1600) =>
            {
                Some("mithril_mines")
            }
            _ => self
                .0
                .iter()
                .position(|r| r.has([x, y, z]))
                .map(|i| SEVEN[i].0),
        }
    }
}
