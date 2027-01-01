//! BotPersona.of is a boot-time read. Only a fixed-size numeric profile stays
//! with the simulation. Dialogue cards and creation metadata remain in the
//! JS-compatible bot_personas table. A class change never rerolls personality.
use super::{BotLifeRow, WorldStore, sql_err};
use l2_bot_travel_core::persona_pk as policy;
use rusqlite::{Transaction, params};
use serde_json::Value;
use std::{collections::HashMap, io};

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Persona {
    pub traits: policy::Traits,
    pub inclinations: policy::Inclinations,
    pub archetype: &'static str,
    pub drive: &'static str,
}
impl Persona {
    fn from_record(record: &policy::BotPersonaRecord) -> Self {
        let archetype =
            policy::type_index(&record.archetype).map_or("custom", |i| policy::TYPES[i].id);
        Self {
            traits: record.traits,
            inclinations: record.inclinations,
            archetype,
            drive: policy::PRIMARY_DRIVES
                .iter()
                .copied()
                .find(|s| *s == record.primary_drive)
                .unwrap_or("progression"),
        }
    }

    pub(crate) fn preference(&self, runs: u32, supports: u32) -> i32 {
        let t = &self.traits;
        (t.sociability * 40.
            + t.ambition * 12.
            + t.empathy * 8.
            + f64::from(runs) * (10. + t.commitment * 10.)
            + t.caution * f64::from(supports) * 5.)
            .round() as i32
    }
}

#[derive(Default)]
pub(crate) struct Population {
    counts: [f64; policy::TYPE_COUNT],
    pub configured: usize,
    size: usize,
}
impl Population {
    pub(super) fn register(&mut self, persona: Persona) {
        self.size += 1;
        if let Some(i) = policy::type_index(persona.archetype) {
            self.counts[i] += 1.;
        }
    }
    pub(super) fn seed(
        &self,
        tx: &Transaction<'_>,
        id: i64,
        class: i32,
        seed: &str,
        now: i64,
    ) -> io::Result<Persona> {
        let total = self.configured.max(self.size + 1) as f64;
        let p = policy::generate(id as f64, class.into(), seed, &self.counts, total, None)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "invalid bot persona"))?;
        let traits = packed(policy::TRAIT_NAMES, p.traits.to_array());
        let inclinations = packed(policy::INCLINATION_NAMES, p.inclinations.to_array());
        tx.prepare_cached("INSERT INTO bot_personas
            (characterId,version,seed,primaryDrive,archetype,traitsJson,inclinationsJson,textCard,createdAt,updatedAt)
            VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?9) ON CONFLICT(characterId) DO NOTHING")
            .map_err(sql_err)?.execute(params![id,p.version,p.seed,p.primary_drive,p.archetype,traits,inclinations,p.text_card,now])
            .map_err(sql_err)?;
        Ok(Persona::from_record(&p))
    }
}

fn packed<const N: usize>(names: [&str; N], values: [f64; N]) -> String {
    Value::Object(
        names
            .into_iter()
            .zip(values)
            .map(|(name, v)| (name.to_string(), v.into()))
            .collect(),
    )
    .to_string()
}
fn numbers<const N: usize>(names: [&str; N], text: &str) -> [f64; N] {
    let o = serde_json::from_str::<Value>(text).unwrap_or_default();
    names.map(|name| {
        let v = &o[name];
        v.as_f64()
            .or_else(|| v.as_str()?.parse().ok())
            .unwrap_or(f64::NAN)
    })
}

fn seed_for(row: &BotLifeRow) -> String {
    if row.stats_json.contains("generatedIndex")
        && let Ok(stats) = serde_json::from_str::<Value>(&row.stats_json)
    {
        match &stats["generatedIndex"] {
            Value::String(v) if !v.is_empty() => return v.clone(),
            Value::Number(v) => return v.to_string(),
            _ => (),
        }
    }
    row.character_id.to_string()
}

impl WorldStore {
    /// Import JS rows first so their actual archetype mix affects every missing
    /// bot. Fill old saves in character order, in one transaction before play.
    pub(crate) fn bot_personas<'a>(
        &mut self,
        rows: impl Iterator<Item = &'a BotLifeRow>,
        configured: usize,
        now: i64,
    ) -> io::Result<(Population, HashMap<i64, Persona>)> {
        let mut pool = Population {
            configured,
            ..Default::default()
        };
        let mut profiles = HashMap::new();
        {
            let mut q=self.conn.prepare("SELECT characterId,version,seed,primaryDrive,archetype,traitsJson,inclinationsJson
                FROM bot_personas ORDER BY characterId").map_err(sql_err)?;
            let mut saved = q.query([]).map_err(sql_err)?;
            while let Some(r) = saved.next().map_err(sql_err)? {
                let id = r.get::<_, i64>(0).map_err(sql_err)?;
                let string = |idx| r.get_ref(idx).ok()?.as_str().ok();
                let Some(row) = policy::normalize(
                    id as f64,
                    r.get::<_, f64>(1).unwrap_or_default(),
                    string(2).unwrap_or(""),
                    string(3).unwrap_or(""),
                    string(4).unwrap_or(""),
                    numbers(policy::TRAIT_NAMES, string(5).unwrap_or("")),
                    numbers(policy::INCLINATION_NAMES, string(6).unwrap_or("")),
                    "",
                    0.,
                    0.,
                ) else {
                    continue;
                };
                let person = Persona::from_record(&row.persona);
                pool.register(person);
                profiles.insert(id, person);
            }
        }
        let mut missing = rows
            .filter(|row| !profiles.contains_key(&row.character_id))
            .collect::<Vec<_>>();
        if !missing.is_empty() {
            missing.sort_unstable_by_key(|r| r.character_id);
            let tx = self.conn.transaction().map_err(sql_err)?;
            for row in missing {
                let p = pool.seed(&tx, row.character_id, row.class_id, &seed_for(row), now)?;
                pool.register(p);
                profiles.insert(row.character_id, p);
            }
            tx.commit().map_err(sql_err)?;
        }
        Ok((pool, profiles))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn js_class_mix_choice_traits_inclinations_and_preference() {
        let oracle: Value =
            serde_json::from_str(include_str!("../../tests/fixtures/bot-personas.json")).unwrap();
        let rows = oracle["rows"].as_array().unwrap();
        let mut pool = Population {
            configured: rows.len(),
            ..Default::default()
        };
        for r in rows {
            let p = policy::generate(
                r[1].as_f64().unwrap(),
                r[0].as_f64().unwrap(),
                r[2].as_str().unwrap(),
                &pool.counts,
                pool.configured as f64,
                None,
            )
            .unwrap();
            let actor = Persona::from_record(&p);
            assert_eq!(r[3], actor.drive);
            assert_eq!(r[4], actor.archetype, "seed {}", r[2]);
            for (idx, v) in actor
                .traits
                .to_array()
                .into_iter()
                .chain(actor.inclinations.to_array())
                .enumerate()
            {
                assert_eq!(
                    r[5 + idx].as_f64().unwrap(),
                    v,
                    "seed {}, field {idx}",
                    r[2]
                );
            }
            assert_eq!(
                r[17],
                actor.preference(
                    r[15].as_u64().unwrap() as u32,
                    r[16].as_u64().unwrap() as u32
                )
            );
            pool.register(actor);
        }
        for (i, kind) in policy::TYPES.iter().enumerate() {
            assert_eq!(oracle["counts"][kind.id].as_f64(), Some(pool.counts[i]));
        }
    }

    fn life() -> BotLifeRow {
        BotLifeRow {
            pvp: 0,
            character_id: 0,
            account_name: "bot_u1".into(),
            character_name: "BotFen".into(),
            level: 5,
            class_id: 53,
            exp: 100,
            sp: 20,
            adena: 1234,
            home_region: None,
            current_region: None,
            spot_id: None,
            activity: "hunting".into(),
            phase: "cold".into(),
            loc_x: 0,
            loc_y: 0,
            loc_z: 0,
            hp: 80.,
            max_hp: 80.,
            mp: 30.,
            max_mp: 30.,
            party_id: None,
            stats_json: r#"{"generatedIndex":43}"#.into(),
            activity_started_at: None,
            next_resolve_at: None,
            last_resolved_at: None,
            updated_at: 123,
        }
    }
    #[test]
    fn one_initial_seed_class_change_legacy_import_and_missing_row_backfill() {
        let (mut db, _) = WorldStore::open(Path::new(":memory:")).unwrap();
        let mut pool = Population::default();
        let (id, _, p) = db.seed_bot(life(), 4, 0, &[], &[], &mut pool, 43).unwrap();
        assert_eq!(pool.size, 1);
        let mut rows = db.load_bot_life_states();
        rows[0].class_id = 57;
        db.upsert_bot_life_states(&rows).unwrap();
        let (pool, saved) = db.bot_personas(rows.iter(), 5000, 456).unwrap();
        assert_eq!(pool.size, 1);
        assert_eq!(saved[&id], p);
        let text: String = db
            .conn
            .query_row("SELECT textCard FROM bot_personas", [], |r| r.get(0))
            .unwrap();
        assert!(!text.is_empty());
        db.conn.execute("UPDATE bot_personas SET primaryDrive='social', archetype='party_regular', inclinationsJson='{}', traitsJson=json_set(traitsJson, '$.commitment', 0.271)",[]).unwrap();
        let (_, imported) = db.bot_personas(rows.iter(), 5000, 789).unwrap();
        assert_eq!(imported[&id].traits.commitment, 0.271);
        assert_eq!(imported[&id].drive, "social");
        assert_eq!(
            imported[&id].inclinations,
            policy::TYPES[policy::type_index("party_regular").unwrap()].inclinations
        );
        db.conn.execute("DELETE FROM bot_personas", []).unwrap();
        let (pool, backfill) = db.bot_personas(rows.iter(), 5000, 1000).unwrap();
        assert_eq!(pool.size, 1);
        assert_eq!(backfill.len(), 1);
        assert_eq!(
            db.conn
                .query_row("SELECT seed FROM bot_personas", [], |r| r
                    .get::<_, String>(0))
                .unwrap(),
            "43"
        );
    }

    #[test]
    fn a_rejected_profile_rolls_back_the_whole_character_and_type_counts() {
        let (mut db, _) = WorldStore::open(Path::new(":memory:")).unwrap();
        let mut pool = Population::default();
        db.conn
            .execute_batch(
                "CREATE TRIGGER stop_seed BEFORE INSERT ON bot_personas
            BEGIN SELECT RAISE(ABORT,'test'); END;",
            )
            .unwrap();
        assert!(db.seed_bot(life(), 4, 0, &[], &[], &mut pool, 43).is_err());
        assert_eq!(pool.size, 0);
        assert!(db.load_bot_life_states().is_empty());
        assert!(!db.character_name_taken("BotFen"));
    }
}
