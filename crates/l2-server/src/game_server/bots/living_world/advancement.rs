//! Skill grants are immutable per (class, level). Restoration reads kits in
//! bulk, then evaluates independent profiles without holding the store lock.
use super::*;
use crate::persistence::NewSkillSpec;

type Plan = Arc<[NewSkillSpec]>;
type Kits = HashMap<i64, crate::persistence::StoredBotKit>;

pub(super) struct Restore<'a> {
    pub promoted: &'a HashSet<i64>,
    pub kits: Option<Kits>,
}

// A C4 death can lower the level without forgetting learned ranks.
// Rebuild the historical plan only from a saved, paid level loss. An
// older database may be missing ranks added to the trainer since then.
fn trained_level(bot: &BotState, world: &LoadedWorldData) -> i32 {
    let Some(peak) = bot.extra_stats.get("trainedThroughLevel")
        .and_then(Value::as_i64).and_then(|v| i32::try_from(v).ok())
    else {return bot.level};
    if peak > bot.level
        && peak <= world.static_world.experience().max_level() as i32
        && u64::from(peak.abs_diff(bot.level)) <= bot.deaths
        && bot.extra_stats.get("deathExperience")
            .and_then(|d| d.get("expLost")).and_then(Value::as_i64).is_some_and(|v| v > 0)
    {
        peak
    } else {
        bot.level
    }
}

struct Training {
    row: Option<BotLifeRow>,
    grant: Option<(i64, Plan)>,
}

fn prepare(
    bot: &mut BotState,
    mut kit: Kit,
    plan: &Plan,
    world: &LoadedWorldData,
    now: i64,
    advanced: bool,
    retry: bool,
) -> Training {
    if let Some(old) = bot.profile.take() {
        kit = old.kit;
    }
    // The cached ranks are speculative after a failed transaction. Replay
    // the complete plan in that case; all other grants are deltas.
    let mut changes = Vec::new();
    if !retry {
        for grant in plan.iter() {
            let rank = kit
                .skills
                .binary_search_by_key(&(grant.self_id as i32), |s| s.0)
                .map_or(0, |i| kit.skills[i].1);
            if rank < grant.level {
                changes.push(grant.clone());
            }
        }
    }
    let refill = advanced && !bot.dead && !retry;
    let old_caps = (bot.max_hp, bot.max_mp);
    profile::refresh(bot, world, kit, plan, refill);
    Training {
        row: (advanced || old_caps != (bot.max_hp, bot.max_mp)).then(|| bot_life_row(bot, now)),
        grant: if retry {
            Some((bot.id, Arc::clone(plan)))
        } else if !changes.is_empty() {
            Some((bot.id, Arc::from(changes)))
        } else {
            None
        },
    }
}

impl LivingWorld {
    fn restore_profiles(
        &mut self,
        world: &LoadedWorldData,
        store: &Mutex<WorldStore>,
        now: i64,
        restore: &mut Restore<'_>,
    ) -> Option<Vec<Training>> {
        let promoted = restore.promoted;
        let mut kits = restore.kits.take().or_else(|| {
            store.lock().ok()?.load_bot_kits().map_err(|err| {
                eprintln!("[living-world] bulk kit read failed, falling back to individual reads: {err}");
            }).ok()
        })?;
        let mut inputs = Vec::with_capacity(self.bots.len());
        for bot in &self.bots {
            let level = trained_level(bot, world);
            let plan = self
                .skill_plans
                .entry((bot.class_id, level))
                .or_insert_with(|| {
                    super::super::training::eligible(world, bot.class_id, level).into()
                });
            let stored = kits.remove(&bot.id).unwrap_or_default();
            inputs.push((
                Kit {
                    items: stored.items,
                    skills: stored.skills,
                },
                Arc::clone(plan),
            ));
        }
        drop(kits);
        let retry = self.retry_training;
        Some(
            self.bots
                .par_iter_mut()
                .zip(inputs.into_par_iter())
                .with_min_len(64)
                .map(|(bot, (kit, plan))| {
                    prepare(
                        bot,
                        kit,
                        &plan,
                        world,
                        now,
                        promoted.contains(&bot.id),
                        retry,
                    )
                })
                .collect(),
        )
    }

    pub(super) fn reconcile_training(
        &mut self,
        world: &LoadedWorldData,
        store: &Arc<Mutex<WorldStore>>,
        now: i64,
        mut restoring: Option<Restore<'_>>,
    ) {
        if self.pending_training.is_empty() {
            return;
        }
        let asynchronous = restoring.is_none() && self.persist_tx.is_some();
        self.finish_checkpoint(!asynchronous);
        let bulk = restoring
            .as_mut()
            .filter(|_| self.pending_training.len() == self.bots.len())
            .and_then(|promoted| self.restore_profiles(world, store, now, promoted));
        let updates = if let Some(updates) = bulk {
            updates
        } else {
            let mut updates = Vec::with_capacity(self.pending_training.len());
            for &id in &self.pending_training {
                let bot = &mut self.bots[self.by_id[&id]];
                let level = trained_level(bot, world);
                let plan = self
                    .skill_plans
                    .entry((bot.class_id, level))
                    .or_insert_with(|| {
                        super::super::training::eligible(world, bot.class_id, level).into()
                    });
                let kit = if bot.profile.is_none() {
                    let Ok(st) = store.lock() else { return };
                    let Ok(items) = st.load_items(id) else {
                        self.retry_training = true;
                        eprintln!("[living-world] cannot load bot kit {id}");
                        return;
                    };
                    Kit {
                        items,
                        skills: st.skills_for_character(id),
                    }
                } else {
                    Kit::default()
                };
                updates.push(prepare(
                    bot,
                    kit,
                    plan,
                    world,
                    now,
                    restoring
                        .as_ref()
                        .is_none_or(|restore| restore.promoted.contains(&id)),
                    self.retry_training,
                ));
                self.bot_visibility.invalidate_stats(id);
            }
            updates
        };
        // Publish the new profile immediately. Keep grants with the next
        // durable row for this character, including intervening delevels.
        if asynchronous {
            for change in updates {
                if let Some(row) = change.row {
                    let id = row.character_id;
                    let skills = change.grant.map(|(_, skills)| skills).unwrap_or_default();
                    self.stage_training(id, skills);
                }
            }
            self.pending_training.clear();
            self.retry_training = false;
            return;
        }
        let mut rows = Vec::new();
        let mut grants = Vec::new();
        for change in updates {
            rows.extend(change.row);
            grants.extend(change.grant);
        }
        if rows.is_empty() && grants.is_empty() {
            self.pending_training.clear();
            self.retry_training = false;
            return;
        }
        self.flush_persist_barrier();
        if let Ok(mut st) = store.lock() {
            match self.commit_snapshot(&mut st, &rows, &grants) {
                Ok(()) => {
                    self.pending_training.clear();
                    self.retry_training = false;
                }
                Err(err) => {
                    self.retry_training = true;
                    eprintln!("[living-world] failed to save bot progression: {err}");
                }
            }
        }
    }

    fn stage_training(&mut self, id: i64, delta: Plan) {
        let next = if let Some(old) = self.dirty_training.get(&id) {
            let mut combined = old.to_vec();
            for grant in delta.iter() {
                if let Some(prior) = combined.iter_mut().find(|s| s.self_id == grant.self_id) {
                    if prior.level < grant.level {
                        *prior = grant.clone();
                    }
                } else {
                    combined.push(grant.clone())
                }
            }
            Arc::from(combined)
        } else {
            delta
        };
        self.dirty_training.insert(id, next);
    }
}
