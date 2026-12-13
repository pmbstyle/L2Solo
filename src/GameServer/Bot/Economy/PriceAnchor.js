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
const ItemTemplateIndex = require('../../Item/ItemTemplateIndex');
const DataCache = invoke('GameServer/DataCache');
const NpcSellRules = invoke('GameServer/Items/NpcSellRules');
const { CRYSTAL_IDS } = invoke('GameServer/Items/C4EnchantRules');
const { GRADES, levelForGrade } = require('../AI/GearGradeRule');
const { SHOT_GRADE } = require('./ProductionPolicy');
const { COST_RATE } = require('./SupplierRoles');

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

// { hours, income, shotCost } of a grade's band, cached on the spot table's revision
// (its file, spot catalogue, rewards and rates) and the datapack.
let huntInputs = null;
const hunts = new Map();
function hunt(grade) {
    const Table = invoke('GameServer/Bot/AI/SpotValueTable');
    const revision = Table.revision();
    if (huntInputs?.revision !== revision || huntInputs.items !== DataCache.items || huntInputs.experience !== DataCache.experience) {
        hunts.clear();
        huntInputs = { revision, items: DataCache.items, experience: DataCache.experience };
    }
    if (hunts.has(grade)) return hunts.get(grade);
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
    return result;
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

module.exports = { anchor, shotAnchor, kitPrice, warmup, SHOT_SHARE, KIT_HOURS };
