'use strict';
const Table = require('./SpotValueTable');
const Roles = invoke('GameServer/Bot/AI/BotRoles');
const ClassProgression = invoke('GameServer/ClassProgression');
const BotGear = invoke('GameServer/Bot/AI/BotGear');
const Diagnostics = require('../Economy/EconomyDiagnostics');
const Hunt = invoke('GameServer/Bot/AI/BotHuntEfficiency');
const Profile = invoke('GameServer/Bot/Population/ColdCombatProfile');
const ColdRest = invoke('GameServer/Bot/Population/ColdRest');
const Rewards = require('../Economy/SpotRewardExpectation');
const addon = require('../../../NativeAddon').createRequiredLoader([
    'botHuntCycleKitFeatures',
    'botHuntCycleWeighFeatures',
    'BotHuntCycleModel'
])();

const REFERENCE_ID = 990001;
const REFERENCE_ID_SEARCH = 1000;
const SPOTS = 3;
const OPEN_CHECKS = 16;
const REFERENCE_NUMBERS = ['pAtk', 'atkSpd', 'accur', 'critical', 'mAtk', 'castSpd', 'pDef', 'mDef', 'evasion', 'maxHp', 'con', 'men'];
const KIT_FEATURES = ['offence', 'pDefence', 'mDefence', 'hp'];
const KIT_PRIOR = Object.freeze({ fight: Object.freeze([-1, 0, 0, 0]), taken: Object.freeze([-1, -1, -1, 0]) });

function referenceId(classId, line = null) {
    const own = Roles.inferRole(classId), ownPet = Roles.isSummoner(classId);
    const target = ClassProgression.secondProfMap[classId]?.includes(Number(line)) ? Number(line) : null;
    for (let characterId = REFERENCE_ID; characterId < REFERENCE_ID + REFERENCE_ID_SEARCH; characterId++) {
        const future = Roles.kitClassId({ classId, characterId });
        if (future === null) return REFERENCE_ID;
        if (target ? future === target : Roles.inferRole(future) === own && Roles.isSummoner(future) === ownPet) return characterId;
    }
    return REFERENCE_ID;
}

function referenceState(classId, level, { gear = BotGear, profile = Profile, line = null } = {}) {
    const characterId = referenceId(classId, line);
    const inventory = {};
    for (const entry of gear.planFor({ classId, level, characterId }).items) {
        const key = `kit-${entry.selfId}`, prior = inventory[key], amount = (prior?.amount || 0) + 1;
        inventory[key] = { selfId: Number(entry.selfId), amount, equipped: true, equippedCount: amount,
            equippedSlots: [...(prior?.equippedSlots || []), Number(entry.slot)], slot: Number(entry.slot) };
    }
    const state = { characterId, name: 'SpotTable', classId, level, activity: 'hunting', phase: 'cold',
        vitals: {}, stats: { classId }, inventory };
    state.stats.coldCombat = { skillSource: 'database',
        skills: profile.skillSnapshotsFromRecords(profile.skillRecordsFromTree(classId, level)) };
    return state;
}

const references = new Map();
let referenceRevision = -1;
function regenOfKit(state, numbers, profile = undefined) {
    return ColdRest.coldRestRegenPerTick(state, { stats: { con: numbers.con, men: numbers.men }, profile });
}

function reference(role, level) {
    if (Table.revision() !== referenceRevision) { references.clear(); referenceRevision = Table.revision(); }
    const key = `${role}:${level}`;
    let held = references.get(key);
    if (held === undefined) {
        const classId = Table.roleClass(role, level);
        held = null;
        if (classId !== null) {
            const state = referenceState(classId, level, { line: Table.lineClass(role) });
            const profile = Profile.profileFor(state, 0, { store: false });
            const numbers = {};
            for (const f of REFERENCE_NUMBERS) numbers[f] = profile[f];
            held = { numbers, regen: regenOfKit(state, numbers, profile) };
        }
        references.set(key, held);
    }
    return held;
}

const bowMs = (n) => (n.equipment?.weaponKind === 'Weapon.Bow'
    ? Profile.normalAttackMs(n.atkSpd ? n : { ...n, atkSpd: 300 }) : 0);

const packKit = (n) => ({
    pAtk: Number(n.pAtk), atkSpd: Number(n.atkSpd), accur: Number(n.accur), critical: Number(n.critical),
    mAtk: Number(n.mAtk), castSpd: Number(n.castSpd), pDef: Number(n.pDef), mDef: Number(n.mDef),
    evasion: Number(n.evasion), maxHp: Number(n.maxHp), bowAtkMs: bowMs(n)
});

const kitFeatures = (numbers, refNumbers, row, magic) => addon.botHuntCycleKitFeatures(
    packKit(numbers), packKit(refNumbers), Number(row.mobAccur), Number(row.mobEvasion), Boolean(magic)
);

const weighFeatures = (features, spellShare) => addon.botHuntCycleWeighFeatures(
    Float64Array.from(features, Number), Number(spellShare)
);

const readers = new WeakMap();
function reader(state, ctx = {}) {
    const held = readers.get(state);
    if (held && held.hunt === ctx.hunt && held.hourAdena === ctx.hourAdena && held.deathHours === ctx.deathHours
        && held.mask === ctx.gearThreatMask && held.level === state.level) return held.reader;
    const built = build(state, ctx);
    readers.set(state, { hunt: ctx.hunt, hourAdena: ctx.hourAdena, deathHours: ctx.deathHours,
        mask: ctx.gearThreatMask, level: state.level, reader: built });
    return built;
}

function build(state, ctx) {
    const role = Table.roleFor(state), level = Number(state.level) || 1;
    const ref = reference(role, level);
    const ShotStock = invoke('GameServer/Inventory/ShotStock');
    const shots = ShotStock.shotRows(ShotStock.planForState(state), ctx.hunt?.useShots);
    const costs = Hunt.consumablePrices(state);
    const rewardOptions = { spoilSkillLevel: Rewards.spoilSkillLevel(state) };
    const ranked = Table.rankedIncome(role, level, costs, -7, shots, rewardOptions);
    const ids = new Set(ranked.slice(0, SPOTS).map((row) => row.spotId));
    if (ctx.hunt?.spotId) ids.add(ctx.hunt.spotId);
    const rows = [];
    let open = false;
    const add = (spotId) => {
        const row = ref && Table.cycle(spotId, role, level, shots, rewardOptions);
        if (!row) return;
        rows.push(row);
        open ||= row.kph < row.cap;
    };
    for (const spotId of ids) add(spotId);
    const weighed = rows.length;
    for (let at = SPOTS; !open && at < Math.min(ranked.length, OPEN_CHECKS); at++) {
        if (!ids.has(ranked[at].spotId)) add(ranked[at].spotId);
        if (!open) rows.length = weighed;
    }
    if (Diagnostics.active()) Diagnostics.count('hunt_cycle', 'reader', !rows.length ? 'none' : rows.length > weighed ? 'open' : 'top');
    if (!rows.length) {
        return {
            income: () => 0, spotIds: [],
            hourAt: () => { throw new TypeError('No cycle rows'); },
            gain: () => 0, potionGain: () => 0, kept: () => 1
        };
    }
    const hourAdena = Math.max(1, Number(ctx.hourAdena) || Hunt.huntHour(ctx.hunt, state));
    const deathAdena = Math.max(0, Number(ctx.deathHours) || 0) * hourAdena;
    const mayCast = ctx.gearThreatMask !== 1;
    const surface = Table.kitSurface(role, level);
    const model = new addon.BotHuntCycleModel(
        rows.map((r) => ({
            spotId: String(r.spotId ?? ''), fight: Number(r.fight), rest: Number(r.rest), taken: Number(r.taken),
            spellTaken: Number(r.spellTaken), hpLost: Number(r.hpLost), mpLost: Number(r.mpLost),
            potions: Number(r.potions), deaths: Number(r.deaths), kph: Number(r.kph), cap: Number(r.cap),
            pull: Number(r.pull), money: Number(r.money), shots: Number(r.shots),
            mobAccur: Number(r.mobAccur), mobEvasion: Number(r.mobEvasion)
        })),
        packKit(ref.numbers), Number(ref.regen.hp), Number(ref.regen.mp),
        surface ? { fight: surface.fight ?? undefined, taken: surface.taken ?? undefined } : undefined,
        Roles.usesCasterWeaponCombat(state), ColdRest.requiresManaRecovery(state), mayCast,
        hourAdena, deathAdena, Number(costs.shots), Number(costs.potions)
    );
    const regens = new Map();
    const regenOf = (numbers) => {
        const key = numbers.con * 1024 + numbers.men;
        let regen = regens.get(key);
        if (!regen) regens.set(key, regen = regenOfKit(state, numbers));
        return regen;
    };
    const inc = (n, r, spells, potionHeal, potionCost) => model.income(
        Number(n.pAtk), Number(n.atkSpd), Number(n.accur), Number(n.critical),
        Number(n.mAtk), Number(n.castSpd), Number(n.pDef), Number(n.mDef),
        Number(n.evasion), Number(n.maxHp), bowMs(n), r.hp, r.mp,
        Boolean(spells), Number(potionHeal), Boolean(potionCost)
    );
    let heldNumbers = null, held = null;
    const current = (numbers) => {
        if (numbers !== heldNumbers) {
            heldNumbers = numbers;
            const r = regenOf(numbers);
            held = [inc(numbers, r, false, 0, true), mayCast ? inc(numbers, r, true, 0, true) : 0];
        }
        return held;
    };
    return {
        income: (numbers, spells = false, potionHeal = 0, potionCost = true) =>
            inc(numbers, regenOf(numbers), spells, potionHeal, potionCost),
        spotIds: rows.map((row) => row.spotId),
        hourAt: (numbers, index) => {
            const r = regenOf(numbers);
            const o = model.hourAt(
                Number(numbers.pAtk), Number(numbers.atkSpd), Number(numbers.accur), Number(numbers.critical),
                Number(numbers.mAtk), Number(numbers.castSpd), Number(numbers.pDef), Number(numbers.mDef),
                Number(numbers.evasion), Number(numbers.maxHp), bowMs(numbers), r.hp, r.mp,
                index >>> 0, false, 0, true
            );
            return { fight: o.fight, rest: o.rest, share: o.share, takenShare: o.takenShare, deaths: o.deaths, own: o.own, kills: o.kills, income: o.income };
        },
        gain: (before, after) => {
            const [hits, spells] = current(before), r = regenOf(after);
            return model.gainFromBaseline(
                hits, spells,
                Number(after.pAtk), Number(after.atkSpd), Number(after.accur), Number(after.critical),
                Number(after.mAtk), Number(after.castSpd), Number(after.pDef), Number(after.mDef),
                Number(after.evasion), Number(after.maxHp), bowMs(after), r.hp, r.mp
            );
        },
        potionGain: (numbers, heal) => {
            if (!(heal > 0)) return 0;
            const r = regenOf(numbers);
            return model.potionGain(
                Number(numbers.pAtk), Number(numbers.atkSpd), Number(numbers.accur), Number(numbers.critical),
                Number(numbers.mAtk), Number(numbers.castSpd), Number(numbers.pDef), Number(numbers.mDef),
                Number(numbers.evasion), Number(numbers.maxHp), bowMs(numbers), r.hp, r.mp, Number(heal)
            );
        },
        kept: (before, after) => {
            const was = current(before)[0];
            if (!(was > 0)) return 1;
            const r = regenOf(after);
            return model.keptFromBaseline(
                was,
                Number(after.pAtk), Number(after.atkSpd), Number(after.accur), Number(after.critical),
                Number(after.mAtk), Number(after.castSpd), Number(after.pDef), Number(after.mDef),
                Number(after.evasion), Number(after.maxHp), bowMs(after), r.hp, r.mp
            );
        }
    };
}

module.exports = { reader, referenceState, referenceId, kitFeatures, weighFeatures, KIT_FEATURES, KIT_PRIOR };
