//! Reconcile old multi-castle saves before completing any order. Keep
//! ambiguous claims while a party is absent. A party on the field wins
//! over distance to the castle herald.
use super::*;
use crate::persistence::bot_clans::{castle::SiegeWindow, orders::Saved};
use orders::{Plan, Scope};
use std::collections::{HashMap, HashSet};

const BUSY: &str = "Siege orders are busy. Please refresh.";
const NOT_ACTIVE: &str = "Orders are available once the siege starts.";
const NOT_REGISTERED: &str = "Only a participating clan leader can issue orders.";
pub(super) const LEADER: &str = "Clan leader required.";

pub(super) struct Page<'a> {
    pub castle: u32,
    pub action: &'a [&'a str],
    pub previous: Option<(i64, bool)>,
}

pub(super) fn window(c: &CastleState) -> SiegeWindow {
    SiegeWindow {
        castle: c.id,
        starts_at: c.starts_at,
        ends_at: c.ends_at,
        owner: c.owner_clan_id.unwrap_or(0),
    }
}

fn nearest(s: &WorldState, at: Point, keys: impl Iterator<Item = u32>) -> Option<u32> {
    keys.filter_map(|id| s.sim.sieges.iter().find(|c| c.id == id))
        .min_by_key(|c| {
            (
                !posts::in_field(c.id, at),
                fight::distance(at, (c.herald_x, c.herald_y, c.herald_z)) as u64,
                c.id,
            )
        })
        .map(|c| c.id)
}

fn reconcile(s: &WorldState, groups: &[Group], books: &mut [Saved]) -> HashSet<Scope> {
    let mut unresolved = HashSet::new();
    if books.len() < 2 {
        return unresolved;
    }
    let mut claims = HashMap::<Scope, Vec<u32>>::new();
    for row in books.iter() {
        for &key in row
            .plan
            .active
            .iter()
            .flat_map(|o| &o.groups)
            .chain(&row.plan.pending_releases)
        {
            claims.entry(key).or_default().push(row.window.castle);
        }
    }
    for (scope, candidates) in claims {
        let keep = if candidates.len() == 1 {
            candidates.first().copied()
        } else if let Some(g) = groups.iter().find(|g| g.members.group == scope) {
            nearest(s, g.at, candidates.into_iter())
        } else {
            unresolved.insert(scope);
            continue;
        };
        for row in books.iter_mut() {
            if Some(row.window.castle) != keep || row.plan.pending_releases.contains(&scope) {
                row.plan.release(scope);
            }
        }
    }
    unresolved
}

fn retire(plan: &mut Plan, unresolved: &HashSet<Scope>, test: impl Fn(&orders::Order) -> bool) {
    plan.active.retain(|o| {
        if !test(o) {
            return true;
        }
        plan.pending_releases
            .extend(o.groups.iter().filter(|k| unresolved.contains(k)).copied());
        false
    })
}

pub(super) struct Ledger {
    pub clan: i64,
    pub review: i64,
    pub books: Vec<Saved>,
}
pub(super) struct Brief {
    pub captain: Captain,
    pub groups: Vec<Group>,
    pub boards: HashMap<u32, Arc<targets::Board>>,
    pub books: Vec<Saved>,
    pub message: String,
}

impl Brief {
    pub fn plan(&self, cid: u32) -> Option<&Plan> {
        self.books
            .iter()
            .find(|r| r.window.castle == cid)
            .map(|r| &r.plan)
    }
    pub fn assigned(&self, s: &WorldState, g: &Group) -> Option<u32> {
        self.books
            .iter()
            .find(|r| r.plan.assigned(g.members.group).is_some())
            .map(|r| r.window.castle)
            .or_else(|| nearest(s, g.at, self.books.iter().map(|r| r.window.castle)))
    }

    fn apply(
        &mut self,
        s: &WorldState,
        page: &Page,
        unresolved: &HashSet<Scope>,
    ) -> Result<&'static str, &'static str> {
        let cid = page.castle;
        let c = s
            .sim
            .sieges
            .iter()
            .find(|c| c.id == cid)
            .ok_or(NOT_REGISTERED)?;
        let side = rosters::side(s, c, self.captain.clan).ok_or(NOT_REGISTERED)?;
        if let Some((start, defending)) = page.previous {
            if (side == Side::Defender) != defending {
                return Err("Castle ownership changed. Choose a new order.");
            }
            if start != c.starts_at {
                return Err("The siege schedule changed. Choose a new order.");
            }
        }
        let row = self
            .books
            .iter_mut()
            .find(|r| r.window.castle == cid)
            .ok_or(NOT_ACTIVE)?;
        let plan = &mut row.plan;
        let source = self
            .groups
            .iter()
            .map(|g| g.members.clone())
            .collect::<Vec<_>>();
        let objective = page
            .action
            .get(2)
            .and_then(|t| self.boards.get(&cid)?.get(t))
            .map(|t| t.objective());
        let old = if let ["stop", key] = page.action {
            plan.active
                .iter()
                .find(|o| o.id.to_string() == *key)
                .map(|o| o.groups.clone())
        } else {
            None
        };
        let change = plan.apply(page.action, &source, objective)?;
        if let Some(groups) = old {
            plan.pending_releases
                .extend(groups.into_iter().filter(|k| unresolved.contains(k)));
        }
        if let Some(key) = change.assigned {
            for row in self.books.iter_mut().filter(|r| r.window.castle != cid) {
                row.plan.release(key);
            }
        }
        Ok(change.message)
    }
}

impl Commands {
    pub(super) fn prepare(
        &mut self,
        s: &mut WorldState,
        store: &Mutex<WorldStore>,
        captain: Captain,
        page: Option<&Page>,
        now: i64,
    ) -> Result<Brief, &'static str> {
        let clan = captain.clan;
        let battles = s
            .sim
            .sieges
            .iter()
            .filter(|c| c.active && (c.starts_at..c.ends_at).contains(&now))
            .filter_map(|c| Some((window(c), rosters::side(s, c, clan)? == Side::Defender)))
            .collect::<Vec<_>>();
        let cached = self.ledgers.get(&captain.id).filter(|ledger| {
            ledger.clan == clan
                && ledger.books.len() == battles.len()
                && ledger
                    .books
                    .iter()
                    .zip(&battles)
                    .all(|(r, (w, def))| r.window == *w && r.plan.defending == *def)
        });
        let (mut books, review) =
            if let Some(ledger) = cached.filter(|l| page.is_none() && now < l.review) {
                (ledger.books.clone(), ledger.review)
            } else {
                let writer;
                let db = if let Some(reader) = &s.sim.inventory_reader {
                    reader.siege_reader()
                } else {
                    writer = store.try_lock().map_err(|_| BUSY)?;
                    writer.siege_reader()
                };
                if !db.siege_commander(clan, captain.id).map_err(|_| BUSY)? {
                    self.ledgers.remove(&captain.id);
                    return Err(LEADER);
                }
                let books = if let Some(ledger) = cached {
                    ledger.books.clone()
                } else {
                    battles
                        .iter()
                        .map(|(w, def)| db.siege_orders(*w, clan, captain.id, *def, now))
                        .collect::<Result<Vec<_>, _>>()
                        .map_err(|_| BUSY)?
                };
                (books, now + 5000)
            };
        let groups = captain.groups(s);
        let unresolved = reconcile(s, &groups, &mut books);
        let mut boards = HashMap::new();
        for r in &mut books {
            if r.plan.active.is_empty() {
                continue;
            }
            let cid = r.window.castle;
            let b = targets::Board::read(s, cid, clan, r.plan.defending, &mut self.posts);
            let defending = r.plan.defending;
            retire(&mut r.plan, &unresolved, |o| {
                o.completed(defending, b.get(&o.target).map(|t| t.objective()))
            });
            boards.insert(cid, Arc::new(b));
        }
        let mut brief = Brief {
            captain,
            groups,
            boards,
            books,
            message: String::new(),
        };
        if let Some(page) = page {
            let cid = page.castle;
            brief.boards.entry(cid).or_insert_with(|| {
                let defending = s
                    .sim
                    .sieges
                    .iter()
                    .find(|c| c.id == cid)
                    .and_then(|c| rosters::side(s, c, clan))
                    == Some(Side::Defender);
                Arc::new(targets::Board::read(
                    s,
                    cid,
                    clan,
                    defending,
                    &mut self.posts,
                ))
            });
            if !page.action.is_empty() {
                let line = brief.apply(s, page, &unresolved).unwrap_or_else(|e| e);
                brief.message = line.into();
            }
        }
        if brief.books.iter().any(Saved::changed) {
            let mut db = store.try_lock().map_err(|_| BUSY)?;
            if let Err(err) = db.save_siege_orders(clan, captain.id, &brief.books, now) {
                self.ledgers.remove(&captain.id);
                eprintln!("l2-server: cannot commit siege orders for clan {clan}: {err}");
                return Err(BUSY);
            }
            for row in &mut brief.books {
                row.accept();
            }
            self.refresh_at = 0;
        }
        self.ledgers.insert(
            captain.id,
            Ledger {
                clan,
                review,
                books: brief.books.clone(),
            },
        );
        Ok(brief)
    }
}
