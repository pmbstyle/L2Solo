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
const loadAddon = NativeAddon.createRequiredLoader([
    'botEcoPriceAnchorAggregateHuntBand',
    'botEcoPriceAnchorComputeAllKitPrices',
    'botEcoPriceAnchorGrossCrystalValue',
    'botEcoPriceAnchorComputeAnchor',
    'botEcoPriceAnchorComputeShotAnchor'
]);
const ItemTemplateIndex = require('../../Item/ItemTemplateIndex');
const DataCache = invoke('GameServer/DataCache');
const { CRYSTAL_IDS } = invoke('GameServer/Items/C4EnchantRules');
const { GRADES, levelForGrade } = require('../AI/GearGradeRule');
const { SHOT_GRADE } = require('./ProductionPolicy');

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

function datapack(selfId) {
    return Number(ItemTemplateIndex.find(DataCache.items, Number(selfId))?.template?.price || 0);
}
function optNum(value) {
    return value === null || value === undefined || value === '' ? undefined : Number(value);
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
    const exp = DataCache.experience;
    const expNums = Array.isArray(exp) ? exp.map(Number) : [];
    const next = GRADES[GRADES.indexOf(grade) + 1];
    const last = next ? levelForGrade(next) - 1 : expNums.length - 1;
    const roles = Table.roles();
    const levelSamples = [];
    for (let level = levelForGrade(grade); level <= last; level++) {
        const samples = [];
        for (let i = 0; i < roles.length; i++) {
            const role = roles[i];
            const row = Table.best(role, level, true);
            if (!row || !(row.exp > 0)) continue;
            const shotId = Shots.planFor({ classId: Table.roleClass(role, level), rank: grade }).selfId;
            samples.push({
                exp: Number(row.exp),
                adena: Number(row.adena),
                loot: Number(row.loot),
                shots: Number(row.shots),
                shotDatapackPrice: datapack(shotId)
            });
        }
        if (samples.length) levelSamples.push({ level, samples });
    }
    const raw = loadAddon().botEcoPriceAnchorAggregateHuntBand(grade, expNums, levelSamples);
    const result = Object.freeze({ hours: raw.hours, income: raw.income, shotCost: raw.shotCost });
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
const PAID_GRADES = Object.freeze(Object.keys(PAID_BY));
let kitCacheKey = null;
const kits = new Map();

function computeAllKitPrices() {
    const Table = invoke('GameServer/Bot/AI/SpotValueTable');
    const Sources = invoke('GameServer/Items/ItemAcquisitionCatalog');
    const BotRoles = invoke('GameServer/Bot/AI/BotRoles');
    const Compat = invoke('GameServer/Bot/AI/BotEquipmentCompatibility');
    const ArmorSets = invoke('GameServer/Items/C4ArmorSets');
    const roles = Table.roles();
    if (!roles.length || !Array.isArray(DataCache.items)) {
        for (const g of PAID_GRADES) kits.set(g, 0);
        return;
    }

    const items = [];
    for (let i = 0; i < DataCache.items.length; i++) {
        const item = DataCache.items[i];
        const kind = item?.template?.kind || '';
        if (!(kind.startsWith('Weapon.') || kind.startsWith('Armor.'))) continue;
        const rawSlot = Number(item.etc?.slot) || 0;
        const stats = item.stats || {};
        items.push({
            selfId: Number(item.selfId),
            name: String(item.template?.name ?? item.name ?? ''),
            kind,
            slot: Number.isInteger(rawSlot) && rawSlot >= 0 && rawSlot <= 0xffffffff ? rawSlot : 0,
            rank: String(item.etc?.rank || 'none'),
            price: Number(item.template?.price),
            pAtk: optNum(stats.pAtk),
            mAtk: optNum(stats.mAtk),
            pDef: optNum(stats.pDef),
            mDef: optNum(stats.mDef),
            atkSpd: optNum(stats.atkSpd),
            crit: optNum(stats.crit),
            shieldRate: optNum(stats.shieldRate),
            hasSource: Boolean(Sources.hasSource(item.selfId))
        });
    }

    const armorSets = ArmorSets.ARMOR_SETS.map((set) => {
        const setStats = set.skillId ? ArmorSets.resolveSkill(set.skillId)?.stats : null;
        const shieldStats = set.shield && set.shieldSkillId ? ArmorSets.resolveSkill(set.shieldSkillId)?.stats : null;
        return {
            chest: Number(set.chest) || 0,
            legs: Number(set.legs) || 0,
            head: Number(set.head) || 0,
            gloves: Number(set.gloves) || 0,
            feet: Number(set.feet) || 0,
            shield: Number(set.shield) || 0,
            pDefMul: Number.isFinite(setStats?.pDefMul) ? setStats.pDefMul : undefined,
            pDefAdd: Number.isFinite(setStats?.pDefAdd) ? setStats.pDefAdd : undefined,
            shieldPDefMul: Number.isFinite(shieldStats?.pDefMul) ? shieldStats.pDefMul : undefined,
            shieldPDefAdd: Number.isFinite(shieldStats?.pDefAdd) ? shieldStats.pDefAdd : undefined
        };
    });

    const classLines = roles.map((roleLine) => {
        const classId = Table.roleClass(roleLine, 40);
        const role = classId === null ? roleLine : BotRoles.combatRoleFor({ classId });
        const profile = Compat.profileFor(role, classId);
        return {
            isCaster: Compat.isCasterRole(role, classId),
            usesShield: Boolean(profile.shield),
            armorKind: Compat.armorKindFor(role, classId),
            weaponKinds: profile.weaponKinds,
            twoHandedWeaponKinds: profile.twoHandedWeaponKinds,
            starterWeaponKinds: profile.weaponKinds.filter((kind) => Compat.isStarterWeaponKind(kind, classId))
        };
    });

    const result = loadAddon().botEcoPriceAnchorComputeAllKitPrices(items, armorSets, classLines);
    for (const g of PAID_GRADES) kits.set(g, result[g] || 0);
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
    const rank = String(item.etc?.rank || '');
    const crystalId = CRYSTAL_IDS[rank.trim().toUpperCase()];
    const crystal = crystalId ? ItemTemplateIndex.find(DataCache.items, crystalId) : null;
    const crystalPrice = crystal ? optNum(crystal.template?.price) : undefined;
    return loadAddon().botEcoPriceAnchorGrossCrystalValue(kind, rank, optNum(item.etc?.cristals), crystalPrice);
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
    const paidByHunt = hunt(PAID_BY[grade]);
    const kit = kitPrice(grade);
    if (!(kit > 0)) return 0;
    return loadAddon().botEcoPriceAnchorComputeAnchor(
        optNum(item?.template?.price),
        grade,
        paidByHunt,
        kit,
        grossCrystalValue(item)
    );
}

// A graded shot's anchor in Adena: its datapack share of SHOT_SHARE of its grade's
// hourly income, at least the datapack price (C4's price; above the NPC buy-back, so
// no shot resells at a profit); 0 for a no-grade shot or any other item.
function shotAnchor(selfId) {
    const id = Number(selfId);
    const grade = SHOT_GRADE[id];
    if (!grade) return 0;
    return loadAddon().botEcoPriceAnchorComputeShotAnchor(id, datapack(id), hunt(grade));
}

// Boot, on main and in each cold worker before any bot decides (after the spot catalogue
// is set): every grade's hunt and kit, so no game turn pays their ~1.7 s of spot table reads.
function warmup() {
    for (const grade of new Set(Object.values(SHOT_GRADE))) hunt(grade);
    for (const grade of Object.keys(PAID_BY)) kitPrice(grade);
}

module.exports = { anchor, shotAnchor, kitPrice, warmup, exportSnapshot, importSnapshot, SHOT_SHARE, KIT_HOURS };
