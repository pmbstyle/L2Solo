const DataCache = invoke('GameServer/DataCache');
const BotRoles = invoke('GameServer/Bot/AI/BotRoles');
const GearSkillHints = invoke('GameServer/Bot/AI/GearSkillHints');
const BotEquipmentCompatibility = invoke('GameServer/Bot/AI/BotEquipmentCompatibility');
const BotWeaponCompatibility = invoke('GameServer/Bot/AI/BotWeaponCompatibility');
const ArmorPolicy = invoke('GameServer/Bot/AI/BotArmorPolicy');

const ARMOR_SLOTS = {
    earringRight: 1,
    earringLeft: 2,
    necklace: 3,
    ringRight: 4,
    ringLeft: 5,
    head: 6,
    weapon: 7,
    shield: 8,
    hands: 9,
    chest: 10,
    pants: 11,
    feet: 12,
    dual: 14,
    fullArmor: 15
};

const GRADE_BANDS = [
    { rank: 'none', min: 1, max: 19 },
    { rank: 'd', min: 20, max: 39 },
    { rank: 'c', min: 40, max: 51 },
    { rank: 'b', min: 52, max: 60 },
    { rank: 'a', min: 61, max: 75 },
    { rank: 's', min: 76, max: 99 }
];

const { GRADES: RANK_ORDER } = invoke('GameServer/Bot/AI/GearGradeRule');
const NO_GRADE_PRICE_CAPS = [
    { maxLevel: 5, price: 1000 },
    { maxLevel: 10, price: 12500 },
    { maxLevel: 15, price: 33600 },
    { maxLevel: 19, price: 66600 }
];

function gradeForLevel(level) {
    const value = Number(level || 1);
    return GRADE_BANDS.find((band) => value >= band.min && value <= band.max) || GRADE_BANDS[0];
}

function progression(level, band) {
    const value = Number(level || 1);
    const span = Math.max(1, band.max - band.min);
    const inBand = Math.max(0, Math.min(1, (value - band.min) / span));
    return Math.max(0.20, Math.min(0.78, 0.30 + inBand * 0.42));
}

function flattenItem(item) {
    const stats = item.stats || {};
    const etc = item.etc || {};
    const template = item.template || {};

    return {
        selfId: item.selfId,
        name: template.name,
        kind: template.kind || '',
        price: Number(template.price || 0),
        slot: etc.slot,
        rank: etc.rank || 'none',
        pAtk: stats.pAtk || 0,
        mAtk: stats.mAtk || 0,
        pDef: stats.pDef || 0,
        mDef: stats.mDef || 0,
        maxMp: stats.maxMp || 0
    };
}

// A datapack row with a real name: legacy placeholders are named '0' or '_'
// (Flail 163, Heavy Flail 170: no C4 source, l2hub.info/c4 lists none), and no
// bot plans, wishes for or wears them.
function isNamedItem(item = {}) {
    const name = String(item.template?.name ?? item.name ?? '').trim();
    return name.length > 0 && name !== '0' && !/^_+$/.test(name);
}

// The item catalog is static after load, but gear planning asks for it once
// per slot choice; rebuilding it each time dominated bot need evaluation.
let catalogSource = null;
let catalogSize = -1;
let gearCatalog = [];
let catalogById = new Map();
let catalogByRank = new Map();
let catalogAllByRank = new Map();

function allItems() {
    const items = DataCache.items || [];
    if (catalogSource !== items || catalogSize !== items.length) {
        catalogSource = items;
        catalogSize = items.length;
        gearCatalog = Object.freeze(items
            .filter((item) => {
                const kind = item?.template?.kind || '';
                return (kind.startsWith('Weapon.') || kind.startsWith('Armor.')) && isNamedItem(item);
            })
            .map((item) => Object.freeze(flattenItem(item))));
        const byId = new Map();
        const byRank = new Map();
        const allByRank = new Map();
        for (let i = 0; i < gearCatalog.length; i++) {
            const item = gearCatalog[i];
            byId.set(item.selfId, item);
            let allBucket = allByRank.get(item.rank);
            if (!allBucket) {
                allBucket = [];
                allByRank.set(item.rank, allBucket);
            }
            allBucket.push(item);
            if (RANK_ORDER.indexOf(item.rank) >= 0 && notQuestOddity(item)) {
                let bucket = byRank.get(item.rank);
                if (!bucket) {
                    bucket = [];
                    byRank.set(item.rank, bucket);
                }
                bucket.push(item);
            }
        }
        for (const bucket of byRank.values()) {
            bucket.sort((a, b) => a.price - b.price || a.selfId - b.selfId);
            Object.freeze(bucket);
        }
        for (const bucket of allByRank.values()) Object.freeze(bucket);
        catalogById = byId;
        catalogByRank = byRank;
        catalogAllByRank = allByRank;
    }
    return gearCatalog;
}

// Fresh projections deliberately re-read rows: these callers historically
// observed same-array and nested item edits without a catalogue revision.
function currentRankRows(items, rank) {
    return (items || []).filter(item => String(item.etc?.rank || 'none').toLowerCase() === rank);
}
function currentSlotRows(items, wanted, paired = false) {
    return (items || []).filter(item => {
        const slot = Number(item.etc?.slot || 0);
        if (wanted === 'weapon' || BotEquipmentCompatibility.isWeaponSlot(Number(wanted)))
            return BotEquipmentCompatibility.isWeaponSlot(slot);
        if (paired && [1, 2].includes(Number(wanted))) return [1, 2].includes(slot);
        if (paired && [4, 5].includes(Number(wanted))) return [4, 5].includes(slot);
        return slot === wanted;
    });
}
function currentWearableRows(items) {
    return (items || []).filter(item => Number(item.etc?.slot) > 0);
}
let npcItemIds = null;
function currentNpcRows(items, shops) {
    if (!npcItemIds?.size) {
        const ids = new Set((shops.allEntries?.() || []).map(row => Number(row.selfId)).filter(Boolean));
        if (!ids.size) return [];
        npcItemIds = ids;
    }
    return (items || []).filter(item => npcItemIds.has(Number(item.selfId)));
}

// This is the wish provider's original identity+source-revision observation.
// Its sorted/scored columns are shared class/role game data, never actor state.
let wishSource = null, wishRevision = -1;
const wishKits = new Map();
function wishKitsFor(items, revision, classId, role, Planner, Sources) {
    if (wishSource !== items || wishRevision !== revision) {
        wishSource = items; wishRevision = revision; wishKits.clear();
    }
    const key = `${classId}:${role}`;
    if (!wishKits.has(key)) {
        const slots = new Map(), empty = { classId, stats: { classId }, inventory: {} };
        for (const item of items || []) {
            if (!Sources.hasSource(item.selfId) || !Planner.suitable(item, empty, role, String(item.etc?.rank || 'none'))) continue;
            const slot = Number(item.etc?.slot);
            if (!slots.has(slot)) slots.set(slot, []);
            slots.get(slot).push(item);
        }
        for (const [slot, list] of slots) {
            const scored = list.map(item => ({ item, score: Planner.itemScore(item, role, classId) }));
            scored.sort((a, b) => b.score - a.score
                || Number(a.item.template.price) - Number(b.item.template.price)
                || Number(a.item.selfId) - Number(b.item.selfId));
            const items = scored.map(row => row.item), scores = Float64Array.from(scored, row => row.score);
            const ranks = Int8Array.from(scored, row => RANK_ORDER.indexOf(String(row.item.etc?.rank || 'none')));
            // Derived ordering/scores/ranks belong to this owner. Borrow raw
            // item rows, without publishing its mutable arrays or typed columns.
            slots.set(slot, Object.freeze({ length: items.length,
                itemAt: at => items[at], scoreAt: at => scores[at], rankAt: at => ranks[at] }));
        }
        wishKits.set(key, Object.freeze({ get: slot => slots.get(slot),
            [Symbol.iterator]: () => slots[Symbol.iterator]() }));
    }
    return wishKits.get(key);
}

function notQuestOddity(item) {
    return item.price > 0 && item.pAtk < 1000 && item.mAtk < 1000;
}

function priceCapFor(rank, level) {
    if (rank !== 'none') return Infinity;

    const value = Number(level || 1);
    const band = NO_GRADE_PRICE_CAPS.find((entry) => value <= entry.maxLevel);
    return band ? band.price : NO_GRADE_PRICE_CAPS[NO_GRADE_PRICE_CAPS.length - 1].price;
}

function candidatesFor(rank, predicate) {
    allItems();
    const bucket = catalogByRank.get(rank);
    if (!bucket) return [];
    return bucket.filter(predicate);
}

function choose(rank, level, predicate, score) {
    const candidates = candidatesFor(rank, predicate);
    if (candidates.length === 0) return null;

    const band = gradeForLevel(level);
    const pct = rank === band.rank ? progression(level, band) : 0.55;
    const levelPriceCap = priceCapFor(rank, level);
    const priced = candidates.filter((item) => item.price > 0);
    const sorted = priced.length > 0 ? priced : candidates;
    const capIndex = Math.max(0, Math.min(sorted.length - 1, Math.floor((sorted.length - 1) * pct)));
    const progressivePriceCap = sorted[capIndex].price;
    const priceCap = Number.isFinite(levelPriceCap)
        ? Math.min(progressivePriceCap || levelPriceCap, levelPriceCap)
        : progressivePriceCap;
    const affordable = candidates.filter((item) => !priceCap || item.price <= priceCap);
    if (affordable.length === 0 && Number.isFinite(levelPriceCap)) return null;

    const pool = affordable.length > 0 ? affordable : candidates;

    return pool.reduce((best, item) => {
        if (!best) return item;
        const itemScore = score(item);
        const bestScore = score(best);
        if (itemScore !== bestScore) return itemScore > bestScore ? item : best;
        if (item.price !== best.price) return item.price < best.price ? item : best;
        return item.selfId < best.selfId ? item : best;
    }, null);
}

function chooseWeapon(rank, level, role, classId) {
    const allowedKinds = BotEquipmentCompatibility.weaponKindsFor(role, classId);
    const preferredKinds = BotEquipmentCompatibility.preferredWeaponKindsFor(role, classId);
    const chooseKinds = (kinds, candidateRank = rank) => choose(
        candidateRank,
        level,
        (item) => kinds.includes(item.kind)
            && BotWeaponCompatibility.isSuitableWeapon(item.kind, item.name, item.pAtk, item.mAtk, role, classId)
            && (
                item.slot === ARMOR_SLOTS.weapon
                || item.slot === ARMOR_SLOTS.dual
                    && BotEquipmentCompatibility.allowsTwoHandedWeapon(item.kind, role, classId)
            ),
        (item) => BotWeaponCompatibility.scoreWeapon(item.pAtk, item.mAtk, role, classId)
    );

    const exact = chooseKinds(preferredKinds) || chooseKinds(allowedKinds);
    if (exact || !allowedKinds.includes('Weapon.Dual')) return exact;

    // Dual-only classes must keep a compatible lower-grade dual when the
    // current grade has no catalog entry instead of generating an empty
    // weapon slot during a temporary progression gap.
    for (let index = RANK_ORDER.indexOf(rank) - 1; index >= 0; index--) {
        const fallback = chooseKinds(preferredKinds, RANK_ORDER[index]) || chooseKinds(allowedKinds, RANK_ORDER[index]);
        if (fallback) return fallback;
    }
    return null;
}

function chooseArmorPiece(rank, level, style, slot) {
    const kind = style === 'robe'
        ? 'Armor.Fabric'
        : style === 'light'
            ? 'Armor.Leather'
            : 'Armor.Chain';

    return choose(
        rank,
        level,
        (item) => item.kind === kind && item.slot === slot,
        (item) => item.pDef + item.maxMp
    );
}

function chooseWear(rank, level, slot) {
    return choose(
        rank,
        level,
        (item) => item.kind === 'Armor.Wear' && item.slot === slot,
        (item) => item.pDef
    );
}

function chooseJewel(rank, level, slot) {
    return choose(
        rank,
        level,
        (item) => item.kind === 'Armor.Jewel' && item.slot === slot,
        (item) => item.mDef
    );
}

function chooseShield(rank, level) {
    return choose(
        rank,
        level,
        (item) => item.kind === 'Armor.Shield' && item.slot === ARMOR_SLOTS.shield,
        (item) => item.pDef
    );
}

function noGradeArmorStyles(style, rank) {
    if (rank !== 'none') return [style];
    if (style === 'heavy') return ['heavy', 'light'];
    if (style === 'light') return ['light', 'heavy'];
    return [style];
}

function itemEntry(item, slot) {
    if (!item) return null;
    return {
        selfId: item.selfId,
        name: item.name,
        amount: 1,
        equipped: true,
        slot: slot || item.slot
    };
}

function buildArmor(rank, level, style) {
    const pieces = [];
    let fullFallback = null;

    noGradeArmorStyles(style, rank).some((candidateStyle) => {
        const chest = chooseArmorPiece(rank, level, candidateStyle, ARMOR_SLOTS.chest);
        const pants = chooseArmorPiece(rank, level, candidateStyle, ARMOR_SLOTS.pants);
        const full = chooseArmorPiece(rank, level, candidateStyle, ARMOR_SLOTS.fullArmor);

        if (candidateStyle === 'robe' && full) fullFallback = fullFallback || full;

        if (chest && pants) {
            pieces.push(itemEntry(chest, ARMOR_SLOTS.chest));
            pieces.push(itemEntry(pants, ARMOR_SLOTS.pants));
            return true;
        }

        if (candidateStyle !== 'robe' && full) {
            pieces.push(itemEntry(full, ARMOR_SLOTS.fullArmor));
            return true;
        }

        return false;
    });

    if (pieces.length === 0 && fullFallback) {
        pieces.push(itemEntry(fullFallback, ARMOR_SLOTS.fullArmor));
    }

    pieces.push(itemEntry(chooseWear(rank, level, ARMOR_SLOTS.head), ARMOR_SLOTS.head));
    pieces.push(itemEntry(chooseWear(rank, level, ARMOR_SLOTS.hands), ARMOR_SLOTS.hands));
    pieces.push(itemEntry(chooseWear(rank, level, ARMOR_SLOTS.feet), ARMOR_SLOTS.feet));

    return pieces.filter(Boolean);
}

function buildJewels(rank, level) {
    const earring = chooseJewel(rank, level, ARMOR_SLOTS.earringRight);
    const necklace = chooseJewel(rank, level, ARMOR_SLOTS.necklace);
    const ring = chooseJewel(rank, level, ARMOR_SLOTS.ringRight);

    return [
        itemEntry(earring, ARMOR_SLOTS.earringRight),
        itemEntry(earring, ARMOR_SLOTS.earringLeft),
        itemEntry(necklace, ARMOR_SLOTS.necklace),
        itemEntry(ring, ARMOR_SLOTS.ringRight),
        itemEntry(ring, ARMOR_SLOTS.ringLeft)
    ].filter(Boolean);
}

// A plan depends only on class, level and the static catalog, but goal review
// asks for it for every bot on every pass; each build scans the catalog about
// a dozen times. Callers get their own copy so the cached plan stays intact;
// options.shared: the cached plan itself, frozen, for a caller that only reads
// it (PersonalGearProgression.assess).
let planCatalog = null;
const plans = new Map();

function planFor(character, options = {}) {
    const level = Number(character.fetchLevel?.() || character.level || character.stats?.level || 1);
    const classId = Number(BotRoles.classIdOf(character) ?? 0);
    const catalog = allItems();
    if (planCatalog !== catalog) {
        planCatalog = catalog;
        plans.clear();
    }
    // A split-kit first class gears for its future second class's role.
    const role = BotRoles.inferRole(BotRoles.kitClassId(character) ?? classId);
    const key = `${classId}:${role}:${level}`;
    if (!plans.has(key)) {
        plans.set(key, deepFreeze(buildPlan(classId, level, role)));
    }
    const plan = plans.get(key);
    if (options.shared === true) return plan;
    return {
        ...plan,
        hint: structuredClone(plan.hint),
        items: plan.items.map((item) => ({ ...item }))
    };
}

function deepFreeze(value) {
    if (value === null || typeof value !== 'object' || Object.isFrozen(value)) return value;
    Object.freeze(value);
    for (const key of Object.keys(value)) deepFreeze(value[key]);
    return value;
}

function buildPlan(classId, level, role) {
    const band = gradeForLevel(level);
    const rank = band.rank;
    const style = BotEquipmentCompatibility.armorStyleFor(role, classId);
    const weapon = chooseWeapon(rank, level, role, classId);
    const plan = [];

    if (weapon) {
        plan.push(itemEntry(weapon, weapon.slot));
        if (weapon.slot === ARMOR_SLOTS.weapon && BotEquipmentCompatibility.usesShield(role, classId)) {
            plan.push(itemEntry(chooseShield(rank, level), ARMOR_SLOTS.shield));
        }
    }

    const armor = buildArmor(rank, level, style);
    allItems();
    const baseline = armor.map(item => catalogById.get(item.selfId)).filter(Boolean);
    const kind = BotEquipmentCompatibility.armorKindFor(role, classId);
    const rankItems = catalogAllByRank.get(rank) || [];
    const available = rankItems.filter(item => item.price > 0
        && (item.kind === kind || item.kind === 'Armor.Wear') && item.price <= priceCapFor(rank,level));
    plan.push(...ArmorPolicy.optimize(baseline,available,{ role, classId,
        budget: baseline.reduce((sum,item) => sum + item.price,0) }).map(item => itemEntry(item,item.slot)));
    plan.push(...buildJewels(rank, level));

    return {
        rank,
        role,
        style,
        hint: GearSkillHints.forCharacter({ classId, level }, { role }),
        items: plan.filter(Boolean)
    };
}

const BotGear = {
    planFor, currentRankRows, currentSlotRows, currentWearableRows, currentNpcRows, wishKitsFor, isNamedItem
};

module.exports = BotGear;
