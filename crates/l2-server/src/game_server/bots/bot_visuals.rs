//! Layer 2 bot visual diversity (`P3-07`) and real clan/alliance crest pack
//! loading from `data/crests/`.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use l2_clan_core::bmp_to_dxt1_dds;
use l2_clan_core::lifecycle::MAX_CLAN_CREST_BYTES;
use l2_cold_resolver_core::clan_core_services::validate_bmp_header;

use crate::persistence::WorldStore;

use super::living_world::SimClan;

/// NA C4 `chargrp.dat` exposes 3 face textures (`0..=2`) for every race/sex.
pub(crate) const BOT_MAX_FACE: i32 = 2;
/// NA C4 `hairgrp.dat` exposes 5 male hairstyles (`0..=4`) across all races.
pub(crate) const BOT_MAX_HAIR_MALE: i32 = 4;
/// NA C4 `hairgrp.dat` exposes 7 female hairstyles (`0..=6`) across all races.
pub(crate) const BOT_MAX_HAIR_FEMALE: i32 = 6;
/// NA C4 character creation allows 4 hair colors (`0..=3`).
pub(crate) const BOT_MAX_HAIR_COLOR: i32 = 3;
/// C4 minimum clan level required to display/upload a pledge crest (`level >= 3`).
pub(super) const CLAN_CREST_MIN_LEVEL: i32 = 3;

const FACE_SALT: u64 = 0x4641_4345_5f30_3031;
const HAIR_SALT: u64 = 0x4841_4952_5f30_3032;
const HAIR_COLOR_SALT: u64 = 0x434f_4c52_5f30_3033;
const CLAN_CREST_SALT: u64 = 0x434c_414e_5f43_5253;
const ALLY_CREST_SALT: u64 = 0x414c_4c59_5f43_5253;
const MAX_CREST_LOAD_ATTEMPTS: usize = 8;

#[inline]
fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

/// Deterministically derives a valid NA C4 `(face, hair, hair_color)` tuple for
/// a bot character from its character id and sex (`0` male, `1` female).
pub(crate) fn deterministic_bot_appearance(bot_id: i64, sex: i32) -> (i32, i32, i32) {
    let seed = bot_id as u64;
    let max_hair = if sex == 1 {
        BOT_MAX_HAIR_FEMALE
    } else {
        BOT_MAX_HAIR_MALE
    };
    let face = (splitmix64(seed ^ FACE_SALT) % (BOT_MAX_FACE as u64 + 1)) as i32;
    let hair = (splitmix64(seed ^ HAIR_SALT) % (max_hair as u64 + 1)) as i32;
    let hair_color =
        (splitmix64(seed ^ HAIR_COLOR_SALT) % (BOT_MAX_HAIR_COLOR as u64 + 1)) as i32;
    (face, hair, hair_color)
}

/// Lazy, bounded index of real 8-bit BMP crest assets under `data/crests/`.
/// Stores only sorted file paths and reads/validates at most one candidate set
/// when actually assigning a crest to a bot clan or bot-led alliance.
#[derive(Default, Debug, Clone)]
pub(super) struct BotCrestPack {
    clan_files: Vec<PathBuf>,
    ally_files: Vec<PathBuf>,
}

fn scan_crest_dir(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.is_file()
                && path
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("bmp"))
        })
        .collect();
    files.sort_by(|a, b| a.file_name().cmp(&b.file_name()));
    files
}

impl BotCrestPack {
    /// Indexes `data_dir/crests/{clan,ally}/*.bmp`. Missing directories produce
    /// an empty pack and never panic.
    pub(super) fn from_data_dir(data_dir: &Path) -> Self {
        let crests_root = data_dir.join("crests");
        Self {
            clan_files: scan_crest_dir(&crests_root.join("clan")),
            ally_files: scan_crest_dir(&crests_root.join("ally")),
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.clan_files.is_empty() && self.ally_files.is_empty()
    }

    /// Reads and validates one deterministic BMP asset for `kind` (`"clan"` or
    /// `"ally"`), rejecting oversized, missing, corrupt, or non-DXT1-convertible
    /// files cleanly without panicking.
    fn load_validated_bmp(&self, kind: &str, seed_id: i64) -> Option<Vec<u8>> {
        let (files, salt) = match kind {
            "clan" => (&self.clan_files, CLAN_CREST_SALT),
            "ally" => (&self.ally_files, ALLY_CREST_SALT),
            _ => return None,
        };
        if files.is_empty() {
            return None;
        }
        let start = (splitmix64((seed_id as u64) ^ salt) % files.len() as u64) as usize;
        let attempts = files.len().min(MAX_CREST_LOAD_ATTEMPTS);
        for offset in 0..attempts {
            let path = &files[(start + offset) % files.len()];
            let Ok(meta) = fs::metadata(path) else {
                continue;
            };
            if meta.len() == 0 || meta.len() > MAX_CLAN_CREST_BYTES as u64 {
                continue;
            }
            let Ok(bytes) = fs::read(path) else {
                continue;
            };
            if bytes.len() > MAX_CLAN_CREST_BYTES {
                continue;
            }
            if validate_bmp_header(&bytes, kind).is_err() {
                continue;
            }
            if bmp_to_dxt1_dds(&bytes).is_none() {
                continue;
            }
            return Some(bytes);
        }
        None
    }

    /// Ensures every bot clan meeting C4 `level >= 3` has a persisted real clan
    /// crest and every bot-led alliance joined by a bot clan has a persisted
    /// real alliance crest. Returns `true` when any cache entry changed.
    ///
    /// Human clans and human-led alliances are never modified. When
    /// `verify_existing` is `false` (periodic tick path), clans that already
    /// have a cached non-zero crest id perform zero SQLite reads.
    pub(super) fn ensure_bot_clan_crests(
        &self,
        clans: &[SimClan],
        cache: &mut HashMap<i64, (i32, i64, i32)>,
        store: &Arc<Mutex<WorldStore>>,
        now_ms: i64,
        verify_existing: bool,
    ) -> bool {
        if self.is_empty() || clans.is_empty() {
            return false;
        }
        let bot_clan_ids: HashSet<i64> = clans.iter().map(|c| c.id).collect();
        let mut changed = false;
        let mut candidate_allies: HashSet<i64> = HashSet::new();

        for clan in clans {
            let entry = cache.get(&clan.id).copied().unwrap_or((0, 0, 0));
            let (mut crest_id, ally_id, ally_crest_id) = entry;
            if ally_id > 0 && (ally_crest_id <= 0 || verify_existing) {
                candidate_allies.insert(ally_id);
            }
            if clan.level < CLAN_CREST_MIN_LEVEL {
                continue;
            }
            let needs_clan_crest = if crest_id <= 0 {
                true
            } else if verify_existing {
                store
                    .lock()
                    .ok()
                    .is_some_and(|st| {
                        st.fetch_clan_crest(crest_id)
                            .is_none_or(|row| row.kind != "pledge")
                    })
            } else {
                false
            };
            if needs_clan_crest {
                if let Some(bmp) = self.load_validated_bmp("clan", clan.id) {
                    let assigned = store
                        .lock()
                        .ok()
                        .and_then(|mut st| st.set_clan_crest(clan.id, &bmp).ok().flatten());
                    if let Some(new_id) = assigned {
                        crest_id = new_id;
                        cache.insert(clan.id, (crest_id, ally_id, ally_crest_id));
                        changed = true;
                    }
                }
            }
        }

        let mut sorted_allies: Vec<i64> = candidate_allies.into_iter().collect();
        sorted_allies.sort_unstable();
        for ally_id in sorted_allies {
            let ally = store
                .lock()
                .ok()
                .and_then(|st| st.alliance_by_id(ally_id));
            let Some(ally) = ally else {
                continue;
            };
            // Never overwrite a human-led alliance's crest.
            if !bot_clan_ids.contains(&ally.leader_clan_id) {
                continue;
            }
            let existing_valid = ally.crest_id > 0
                && store.lock().ok().is_some_and(|st| {
                    st.fetch_clan_crest(ally.crest_id)
                        .is_some_and(|row| row.kind == "ally")
                });
            let new_ally_crest = if existing_valid {
                ally.crest_id
            } else if let Some(bmp) = self.load_validated_bmp("ally", ally.id) {
                match store.lock().ok().and_then(|mut st| {
                    st.set_alliance_crest(ally.id, ally.leader_clan_id, Some(&bmp), now_ms)
                        .ok()
                }) {
                    Some((_, cid)) if cid > 0 => cid,
                    _ => continue,
                }
            } else {
                continue;
            };
            for clan in clans {
                let entry = cache.entry(clan.id).or_insert((0, 0, 0));
                if entry.1 == ally.id && entry.2 != new_ally_crest {
                    entry.2 = new_ally_crest;
                    changed = true;
                }
            }
        }

        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::persistence::NewCharacterSpec;
    use std::collections::HashSet;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn real_data_dir() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data")
    }

    fn temp_dir(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "l2-bot-visuals-{label}-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn deterministic_appearance_respects_na_bounds_and_diversity() {
        let mut male_faces = HashSet::new();
        let mut male_hairs = HashSet::new();
        let mut male_colors = HashSet::new();
        let mut female_faces = HashSet::new();
        let mut female_hairs = HashSet::new();
        let mut female_colors = HashSet::new();

        for id in [i64::MIN, -42, 0, 1, 2, 1000, i64::MAX] {
            let m = deterministic_bot_appearance(id, 0);
            assert_eq!(m, deterministic_bot_appearance(id, 0));
            assert!((0..=BOT_MAX_FACE).contains(&m.0));
            assert!((0..=BOT_MAX_HAIR_MALE).contains(&m.1));
            assert!((0..=BOT_MAX_HAIR_COLOR).contains(&m.2));

            let f = deterministic_bot_appearance(id, 1);
            assert_eq!(f, deterministic_bot_appearance(id, 1));
            assert!((0..=BOT_MAX_FACE).contains(&f.0));
            assert!((0..=BOT_MAX_HAIR_FEMALE).contains(&f.1));
            assert!((0..=BOT_MAX_HAIR_COLOR).contains(&f.2));
        }

        for id in 1..=500i64 {
            let (mf, mh, mc) = deterministic_bot_appearance(id, 0);
            assert!((0..=2).contains(&mf) && (0..=4).contains(&mh) && (0..=3).contains(&mc));
            male_faces.insert(mf);
            male_hairs.insert(mh);
            male_colors.insert(mc);

            let (ff, fh, fc) = deterministic_bot_appearance(id, 1);
            assert!((0..=2).contains(&ff) && (0..=6).contains(&fh) && (0..=3).contains(&fc));
            female_faces.insert(ff);
            female_hairs.insert(fh);
            female_colors.insert(fc);
        }

        assert_eq!(male_faces.len(), 3, "all 3 male faces covered");
        assert_eq!(male_hairs.len(), 5, "all 5 male hair styles covered");
        assert_eq!(male_colors.len(), 4, "all 4 male hair colors covered");
        assert_eq!(female_faces.len(), 3, "all 3 female faces covered");
        assert_eq!(female_hairs.len(), 7, "all 7 female hair styles covered");
        assert_eq!(female_colors.len(), 4, "all 4 female hair colors covered");
    }

    #[test]
    fn real_crest_pack_validates_all_485_bmps_and_transcodes_to_dxt1_dds() {
        let pack = BotCrestPack::from_data_dir(&real_data_dir());
        assert_eq!(pack.clan_files.len(), 240);
        assert_eq!(pack.ally_files.len(), 245);

        for path in &pack.clan_files {
            let bytes = fs::read(path).unwrap();
            assert!(bytes.len() <= MAX_CLAN_CREST_BYTES, "{}", path.display());
            let hdr = validate_bmp_header(&bytes, "clan").expect("valid clan BMP");
            assert_eq!((hdr.width, hdr.height, hdr.bits_per_pixel), (16, 12, 8));
            let dds = bmp_to_dxt1_dds(&bytes).expect("clan BMP converts to DXT1 DDS");
            assert_eq!(&dds[0..4], b"DDS ");
            assert_eq!(&dds[84..88], b"DXT1");
            assert_eq!(dds.len(), 256);
        }
        for path in &pack.ally_files {
            let bytes = fs::read(path).unwrap();
            assert!(bytes.len() <= MAX_CLAN_CREST_BYTES, "{}", path.display());
            let hdr = validate_bmp_header(&bytes, "ally").expect("valid ally BMP");
            assert_eq!((hdr.width, hdr.height, hdr.bits_per_pixel), (8, 12, 8));
            let dds = bmp_to_dxt1_dds(&bytes).expect("ally BMP converts to DXT1 DDS");
            assert_eq!(&dds[0..4], b"DDS ");
            assert_eq!(&dds[84..88], b"DXT1");
            assert_eq!(dds.len(), 192);
        }
    }

    #[test]
    fn crest_pack_handles_missing_and_corrupt_files_gracefully() {
        let dir = temp_dir("missing-corrupt");
        let empty = BotCrestPack::from_data_dir(&dir.join("nonexistent"));
        assert!(empty.is_empty());
        assert!(empty.load_validated_bmp("clan", 1).is_none());
        assert!(empty.load_validated_bmp("ally", 1).is_none());

        let clan_dir = dir.join("crests").join("clan");
        fs::create_dir_all(&clan_dir).unwrap();
        fs::write(clan_dir.join("crest-001.bmp"), b"NOT_A_BMP").unwrap();
        fs::write(
            clan_dir.join("crest-002.bmp"),
            vec![0u8; MAX_CLAN_CREST_BYTES + 16],
        )
        .unwrap();
        let corrupt = BotCrestPack::from_data_dir(&dir);
        assert!(corrupt.load_validated_bmp("clan", 1).is_none());

        let valid_src = real_data_dir().join("crests/clan/crest-001.bmp");
        fs::copy(valid_src, clan_dir.join("crest-003.bmp")).unwrap();
        let fallback = BotCrestPack::from_data_dir(&dir);
        let loaded = fallback
            .load_validated_bmp("clan", 1)
            .expect("skips corrupt/oversized files and loads valid fallback BMP");
        assert_eq!(&loaded[0..2], b"BM");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn ensure_bot_clan_crests_enforces_level_3_idempotence_and_alliance_ownership() {
        let dir = temp_dir("clan-crests");
        let db_path = dir.join("test.sqlite");
        let (ws, _) = WorldStore::open(&db_path).unwrap();
        let store = Arc::new(Mutex::new(ws));
        let pack = BotCrestPack::from_data_dir(&real_data_dir());

        let (lv2_clan, lv3_clan, lv5_clan_a, lv5_clan_b, human_clan, bot_ally, human_ally) = {
            let mut st = store.lock().unwrap();
            let b1 = st
                .create_bot_character("bot_c1", "BotLead1", 0, 0, 0, 40, (0, 0, 0), 100.0, 100.0, 50.0, 50.0)
                .unwrap();
            let b2 = st
                .create_bot_character("bot_c2", "BotLead2", 0, 1, 18, 45, (0, 0, 0), 100.0, 100.0, 50.0, 50.0)
                .unwrap();
            let b3 = st
                .create_bot_character("bot_c3", "BotLead3", 1, 0, 18, 55, (0, 0, 0), 100.0, 100.0, 50.0, 50.0)
                .unwrap();
            let b4 = st
                .create_bot_character("bot_c4", "BotLead4", 2, 1, 31, 55, (0, 0, 0), 100.0, 100.0, 50.0, 50.0)
                .unwrap();
            st.ensure_account("human_acc", "").unwrap();
            let human = st
                .create_character(NewCharacterSpec {
                    username: "human_acc".to_string(),
                    name: "HumanLead".to_string(),
                    race: 0,
                    class_id: 0,
                    sex: 0,
                    hair: 0,
                    hair_color: 0,
                    face: 0,
                    level: 1,
                    hp: 100.0,
                    max_hp: 100.0,
                    mp: 50.0,
                    max_mp: 50.0,
                    cp: 0.0,
                    max_cp: 0.0,
                    loc_x: 0,
                    loc_y: 0,
                    loc_z: 0,
                    starter_items: Vec::new(),
                    starter_skills: Vec::new(),
                    starter_shortcuts: Vec::new(),
                })
                .unwrap();

            let c_lv2 = st.create_clan("LowBotClan", b1).unwrap();
            st.level_up_bot_clan_atomic(c_lv2.id, 0, 2, b1, 0, 0).unwrap();
            let c_lv3 = st.create_clan("MidBotClan", b2).unwrap();
            st.level_up_bot_clan_atomic(c_lv3.id, 0, 3, b2, 0, 0).unwrap();
            let c_a = st.create_clan("HighBotA", b3).unwrap();
            st.level_up_bot_clan_atomic(c_a.id, 0, 5, b3, 0, 0).unwrap();
            let c_b = st.create_clan("HighBotB", b4).unwrap();
            st.level_up_bot_clan_atomic(c_b.id, 0, 5, b4, 0, 0).unwrap();
            let c_human = st.create_clan("HumanClan", human.id).unwrap();

            let b_ally = st.create_alliance("BotAlly", c_a.id, 1_000).unwrap();
            st.add_clan_to_alliance(b_ally.id, c_b.id).unwrap();
            let h_ally = st.create_alliance("HumanAlly", c_human.id, 1_000).unwrap();
            (c_lv2, c_lv3, c_a, c_b, c_human, b_ally, h_ally)
        };

        let clans = vec![
            SimClan {
                id: lv2_clan.id,
                name: lv2_clan.name,
                level: 2,
                leader_id: lv2_clan.leader_id,
                members: vec![lv2_clan.leader_id],
                founded_at: 1_000,
                at_war_with: Vec::new(),
            },
            SimClan {
                id: lv3_clan.id,
                name: lv3_clan.name,
                level: 3,
                leader_id: lv3_clan.leader_id,
                members: vec![lv3_clan.leader_id],
                founded_at: 1_000,
                at_war_with: Vec::new(),
            },
            SimClan {
                id: lv5_clan_a.id,
                name: lv5_clan_a.name,
                level: 5,
                leader_id: lv5_clan_a.leader_id,
                members: vec![lv5_clan_a.leader_id],
                founded_at: 1_000,
                at_war_with: Vec::new(),
            },
            SimClan {
                id: lv5_clan_b.id,
                name: lv5_clan_b.name,
                level: 5,
                leader_id: lv5_clan_b.leader_id,
                members: vec![lv5_clan_b.leader_id],
                founded_at: 1_000,
                at_war_with: Vec::new(),
            },
        ];
        let mut cache: HashMap<i64, (i32, i64, i32)> = HashMap::new();
        cache.insert(lv2_clan.id, (0, 0, 0));
        cache.insert(lv3_clan.id, (0, 0, 0));
        cache.insert(lv5_clan_a.id, (0, bot_ally.id, 0));
        cache.insert(lv5_clan_b.id, (0, bot_ally.id, 0));

        assert!(pack.ensure_bot_clan_crests(&clans, &mut cache, &store, 2_000, true));

        let (lv2_rec, lv3_rec, a_rec, b_rec, h_rec, ba_rec, ha_rec) = {
            let st = store.lock().unwrap();
            (
                st.clan_by_id(lv2_clan.id).unwrap(),
                st.clan_by_id(lv3_clan.id).unwrap(),
                st.clan_by_id(lv5_clan_a.id).unwrap(),
                st.clan_by_id(lv5_clan_b.id).unwrap(),
                st.clan_by_id(human_clan.id).unwrap(),
                st.alliance_by_id(bot_ally.id).unwrap(),
                st.alliance_by_id(human_ally.id).unwrap(),
            )
        };
        assert_eq!(lv2_rec.crest_id, 0, "level < 3 bot clan must not receive crest");
        assert!(lv3_rec.crest_id >= 0x1000_0000);
        assert!(a_rec.crest_id >= 0x1000_0000);
        assert!(b_rec.crest_id >= 0x1000_0000);
        assert_eq!(h_rec.crest_id, 0, "human clan untouched");
        assert!(ba_rec.crest_id >= 0x1000_0000, "bot-led alliance receives crest");
        assert_eq!(a_rec.ally_crest_id, ba_rec.crest_id);
        assert_eq!(b_rec.ally_crest_id, ba_rec.crest_id);
        assert_eq!(ha_rec.crest_id, 0, "human-led alliance untouched");
        assert_eq!(cache[&lv3_clan.id].0, lv3_rec.crest_id);
        assert_eq!(cache[&lv5_clan_a.id].2, ba_rec.crest_id);

        // Stored blobs are real 8-bit BMPs convertible to DXT1 DDS.
        {
            let st = store.lock().unwrap();
            let c_blob = st.fetch_clan_crest(lv3_rec.crest_id).unwrap();
            assert_eq!(c_blob.kind, "pledge");
            assert!(validate_bmp_header(&c_blob.data, "clan").is_ok());
            assert_eq!(bmp_to_dxt1_dds(&c_blob.data).unwrap().len(), 256);

            let a_blob = st.fetch_clan_crest(ba_rec.crest_id).unwrap();
            assert_eq!(a_blob.kind, "ally");
            assert!(validate_bmp_header(&a_blob.data, "ally").is_ok());
            assert_eq!(bmp_to_dxt1_dds(&a_blob.data).unwrap().len(), 192);
        }

        // Second pass is strictly idempotent (zero reassignments).
        assert!(!pack.ensure_bot_clan_crests(&clans, &mut cache, &store, 3_000, true));
        let st = store.lock().unwrap();
        assert_eq!(st.clan_by_id(lv3_clan.id).unwrap().crest_id, lv3_rec.crest_id);
        assert_eq!(st.alliance_by_id(bot_ally.id).unwrap().crest_id, ba_rec.crest_id);
        drop(st);

        let _ = fs::remove_dir_all(&dir);
    }
}
