'use strict';
// The bot-side price anchor of an item (our rule, not C4): what a hunting bot of the
// grade can pay for it, from what an hour of hunting gives it. Pure: the datapack, the
// spot table and the server rates, the same answer on main and on the workers.
//
// A grade's hunt: the spot table's best exp spot (SpotValueTable.best) for each class
// line at each level of the grade's band, the median over the lines per level. Over
// the band, hours = the C4 exp each level needs / its exp an hour (exp rate applied),
// income = adena plus loot at the NPC buy-back an hour (Adena and drop rates applied),
// weighted by those hours, and the datapack price of an hour's shots alike.
//   Shots: an hour of shooting costs SHOT_SHARE of the grade's income; a graded shot
//   is priced at its datapack share of that hour's shots, never below its datapack.
//   Gear: the next grade's kit costs KIT_HOURS x the grade's hours of its income (it
//   buys the kit in the middle of the next band); a C/B/A/S piece is priced at its
//   datapack share of that kit, never below its datapack and floored so a supplier's
//   consignment cost (COST_RATE x anchor) stays strictly above both NPC buy-back and
//   gross crystal liquidation. None and D pieces have no anchor (the NPC sells them).
const fs = require('fs');
const os = require('os');
const path = require('path');
const crypto = require('crypto');
const { threadId } = require('worker_threads');
const NativeAddon = require('../../../NativeAddon');
const ItemTemplateIndex = require('../../Item/ItemTemplateIndex');
const DataCache = invoke('GameServer/DataCache');
const NpcSellRules = invoke('GameServer/Items/NpcSellRules');
const { CRYSTAL_IDS } = invoke('GameServer/Items/C4EnchantRules');
const { GRADES, levelForGrade } = require('../AI/GearGradeRule');
const { SHOT_GRADE } = require('./ProductionPolicy');
const { COST_RATE } = require('./SupplierRoles');

const NATIVE_ADDON_FILE = path.resolve(__dirname, `../../../native/l2_napi.${process.platform}-${process.arch}.node`);
const STATIC_SIG_FILES = Object.freeze([
    NATIVE_ADDON_FILE,
    path.resolve(__dirname, '../../../../data/Bots/spot-reward-npcs.json'),
    __filename,
    path.resolve(__dirname, './ProductionPolicy.js'),
    path.resolve(__dirname, './SupplierRoles.js'),
    path.resolve(__dirname, './SpotRewardExpectation.js'),
    path.resolve(__dirname, '../AI/SpotValueNativeEvaluator.js'),
    path.resolve(__dirname, '../AI/SpotValueTable.js'),
    path.resolve(__dirname, '../AI/SpotEvalNative.js'),
    path.resolve(__dirname, '../AI/BotGear.js'),
    path.resolve(__dirname, '../AI/BotRoles.js'),
    path.resolve(__dirname, '../AI/BotTargetMatchup.js'),
    path.resolve(__dirname, '../AI/BotTargetMatchupNative.js'),
    path.resolve(__dirname, '../AI/GearGradeRule.js'),
    path.resolve(__dirname, '../AI/HuntCycle.js'),
    path.resolve(__dirname, '../AI/PartyBuffLoadout.js'),
    path.resolve(__dirname, '../AI/RestPolicy.js'),
    path.resolve(__dirname, '../AI/HealingPotionStock.js'),
    path.resolve(__dirname, '../AI/SoloSelfHeal.js'),
    path.resolve(__dirname, '../Population/ColdCombatProfile.js'),
    path.resolve(__dirname, '../Population/ColdRest.js'),
    path.resolve(__dirname, '../../Inventory/ShotStock.js'),
    path.resolve(__dirname, '../../Items/NpcSellRules.js'),
    path.resolve(__dirname, '../../Items/C4ArmorSets.js'),
    path.resolve(__dirname, '../../Items/ItemAcquisitionCatalog.js'),
    path.resolve(__dirname, '../../ProgressionRates.js')
]);
const DISK_CACHE_PREFIX = 'l2solo-pa-v2-';

const SHOT_SHARE = 0.10, KIT_HOURS = 2;
// The grade whose hunt pays for a gear grade.
const PAID_BY = Object.freeze({ c: 'd', b: 'c', a: 'b', s: 'a' });
// A kit's earring and ring are worn twice (paperdoll slots 1-2, 4-5).
const PAIRED_SLOTS = new Set([1, 2, 4, 5]);

function datapack(selfId) {
    return Number(ItemTemplateIndex.find(DataCache.items, Number(selfId))?.template?.price || 0);
}
function median(values) {
    const sorted = values.slice().sort((a, b) => a - b);
    return sorted.length ? sorted[(sorted.length - 1) >> 1] : 0;
}

function fnvMix(hash, num) {
    const n = Number(num);
    const lo = Number.isFinite(n) ? (Math.trunc(n) | 0) : 0x55555555;
    hash = Math.imul(hash ^ lo, 0x01000193);
    if (Number.isFinite(n) && n !== Math.trunc(n)) {
        const frac = Math.round((n - Math.trunc(n)) * 1e6) | 0;
        hash = Math.imul(hash ^ frac, 0x01000193);
    }
    return hash >>> 0;
}

function fnvStr(hash, str) {
    const s = String(str || '');
    for (let i = 0; i < s.length; i++) {
        hash = Math.imul(hash ^ s.charCodeAt(i), 0x01000193);
    }
    return hash >>> 0;
}

function fileSig(filePath) {
    try {
        const st = fs.statSync(filePath);
        return `${Math.trunc(st.mtimeMs)}:${st.size}`;
    } catch (_) {
        return 'missing';
    }
}

let cachedFileSig = null;
function staticFilesSig() {
    if (cachedFileSig === null) {
        const parts = [String(NativeAddon.EXPECTED_ABI)];
        for (let i = 0; i < STATIC_SIG_FILES.length; i++) parts.push(fileSig(STATIC_SIG_FILES[i]));
        cachedFileSig = parts.join('|');
    }
    return cachedFileSig;
}

function hashRewardGroups(hash, groups) {
    if (!Array.isArray(groups)) return fnvMix(hash, 0);
    hash = fnvMix(hash, groups.length);
    for (let g = 0; g < groups.length; g++) {
        const grp = groups[g];
        hash = fnvMix(hash, grp?.overall ?? grp?.chance);
        const items = Array.isArray(grp?.items) ? grp.items : null;
        hash = fnvMix(hash, items ? items.length : 0);
        if (items) {
            for (let k = 0; k < items.length; k++) {
                const it = items[k];
                hash = fnvMix(hash, it?.selfId);
                hash = fnvMix(hash, it?.min);
                hash = fnvMix(hash, it?.max);
                hash = fnvMix(hash, it?.chance);
            }
        }
    }
    return hash;
}

function computeInputFingerprint(Table) {
    if (typeof Table.isDefaultLive !== 'function' || !Table.isDefaultLive()) return null;
    try {
        const ProgressionRates = invoke('GameServer/ProgressionRates');
        const rates = ProgressionRates.profile();
        const items = Array.isArray(DataCache.items) ? DataCache.items : null;
        const npcs = Array.isArray(DataCache.npcs) ? DataCache.npcs : null;
        const npcRewards = Array.isArray(DataCache.npcRewards) ? DataCache.npcRewards : null;
        const skills = Array.isArray(DataCache.skills) ? DataCache.skills : null;
        const experience = Array.isArray(DataCache.experience) ? DataCache.experience : null;
        const skillTree = Array.isArray(DataCache.skillTree) ? DataCache.skillTree : null;
        const classTemplates = Array.isArray(DataCache.classTemplates) ? DataCache.classTemplates : null;
        if (!items || !npcs || !npcRewards || !skills || !experience) return null;

        let hItems = 0x811c9dc5;
        for (let i = 0; i < items.length; i++) {
            const it = items[i];
            if (!it) continue;
            hItems = fnvMix(hItems, it.selfId);
            hItems = fnvStr(hItems, it.template?.kind);
            hItems = fnvMix(hItems, it.template?.price);
            hItems = fnvMix(hItems, it.template?.mass);
            hItems = fnvMix(hItems, it.stats?.pAtk);
            hItems = fnvMix(hItems, it.stats?.mAtk);
            hItems = fnvMix(hItems, it.stats?.pDef);
            hItems = fnvMix(hItems, it.stats?.mDef);
            hItems = fnvMix(hItems, it.stats?.atkSpd);
            hItems = fnvMix(hItems, it.stats?.crit);
            hItems = fnvMix(hItems, it.stats?.evasion);
            hItems = fnvMix(hItems, it.stats?.maxMp);
            hItems = fnvMix(hItems, it.etc?.slot);
            hItems = fnvStr(hItems, it.etc?.rank);
            hItems = fnvMix(hItems, it.etc?.cristals);
            hItems = fnvMix(hItems, it.etc?.soulshot);
            hItems = fnvMix(hItems, it.etc?.spiritshot);
        }

        let hNpcs = 0x811c9dc5;
        for (let i = 0; i < npcs.length; i++) {
            const n = npcs[i];
            if (!n) continue;
            hNpcs = fnvMix(hNpcs, n.selfId);
            hNpcs = fnvMix(hNpcs, n.template?.level);
            hNpcs = fnvStr(hNpcs, n.template?.race);
            hNpcs = fnvMix(hNpcs, n.stats?.maxHp);
            hNpcs = fnvMix(hNpcs, n.stats?.pAtk);
            hNpcs = fnvMix(hNpcs, n.stats?.mAtk);
            hNpcs = fnvMix(hNpcs, n.stats?.pDef);
            hNpcs = fnvMix(hNpcs, n.stats?.mDef);
            hNpcs = fnvMix(hNpcs, n.stats?.atkSpd);
            hNpcs = fnvMix(hNpcs, n.stats?.runSpd);
            hNpcs = fnvMix(hNpcs, n.template?.rewardExp);
            hNpcs = fnvMix(hNpcs, n.template?.rewardSp);
        }

        let hRewards = 0x811c9dc5;
        for (let i = 0; i < npcRewards.length; i++) {
            const r = npcRewards[i];
            if (!r) continue;
            hRewards = fnvMix(hRewards, r.selfId);
            hRewards = hashRewardGroups(hRewards, r.rewards);
            hRewards = hashRewardGroups(hRewards, r.spoils);
        }

        let hSkills = 0x811c9dc5;
        for (let i = 0; i < skills.length; i++) {
            const sk = skills[i];
            if (!sk) continue;
            hSkills = fnvMix(hSkills, sk.selfId);
            hSkills = fnvMix(hSkills, sk.template?.passive ? 1 : 0);
            hSkills = fnvMix(hSkills, sk.template?.spell ? 1 : 0);
            hSkills = fnvMix(hSkills, sk.template?.distance);
            hSkills = fnvMix(hSkills, sk.time?.hitTime);
            hSkills = fnvMix(hSkills, sk.time?.reuse);
            hSkills = fnvMix(hSkills, sk.time?.buff);
            const levels = Array.isArray(sk.levels) ? sk.levels : null;
            hSkills = fnvMix(hSkills, levels ? levels.length : 0);
            if (levels) {
                for (let j = 0; j < levels.length; j++) {
                    const lv = levels[j];
                    hSkills = fnvMix(hSkills, lv?.level);
                    hSkills = fnvMix(hSkills, lv?.power);
                    hSkills = fnvMix(hSkills, lv?.mp);
                    hSkills = fnvMix(hSkills, lv?.hp);
                }
            }
        }

        let hExp = 0x811c9dc5;
        for (let i = 0; i < experience.length; i++) hExp = fnvMix(hExp, experience[i]);

        let hSkillTree = 0x811c9dc5;
        if (skillTree) {
            for (let i = 0; i < skillTree.length; i++) {
                const row = skillTree[i];
                if (!row) continue;
                hSkillTree = fnvMix(hSkillTree, row.classId);
                const sList = Array.isArray(row.skills) ? row.skills : null;
                hSkillTree = fnvMix(hSkillTree, sList ? sList.length : 0);
                if (sList) {
                    for (let j = 0; j < sList.length; j++) {
                        const s = sList[j];
                        hSkillTree = fnvMix(hSkillTree, s?.selfId);
                        const lvs = Array.isArray(s?.levels) ? s.levels : null;
                        hSkillTree = fnvMix(hSkillTree, lvs ? lvs.length : 0);
                        if (lvs) {
                            for (let k = 0; k < lvs.length; k++) {
                                hSkillTree = fnvMix(hSkillTree, lvs[k]?.level);
                                hSkillTree = fnvMix(hSkillTree, lvs[k]?.pLevel);
                            }
                        }
                    }
                }
            }
        }

        let hClasses = 0x811c9dc5;
        if (classTemplates) {
            for (let i = 0; i < classTemplates.length; i++) {
                const ct = classTemplates[i];
                if (!ct) continue;
                hClasses = fnvMix(hClasses, ct.classId);
                hClasses = fnvMix(hClasses, ct.base?.str);
                hClasses = fnvMix(hClasses, ct.base?.dex);
                hClasses = fnvMix(hClasses, ct.base?.con);
                hClasses = fnvMix(hClasses, ct.base?.int);
                hClasses = fnvMix(hClasses, ct.base?.wit);
                hClasses = fnvMix(hClasses, ct.base?.men);
                hClasses = fnvMix(hClasses, ct.stats?.pAtk);
                hClasses = fnvMix(hClasses, ct.stats?.mAtk);
                hClasses = fnvMix(hClasses, ct.stats?.pDef);
                hClasses = fnvMix(hClasses, ct.stats?.mDef);
                hClasses = fnvMix(hClasses, ct.stats?.crit);
                hClasses = fnvMix(hClasses, ct.stats?.atkSpd);
                hClasses = fnvMix(hClasses, ct.stats?.castSpd);
                hClasses = fnvMix(hClasses, ct.vitals?.maxHp);
                hClasses = fnvMix(hClasses, ct.vitals?.maxMp);
                hClasses = fnvMix(hClasses, ct.vitals?.maxLoad);
            }
        }

        const activeSpots = typeof Table.activeSpots === 'function' ? Table.activeSpots() : [];
        let hSpots = 0x811c9dc5;
        for (let i = 0; i < activeSpots.length; i++) {
            const sp = activeSpots[i];
            if (!sp) continue;
            hSpots = fnvStr(hSpots, sp.id);
            hSpots = fnvMix(hSpots, sp.avgLevel);
            hSpots = fnvMix(hSpots, sp.density);
            hSpots = fnvMix(hSpots, sp.spawnArea);
            hSpots = fnvMix(hSpots, sp.raidBoss ? 1 : 0);
            hSpots = fnvMix(hSpots, sp.rewards?.adenaMin);
            hSpots = fnvMix(hSpots, sp.rewards?.adenaMax);
            if (Array.isArray(sp.tags)) {
                for (let t = 0; t < sp.tags.length; t++) hSpots = fnvStr(hSpots, sp.tags[t]);
            }
            const entries = sp.npcEntries || [];
            hSpots = fnvMix(hSpots, entries.length);
            for (let j = 0; j < entries.length; j++) {
                const e = entries[j];
                hSpots = fnvMix(hSpots, e?.selfId);
                hSpots = fnvMix(hSpots, e?.count);
                hSpots = fnvMix(hSpots, e?.production);
                const pulls = Array.isArray(e?.pulls) ? e.pulls : null;
                hSpots = fnvMix(hSpots, pulls ? pulls.length : 0);
                if (pulls) {
                    for (let p = 0; p < pulls.length; p++) {
                        const row = pulls[p];
                        const sz = Array.isArray(row) ? row[0] : row?.size;
                        const pt = Array.isArray(row) ? row[1] : row?.part;
                        hSpots = fnvMix(hSpots, sz);
                        hSpots = fnvMix(hSpots, pt);
                    }
                }
            }
        }

        const hash = crypto.createHash('sha256');
        hash.update(`pa-v2|${staticFilesSig()}`);
        hash.update(`|r:${rates.exp},${rates.sp},${rates.adena},${rates.drop},${rates.spoil},${ProgressionRates.DEEP_BLUE_LEVEL_GAP}`);
        hash.update(`|i:${items.length}:${hItems}|n:${npcs.length}:${hNpcs}|rw:${npcRewards.length}:${hRewards}`);
        hash.update(`|sk:${skills.length}:${hSkills}|ex:${experience.length}:${hExp}`);
        hash.update(`|st:${skillTree ? skillTree.length : 0}:${hSkillTree}|ct:${classTemplates ? classTemplates.length : 0}:${hClasses}`);
        hash.update(`|sp:${activeSpots.length}:${hSpots}`);
        return hash.digest('hex');
    } catch (_) {
        return null;
    }
}

let cachedDiskDir = null;
function diskCacheDir() {
    if (cachedDiskDir === null) {
        const uid = typeof process.getuid === 'function' ? String(process.getuid()) : 'u';
        cachedDiskDir = path.join(os.tmpdir(), `l2solo-pa-cache-${uid}`);
    }
    return cachedDiskDir;
}

function diskCachePath(fingerprint) {
    return path.join(diskCacheDir(), `${DISK_CACHE_PREFIX}${fingerprint.slice(0, 32)}.json`);
}

function loadHuntsFromDisk(fingerprint) {
    if (!fingerprint || process.env.L2NODE_DISABLE_PRICE_ANCHOR_CACHE === '1') return null;
    try {
        const raw = JSON.parse(fs.readFileSync(diskCachePath(fingerprint), 'utf8'));
        if (!raw || raw.fingerprint !== fingerprint || !raw.hunts || typeof raw.hunts !== 'object') return null;
        return raw.hunts;
    } catch (_) {
        return null;
    }
}

function saveHuntsToDisk(fingerprint) {
    if (!fingerprint || process.env.L2NODE_DISABLE_PRICE_ANCHOR_CACHE === '1' || !hunts.size) return;
    const dir = diskCacheDir();
    const target = diskCachePath(fingerprint);
    const tmp = `${target}.${process.pid}.${threadId}.${Math.random().toString(36).slice(2)}.tmp`;
    try {
        fs.mkdirSync(dir, { recursive: true, mode: 0o700 });
        const merged = {};
        const existing = loadHuntsFromDisk(fingerprint);
        if (existing) Object.assign(merged, existing);
        for (const [g, row] of hunts) merged[g] = row;
        fs.writeFileSync(tmp, JSON.stringify({ fingerprint, hunts: merged }), { encoding: 'utf8', mode: 0o600 });
        fs.renameSync(tmp, target);
    } catch (_) {
        try { fs.unlinkSync(tmp); } catch (_) { /* ignore */ }
    }
}

// { hours, income, shotCost } of a grade's band, cached on the spot table's revision
// (its file, spot catalogue, rewards and rates) and the datapack.
let huntInputs = null;
let huntFingerprint = null;
const hunts = new Map();
function syncHuntInputs(Table) {
    const revision = Table.revision();
    if (huntInputs?.revision !== revision || huntInputs.items !== DataCache.items || huntInputs.experience !== DataCache.experience) {
        hunts.clear();
        huntInputs = { revision, items: DataCache.items, experience: DataCache.experience };
        huntFingerprint = null;
    }
}

function isValidHuntRow(grade, row) {
    return GRADES.includes(grade) && row && typeof row === 'object'
        && Number.isFinite(row.hours) && row.hours >= 0
        && Number.isFinite(row.income) && row.income >= 0
        && Number.isFinite(row.shotCost) && row.shotCost >= 0;
}

function hunt(grade) {
    const Table = invoke('GameServer/Bot/AI/SpotValueTable');
    syncHuntInputs(Table);
    if (hunts.has(grade)) return hunts.get(grade);
    if (huntFingerprint === null) {
        huntFingerprint = computeInputFingerprint(Table) || '';
        if (huntFingerprint) {
            const diskHunts = loadHuntsFromDisk(huntFingerprint);
            if (diskHunts) {
                for (const [g, row] of Object.entries(diskHunts)) {
                    if (isValidHuntRow(g, row)) {
                        hunts.set(g, Object.freeze({ hours: row.hours, income: row.income, shotCost: row.shotCost }));
                    }
                }
                if (hunts.has(grade)) return hunts.get(grade);
            }
        }
    }
    const Shots = invoke('GameServer/Inventory/ShotStock');
    const exp = DataCache.experience, next = GRADES[GRADES.indexOf(grade) + 1];
    const last = next ? levelForGrade(next) - 1 : exp.length - 1;
    let hours = 0, money = 0, shots = 0;
    for (let level = levelForGrade(grade); level <= last; level++) {
        const rows = Table.roles().map(role => [role, Table.best(role, level, true)]).filter(([, row]) => row && row.exp > 0);
        if (!rows.length) continue;
        const spent = (Number(exp[level]) - Number(exp[level - 1])) / median(rows.map(([, row]) => row.exp));
        hours += spent;
        money += spent * median(rows.map(([, row]) => row.adena + row.loot));
        shots += spent * median(rows.map(([role, row]) => row.shots
            * datapack(Shots.planFor({ classId: Table.roleClass(role, level), rank: grade }).selfId)));
    }
    const result = Object.freeze({ hours, income: hours > 0 ? money / hours : 0, shotCost: hours > 0 ? shots / hours : 0 });
    hunts.set(grade, result);
    if (huntFingerprint) saveHuntsToDisk(huntFingerprint);
    return result;
}

function exportSnapshot() {
    const Table = invoke('GameServer/Bot/AI/SpotValueTable');
    syncHuntInputs(Table);
    if (!hunts.size) return null;
    if (huntFingerprint === null) huntFingerprint = computeInputFingerprint(Table) || '';
    if (!huntFingerprint) return null;
    const out = {};
    for (const [g, row] of hunts) out[g] = { hours: row.hours, income: row.income, shotCost: row.shotCost };
    return { fingerprint: huntFingerprint, hunts: out };
}

function importSnapshot(snapshot) {
    if (!snapshot || typeof snapshot !== 'object' || !snapshot.fingerprint || !snapshot.hunts || typeof snapshot.hunts !== 'object') {
        return false;
    }
    const Table = invoke('GameServer/Bot/AI/SpotValueTable');
    syncHuntInputs(Table);
    const fp = computeInputFingerprint(Table);
    if (!fp || fp !== snapshot.fingerprint) return false;
    huntFingerprint = fp;
    hunts.clear();
    for (const [g, row] of Object.entries(snapshot.hunts)) {
        if (!isValidHuntRow(g, row)) continue;
        hunts.set(g, Object.freeze({ hours: row.hours, income: row.income, shotCost: row.shotCost }));
    }
    return hunts.size > 0;
}

// The datapack price of a grade's kit: per class line, build its undominated
// equipment ladder across grades (matching the offline gear-ladder rule), pick
// the grade's top weapon, best full armor (including C4 armor sets) and jewels,
// and take the median across class lines. Cached per DataCache/SpotValueTable/
// ItemAcquisitionCatalog revision; populates all paid grades in a single pass.
const BODY_SLOTS = new Set([10, 11, 15]);
const WEAR_SLOTS = new Set([6, 9, 12]);
const JEWEL_SLOTS = new Set([1, 2, 3, 4, 5]);
const PAID_GRADES = Object.freeze(Object.keys(PAID_BY));
const SET_PART_KEYS = Object.freeze(['chest', 'legs', 'head', 'gloves', 'feet']);
let kitCacheKey = null;
const kits = new Map();

function nonNegativeFinite(value, fallback = 0) {
    if (value === null || value === undefined || value === '') return fallback;
    const parsed = Number(value);
    return Number.isFinite(parsed) && parsed >= 0 ? parsed : fallback;
}

function suitableKitPiece(item, role, classId, Compat, WeaponCompat, usesShield) {
    const kind = item?.template?.kind || '';
    const slot = Number(item?.etc?.slot || 0);
    if (Compat.isWeaponSlot(slot)) {
        return WeaponCompat.isSuitableWeapon(kind, item.template?.name, item.stats?.pAtk, item.stats?.mAtk, role, classId)
            && (slot === 7 || Compat.allowsTwoHandedWeapon(kind, role, classId));
    }
    if (slot === 8) return usesShield && kind === 'Armor.Shield';
    if (BODY_SLOTS.has(slot)) return kind === Compat.armorKindFor(role, classId);
    if (WEAR_SLOTS.has(slot)) return kind === 'Armor.Wear';
    return JEWEL_SLOTS.has(slot) && kind === 'Armor.Jewel';
}

function undominatedPieces(list) {
    return list.filter(a => !list.some(b => b !== a
        && b.score >= a.score
        && b.wearLevel <= a.wearLevel
        && b.price <= a.price
        && (b.score > a.score || b.wearLevel < a.wearLevel || b.price < a.price || b.selfId < a.selfId)));
}

function effectiveArmorDef(pieces, ArmorSets) {
    let baseDef = 0;
    const ids = new Set();
    for (const piece of pieces) {
        ids.add(piece.selfId);
        if (piece.slot !== 8) baseDef += piece.pDef;
    }
    let mul = 1, add = 0;
    for (const effect of ArmorSets.effectsForEquippedIds(ids)) {
        if (Number.isFinite(effect?.stats?.pDefMul)) mul *= effect.stats.pDefMul;
        if (Number.isFinite(effect?.stats?.pDefAdd)) add += effect.stats.pDefAdd;
    }
    return baseDef * mul + add;
}

function bestOfGrade(ladder, rank, slots) {
    let best = null;
    for (const entry of ladder) {
        if (entry.rank !== rank || !slots.includes(entry.slot)) continue;
        if (!best || entry.score > best.score
            || (entry.score === best.score && (entry.price < best.price || (entry.price === best.price && entry.selfId < best.selfId)))) {
            best = entry;
        }
    }
    return best;
}

function computeAllKitPrices() {
    const Table = invoke('GameServer/Bot/AI/SpotValueTable');
    const Sources = invoke('GameServer/Items/ItemAcquisitionCatalog');
    const BotRoles = invoke('GameServer/Bot/AI/BotRoles');
    const BotGear = invoke('GameServer/Bot/AI/BotGear');
    const Compat = invoke('GameServer/Bot/AI/BotEquipmentCompatibility');
    const WeaponCompat = invoke('GameServer/Bot/AI/BotWeaponCompatibility');
    const ArmorSets = invoke('GameServer/Items/C4ArmorSets');
    const roles = Table.roles();
    if (!roles.length || !Array.isArray(DataCache.items)) {
        for (const g of PAID_GRADES) kits.set(g, 0);
        return;
    }
    const allWearable = DataCache.items.filter(item => {
        const kind = item?.template?.kind || '';
        const rank = String(item?.etc?.rank || 'none').toLowerCase();
        const price = Number(item?.template?.price);
        return (kind.startsWith('Weapon.') || kind.startsWith('Armor.'))
            && !kind.endsWith('.Pet')
            && BotGear.isNamedItem(item)
            && Number.isFinite(price) && price > 0
            && GRADES.includes(rank);
    });
    const obtainable = allWearable.filter(item => Sources.hasSource(item.selfId));
    const pool = obtainable.length ? obtainable : allWearable;
    if (!pool.length) {
        for (const g of PAID_GRADES) kits.set(g, 0);
        return;
    }

    const byGradePrices = Object.fromEntries(PAID_GRADES.map(g => [g, []]));
    for (const roleLine of roles) {
        const classId = Table.roleClass(roleLine, 40);
        const role = classId === null ? roleLine : BotRoles.combatRoleFor({ classId });
        const caster = Compat.isCasterRole(role, classId);
        const usesShield = Compat.usesShield(role, classId);
        const groups = new Map();
        const suitableById = new Map();

        for (const item of pool) {
            if (!suitableKitPiece(item, role, classId, Compat, WeaponCompat, usesShield)) continue;
            const slot = Number(item.etc?.slot) || 0;
            const rank = String(item.etc?.rank || 'none').toLowerCase();
            const stats = item.stats || {};
            const price = nonNegativeFinite(item.template?.price);
            const pDef = nonNegativeFinite(stats.pDef);
            const isWeapon = Compat.isWeaponSlot(slot);
            let score;
            if (isWeapon) {
                score = caster
                    ? nonNegativeFinite(stats.mAtk)
                    : nonNegativeFinite(stats.pAtk)
                        * Math.max(1, nonNegativeFinite(stats.atkSpd, 300))
                        * (1 + nonNegativeFinite(stats.crit) / 1000);
            } else if (slot === 8) {
                score = pDef * nonNegativeFinite(stats.shieldRate, 20) / 100;
            } else if (JEWEL_SLOTS.has(slot)) {
                score = nonNegativeFinite(stats.mDef);
            } else {
                score = pDef;
            }
            const entry = {
                selfId: Number(item.selfId),
                slot,
                rank,
                price,
                wearLevel: levelForGrade(rank) || 1,
                score,
                pDef
            };
            suitableById.set(entry.selfId, entry);
            const groupKey = isWeapon ? 'weapon' : slot === 2 ? 1 : slot === 5 ? 4 : slot;
            if (!groups.has(groupKey)) groups.set(groupKey, []);
            groups.get(groupKey).push(entry);
        }

        const ladder = [];
        for (const list of groups.values()) ladder.push(...undominatedPieces(list));

        for (const rank of PAID_GRADES) {
            const weapon = bestOfGrade(ladder, rank, [7, 14]);
            const includeShield = usesShield && weapon?.slot !== 14;
            const chest = bestOfGrade(ladder, rank, [10]);
            const legs = bestOfGrade(ladder, rank, [11]);
            const full = bestOfGrade(ladder, rank, [15]);
            const restSlots = [6, 9, 12, ...(includeShield ? [8] : [])]
                .map(slot => bestOfGrade(ladder, rank, [slot]))
                .filter(Boolean);
            const split = [...[chest, legs].filter(Boolean), ...restSlots];
            const whole = full ? [full, ...restSlots] : null;
            const baseArmor = whole && effectiveArmorDef(whole, ArmorSets) >= effectiveArmorDef(split, ArmorSets)
                ? whole
                : split;
            let bestArmor = baseArmor;
            let bestDef = effectiveArmorDef(baseArmor, ArmorSets);

            for (const set of ArmorSets.ARMOR_SETS) {
                const chestPiece = suitableById.get(Number(set.chest));
                if (!chestPiece || chestPiece.rank !== rank) continue;
                const keys = includeShield ? [...SET_PART_KEYS, 'shield'] : SET_PART_KEYS;
                const setParts = keys.map(part => Number(set[part])).filter(id => id > 0).map(id => suitableById.get(id) || null);
                if (setParts.some(part => !part)) continue;
                const taken = new Set(setParts.flatMap(part => part.slot === 15 ? [10, 11, 15] : [part.slot]));
                const remainder = baseArmor.filter(part => !(part.slot === 15 ? [10, 11, 15] : [part.slot]).some(sl => taken.has(sl)));
                const candidate = [...setParts, ...remainder];
                const def = effectiveArmorDef(candidate, ArmorSets);
                if (def > bestDef) {
                    bestArmor = candidate;
                    bestDef = def;
                }
            }

            const jewels = [
                bestOfGrade(ladder, rank, [3]),
                bestOfGrade(ladder, rank, [1, 2]),
                bestOfGrade(ladder, rank, [4, 5])
            ].filter(Boolean);
            const pieces = [...(weapon ? [weapon] : []), ...bestArmor, ...jewels];
            const total = pieces.reduce((sum, entry) => sum + entry.price * (PAIRED_SLOTS.has(entry.slot) ? 2 : 1), 0);
            if (total > 0) byGradePrices[rank].push(total);
        }
    }

    for (const g of PAID_GRADES) kits.set(g, median(byGradePrices[g]));
}

function kitPrice(grade) {
    const normalized = typeof grade === 'string' ? grade.toLowerCase() : '';
    if (!Object.hasOwn(PAID_BY, normalized)) return 0;
    const Table = invoke('GameServer/Bot/AI/SpotValueTable');
    const Sources = invoke('GameServer/Items/ItemAcquisitionCatalog');
    const sourceRev = typeof Sources.revision === 'function' ? Sources.revision() : 0;
    const key = `${Table.revision()}|${sourceRev}`;
    if (kitCacheKey?.items !== DataCache.items || kitCacheKey?.key !== key) {
        kits.clear();
        kitCacheKey = { items: DataCache.items, key };
    }
    if (!kits.size) computeAllKitPrices();
    return kits.get(normalized) || 0;
}

function grossCrystalValue(item) {
    if (!item) return 0;
    const kind = String(item.template?.kind || '');
    if (!(kind.startsWith('Weapon.') || kind.startsWith('Armor.'))) return 0;
    const crystals = Math.max(0, Number(item.etc?.cristals || 0));
    if (!(crystals > 0)) return 0;
    const crystalId = CRYSTAL_IDS[String(item.etc?.rank || '').trim().toUpperCase()];
    const crystal = crystalId ? ItemTemplateIndex.find(DataCache.items, crystalId) : null;
    if (!crystal) return 0;
    return crystals * NpcSellRules.npcBuyPrice(Number(crystal.template?.price || 0));
}

// A C/B/A/S piece's anchor in Adena: its datapack share of KIT_HOURS x the grade
// below's hours of its income, floored at the datapack price (matching shotAnchor)
// and high enough that a supplier's consignment cost (COST_RATE x anchor) stays
// strictly above both NPC buy-back and gross crystal liquidation; 0 (no anchor) for
// an item of any other grade.
function anchor(selfId) {
    const item = ItemTemplateIndex.find(DataCache.items, Number(selfId));
    const grade = String(item?.etc?.rank || '').toLowerCase();
    if (!Object.hasOwn(PAID_BY, grade)) return 0;
    const { hours, income } = hunt(PAID_BY[grade]), kit = kitPrice(grade);
    if (!(kit > 0)) return 0;
    const dp = Number(item?.template?.price || 0);
    const earned = Math.max(1, Math.round(dp * KIT_HOURS * hours * income / kit));
    const buyback = dp > 0 ? NpcSellRules.npcBuyPrice(dp) : 0;
    const liquidation = Math.max(buyback, grossCrystalValue(item));
    if (!(liquidation > 0)) return earned;
    let minAnchor = Math.ceil((liquidation + 0.5) / COST_RATE);
    while (Math.round(COST_RATE * minAnchor) <= liquidation) minAnchor += 1;
    return Math.max(dp, minAnchor, earned);
}

// A graded shot's anchor in Adena: its datapack share of SHOT_SHARE of its grade's
// hourly income, at least the datapack price (C4's price; above the NPC buy-back, so
// no shot resells at a profit); 0 for a no-grade shot or any other item.
function shotAnchor(selfId) {
    const grade = SHOT_GRADE[Number(selfId)];
    if (!grade) return 0;
    const { income, shotCost } = hunt(grade);
    return Math.max(1, Math.round(datapack(selfId) * Math.max(1, shotCost > 0 ? SHOT_SHARE * income / shotCost : 1)));
}

// Boot, on main and in each cold worker before any bot decides (after the spot catalogue
// is set): every grade's hunt and kit, so no game turn pays their ~1.7 s of spot table reads.
function warmup() {
    for (const grade of new Set(Object.values(SHOT_GRADE))) hunt(grade);
    for (const grade of Object.keys(PAID_BY)) kitPrice(grade);
}

module.exports = { anchor, shotAnchor, kitPrice, warmup, exportSnapshot, importSnapshot, SHOT_SHARE, KIT_HOURS };
