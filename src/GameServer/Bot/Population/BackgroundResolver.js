const { coldRestRegenPerTick, requiresManaRecovery, estimateRestMs } = require('./ColdRest');
const PveEncounter = require('./ColdPveEncounter');
const Expedition = require('../../Clan/ClanRaidExpedition');
const ColdSoulCrystal = require('./ColdSoulCrystal');
const Packet = require('../Economy/StatsPacket');
const ProgressionRates = invoke('GameServer/ProgressionRates');
const DataCache = invoke('GameServer/DataCache');
const Formulas = invoke('GameServer/Formulas');
const C4SkillRules = invoke('GameServer/Skills/C4SkillRules');
const ColdCombatProfile = invoke('GameServer/Bot/Population/ColdCombatProfile');
const ColdSummonProfile = invoke('GameServer/Bot/Population/ColdSummonProfile');
const ColdKillRewards = invoke('GameServer/Bot/Population/ColdKillRewards');
const PartyHuntMana = require('./PartyHuntMana');
const ColdClassPolicy = invoke('GameServer/Bot/Population/ColdClassPolicy');
const SoloSelfHeal = invoke('GameServer/Bot/AI/SoloSelfHeal');
const PetHealRule = invoke('GameServer/Bot/AI/PetHealRule');
const PetTankRule = invoke('GameServer/Bot/AI/PetTankRule');
const DangerRule = invoke('GameServer/Bot/AI/DangerRule');
const PartyHealPolicy = invoke('GameServer/Bot/AI/PartyHealPolicy');
const BotSkillIntent = invoke('GameServer/Bot/AI/BotSkillIntent');
const BotCombatUtility = invoke('GameServer/Bot/AI/BotCombatUtility');
const BotRoles = invoke('GameServer/Bot/AI/BotRoles');
const RestPolicy = invoke('GameServer/Bot/AI/RestPolicy');
const BotPersona = invoke('GameServer/Bot/AI/BotPersona');
const ChargeLifecycle = invoke('GameServer/Skills/ChargeLifecycle');
const HealingPotionStock = invoke('GameServer/Bot/AI/HealingPotionStock');
const RestPotion = invoke('GameServer/Bot/AI/RestPotion');
const TargetMatchup = invoke('GameServer/Bot/AI/BotTargetMatchup');
const SpotRiskPolicy = invoke('GameServer/Bot/Population/SpotRiskPolicy');
const LevelingRoutes = invoke('GameServer/Bot/AI/LevelingRoutes');
const BotPullEstimate = invoke('GameServer/Bot/AI/BotPullEstimate');
const EncounterReadiness = invoke('GameServer/Bot/AI/BotEncounterReadiness');
const Karma = invoke('GameServer/Karma');
const NpcHate = invoke('GameServer/Npc/NpcHate');
const HitRules = invoke('GameServer/Combat/HitRules');
const CombatantView = invoke('GameServer/Combat/CombatantView');
// A monster's side of the fight, and the fighter's views, hit roll, action
// times and shot supply: their owners' (combat core).
const ColdMobAction = require('./ColdMobAction');
const { mobHitModifier, coldMobFight, coldMobFightSave, coldMobAction, mobAttackMs, dotDamage, landOnMob, controlLandChance,
    KIND_NAMES: MOB_KIND_NAMES, EMPTY_U32, EMPTY_F64, EMPTY_STR, customRng: customFightRng, knownNum: knownFightNum } = ColdMobAction;
const { hitSources, attackerView, defenderView, hitSucceeds, actionDelayMs } = ColdCombatProfile;
const summonAttackDelay = ColdCombatProfile.summonAttackMs, coldShotSupply = ColdCombatProfile.shotSupply;
const SurvivalFloor = require('./SurvivalFloor');
const RoundLoot = require('./RoundLoot');
const InventoryLimits = require('../../Inventory/InventoryLimits');
const ProgressionCap = invoke('GameServer/Progression/ProgressionCap');
const { SPOT_CELL_SIZE } = invoke('GameServer/World/WorldConstants');
const { RUN_SPEED } = require('./ColdTrip');
const ColdClock = require('./ColdClock');
const Diagnostics = require('../Economy/EconomyDiagnostics');
const GameTime = invoke('GameServer/World/GameTime');
const WorldDataNative = invoke('GameServer/WorldDataNative');
const { VULN_STAT_LIST, VULN_INDEX, CHOICE_AI_CODE } = WorldDataNative;
const bgAddon = require('../../../NativeAddon').createRequiredLoader([
    'coldResBgResolveTravel',
    'coldResBgResolveDeathRecovery',
    'coldResBgSoloPreGate',
    'coldResBgSoloRoundPlan',
    'coldResBgSoloRoundFinalize',
    'coldResBgPlanBuffs',
    'coldResBgBuffDueAny',
    'coldResBgReplaceColdBuff',
    'coldResBgChooseMusic'
])();
const strOpt = v => (v == null ? undefined : String(v));
const mapEffectSnap = (e = {}, nullOrderZero = false) => ({
    key: String(e.key || ''), id: (Number(e.id) || 0) >>> 0, level: Number(e.level || 0), effectType: String(e.type || ''),
    toggle: e.toggle === true, dispellable: e.dispellable !== false,
    expiresAt: e.expiresAt == null ? undefined : Number(e.expiresAt),
    stackFamily: e.stackFamily == null ? undefined : String(e.stackFamily),
    stackOrder: e.stackOrder == null ? (nullOrderZero && e.stackOrder === null ? 0 : undefined) : Number(e.stackOrder),
    regHp: Number(e.stats?.regHp) || 0, runSpdAdd: Number(e.stats?.runSpdAdd) || 0, pAtkMul: Number(e.stats?.pAtkMul) || 0,
    pDefMul: Number(e.stats?.pDefMul) || 0, pAtkSpdMul: Number(e.stats?.pAtkSpdMul) || 0,
    castSpdMul: Number(e.stats?.castSpdMul) || 0, mAtkMul: Number(e.stats?.mAtkMul) || 0
});
const mapEffects = (effects, nullOrderZero = false) => (effects || []).filter(Boolean).map((e) => mapEffectSnap(e, nullOrderZero));
const sumProp = (list, key) => list.reduce((sum, item) => sum + Number(item?.[key] || 0), 0);
const SUM_KEYS = Object.freeze(['shotActions', 'skillUses', 'heals', 'petHeals', 'musicUses', 'summonUses',
    'summonActions', 'potionsUsed', 'damageTaken', 'spellTaken', 'petTaken', 'summonDeaths', 'areaPullHits']);
const emptyMat = () => ({ exp: 0, sp: 0, adena: 0, items: [] });
const soloEarly = (patch, nextResolveAt, debug, extra = null) => ({ patch, events: [], materialize: emptyMat(), nextResolveAt, ...extra, debug });
const SOLO_POTION_IDS = Object.freeze([1060, 727, 1061, 1539, 1540]);
const RULE_NAMES = Object.freeze(['lethal', 'reflect', 'drain', 'life_steal', 'effect_landed', 'bow_mp_wait']);
let fightScratchBusy = false;
const sCfgF64 = new Float64Array(66), sCfgI32 = new Int32Array(14), sVulnsF64 = new Float64Array(27);
const sStateF64 = new Float64Array(55), sStateI32 = new Int32Array(38), sBotCds = new Float64Array(256);
const sBotRes = new Float64Array(64), sMobBotRes = new Float64Array(64), sMobPetRes = new Float64Array(64);
function writeMergedView(b, o, a, d) {
    b.set([a.pAtk, a.pAtkRnd, a.mAtk, d.pDef, d.mDef, a.critRate, a.critDamageMul, a.critDamageAdd, a.mCritRate, d.dex, d.shieldPDef, d.shieldRate], o);
}

function clamp(value, min, max) {
    return Math.max(min, Math.min(max, value));
}

// The fighter numbers with the bot's buffs and night at timestamp.
function botCombatStats(state, timestamp = Date.now()) {
    return ColdCombatProfile.fightProfile(state, timestamp);
}

// combat_profile: the profile builds and their ms in one fight or one solo
// step (unit), read from the profile's own totals around it; only while
// diagnostics count.
function countedBuilds(unit, kind, resolve, options) {
    if (!Diagnostics.active()) return resolve(options);
    const builds = ColdCombatProfile.buildCount(), ms = ColdCombatProfile.buildMs();
    // The fight's builds count under their own site (combat_profile:build:fight).
    const result = ColdCombatProfile.withBuildSite(unit === 'fight' ? 'fight' : null, () => resolve(options));
    Diagnostics.count('combat_profile', unit, kind);
    Diagnostics.count('combat_profile', `${unit}_build`, kind, ColdCombatProfile.buildCount() - builds);
    Diagnostics.duration(`combat_profile:${unit}`, ColdCombatProfile.buildMs() - ms);
    return result;
}

function combatRoleForState(state) {
    if (BotRoles.isSpoiler(state)) return 'spoiler';
    const persistedRole = state?.party?.role || state?.stats?.role;
    return persistedRole === 'crafter'
        ? BotRoles.combatRoleFor(state)
        : persistedRole || BotRoles.combatRoleFor(state);
}

// Monsters have template vulnerabilities and race bonuses. Characters use
// their profile's resistances, including worn armor sets.
function coldTargetModifier(fighter, target, semantic, { magic = false, skill = false, at, vsMob }) {
    const profile = fighter.profile;
    return HitRules.targetModifier({ magic, skill, trait: semantic.trait, weaponKind: profile.equipment?.weaponKind || '',
        race: vsMob ? target.race : undefined, undead: vsMob && target.undead === true },
    stat => vsMob ? ColdCombatProfile.npcVulnerability(target, stat) : ColdCombatProfile.statMultiplier(target, stat, at),
    stat => ColdCombatProfile.statMultiplier(profile, stat, at, hitSources(fighter, at)));
}

function coldChargeState(state, timestamp) {
    const coldCombat = state.stats?.coldCombat || {};
    const expiresAt = Number(coldCombat.chargeExpiresAt) || 0;
    return expiresAt > timestamp
        ? { charges: Math.max(0, Number(coldCombat.charges) || 0), chargeExpiresAt: expiresAt }
        : { charges: 0, chargeExpiresAt: null };
}

function expireCharges(holder, timestamp) {
    if (holder.chargeExpiresAt && holder.chargeExpiresAt <= timestamp) {
        holder.charges = 0;
        holder.chargeExpiresAt = null;
    }
}

function addCharges(holder, amount, maximum, timestamp) {
    const previous = Math.max(0, Number(holder.charges) || 0);
    const maxCharges = Math.max(1, Number(maximum) || 1);
    holder.charges = Math.min(maxCharges, previous + Math.max(0, Number(amount) || 0));
    if (previous === 0 && holder.charges > 0) {
        holder.chargeExpiresAt = timestamp + ChargeLifecycle.EXPIRY_MS;
    }
}

function consumeCharges(holder, amount) {
    holder.charges = Math.max(0, Number(holder.charges) - Math.max(0, Number(amount) || 0));
    if (holder.charges === 0) holder.chargeExpiresAt = null;
}

// A used skill costs its MP; its reuse starts when the cast starts (C4).
function spendSkill(fighter, skill, at, mpCost = Number(skill.mp || 0)) {
    fighter.vitals.mp = Math.max(0, fighter.vitals.mp - mpCost);
    fighter.cooldowns[skill.selfId] = at + Math.max(0, Number(skill.reuse || 0));
}

// A used attack skill spends the charges it needs and adds those it grants.
function settleCharges(fighter, semantic, at) {
    consumeCharges(fighter, semantic.requires?.charges);
    if (Number(semantic.chargeOnUse) > 0) addCharges(fighter, semantic.chargeOnUse, semantic.maxCharges, at);
}

// options.pet: the pet's rest view (coldPetView).
function needsRest(state, vitals, options = {}) {
    const hpRatio = Number(vitals?.hp ?? 0) / Math.max(1, Number(vitals?.maxHp ?? vitals?.hp ?? 1));
    const mpRatio = Number(vitals?.mp ?? 0) / Math.max(1, Number(vitals?.maxMp ?? vitals?.mp ?? 1));
    return RestPolicy.needsRest(state, hpRatio, mpRatio, { party: options.party === true, pet: options.pet || null });
}

// A living pet as the rest rule reads it (PetHealRule.restView): may its
// owner, at these vitals, heal it now or once a reuse ends. Null without one.
function coldPetView(profile, summon, vitals, cooldowns = {}, at = Date.now()) {
    if (!profile || !summon?.active || Number(summon.expiresAt || Infinity) <= at) return null;
    const pet = fullPet(profile, summon);
    return PetHealRule.restView(ColdClassPolicy.actorFor(profile, { hp: vitals.hp, mp: vitals.mp, cooldowns, time: at }),
        pet.hp, pet.maxHp);
}

// A state's pet as the rest rule reads it, from its stored kit profile (party rests).
function petViewForState(state, vitals, at = Date.now()) {
    const summon = state?.stats?.coldCombat?.summon;
    if (!summon?.active) return null;
    return coldPetView(ColdCombatProfile.profileFor(state, at), summon, vitals, state.stats.coldCombat.cooldowns, at);
}

// The rest a pet needs on top of its owner's: none when the owner heals it
// once rested (the rest refills its MP; the hot bot wakes and heals); else
// its own regeneration to whole (RestPolicy.petRested), no longer than it lives.
function petRestMs(profile, summon, vitals, at) {
    if (!summon?.active) return 0;
    if (coldPetView(profile, summon, { hp: vitals.maxHp ?? vitals.hp, mp: vitals.maxMp ?? profile?.maxMp ?? vitals.mp }, {}, at)?.healable) return 0;
    const lives = Math.max(0, Number(summon.expiresAt || Infinity) - at);
    const missing = 0.95 * Number(summon.maxHp || 0) - Number(summon.hp || 0), regen = Number(summon.revHp || 0);
    if (!(missing > 0)) return 0;
    return Math.min(lives, regen > 0 ? missing / regen * Formulas.REGEN_TICK_MS : lives);
}

// The rest a solo cold bot sits down to (RestPolicy.restOver, the hot rest's rule):
// to its rested line; one its next fight sent it to when it was already rested
// (refused at its line) goes on to a full bar, HP and MP.
function soloRestMs(state, vitals, { refused = false } = {}) {
    const persona = BotPersona.of(state);
    if (refused && RestPolicy.restOver(vitals, { mana: requiresManaRecovery(state), persona })) {
        return estimateRestMs(state, vitals, { requireMana: true });
    }
    return estimateRestMs(state, vitals, { line: RestPolicy.restedLine(persona) });
}

function resolveRest(state, elapsedMs, timestamp, options = {}) {
    const combat = botCombatStats(state, timestamp);
    const seated = ColdClock.seated(state, { vitals: {
        hp: Math.max(0, Number(state.vitals?.hp || 0)), maxHp: combat.maxHp,
        mp: Math.max(0, Number(state.vitals?.mp || 0)), maxMp: combat.maxMp
    }, stats: state.stats }, elapsedMs, timestamp, combat, options);
    const { vitals, regen } = seated;
    const requireMana = requiresManaRecovery(state, options);
    const summon = seated.stats?.coldCombat?.summon;
    const petView = coldPetView(combat, summon, vitals, seated.stats?.coldCombat?.cooldowns, timestamp);
    const petReady = RestPolicy.petRested(petView);
    const party = options.party === true, persona = party ? null : BotPersona.of(state);
    const line = party ? (options.hunt ? RestPolicy.partyHuntLine(state) : null) : RestPolicy.restedLine(persona);
    const resting = !RestPolicy.restOver(vitals, { mana: requireMana, pet: petView, party, line });
    const scheduledRemainingMs = resting && requireMana ? Math.max(0, Number(state.stats?.restUntil || 0) - timestamp) : 0;
    const remainingMs = resting ? Math.max(estimateRestMs(state, vitals, line ? { ...options, line } : options),
        scheduledRemainingMs, petReady ? 0 : petRestMs(combat, summon, vitals, timestamp)) : 0;
    const routeNow = !resting && state.activity === 'resting' && state.spotId == null && !options.party && !state.party?.partyId && !state.partyId;
    const restUntil = resting ? Math.ceil(timestamp + remainingMs) : null;
    return {
        patch: { activity: resting ? 'resting' : 'hunting', vitals, stats: { ...(seated.stats || {}), restUntil } },
        events: resting ? [] : [{ type: 'recovered', summary: `${state.name || 'Bot'} finished recovering and returned to hunting`, weight: 1 }],
        materialize: emptyMat(),
        nextResolveAt: resting ? restUntil : routeNow ? timestamp : timestamp + 30000,
        debug: { activity: resting ? 'resting' : 'recovered', regen, remainingMs, requireMana }
    };
}

function travelRecord(travel) {
    return !!(travel?.to && travel.arrivalAt);
}

function resolveTravel(state, timestamp = Date.now()) {
    const travel = state.stats?.travel;
    if (!travelRecord(travel)) return null;
    const from = travel.from || state.loc || {}, to = travel.to;
    const out = bgAddon.coldResBgResolveTravel({
        botName: String(state.name || ''), fromX: Number(from.locX || 0), fromY: Number(from.locY || 0), fromZ: Number(from.locZ || 0),
        toX: Number(to.locX || 0), toY: Number(to.locY || 0), toZ: Number(to.locZ || 0),
        startedAt: Number(travel.startedAt || timestamp), arrivalAt: Number(travel.arrivalAt), timestamp,
        townName: strOpt(travel.townName), regionName: strOpt(travel.regionName), currentRegion: strOpt(state.currentRegion),
        viaTown: strOpt(travel.viaTown), stationId: strOpt(travel.stationId), reason: strOpt(travel.reason), method: strOpt(travel.method),
        arrivalActivity: strOpt(travel.arrivalActivity), arrivalEvent: strOpt(travel.arrivalEvent),
        hasTravelSpotId: Boolean(travel.spotId), clearMarketReturn: Boolean(travel.clearMarketReturn)
    });
    const nextStats = { ...(state.stats || {}), travel: out.clearTravel ? null : travel, ...(out.clearMarketReturn ? { marketReturn: null } : {}) };
    return {
        patch: { activity: out.activity, loc: { locX: out.locX, locY: out.locY, locZ: out.locZ },
            currentRegion: out.currentRegion ?? state.currentRegion, spotId: out.useTravelSpotId ? travel.spotId : state.spotId, stats: nextStats },
        events: out.eventType ? [{ type: out.eventType, summary: out.eventSummary, weight: out.eventWeight,
            meta: { townName: out.metaTownName ?? null, stationId: out.metaStationId ?? null, reason: out.metaReason ?? null } }] : [],
        materialize: emptyMat(), nextResolveAt: out.nextResolveAt,
        debug: { activity: 'traveling', arrived: out.arrived, progress: out.progress, townName: out.debugTownName ?? null, arrivalActivity: out.debugArrivalActivity }
    };
}

function staleShopping(state) {
    return state?.activity === 'shopping' && !state.stats?.marketReturn && !state.stats?.supplyErrand && state.currentRegion !== 'Giran';
}

function resolveDeathRecovery(state, timestamp = Date.now(), diedAt = timestamp) {
    const pvpRecovery = Number(state.stats?.coldPvp?.recoverUntil || 0);
    if (pvpRecovery > timestamp) {
        return { patch: {}, events: [], materialize: emptyMat(), nextResolveAt: pvpRecovery, debug: { activity: 'dead', reason: 'pvp_recovery' } };
    }
    const combat = botCombatStats(state, timestamp);
    const out = bgAddon.coldResBgResolveDeathRecovery({
        botName: String(state.name || ''), currentRegion: strOpt(state.currentRegion), pvpRecoverUntil: pvpRecovery,
        timestamp, diedAt, maxHp: Number(combat.maxHp), maxMp: Number(combat.maxMp), mp: Number(state.vitals?.mp) || 0
    });
    const coldCombat = { ...(state.stats?.coldCombat || {}), ...(out.clearPvp ? { effects: [] } : {}),
        ...(Number.isFinite(state.stats?.coldCombat?.cp) ? { cpAt: timestamp } : {}), charges: 0, chargeExpiresAt: null, summon: null };
    return {
        patch: { activity: 'resting', clearDeathExperience: 'restart_to_town',
            vitals: { hp: out.hp, maxHp: out.maxHp, mp: out.mp, maxMp: out.maxMp },
            stats: { ...(state.stats || {}), lastRespawnAt: out.startAt,
                ...(out.clearPvp ? { coldPvp: { ...state.stats.coldPvp, recoverUntil: 0, flagUntil: 0 } } : {}),
                restUntil: out.nextResolveAt, coldCombat } },
        events: [{ type: 'respawn', summary: out.eventSummary, weight: 2, meta: { spotId: state.spotId || null } }],
        materialize: emptyMat(), doneAt: out.doneAt, nextResolveAt: out.nextResolveAt,
        debug: { activity: 'respawning', respawnDelayMs: out.respawnDelayMs }
    };
}

// A skill's power at the caster's HP (HitRules.skillPower: Death Link, Fatal).
function effectiveSkillPower(profile, skill, hp) {
    return HitRules.skillPower(C4SkillRules.resolveCached(skill || {}), Number(skill?.power) || 0, hp, profile.maxHp);
}

// The solo self-heal of a cold fighter in its fight (SoloSelfHeal.inFight):
// the fight's pace from the fighter's first turn of the slice.
function coldSoloHeal(fighter, mobHp, time, at) {
    if (!fighter.pace) {
        fighter.pace = { at: time, hp: fighter.vitals.hp, mobHp, healed: 0 };
        return null;
    }
    const actor = ColdClassPolicy.actorFor(fighter.profile, { hp: fighter.vitals.hp, mp: fighter.vitals.mp,
        cooldowns: fighter.cooldowns, time: at, charges: fighter.charges });
    const skill = SoloSelfHeal.inFight(actor, { mobHp,
        ...SoloSelfHeal.pace(fighter.pace, { at: time, hp: fighter.vitals.hp, mobHp }) });
    return skill ? { skill: skill.coldRecord, target: fighter } : null;
}

function coldPetHeal(profile, summon, vitals, cooldowns, at) {
    if (!summon?.active || Number(summon.expiresAt || Infinity) <= at || !PetHealRule.wantsHeal(summon.hp, summon.maxHp)) return null;
    return PetHealRule.choose(ColdClassPolicy.actorFor(profile, { hp: vitals.hp, mp: vitals.mp, cooldowns, time: at }))?.coldRecord || null;
}

function castColdPetHeal(profile, summon, vitals, cooldowns, skill, at, shooter = null) {
    const shot = shooter ? loadColdShot(shooter, skill) : null;
    summon.hp = Math.min(Number(summon.maxHp), Number(summon.hp) + PetHealRule.amount(skill, shot));
    vitals.mp = Math.max(0, vitals.mp - Number(skill.mp || 0));
    cooldowns[skill.selfId] = at + Math.max(0, Number(skill.reuse || 0));
    if (shot) spendColdShot(shooter);
    return actionDelayMs(profile, skill, shot?.spiritshot === true);
}

function coldHealBetweenFights(profile, vitals, cooldowns, at, summon = null, options = {}) {
    let casts = 0, petCasts = 0, ms = 0;
    for (let guard = 0; guard < 20; guard++) {
        const skill = coldPetHeal(profile, summon, vitals, cooldowns, at + ms);
        if (!skill) break;
        ms += castColdPetHeal(profile, summon, vitals, cooldowns, skill, at + ms, options.shooter || null);
        petCasts += 1;
    }
    if (options.solo === false) return { casts, petCasts, ms };
    for (;;) {
        const actor = ColdClassPolicy.actorFor(profile, { hp: vitals.hp, mp: vitals.mp, cooldowns, time: at + ms });
        const pick = SoloSelfHeal.betweenFights(actor, { wait: options.wait === true });
        if (!pick) return { casts, petCasts, ms };
        ms += pick.waitMs;
        const skill = pick.skill;
        vitals.hp = Math.min(profile.maxHp, vitals.hp + SoloSelfHeal.healAmount(actor, skill, skill.fetchSemantic?.() || {}, true));
        vitals.mp = Math.max(0, vitals.mp - skill.fetchConsumedMp());
        cooldowns[skill.fetchSelfId()] = at + ms + Math.max(0, Number(skill.fetchReuseTime?.()) || 0);
        ms += actionDelayMs(profile, skill.coldRecord);
        casts += 1;
        if (pick.waitMs > 0) return { casts, petCasts, ms };
    }
}

function coldRestPotions(profile, vitals, stats, bag, at, { resting = false, pet = null, shared = null, use = undefined } = {}) {
    const outcome = { bag, drunk: null, count: 0, ms: 0, until: 0 };
    const combat = stats.coldCombat, waits = Math.max(0, Number(combat?.potionUntil || 0) - at);
    if (!combat || (waits > 0 && !resting)) return outcome;
    const cooldowns = combat.cooldowns || {};
    const seated = ColdClassPolicy.actorFor(profile, { hp: vitals.hp, mp: vitals.mp, cooldowns, time: at });
    const hpPerMs = BotCombatUtility.seatedHpPerMs(seated), mpPerMs = BotCombatUtility.seatedMpPerMs(seated);
    for (let ms = waits; ; ms += HealingPotionStock.HOT_MS) {
        const actor = ColdClassPolicy.actorFor(profile, { hp: Math.min(vitals.maxHp, vitals.hp + hpPerMs * ms),
            mp: Math.min(vitals.maxMp, vitals.mp + mpPerMs * ms), cooldowns, time: at + ms });
        const potion = RestPotion.betweenFights(actor, { stats, inventory: outcome.bag, pet: () => pet, use });
        if (!potion) return outcome;
        if (outcome.bag === shared) outcome.bag = { ...shared };
        HealingPotionStock.debitColdPotion(outcome.bag, potion);
        vitals.hp = Math.min(vitals.maxHp, vitals.hp + potion.heal);
        (outcome.drunk ||= {})[potion.selfId] = Number(outcome.drunk[potion.selfId] || 0) + 1;
        outcome.count += 1; outcome.ms = ms + HealingPotionStock.HOT_MS; outcome.until = at + outcome.ms;
        if (!resting) return outcome;
    }
}

// A party's won fight's gap (BackgroundPartyResolver): each living
// summoner heals its pet below its line (PetHealRule), on its shots; the pet
// is saved with its owner. at: the fights' clock (their cooldowns').
// Returns { petCasts, ms }: ms the longest member's casts.
function healPartyPetsBetweenFights(fighters, at) {
    let petCasts = 0, ms = 0;
    for (const fighter of fighters) {
        if (!(fighter.vitals?.hp > 0) || !fighter.summon?.active) continue;
        const healed = coldHealBetweenFights(fighter.profile, fighter.vitals, fighter.cooldowns, at, fighter.summon,
            { solo: false, shooter: fighter.shot ? fighter : null });
        if (!healed.petCasts) continue;
        petCasts += healed.petCasts;
        ms = Math.max(ms, healed.ms);
        fighter.petHeals = Number(fighter.petHeals || 0) + healed.petCasts;
        fighter.skillUses = Number(fighter.skillUses || 0) + healed.petCasts;
        setPersistedSummon(fighter, { ...fighter.summon });
    }
    return { petCasts, ms };
}

function chooseSkill(profile, hp, mp, cooldowns, time, charges = 0, rng, context = {}) {
    const selected=ColdClassPolicy.select(profile,{hp,mp,cooldowns,time,charges,...context});
    return selected?{...selected,power:effectiveSkillPower(profile,selected.skill,hp)}:null;
}

function chooseChargeSkill(profile, mp, cooldowns, time, charges = 0, context = {}) {
    return ColdClassPolicy.select(profile,{hp:profile.maxHp,mp,cooldowns,time,charges,...context,prepare:true});
}

function coldRaidControlCapacity(fighters = [], mob = {}) {
    const minionCount = Math.max(0, Number(mob.raidMinionCount || 0));
    if (!minionCount) return 0;
    let held = 0;
    for (const fighter of fighters) {
        if (fighter.vitals?.hp !== undefined && !(fighter.vitals.hp > 0)) continue;
        let best = 0;
        for (const skill of fighter.profile?.skills || []) {
            if (skill.passive || Number(skill.mp || 0) > Number(fighter.vitals?.mp || 0)) continue;
            const semantic = C4SkillRules.resolveCached(skill);
            if (semantic.effectType !== 'debuff' || !/sleep|root|stun/.test(String(semantic.effect || '').toLowerCase())) continue;
            best = Math.max(best, controlLandChance(mob, semantic, skill.spell === true,
                { level: fighter.profile.level, mAtk: fighter.profile.mAtk }) / 100);
        }
        held += best;
    }
    return Math.min(minionCount, held);
}

function remainingRaidMinionHp(mob, mobHp) {
    const minionHp = Math.max(0, Number(mob.raidMinionHp || 0));
    const bossHp = Math.max(0, Number(mob.raidBossMaxHp || (Number(mob.maxHp || 0) - minionHp)));
    return Math.max(0, Math.min(minionHp, Number(mobHp || 0) - bossHp));
}

function coldRaidMinionPressure(mob = {}, mobHp = 0, controlCapacity = 0) {
    const count = Math.max(0, Number(mob.raidMinionCount || 0));
    const minionHp = Math.max(0, Number(mob.raidMinionHp || 0));
    if (!count || !minionHp) return { activeMinions: 0, uncontrolledMinions: 0, pAtk: 0 };
    const remainingMinionHp = remainingRaidMinionHp(mob, mobHp);
    const activeMinions = remainingMinionHp > 0
        ? Math.max(1, Math.ceil(count * remainingMinionHp / minionHp))
        : 0;
    const uncontrolledMinions = Math.max(0, activeMinions - Math.max(0, Number(controlCapacity || 0)));
    return {
        activeMinions,
        uncontrolledMinions,
        pAtk: Math.round(Math.max(0, Number(mob.raidMinionPAtk || 0)) * uncontrolledMinions / Math.max(1, count))
    };
}

function coldRaidEncounterProfile(pending, spot = {}, targetNpcId = 0) {
    const storedMob = pending?.mob;
    const storedHp = Number.isFinite(Number(pending?.hp)) ? Number(pending.hp) : null;
    const existing = { mob: storedMob || null, hp: storedHp, upgraded: false };
    const hasRaidStats = storedMob?.raidBossMaxHp != null;
    if (!storedMob || (hasRaidStats && (!storedMob.raidMinionCount || storedMob.raidMinionMeleeShare != null))) return existing;
    const bossId = Number(storedMob.selfId || targetNpcId || 0);
    const current = ColdCombatProfile.npcForSpot(spot, () => 1, {
        preferredNpcId: bossId,
        allowRaid: true,
        aggressiveInterruptionChance: 0
    });
    if (!current || current.avoided || Number(current.selfId || 0) !== bossId
        || current.raidBossMaxHp == null) return existing;
    if (hasRaidStats) {
        return { ...existing, mob: { ...storedMob, raidMinionMeleeShare: current.raidMinionMeleeShare } };
    }
    const oldMaxHp = Math.max(1, Number(storedMob.maxHp || 1));
    const hpRatio = storedHp === null ? 1 : clamp(storedHp / oldMaxHp, 0, 1);
    return {
        mob: { ...storedMob, ...current },
        hp: Number(current.maxHp || oldMaxHp) * hpRatio,
        upgraded: true
    };
}

function actorLocation(state = {}) {
    return state.loc || state.location || state;
}

function withinSkillRadius(source, target, semantic) {
    const radius = Math.max(0, Number(semantic.radius) || 0);
    if (!radius) return true;
    const sourceLoc = actorLocation(source.state);
    const targetLoc = actorLocation(target.state);
    const x1 = Number(sourceLoc?.locX), y1 = Number(sourceLoc?.locY);
    const x2 = Number(targetLoc?.locX), y2 = Number(targetLoc?.locY);
    if (!Number.isFinite(x1) || !Number.isFinite(y1) || !Number.isFinite(x2) || !Number.isFinite(y2)) return true;
    return (x1 - x2) ** 2 + (y1 - y2) ** 2 <= radius * radius;
}

// options.solo: the provider sings only for itself, so a song must pay its MP.
function chooseMusicAction(provider, targets, timestamp, options = {}) {
    const skills = ColdCombatProfile.partyMusicSkills(provider.profile);
    if (!skills.length) return null;
    const provLoc = actorLocation(provider.state), px = Number(provLoc?.locX), py = Number(provLoc?.locY);
    const solo = options.solo === true;
    const providerRestMsPerMp = solo ? BotCombatUtility.restMsPerMp(ColdClassPolicy.actorFor(provider.profile, {
        hp: provider.vitals.hp, mp: provider.vitals.mp, cooldowns: provider.cooldowns, time: timestamp })) : 0;
    const picked = bgAddon.coldResBgChooseMusic({
        providerMp: Number(provider.vitals.mp) || 0, providerLocX: Number.isFinite(px) ? px : undefined,
        providerLocY: Number.isFinite(py) ? py : undefined, providerCritical: Number(provider.profile.critical) || 0,
        providerRestMsPerMp, timestamp, solo, hunt: options.hunt === true, mobUndead: options.mob?.undead === true,
        skills: skills.map((skill) => {
            const sem = C4SkillRules.resolveCached(skill), st = sem.stats || {};
            return { selfId: Number(skill.selfId) >>> 0, cost: ColdCombatProfile.partyMusicMpCost(provider.profile, skill, timestamp),
                durationMs: solo ? ColdCombatProfile.partyMusicEffect(skill, timestamp).durationMs : 0,
                radius: Math.max(0, Number(sem.radius) || 0), effect: String(sem.effect || ''),
                pAtkMul: Number(st.pAtkMul ?? 1), pAtkSpdMul: Number(st.pAtkSpdMul ?? 1),
                pCritRateMul: Number(st.pCritRateMul ?? 1), pCritDamageMul: Number(st.pCritDamageMul ?? 1) };
        }),
        targets: targets.map((t) => {
            const loc = actorLocation(t.state), tx = Number(loc?.locX), ty = Number(loc?.locY);
            return { hp: Number(t.vitals.hp) || 0, locX: Number.isFinite(tx) ? tx : undefined, locY: Number.isFinite(ty) ? ty : undefined,
                isCaster: BotRoles.usesCasterWeaponCombat(t.profile), isMage: BotRoles.isRole(t.profile, 'mage'), effects: mapEffects(t.profile.effects) };
        })
    });
    return picked ? { skill: skills[picked.skillIdx], affected: picked.affectedIndices.map((i) => targets[i]), cost: picked.cost } : null;
}

function replaceMusicEffect(effects, nextEffect) {
    return [...(effects || []).filter((effect) => Number(effect.id) !== Number(nextEffect.id) && effect.key !== nextEffect.key), nextEffect];
}

function refreshFighterProfile(fighter, effects, timestamp) {
    const coldCombat = { ...(fighter.state.stats?.coldCombat || {}), classId: fighter.profile.classId, skills: fighter.profile.skills, effects };
    fighter.state = { ...fighter.state, stats: { ...(fighter.state.stats || {}), coldCombat } };
    const { hp, mp } = fighter.vitals;
    fighter.profile = botCombatStats(fighter.state, timestamp);
    fighter.vitals.maxHp = fighter.profile.maxHp;
    fighter.vitals.maxMp = fighter.profile.maxMp;
    fighter.vitals.hp = Math.min(hp, fighter.vitals.maxHp);
    fighter.vitals.mp = Math.min(mp, fighter.vitals.maxMp);
}

function applyMusicAction(provider, action, timestamp) {
    if (!action?.affected?.length) return 0;
    const effect = ColdCombatProfile.partyMusicEffect(action.skill, timestamp), semantic = C4SkillRules.resolveCached(action.skill);
    const targets = action.affected.length === 1 && action.affected[0] === provider
        ? action.affected : [provider, ...action.affected.filter((target) => target !== provider)];
    targets.filter((target) => target.vitals.hp > 0 && withinSkillRadius(provider, target, semantic))
        .forEach((target) => refreshFighterProfile(target, replaceMusicEffect(target.profile.effects, effect), timestamp));
    return action.cost;
}

function buildColdFighter(state, timestamp, pending = null, overrides = null) {
    const fighterState = overrides?.state || mutableCombatState(state);
    const profile = overrides?.profile || botCombatStats(fighterState, timestamp);
    const chargeState = coldChargeState(fighterState, timestamp);
    const baseRole = combatRoleForState(fighterState);
    return {
        state: fighterState, profile,
        role: Expedition.helper(Expedition.memberMarker(fighterState), fighterState) && baseRole === 'tank' ? 'damage' : baseRole,
        vitals: { hp: clamp(Number(state.vitals?.hp ?? profile.maxHp), 0, profile.maxHp), maxHp: profile.maxHp,
            mp: clamp(Number(state.vitals?.mp ?? profile.maxMp), 0, profile.maxMp), maxMp: profile.maxMp },
        cooldowns: { ...(state.stats?.coldCombat?.cooldowns || {}) }, readyAt: Number(pending?.readyAt?.[state.characterId] || 0),
        hate: Number(pending?.hate?.[state.characterId] || 0), petHate: Number(pending?.petHate?.[state.characterId] || 0),
        soulCrystalMark: pending?.soulCrystalMarks?.[state.characterId] || null, actions: 0,
        shot: overrides && Object.hasOwn(overrides, 'shot') ? overrides.shot : coldShotSupply(fighterState, timestamp),
        shotActions: 0, skillUses: 0, heals: 0, musicUses: 0, charges: chargeState.charges, chargeExpiresAt: chargeState.chargeExpiresAt,
        summonUses: 0, summonActions: 0, summonReadyAt: Number.POSITIVE_INFINITY, potionsUsed: 0, potionHot: null, now: timestamp, ...overrides
    };
}

function buffActorIn(state, profile, vitals, effects) {
    const weaponKind = String(profile.equipment?.weaponKind || '');
    const weapon = weaponKind ? { fetchKind: () => weaponKind, fetchName: () => '',
        fetchPAtk: () => Number(profile.equipment?.pAtk || 0), fetchMAtk: () => Number(profile.equipment?.mAtk || 0) } : null;
    const actor = { inventory: state.inventory, classId: profile.classId, level: profile.level,
        fetchId: () => Number(state.characterId || 0), fetchClassId: () => Number(profile.classId || 0),
        fetchLevel: () => Number(profile.level || 1), fetchHp: () => Number(vitals.hp || 0),
        fetchMaxHp: () => Number(vitals.maxHp || 1), isDead: () => Number(vitals.hp || 0) <= 0,
        backpack: { fetchItems: () => [], fetchEquippedWeapon: () => weapon, fetchTotalWeaponKind: () => weaponKind } };
    const isCaster = BotRoles.usesCasterWeaponCombat(actor)
        || ([49, 50, 51, 52].includes(BotRoles.roleClassId(actor)) && Boolean(weaponKind) && !BotRoles.hasMeleeWeapon(actor));
    return { id: actor.fetchId(), dead: actor.isDead(), clanId: Number(state.clanId || state.stats?.clanId || 0),
        weaponMask: (Number(profile.weaponMask) || 0) >>> 0, classId: Number(profile.classId || 0),
        role: String(BotRoles.inferRole(actor) || ''), isPartyCasterSupport: BotRoles.isPartyCasterSupport(actor),
        isCaster, hasShield: ColdCombatProfile.hasEquippedShield(actor), weaponKind, effects: mapEffects(effects) };
}

function isColdBuffSkill(sk, sem = C4SkillRules.resolveCached(sk || {}), self = false) {
    if (!sk || sk.passive === true || sem.effectType !== 'buff' || sem.isDance === true) return false;
    if (!(['friendly', 'ally', 'party'].includes(sem.target) || (self && sem.target === 'self' && !sem.condition))) return false;
    if (['hot', 'healHot', 'manaHot'].includes(String(sem.skillType || ''))) return false;
    if (String(sem.effect || '').toLowerCase() === 'kiss_of_eva') return false;
    return Math.max(0, Number(sem.durationMs ?? sk.buffTime) || 0) >= 60000;
}

function buffSkillIn(providerIdx, skillIdx, record, cooldownUntil = 0, sem = C4SkillRules.resolveCached(record || {})) {
    return { providerIdx, skillIdx, selfId: Number(record?.selfId || 0) >>> 0, level: Number(record?.level || 1),
        mp: Math.max(0, Number(record?.mp || 0)), buffTime: Number(record?.buffTime || 0),
        durationMs: sem.durationMs == null ? undefined : Number(sem.durationMs),
        effect: String(sem.effect || ''), stackFamily: sem.stackFamily == null ? undefined : String(sem.stackFamily),
        stackOrder: sem.stackOrder == null ? undefined : Number(sem.stackOrder), target: String(sem.target || ''),
        isDance: sem.isDance === true, skillType: String(sem.skillType || ''), hasCondition: Boolean(sem.condition),
        weaponsAllowed: (Number(sem.requires?.weaponsAllowed) || 0) >>> 0, passive: record?.passive === true,
        effectType: String(sem.effectType || ''), cooldownUntil };
}

function coldBuffEffect(record, timestamp) {
    const semantic = C4SkillRules.resolveCached(record || {}), skillId = Number(record?.selfId || 0);
    const durationMs = Math.max(60000, Number(semantic.durationMs ?? record?.buffTime) || 1200000);
    const key = String(semantic.effect || `skill_${skillId}`).replace(/([a-z0-9])([A-Z])/g, '$1_$2').trim().toLowerCase().replace(/\s+/g, '_');
    return { key, id: skillId, name: semantic.effect || `Skill ${skillId}`, level: Number(record?.level || 1), type: 'buff',
        durationMs, expiresAt: timestamp + durationMs, stackFamily: semantic.stackFamily || null,
        stackOrder: semantic.stackOrder ?? null, stats: { ...(semantic.stats || {}) } };
}

function replaceColdBuff(effects, nextEffect, at) {
    const list = (effects || []).filter(Boolean);
    const out = bgAddon.coldResBgReplaceColdBuff(list.map((e) => mapEffectSnap(e, true)), mapEffectSnap(nextEffect, true), at);
    return out.accepted ? [...out.keptIndices.map((i) => list[i]), nextEffect] : effects;
}

function raidPreparationFighters(members, timestamp) {
    return members.map((state) => {
        const fighter = buildColdFighter(state, timestamp, null, { shot: null });
        refreshFighterProfile(fighter, (fighter.profile.effects || []).filter((e) => !e?.expiresAt || Number(e.expiresAt) > timestamp), timestamp);
        return fighter;
    });
}

function coldBuffPlan(fighters, timestamp, { self = false } = {}) {
    const records = [], skills = [];
    for (let pIdx = 0; pIdx < fighters.length; pIdx++) {
        if (Number(fighters[pIdx].vitals.hp) <= 0) continue;
        for (const sk of fighters[pIdx].profile.skills || []) {
            if (!sk || sk.passive === true) continue;
            const sem = C4SkillRules.resolveCached(sk);
            if (isColdBuffSkill(sk, sem, self)) {
                skills.push(buffSkillIn(pIdx, records.length, sk, 0, sem));
                records.push(sk);
            }
        }
    }
    if (!skills.length) return [];
    const actorsIn = fighters.map((f) => buffActorIn(f.state, f.profile, f.vitals, f.profile.effects));
    return bgAddon.coldResBgPlanBuffs(actorsIn, skills, timestamp, self === true).map((act) => ({
        provider: { fighter: fighters[act.providerIdx] }, skill: records[act.skillIdx],
        recipients: act.recipientIndices.map((idx) => ({ fighter: fighters[idx] }))
    }));
}

function castPartyBuffs(fighters, timestamp, options = {}) {
    let buffCasts = 0, durationMs = 0;
    for (const action of coldBuffPlan(fighters, timestamp, options)) {
        const provider = action.provider.fighter, record = action.skill, cost = Math.max(0, Number(record?.mp || 0));
        if (cost > provider.vitals.mp || (options.self && Number(provider.cooldowns[record.selfId] || 0) > timestamp + durationMs)) continue;
        const at = timestamp + durationMs, effect = coldBuffEffect(record, at);
        action.recipients.forEach((actor) => refreshFighterProfile(actor.fighter, replaceColdBuff(actor.fighter.profile.effects, effect, at), at));
        provider.vitals.mp = Math.max(0, provider.vitals.mp - cost);
        provider.cooldowns[record.selfId] = at + Math.max(0, Number(record?.reuse || 0));
        durationMs += actionDelayMs(provider.profile, record);
        buffCasts += 1;
    }
    return { buffCasts, durationMs };
}

function castHuntPartyBuffs(members, timestamp) {
    const buffer = members.some((state) => ColdCombatProfile.skillsFor(state).some((sk) => isColdBuffSkill(sk)));
    if (!buffer) return { buffCasts: 0, members };
    const fighters = raidPreparationFighters(members, timestamp), { buffCasts } = castPartyBuffs(fighters, timestamp);
    if (buffCasts === 0) return { buffCasts, members };
    return { buffCasts, members: fighters.map((f) => ({ ...f.state, vitals: { ...f.vitals },
        stats: { ...(f.state.stats || {}), coldCombat: { ...(f.state.stats?.coldCombat || {}), cooldowns: f.cooldowns } } })) };
}

function castSoloBuffs(state, timestamp, profile) {
    const effects = state.stats?.coldCombat?.effects, cooldowns = state.stats?.coldCombat?.cooldowns || {};
    const skills = [];
    for (const sk of profile.skills || []) {
        if (!sk || sk.passive === true) continue;
        const sem = C4SkillRules.resolveCached(sk);
        if (isColdBuffSkill(sk, sem, true)) skills.push(buffSkillIn(0, skills.length, sk, Number(cooldowns[sk.selfId] || 0), sem));
    }
    if (!skills.length || !bgAddon.coldResBgBuffDueAny(buffActorIn(state, profile, { hp: 1, maxHp: 1 }, effects),
        skills, Number(state.vitals?.mp) || 0, timestamp)) return null;
    const fighters = raidPreparationFighters([state], timestamp);
    return { ...castPartyBuffs(fighters, timestamp, { self: true }), fighter: fighters[0] };
}

function applySoloBuffs(patch, { buffCasts, fighter }, timestamp) {
    if (!(buffCasts > 0)) return;
    patch.vitals.mp = fighter.vitals.mp;
    patch.stats.coldCombat = { ...(patch.stats.coldCombat || ColdCombatProfile.seedSnapshot(fighter.state, timestamp)),
        effects: fighter.profile.effects || [], cooldowns: fighter.cooldowns };
}

function prepareRaidParty(members, timestamp = Date.now()) {
    const marker = Expedition.memberMarker(members[0]);
    if (marker?.coreMemberIds && members.some(m => Expedition.helper(marker, m)) && members.some(m => !Expedition.helper(marker, m))) {
        const parts = Expedition.groups(marker).map(ids => prepareRaidParty(members.filter(m => ids.includes(m.characterId)), timestamp));
        const nextResolveAt = Math.max(...parts.map(p => p.nextResolveAt));
        return { ready: parts.every(p => p.ready), needsRest: parts.some(p => p.needsRest),
            restUntil: parts.some(p => p.restUntil) ? nextResolveAt : null, nextResolveAt,
            memberResults: parts.flatMap(p => p.memberResults), ...Object.fromEntries(
                ['casts', 'buffCasts', 'musicCasts', 'summonCasts', 'chargeCasts', 'remainingBuffs', 'remainingMusic', 'durationMs']
                    .map(key => [key, sumProp(parts, key)])) };
    }
    const fighters = raidPreparationFighters(members, timestamp);
    const { buffCasts, durationMs: initDur } = castPartyBuffs(fighters, timestamp);
    let musicCasts = 0, summonCasts = 0, chargeCasts = 0, durationMs = initDur;
    for (const fighter of fighters) {
        for (let action = chooseMusicAction(fighter, fighters, timestamp + durationMs);
            action && fighter.vitals.mp >= action.cost && musicCasts < 32;
            action = chooseMusicAction(fighter, fighters, timestamp + durationMs)) {
            applyMusicAction(fighter, action, timestamp + durationMs);
            fighter.vitals.mp = Math.max(0, fighter.vitals.mp - action.cost);
            fighter.cooldowns[action.skill.selfId] = timestamp + durationMs + Math.max(0, Number(action.skill.reuse || 0));
            durationMs += actionDelayMs(fighter.profile, action.skill);
            musicCasts += 1;
        }
        const beforeSummon = Number(fighter.summonUses || 0);
        ensureColdSummon(fighter, timestamp + durationMs, fighter.cooldowns);
        if (Number(fighter.summonUses || 0) > beforeSummon) { summonCasts += 1; durationMs = Math.max(durationMs, Number(fighter.readyAt || 0)); }
        for (let attempts = 0; attempts < 8; attempts += 1) {
            const charge = chooseChargeSkill(fighter.profile, fighter.vitals.mp, fighter.cooldowns,
                timestamp + durationMs, fighter.charges, { party: true, summon: fighter.summon });
            if (!charge || Number(charge.mp || 0) > fighter.vitals.mp) break;
            addCharges(fighter, 1, C4SkillRules.resolve(charge).maxCharges, timestamp + durationMs);
            fighter.vitals.mp = Math.max(0, fighter.vitals.mp - Number(charge.mp || 0));
            fighter.cooldowns[charge.selfId] = timestamp + durationMs + Math.max(0, Number(charge.reuse || 0));
            durationMs += actionDelayMs(fighter.profile, charge);
            chargeCasts += 1;
        }
    }
    const checkAt = timestamp + durationMs, remainingBuffs = coldBuffPlan(fighters, checkAt).length;
    const remainingMusic = fighters.reduce((n, f) => n + (chooseMusicAction(f, fighters, checkAt) ? 1 : 0), 0);
    const ready = remainingBuffs === 0 && remainingMusic === 0;
    const restUntil = ready ? null : timestamp + Math.max(...fighters.map((f) => estimateRestMs(f.state, f.vitals, { party: true, requireMana: true })));
    const casts = buffCasts + musicCasts + summonCasts + chargeCasts, nextResolveAt = restUntil || Math.ceil(timestamp + Math.max(3000, durationMs));
    const memberResults = fighters.map((f) => ({ state: f.state, result: {
        patch: { activity: ready ? 'grouped' : 'resting', ...(f.summonUses > 0 ? { inventory: f.state.inventory } : {}),
            vitals: { ...f.vitals }, stats: { ...(f.state.stats || {}), restUntil, coldCombat: {
                ...(f.state.stats?.coldCombat || {}), classId: f.profile.classId, skills: f.profile.skills,
                effects: f.profile.effects || [], cooldowns: f.cooldowns, charges: f.charges || 0,
                chargeExpiresAt: f.chargeExpiresAt || null, summon: f.summon || null } } },
        events: [], memoryEvents: [], materialize: emptyMat(), nextResolveAt,
        debug: { reason: ready ? 'raid_prepared' : 'raid_preparing', buffCasts, musicCasts, summonCasts, chargeCasts } } }));
    return { ready, needsRest: !ready, casts, buffCasts, musicCasts, summonCasts, chargeCasts,
        remainingBuffs, remainingMusic, durationMs, restUntil, memberResults, nextResolveAt };
}

// owned: what of the state its caller already owns (a solo round's carry,
// resolveFight: the inventory copy its fights spend from, the effects list
// its last fight left), kept as it is; the rest is copied.
function mutableCombatState(state = {}, owned = null) {
    const effects = state.stats?.coldCombat?.effects || [];
    return {
        ...state,
        inventory: owned?.inventory && state.inventory === owned.inventory ? state.inventory
            : Object.fromEntries(Object.entries(state.inventory || {}).map(([key, item]) => [key, { ...item }])),
        stats: {
            ...(state.stats || {}),
            coldCombat: { ...(state.stats?.coldCombat || {}),
                effects: owned?.held && effects === owned.held.effects ? effects : effects.map(effect => ({ ...effect,
                    ...(effect.hot ? { hot: { ...effect.hot } } : {}) })) }
        }
    };
}

function applyColdPotionTicks(fighter, time) {
    const hot = fighter?.potionHot;
    if (!hot) return 0;
    let healed = 0;
    while (hot.remaining > 0 && hot.nextAt <= time) {
        const before = fighter.vitals.hp;
        fighter.vitals.hp = Math.min(fighter.vitals.maxHp, fighter.vitals.hp + hot.heal);
        healed += fighter.vitals.hp - before;
        hot.remaining -= 1;
        hot.nextAt += hot.intervalMs;
    }
    if (hot.remaining <= 0) fighter.potionHot = null;
    return healed;
}

// After a won fight the background time jumps past the tails still running
// on a survivor: its potion HoT and a monster's damage over time tick on in
// their order, as hot (the poison outlives the kill, down to 1 HP). Returns
// the DoT damage taken.
function settleColdTails(fighter) {
    let taken = 0;
    while (fighter.vitals.hp > 0 && fighter.dots?.length) {
        let next = Infinity;
        for (const dot of fighter.dots) if (dot.left > 0 && dot.next < next) next = dot.next;
        if (next === Infinity) break;
        applyColdPotionTicks(fighter, next);
        const damage = dotDamage(fighter, next, fighter.vitals.hp);
        fighter.vitals.hp -= damage;
        taken += damage;
    }
    if (fighter.vitals.hp > 0) applyColdPotionTicks(fighter, Number.MAX_SAFE_INTEGER);
    return taken;
}

// The time a cold bottle runs to: the next one waits for it, as activePotionHot
// makes a hot bot wait, across the round's gaps and fights.
const coldPotionRuns = (fighter) => Number(fighter?.potionUntil ?? fighter?.state?.stats?.coldCombat?.potionUntil) || 0;
const coldBottleFree = (fighter) => !(fighter.potionsUsed > 0) && !fighter.potionHot && coldPotionRuns(fighter) <= fighter.now;

// options: as HealingPotionStock.selectPotion's (the danger moment chooses when).
function startColdPotion(fighter, time, options = {}) {
    if (!fighter || !coldBottleFree(fighter)) return null;
    const potion = HealingPotionStock.consumeColdPotion(
        fighter.state.inventory,
        fighter.vitals.hp,
        fighter.vitals.maxHp,
        fighter.state,
        options
    );
    if (!potion) return null;
    const effect = HealingPotionStock.coldEffectFor(potion, time);
    fighter.vitals.hp = Math.min(fighter.vitals.maxHp, fighter.vitals.hp + Number(effect.immediateHeal || 0));
    fighter.potionHot = effect.hot;
    if (effect.hot) fighter.potionUntil = fighter.now + HealingPotionStock.HOT_MS;
    fighter.potionsUsed = Number(fighter.potionsUsed || 0) + 1;
    // The fight drinks from its own inventory copy (mutableCombatState); the
    // resolve then debits these bottles from the stored stock, as it debits
    // shotActions (BotLifeState.prepareResolve).
    fighter.drunkPotions = { ...(fighter.drunkPotions || {}),
        [potion.selfId]: Number(fighter.drunkPotions?.[potion.selfId] || 0) + 1 };
    return potion;
}

function summonNpcStats(fighter, details) {
    return ColdSummonProfile(fighter.profile, details);
}

function persistedSummon(fighter, timestamp) {
    const saved = fighter.state.stats?.coldCombat?.summon;
    if (!saved?.active || Number(saved.expiresAt || 0) <= timestamp) return null;
    return ColdSummonProfile.savedSummon(fighter.profile, saved);
}

// A saved pet with its numbers (a hot-to-cold snapshot has none yet).
function fullPet(profile, saved) {
    return ColdSummonProfile.fullSummon(profile, saved);
}

// The fighter's living pet as the mob's target (coldMobAction's { profile,
// state }), one per summon; null without one. Its readyAt: the end of a
// stun or a sleep the mob laid on it (fight time).
function petTarget(fighter) {
    const summon = fighter.summon;
    if (!summon?.active || !(Number(summon.hp) > 0)) return null;
    if (fighter.petTarget?.profile !== summon) {
        fighter.petTarget = { profile: summon, state: { characterId: `pet:${fighter.state?.characterId ?? ''}` }, readyAt: 0 };
    }
    return fighter.petTarget;
}

// The hit of a fighter's side on the mob adds its damage as hate (a miss adds
// none, as a missed hot swing never reaches ReceivedHit; NpcHate).
function addHate(hate, damage) {
    return damage > 0 ? NpcHate.add(Number(hate) || 0, NpcHate.fromDamage(damage)) : Number(hate) || 0;
}

// Who holds a fight's mob on a fighter's side, as the hot hate table reads it
// (NpcHate.mostHated, the pet's entry first): 'pet', 'owner', or null while
// neither has hate (a mob with no hate stands, as hot, until a hit lands).
// Without a pet the fighter alone is there.
function mobHolder(fighter) {
    if (!petTarget(fighter)) return 'owner';
    return NpcHate.mostHated([{ side: 'pet', hate: fighter.petHate || 0 }, { side: 'owner', hate: fighter.hate || 0 }])?.side ?? null;
}

// A mob no one holds (mobHolder) stands until the side's next action, the
// time its next turn comes; that turn costs the fight no action.
function mobStandsUntil(fighter, time) {
    return Math.max(time + 1, Math.min(fighter.readyAt, fighter.summonReadyAt));
}

// The fighter's pet is gone (dead, expired): its hate goes with it, a new one
// is a new cast, its MP and reuse (ensureColdSummon).
function dropSummon(fighter) {
    setPersistedSummon(fighter, null);
    fighter.summon = null;
    fighter.petTarget = null;
    fighter.summonReadyAt = Number.POSITIVE_INFINITY;
    fighter.petHate = 0;
}

// One mob action on a solo fighter's side (a party member left alone too;
// a party's mob strikes by its aggro): it hits whoever holds its hate
// (mobHolder). Returns { action, pet }: pet, the summon took it (a stun or a
// sleep holds its next strike); action null, no one holds the mob, it stands.
// The fighter's own HP is the caller's to lower.
function strikeSide(fighter, mob, mobFight, options) {
    const holder = mobHolder(fighter);
    if (!holder) return { action: null, pet: false };
    if (holder === 'owner') return { action: coldMobAction(mob, mobFight, fighter, options), pet: false };
    const pet = petTarget(fighter);
    const action = coldMobAction(mob, mobFight, pet, options);
    if (pet.readyAt > fighter.summonReadyAt) fighter.summonReadyAt = pet.readyAt;
    fighter.summon.hp = Math.max(0, Number(fighter.summon.hp) - Math.max(0, action.damage));
    if (fighter.summon.hp <= 0) {
        dropSummon(fighter);
        fighter.summonDeaths = Number(fighter.summonDeaths || 0) + 1;
    }
    return { action, pet: true };
}

// The cold adapter of PetTankRule.ownerWaits: skill (null: its weapon) is the
// hit it would strike next. A pet the mob stunned or put to sleep cannot take
// it (the hot SummonControl.canTake); the cold fight has no reach to stop a pet by.
function ownerWaitsForPet(fighter, mob, skill, time) {
    const pet = petTarget(fighter);
    if (!pet || !Number.isFinite(fighter.summonReadyAt) || !PetTankRule.binds(fighter.profile)) return false;
    const onOwner = mobHolder(fighter) === 'owner';
    return PetTankRule.ownerWaits({ petCanTake: pet.readyAt <= time, onOwner, ownerHate: fighter.hate || 0, petHate: fighter.petHate || 0,
        nextHit: TargetMatchup.expectedHit(fighter.profile, mob, skill, fighter.shot),
        petHit: onOwner ? TargetMatchup.expectedHit(fighter.summon, mob) : 0 });
}

function setPersistedSummon(fighter, summon) {
    fighter.state = {
        ...fighter.state,
        stats: {
            ...(fighter.state.stats || {}),
            coldCombat: {
                ...(fighter.state.stats?.coldCombat || {}),
                summon: summon || null
            }
        }
    };
}

// The summon the fighter can cast now (its reuse over, its MP there).
function castableSummon(fighter, timestamp, cooldowns, skills = ColdCombatProfile.summonSkills(fighter.profile)) {
    return skills.find((candidate) => (
        Number(cooldowns[candidate.selfId] || 0) <= timestamp
        && Number(candidate.mp || 0) <= fighter.vitals.mp
    ));
}

function startColdSummon(fighter, timestamp, cooldowns, skills) {
    const skill = castableSummon(fighter, timestamp, cooldowns, skills);
    if (!skill) return false;

    const details = ColdCombatProfile.summonDetails(skill);
    fighter.vitals.mp = Math.max(0, fighter.vitals.mp - Number(skill.mp || 0));
    const totalLifeTime = Math.max(30000, Number(details.totalLifeTime || 1200000));
    const stats = summonNpcStats(fighter, details);
    const summon = {
        ...stats,
        hp: stats.maxHp,
        active: true,
        skillId: Number(skill.selfId),
        expiresAt: timestamp + totalLifeTime
    };
    // Cold actors are bots: preserve the hot C4SkillEffects bot exemption
    // from summon crystal costs. Authored skill ownership, MP and reuse still apply.
    setPersistedSummon(fighter, summon);
    fighter.summon = summon;
    fighter.petHate = 0;
    fighter.summonUses = Number(fighter.summonUses || 0) + 1;
    cooldowns[skill.selfId] = timestamp + Math.max(0, Number(skill.reuse || 0));
    fighter.readyAt = Number(fighter.readyAt || 0) + actionDelayMs(fighter.profile, skill);
    fighter.summonReadyAt = fighter.readyAt + summonAttackDelay(summon);
    return true;
}

function startColdCorpseSummon(fighter, timestamp, cooldowns) {
    if (!BotRoles.isNecromancer(fighter.profile?.classId) || fighter.summon) return false;
    const persisted = persistedSummon(fighter, timestamp);
    if (persisted) {
        const sameActiveSummon = fighter.summon?.active === true
            && Number(fighter.summon.skillId) === Number(persisted.skillId)
            && Number(fighter.summon.expiresAt) === Number(persisted.expiresAt);
        fighter.summon = persisted;
        if (!sameActiveSummon) {
            fighter.summonReadyAt = Number(fighter.readyAt || 0) + summonAttackDelay(persisted);
        }
        return false;
    }
    return startColdSummon(
        fighter,
        timestamp,
        cooldowns,
        ColdCombatProfile.corpseSummonSkills(fighter.profile)
    );
}

// The fighter's pet while it is the saved one and not expired: it stays as
// it is, with the HP its fight left it (strikeSide lowers it, the save gets
// it at the fight's end).
function heldSummon(fighter, timestamp) {
    const summon = fighter.summon, saved = fighter.state.stats?.coldCombat?.summon;
    return summon?.active === true && saved?.active === true && Number(summon.skillId) === Number(saved.skillId)
        && Number(summon.expiresAt) === Number(saved.expiresAt) && Number(saved.expiresAt) > timestamp;
}

// The fighter's pet at its side: the held one or the saved one brought back;
// false without one, a new one is a cast (startColdSummon).
function keepColdSummon(fighter, timestamp) {
    if (heldSummon(fighter, timestamp)) return true;
    const existing = persistedSummon(fighter, timestamp);
    if (existing) {
        fighter.summon = existing;
        fighter.summonReadyAt = Number(fighter.readyAt || 0) + summonAttackDelay(existing);
        return true;
    }
    if (fighter.state.stats?.coldCombat?.summon?.active) setPersistedSummon(fighter, null);
    fighter.summon = null;
    return false;
}

function ensureColdSummon(fighter, timestamp, cooldowns) {
    return !keepColdSummon(fighter, timestamp) && startColdSummon(fighter, timestamp, cooldowns);
}

// The cold adapter of PetTankRule.winsAlone: an owner with no pet and a summon to
// cast, the mob on it. With no pet the cold mob comes on to the owner (mobHolder)
// once the fight is under way: its hate, or the mob its dead pet left wounded; a
// mob not yet met is not on it. The owner's profiles are built once a fight.
function strikesAlone(fighter, mob, mobHp, at) {
    if (!(fighter.hate > 0 || mobHp < mob.maxHp) || !castableSummon(fighter, at, fighter.cooldowns)) return false;
    fighter.ownerProfiles ??= TargetMatchup.coldProfiles(fighter.profile, fighter.state, at, { shot: fighter.shot });
    return PetTankRule.winsAlone({ profiles: fighter.ownerProfiles, hp: fighter.vitals.hp, mp: fighter.vitals.mp, enemy: { ...mob, maxHp: mobHp } });
}

function summonDamage(fighter, mob, rng) {
    const summon = fighter.summon;
    if (!summon?.active || Number(summon.expiresAt || 0) <= Number(fighter.now || 0)) return 0;
    if (!hitSucceeds(summon.accur, mob.evasion, rng)) return 0;
    // A hot servitor hits as a monster does (SummonControl -> Attack.prepareNpcMeleeHit).
    return HitRules.melee(attackerView(summon), defenderView(mob), {}, rng).damage;
}

// Damage of one attack action in a cold fight (PvE or PvP): a spell with its
// magic critical, or a weapon hit (hit roll, critical, spread from the fight
// rng), with the target's vulnerabilities; a skill that spends
// charges hits harder with each charge; a loaded `shot` (loadColdShot) boosts
// it as in hot: a soulshot doubles P.Atk, a spiritshot M.Atk, blessed x4. A
// miss deals 0.
function attackDamage(fighter, selected, target, rng, { vsMob = false, at = 0, shot = null } = {}) {
    const profile = fighter.profile;
    const semantic = selected?.skill ? C4SkillRules.resolve(selected.skill) : {};
    const attacker = attackerView(profile, at, fighter), defender = defenderView(target, at);
    const bow = profile.equipment?.weaponKind === 'Weapon.Bow';
    let damage = 0;
    if (selected?.magic) {
        // A nuke or a drain fails whole by the level-fail roll (hot C4SkillEffects.execute).
        if (HitRules.rollsMagicLevel(semantic, true) && !HitRules.magicLevelLands(semantic, profile.level, target.level, rng)) return 0;
        damage = HitRules.magicSkill(attacker, defender, { power: Math.max(1, selected.power),
            spiritshot: shot?.spiritshot === true, blessedSpiritshot: shot?.blessedSpiritshot === true,
            modifier: coldTargetModifier(fighter, target, semantic, { magic: true, at, vsMob }) }, rng).damage;
    } else if (selected?.skill) {
        // A physical skill never misses (the hot Attack rolls the hit only for
        // a weapon hit); a blow lands by its own chance (HitRules.blowLandChance).
        // The cold fight has no positions: the fighter strikes the mob's face.
        const blow = semantic.skillType === C4SkillRules.BLOW;
        if (blow && !HitRules.blowLands(semantic, { dex: profile.dex, front: true,
            rateMul: ColdCombatProfile.statMultiplier(profile, 'blowRateMul', at, hitSources(fighter, at)) }, rng)) return 0;
        damage = HitRules.physicalSkill(attacker, defender, { power: selected.power || 0,
            blow, soulshot: shot?.soulshot === true, bow,
            skillCritRate: HitRules.physicalSkillCritRate(semantic, profile.str),
            modifier: coldTargetModifier(fighter, target, semantic, { skill: true, at, vsMob }) }, rng).damage;
    } else if (hitSucceeds(profile.accur, target.evasion, rng)) {
        damage = HitRules.melee(attacker, defender, { soulshot: shot?.soulshot === true, bow, spreadRng: rng,
            modifier: coldTargetModifier(fighter, target, semantic, { at, vsMob }) }, rng).damage;
    }
    if (Number(semantic.requires?.charges) > 0) damage *= 0.8 + (0.201 * fighter.charges);
    return damage;
}

// The shot a cold action loads (ColdCombatProfile.actionShot), from the
// fight's supply refilled when its loaded charges ran out; null: no bonus,
// nothing spent.
function loadColdShot(fighter, skill) {
    let shot = fighter.shot;
    if (!shot) return null;
    if (shot.left <= 0) shot = fighter.shot = coldShotSupply(fighter.state, shot.timestamp);
    return ColdCombatProfile.actionShot(shot, skill);
}

// A cast or a skill spends its loaded shot at use, a normal attack only when
// the hit lands (Attack.js). The fight's own inventory copy (mutableCombatState)
// is debited so the next fight of the resolve sees the rest; the resolve then
// debits shotActions x perAction from the stored stock (BotLifeState).
function spendColdShot(fighter) {
    const shot = fighter.shot;
    shot.left -= 1;
    const item = fighter.state.inventory[shot.key];
    item.amount = Number(item.amount) - shot.perAction;
    fighter.shotActions += 1;
}

// One cold bot action, shared by the solo and the party fight: servitor,
// charge expiry, potion, heal, song, charge preparation, then a skill or a
// normal attack on the mob. `allies` are the heal and song targets (only the
// bot itself when solo), `party` switches the class policy to party mode and
// heal help events go to `help` when given. Returns null when the action was
// not an attack, otherwise { skill, damage } for the caller's kill
// bookkeeping (WAITED: it waited for its pet, no action of the fight's budget).
// A killing blow lets a living necromancer among the allies raise a servitor
// from the corpse.
const WAITED = Object.freeze({ waited: true });
function castTurnSkill(fighter, skill, at, counterKey, applyFn, cost = Number(skill.mp || 0)) {
    const shot = loadColdShot(fighter, skill);
    applyFn(shot);
    spendSkill(fighter, skill, at, cost);
    fighter.skillUses += 1;
    if (counterKey) fighter[counterKey] = (fighter[counterKey] || 0) + 1;
    fighter.readyAt += actionDelayMs(fighter.profile, skill, shot?.spiritshot === true);
    if (shot) spendColdShot(fighter);
    return null;
}
function coldBotTurn(fighter, { allies, mob, mobFight = null, mobHp, at, time, rng, party = false, hunt = false, help = null }) {
    const marker = Expedition.memberMarker(fighter.state);
    if (marker?.coreMemberIds) {
        const groupIds = Expedition.groups(marker).find(ids => ids.includes(fighter.state.characterId));
        allies = allies.filter(ally => groupIds.includes(ally.state.characterId));
    }
    fighter.now = at;
    // Alone (no other living ally, a party of one too) the bot fights solo:
    // its class mode, MP price and songs are a solo bot's, as a hot bot
    // alone in its party (BotClassPolicy.modeFor).
    const solo = !allies.some((ally) => ally !== fighter && ally.vitals.hp > 0);
    if (!keepColdSummon(fighter, at) && !(solo && strikesAlone(fighter, mob, mobHp, at))
        && startColdSummon(fighter, at, fighter.cooldowns)) return null;
    expireCharges(fighter, at);
    if (startColdPotion(fighter, time)) {
        fighter.readyAt += 250;
        return null;
    }
    // Alone, the bot heals itself by the solo rule (SoloSelfHeal); in a party by the author's.
    const heal = solo ? coldSoloHeal(fighter, mobHp, time, at)
        : chooseHeal(fighter.profile, allies, fighter.vitals.mp, fighter.cooldowns, at, fighter);
    if (heal) {
        return castTurnSkill(fighter, heal.skill, at, 'heals', (shot) => {
            const hpBefore = fighter.vitals.hp;
            const events = applyAllyHeal(fighter, allies, heal, shot, at);
            if (fighter.pace) fighter.pace.healed += Math.max(0, fighter.vitals.hp - hpBefore);
            if (help) for (const event of events) help.set(`${event.sourceId}:${event.targetId}:${event.type}`, event);
        });
    }
    // A summoner keeps its pet alive, solo or in a party, as the hot one does (PetHealRule).
    const petHeal = coldPetHeal(fighter.profile, fighter.summon, fighter.vitals, fighter.cooldowns, at);
    if (petHeal) {
        fighter.readyAt += castColdPetHeal(fighter.profile, fighter.summon, fighter.vitals, fighter.cooldowns, petHeal, at, fighter);
        fighter.skillUses += 1;
        fighter.petHeals = Number(fighter.petHeals || 0) + 1;
        return null;
    }
    const training = hunt && !solo;
    const recharge = training && PartyHuntMana.recharge(fighter, allies, at, withinSkillRadius);
    if (recharge) {
        return castTurnSkill(fighter, recharge.skill, at, 'recharges', () => { recharge.target.vitals.mp += recharge.amount; });
    }
    const music = chooseMusicAction(fighter, allies, at, { solo, hunt: training, mob });
    if (music) {
        return castTurnSkill(fighter, music.skill, at, 'musicUses', () => applyMusicAction(fighter, music, at), music.cost);
    }
    const chargeSkill = chooseChargeSkill(fighter.profile, fighter.vitals.mp, fighter.cooldowns, at, fighter.charges,
        { hp: fighter.vitals.hp, mob, mobHp, party: party && !solo, summon: fighter.summon });
    if (chargeSkill) {
        return castTurnSkill(fighter, chargeSkill, at, null, () => addCharges(fighter, 1, C4SkillRules.resolve(chargeSkill).maxCharges, at));
    }

    if (ColdSoulCrystal.tryCast(fighter, mob, mobHp, at)) return null;
    const profile = fighter.profile;
    const selected = chooseSkill(profile, fighter.vitals.hp, fighter.vitals.mp, fighter.cooldowns, at, fighter.charges, rng,
        { mob, mobHp, party: party && !solo, hunt: training, summon: fighter.summon });
    const skill = selected?.skill || null;
    // Its pet tanks a solo fight (PetTankRule): the owner waits for the pet's
    // next hit. Its heals above stay free.
    if (solo && ownerWaitsForPet(fighter, mob, skill, time)) {
        fighter.readyAt = fighter.summonReadyAt;
        fighter.petWaits = Number(fighter.petWaits || 0) + 1;
        return WAITED;
    }
    // A bow shot costs its MP (C4WeaponSA.expectedBowMp), as a player's does;
    // below it no shot leaves (hot BowResources.consume): the bot stands until
    // its standing regeneration pays the shot (ColdRest), then shoots.
    const bowMp = skill ? 0 : Number(profile.equipment?.bowMp) || 0;
    if (bowMp > fighter.vitals.mp) {
        const perMs = coldRestRegenPerTick(fighter.state, { profile, standing: true, timestamp: at }).mp / Formulas.REGEN_TICK_MS;
        fighter.readyAt += perMs > 0 ? Math.ceil((bowMp - fighter.vitals.mp) / perMs) : actionDelayMs(profile, null);
        if (perMs > 0) fighter.vitals.mp = bowMp;
        countHitRule('bow_mp_wait');
        return null;
    }
    const shot = loadColdShot(fighter, skill);
    let damage = attackDamage(fighter, selected, mob, rng, { vsMob: true, at, shot });
    // An area skill hits every mob of a pull, each for the full hit.
    const struck = skill && Number(mob.pull) > 1 && C4SkillRules.hitsArea(C4SkillRules.resolveCached(skill)) ? Number(mob.pull) : 1;
    if (damage > 0) damage = afterBotHit(fighter, { skill, shot, damage, struck }, mob, mobFight, mobHp, { time, at, rng });
    // A missed normal attack deals 0 and keeps its soulshot.
    if (shot && (skill || damage > 0)) spendColdShot(fighter);
    fighter.vitals.mp -= bowMp;
    if (skill) {
        settleCharges(fighter, C4SkillRules.resolve(skill), at);
        spendSkill(fighter, skill, at);
        fighter.skillUses += 1;
    }
    fighter.readyAt += actionDelayMs(profile, skill, shot?.spiritshot === true);
    if (mobHp - Math.max(0, damage) <= 0) {
        const necromancer = allies.find((ally) => (
            ally.vitals.hp > 0
            && BotRoles.isNecromancer(ally.profile?.classId)
            && !ally.summon
        ));
        if (necromancer) startColdCorpseSummon(necromancer, at, necromancer.cooldowns);
    }
    return { skill, damage, struck };
}

// What a bot's landed hit on a cold monster does beyond its damage, as the
// hot hit does: a lethal strike leaves the struck mob at 1 HP
// (HitRules.lethalStrike; never on a raid boss); a drain heals the caster
// (Formulas.calcDrainHeal, Vampiric Claw) and a normal hit, not a bow's,
// steals life (absorbDam: a weapon SA, Vampiric Rage; HitRules.absorbedHp),
// each of the HP the struck mob had; the monster redirects its reflectDam
// share of normal melee hits; a damage+effect or drain
// skill's effect may land (ColdMobAction.landOnMob). The mobs of a pull share
// one HP pool: the struck one holds what is left over whole mobs. Returns the
// damage after a lethal strike.
function afterBotHit(fighter, { skill, shot, damage, struck }, mob, mobFight, mobHp, { time, at, rng }) {
    const profile = fighter.profile, vitals = fighter.vitals;
    const pull = Math.max(1, Number(mob.pull) || 1), oneMaxHp = mob.maxHp / pull;
    const oneHp = mobHp - Math.max(0, Math.ceil(mobHp / oneMaxHp) - 1) * oneMaxHp;
    const semantic = skill ? C4SkillRules.resolveCached(skill) : null;
    if (semantic?.lethal) {
        const strike = HitRules.lethalStrike(semantic, { level: profile.level },
            { level: mob.level, hp: oneHp, maxHp: oneMaxHp, guarded: mob.boss === true || mob.raidBossMaxHp != null }, skill.level, rng);
        if (strike) {
            damage = Math.max(damage, oneHp - strike.hp);
            countHitRule('lethal');
        }
    }
    if (!skill && mob.reflectDam > 0) {
        const hit = HitRules.meleeReflection(damage, mob.reflectDam, oneMaxHp, profile.equipment?.weaponKind === 'Weapon.Bow');
        damage = hit.damage;
        if (hit.reflected > 0) {
            vitals.hp = Math.max(0, vitals.hp - struck * hit.reflected);
            countHitRule('reflect');
        }
    }
    const hpDamage = Math.min(damage, oneHp);
    if (semantic?.skillType === C4SkillRules.DRAIN) {
        vitals.hp = Math.min(vitals.maxHp, vitals.hp + struck * Formulas.calcDrainHeal({ damage, targetHp: oneHp,
            absorbPart: semantic.absorbPart, absorbAbs: semantic.absorbAbs }));
        countHitRule('drain');
    } else if (!skill && vitals.hp > 0 && profile.equipment?.weaponKind !== 'Weapon.Bow') {
        const stolen = HitRules.absorbedHp(ColdCombatProfile.hitStatAdd(fighter, 'absorbDam', at), hpDamage, vitals.hp, vitals.maxHp);
        vitals.hp += stolen;
        if (stolen > 0) countHitRule('life_steal');
    }
    if (skill && mobFight && landOnMob(mob, mobFight, skill, { level: profile.level, mAtk: profile.mAtk, soulshot: shot?.soulshot === true,
        spiritshot: shot?.spiritshot === true, blessedSpiritshot: shot?.blessedSpiritshot === true,
        characterId: fighter.state?.characterId ?? null }, time, rng, struck)) countHitRule('effect_landed');
    return damage;
}

// cold_fight:<rule>: how often the cold fight meets a hot rule it rolls
// (lethal, drain, life_steal, reflect, effect_landed, bow_mp_wait); only while diagnostics count.

// What a fight's danger moment weighs, from the bot's packet (DangerRule); null
// before its first decision, as a hot body's first ticks (the retreat rule then).
function coldDangerPrice(stats) {
    const deathHours = Packet.deathHours(stats?.dangerPrice), riskWeight = Packet.riskWeight(stats?.dangerPrice);
    const moneyPrice = Number(Packet.moneyPrice(stats?.money));
    return deathHours >= 0 && moneyPrice > 0 ? { deathHours, riskWeight, moneyPrice } : null;
}

// A slice's end is the cold fight's one look at its danger, where the hot bot
// looks each tick (HuntingState, DangerMoment.take), by the same rule: the
// moment at the HP left against the mob's HP left; without a price the retreat
// rule (RestPolicy.needsRetreat). Returns 'flee', after a bottle 'drank', else
// null: the fight goes on. A flight needs a mob it can outrun, and a bot one
// last strike from the kill stays for it (BotEmergencyFinisher). profiles: the
// fight's matchup profiles, its pet replaced by the one beside it now.
function coldDangerMoment(fighter, mob, mobHp, { profiles, time, at, rng }) {
    const { profile: bot, vitals, state } = fighter;
    const { hp, maxHp, mp, maxMp } = vitals;
    fighter.now = at;
    const canEscape = DangerRule.chaseMs(bot.runSpd, mob.runSpd) !== null;
    const price = hp < maxHp ? coldDangerPrice(state.stats) : null;
    let moment = null;
    if (price) {
        const owners = TargetMatchup.ownersAtVitals(profiles, hp, mp);
        const pet = TargetMatchup.servitorProfile(bot, { ...state, vitals, stats: { ...state.stats,
            coldCombat: { ...state.stats?.coldCombat, cooldowns: fighter.cooldowns, ...(fighter.summon ? { summon: fighter.summon } : {}) } } }, at);
        const bottle = coldBottleFree(fighter) ? HealingPotionStock.selectPotion(state.inventory, hp, maxHp, state, { dangerMoment: true }) : null;
        moment = DangerRule.moment({ profiles: pet ? [...owners, pet] : owners, enemy: { ...mob, maxHp: mobHp, engaged: true },
            hp, maxHp, mp, maxMp, level: bot.level, classId: bot.classId, canEscape,
            potion: bottle ? { heal: bottle.heal, price: HealingPotionStock.purchasePotionFor(state).price } : null,
            ...price, botId: state.characterId, targetId: mob.selfId });
        if (moment && Diagnostics.active()) Diagnostics.count('danger_moment', moment.action, 'cold');
    }
    if (moment?.action === 'drink') {
        startColdPotion(fighter, time, { dangerMoment: true });
        // The bottle's ticks pass with the slice's quiet tail, as a survivor's (resolveFight).
        applyColdPotionTicks(fighter, Number.MAX_SAFE_INTEGER);
        fighter.readyAt += 250;
        return 'drank';
    }
    if (!(moment ? moment.action === 'flee' : RestPolicy.needsRetreat(state, hp / maxHp, mp / maxMp)) || !canEscape) return null;
    const next = chooseSkill(bot, hp, mp, fighter.cooldowns, at, fighter.charges, rng, { mob, mobHp, summon: fighter.summon })?.skill || null;
    if (DangerRule.finishes(mobHp, TargetMatchup.expectedHit(bot, mob, next, fighter.shot), actionDelayMs(bot, next))) return null;
    if (Diagnostics.active()) Diagnostics.count('cold_fight', 'flee', moment ? 'moment' : 'retreat_rule');
    return 'flee';
}

function packDots(dots) {
    if (!dots?.length) return { keys: EMPTY_STR, f64: EMPTY_F64 };
    const n = dots.length, keys = new Array(n), f64 = new Float64Array(n * 4);
    for (let i = 0; i < n; i++) {
        const d = dots[i], o = i * 4;
        keys[i] = String(d.key || ''); f64[o] = Number(d.next) || 0; f64[o + 1] = Math.max(0, Number(d.left) || 0);
        f64[o + 2] = Math.max(0, Number(d.damage) || 0); f64[o + 3] = Math.max(1, Number(d.intervalMs) || 3000);
    }
    return { keys, f64 };
}
function unpackDots(keys, f64) {
    const out = [];
    for (let i = 0; i < keys.length; i++) {
        const o = i * 4;
        out.push({ key: keys[i], next: f64[o], left: f64[o + 1], damage: f64[o + 2], intervalMs: f64[o + 3] });
    }
    return out;
}
function nextStatBoundary(effects, at, timestamp) {
    let earliest = at + GameTime.msUntilTransition(at);
    for (const e of effects || []) {
        const end = Number(e?.expiresAt);
        if (end > at && end < earliest) earliest = end;
    }
    const dt = earliest - timestamp;
    return dt > (at - timestamp) ? dt : Infinity;
}
function packMobResists(pairs, profile, at, sources, scratch, useLocal) {
    const n = pairs.length;
    if (!n) return EMPTY_F64;
    const out = !useLocal && n <= scratch.length ? scratch.subarray(0, n) : new Float64Array(n);
    for (let i = 0; i < n; i += 2) {
        out[i] = ColdCombatProfile.statAdd(profile, pairs[i], at, sources);
        out[i + 1] = ColdCombatProfile.statMultiplier(profile, pairs[i + 1], at, sources);
    }
    return out;
}
function packSoloConfig(bundle, fighter, mob, mobFight, timestamp, fightLimitMs, maxActions, at, resistPairs, cf, ci, vf, useLocal) {
    const bot = fighter.profile, { cached, modeData } = bundle, bow = bot.equipment?.weaponKind === 'Weapon.Bow';
    const mobBow = mob.weaponKind === 'Weapon.Bow', sources = hitSources(fighter, at);
    const mobWpnIdx = VULN_INDEX[HitRules.weaponVulnStat(String(mob.weaponKind || ''), '', false)] || 0;
    const raceStat = HitRules.raceStat(mob.race), bowMp = Number(bot.equipment?.bowMp) || 0;
    const sum = fighter.summon?.active && Number(fighter.summon.hp) > 0 ? fighter.summon : null;
    writeMergedView(cf, 0, attackerView(bot, at, fighter), defenderView(bot, at, fighter));
    if (sum) writeMergedView(cf, 12, attackerView(sum), defenderView(sum)); else cf.fill(0, 12, 24);
    cf.set([timestamp, fightLimitMs, nextStatBoundary(bot.effects, at, timestamp), knownFightNum(bot.accur), knownFightNum(bot.evasion),
        Number(bot.level) || 1, Number(bot.str) || 1, Number(fighter.vitals.maxHp) || 1, Number(fighter.vitals.maxMp) || 0,
        cached.atkSpd, cached.castSpd, cached.normalAttackMs, modeData.reserveRatio, modeData.defensiveReserveRatio,
        modeData.sitsForMana ? cached.seatedMpPerMs() : 0, bowMp,
        bowMp > 0 ? coldRestRegenPerTick(fighter.state, { profile: bot, standing: true, timestamp: at }).mp / Formulas.REGEN_TICK_MS : 0,
        mob.undead === true ? ColdCombatProfile.statMultiplier(bot, 'pAtkUndeadMul', at, sources) : 1,
        raceStat ? ColdCombatProfile.statMultiplier(bot, raceStat, at, sources) : 1,
        ColdCombatProfile.statMultiplier(bot, 'blowRateMul', at, sources), bow ? 0 : ColdCombatProfile.hitStatAdd(fighter, 'absorbDam', at),
        mobBow ? 0 : ColdCombatProfile.hitStatAdd(fighter, 'reflectDam', at), ColdCombatProfile.statMultiplier(bot, 'gainHpMul', at, sources),
        HealingPotionStock.useThreshold(fighter.state), Number(mob.level) || 1, Number(mob.maxHp) || 1, Math.max(1, Number(mob.pull) || 1),
        BotPullEstimate.packOf(mob), Number(mob.atkRadius), Number(mob.runSpd) || 0, Number(mobFight.maxMp) || 0, Number(mobFight.revMp) || 0,
        Number(mob.basePDef) || 0, Number(mob.baseMDef) || 0, sum ? knownFightNum(sum.accur) : 0, sum ? knownFightNum(sum.evasion) : 0,
        sum ? Number(sum.level) || 1 : 1, sum ? Number(sum.maxHp) || 0 : 0, sum ? summonAttackDelay(sum) : 1000,
        sum ? Number(sum.expiresAt || 0) : 0, sum && !mobBow ? ColdCombatProfile.hitStatAdd({ profile: sum }, 'reflectDam', at) : 0,
        Number(bot.runSpd) || 1], 24);
    const crystalRule = !fighter.soulCrystalMark && fighter.state.stats?.soulCrystalQuest
        ? require('../../Items/SoulCrystalProgression').catalog.npcs[mob.selfId] : null;
    const aiCode = mobFight.aiCode ?? (CHOICE_AI_CODE[mobFight.aiType] || 0), expAi = CHOICE_AI_CODE[mob.aiType] ?? 255;
    ci.set([maxActions | 0, cached.roleCode | 0, cached.weaponMask | 0, cached.weaponVulnIdx | 0, (mobFight.npcId || 0) | 0,
        (mobWpnIdx | (aiCode << 8) | (expAi << 16)) | 0,
        ((bow ? 1 : 0) | (cached.usesCasterWeapon ? 2 : 0) | (modeData.sitsForMana ? 4 : 0) | (modeData.isServitor ? 8 : 0)
        | (bundle.hasSummonSkills ? 16 : 0) | (bundle.hasPetHealSkills ? 32 : 0) | (bundle.hasMusicSkills || ColdClassPolicy.select !== ColdClassPolicy.DEFAULT_SELECT ? 64 : 0)
        | (bundle.petTankBinds ? 128 : 0) | (crystalRule && crystalRule.maxStage <= 10 ? 256 : 0) | (mobBow ? 512 : 0)
        | (mob.boss === true || mob.raidBossMaxHp != null ? 1024 : 0) | (mob.undead === true ? 2048 : 0)
        | (mob.raidBossMaxHp != null ? 4096 : 0) | (mobFight.hasSkills ? 8192 : 0)) | 0, 0, 0, 0, 0, 0, 0, 0]);
    const inv = fighter.state.inventory;
    if (inv) {
        let seen = 0;
        for (const k in inv) {
            const item = inv[k], idx = SOLO_POTION_IDS.indexOf(Number(item?.selfId));
            if (idx >= 0 && !(seen & (1 << idx))) { seen |= 1 << idx; if (Number(item.amount) > 0) ci[7 + idx] = Number(item.amount) | 0; }
        }
    }
    for (let i = 0; i < 9; i++) {
        vf[i] = ColdCombatProfile.npcVulnerability(mob, VULN_STAT_LIST[i]);
        vf[9 + i] = !mobFight.hasSkills && i !== mobWpnIdx - 1 ? 1 : ColdCombatProfile.statMultiplier(bot, VULN_STAT_LIST[i], at, sources);
        vf[18 + i] = !sum || (!mobFight.hasSkills && i !== mobWpnIdx - 1) ? 1 : ColdCombatProfile.statMultiplier(sum, VULN_STAT_LIST[i], at);
    }
    const tr = bundle.effectSkillTraits, nTr = tr.length;
    const botSkillMobRes = nTr ? (!useLocal && nTr <= sBotRes.length ? sBotRes.subarray(0, nTr) : new Float64Array(nTr)) : EMPTY_F64;
    for (let i = 0; i < nTr; i++) botSkillMobRes[i] = ColdCombatProfile.npcTraitResist(mob, tr[i]);
    return { botSkillMobRes, mobBotRes: packMobResists(resistPairs, bot, at, sources, sMobBotRes, useLocal),
        mobPetRes: sum ? packMobResists(resistPairs, sum, at, undefined, sMobPetRes, useLocal) : EMPTY_F64 };
}
function packFightState(fighter, mob, mobFight, sf, si, id, petId, time, mobHp, mobReadyAt, mobFar) {
    sf.fill(0); si.fill(0);
    writeMergedView(sf, 0, attackerView(mob), defenderView(mob));
    sf.set([time, fighter.vitals.hp, fighter.vitals.mp, fighter.readyAt, mobHp, mobReadyAt, mobFar, knownFightNum(mob.accur),
        knownFightNum(mob.evasion), Number(mob.atkSpd) || 0, Number(mob.castSpd) || 0, Number(mob.reflectDam) || 0,
        Number(mobFight.mp) || 0, Number(mobFight.mpAt) || 0, Number(mobFight.lastDebuffAt), Number(mobFight.heldUntil) || 0,
        Number(mobFight.held.disabled[id]) || 0, Number(mobFight.held.rooted[id]) || 0, Number(mobFight.held.silenced[id]) || 0,
        Number(mobFight.held.disabled[petId]) || 0, Number(mobFight.held.rooted[petId]) || 0, Number(mobFight.held.silenced[petId]) || 0,
        fighter.summon && fighter.petTarget?.profile === fighter.summon ? Number(fighter.petTarget.readyAt) || 0 : 0, Number(fighter.chargeExpiresAt) || 0, Number(fighter.hate) || 0, Number(fighter.petHate) || 0,
        fighter.summon?.active ? Number(fighter.summon.hp) || 0 : 0, Number(fighter.summonReadyAt)], 12);
    if (fighter.potionHot) { sf.set([fighter.potionHot.heal, fighter.potionHot.intervalMs, fighter.potionHot.nextAt], 41); si[9] = fighter.potionHot.remaining | 0; }
    si[13] = fighter.summon?.active && Number(fighter.summon.hp) > 0 ? 4 : 0;
    const cdKeys = mobFight.hasSkills ? Object.keys(mobFight.cooldowns) : EMPTY_STR;
    return {
        mCdIds: cdKeys.length ? Uint32Array.from(cdKeys, k => Number(k) >>> 0) : EMPTY_U32,
        mCdUntils: cdKeys.length ? Float64Array.from(cdKeys, k => Number(mobFight.cooldowns[k]) || 0) : EMPTY_F64,
        mBuffs: mobFight.hasSkills && mobFight.buffs.size > 0 ? [...mobFight.buffs] : EMPTY_STR,
        bDots: packDots(fighter.dots)
    };
}
function flushSoloDiagnostics(si, diagRole) {
    if (!Diagnostics.active()) return;
    for (let i = 0; i < 6; i++) if (si[16 + i] > 0) Diagnostics.count('cold_fight', 'rule', RULE_NAMES[i], si[16 + i]);
    if (si[22] > 0) Diagnostics.count('mana_price', 'rejected', diagRole, si[22]);
    for (let i = 0; i < 7; i++) {
        if (si[23 + i] > 0) Diagnostics.count('cold_mob', 'skill', MOB_KIND_NAMES[i], si[23 + i]);
        if (si[30 + i] > 0) Diagnostics.count('cold_mob', 'landed', MOB_KIND_NAMES[i], si[30 + i]);
    }
}
function syncMobFightBack(mob, mobFight, sf, si, dyn, id, petId) {
    if (si[13] & 1) {
        Object.assign(mob, { pAtk: sf[0], pDef: sf[3], mAtk: sf[2], mDef: sf[4], mCritRate: sf[8],
            accur: sf[19], evasion: sf[20], atkSpd: sf[21], castSpd: sf[22], reflectDam: sf[23] });
        ColdCombatProfile.forgetViews(mob);
    }
    Object.assign(mobFight, { mp: sf[24], mpAt: sf[25], lastDebuffAt: sf[26], heldUntil: sf[27], cooldowns: {},
        buffs: new Set(dyn.mobBuffs), dots: unpackDots(dyn.mobDotKeys, dyn.mobDotF64) });
    for (let i = 0; i < dyn.mobCdIds.length; i++) mobFight.cooldowns[dyn.mobCdIds[i]] = dyn.mobCdUntils[i];
    const h = mobFight.held;
    if (sf[28] > 0) h.disabled[id] = sf[28]; if (sf[29] > 0) h.rooted[id] = sf[29]; if (sf[30] > 0) h.silenced[id] = sf[30];
    if (sf[31] > 0) h.disabled[petId] = sf[31]; if (sf[32] > 0) h.rooted[petId] = sf[32]; if (sf[33] > 0) h.silenced[petId] = sf[33];
}
function syncSummonBack(fighter, sf, si) {
    if (si[13] & 8) dropSummon(fighter);
    else if (fighter.summon?.active) {
        fighter.summon.hp = sf[38]; fighter.summonReadyAt = sf[39];
        const pt = sf[34] > 0 ? petTarget(fighter) : fighter.petTarget;
        if (pt && pt.profile === fighter.summon) pt.readyAt = sf[34];
    }
}
function runColdFleeNative(ws, bundle, fighter, mob, mobFight, resistPairs, { time, mobReadyAt, mobFar, timestamp, rng, mobHp }) {
    const id = fighter.state?.characterId, petId = `pet:${id ?? ''}`, chaseMs = DangerRule.chaseMs(fighter.profile.runSpd, mob.runSpd);
    const useLocal = fightScratchBusy;
    if (!useLocal) fightScratchBusy = true;
    try {
        const cf = useLocal ? new Float64Array(66) : sCfgF64, ci = useLocal ? new Int32Array(14) : sCfgI32;
        const vf = useLocal ? new Float64Array(27) : sVulnsF64, sf = useLocal ? new Float64Array(55) : sStateF64, si = useLocal ? new Int32Array(38) : sStateI32;
        const { mobBotRes, mobPetRes } = packSoloConfig(bundle, fighter, mob, mobFight, timestamp, 0, 0, timestamp + time, resistPairs, cf, ci, vf, useLocal);
        const { mCdIds, mCdUntils, mBuffs, bDots } = packFightState(fighter, mob, mobFight, sf, si, id, petId, time, mobHp, mobReadyAt, mobFar);
        const dyn = ws.runColdFlee(ws.coldWorld, cf, ci, vf, mobBotRes, mobPetRes, sf, si, mCdIds, mCdUntils, mBuffs, bDots.keys, bDots.f64, chaseMs, customFightRng(rng));
        fighter.vitals.hp = sf[13]; fighter.readyAt = sf[15]; fighter.summonActions += si[5]; fighter.summonDeaths = (fighter.summonDeaths || 0) + si[6];
        fighter.potionHot = si[9] > 0 ? { heal: sf[41], remaining: si[9], intervalMs: sf[42], nextAt: sf[43] } : null;
        fighter.dots = unpackDots(dyn.botDotKeys, dyn.botDotF64);
        syncSummonBack(fighter, sf, si);
        flushSoloDiagnostics(si, bundle.modeData.classProfile.role || 'unknown');
        return { runMs: sf[54], taken: sf[48], spellTaken: sf[49], petTaken: sf[50], mobHp: sf[16] };
    } finally { if (!useLocal) fightScratchBusy = false; }
}

function countHitRule(rule) {
    if (Diagnostics.active()) Diagnostics.count('cold_fight', 'rule', rule);
}

// The mob a fight meets, one rule for a solo fight and a party's (resolveFight,
// resolvePartyFight): the whole pull its pick rolled (ColdCombatProfile.npcForSpot
// with pull; the target, its helpers and the aggressive mobs near it come
// together, in C4 as in the hot world) as one view (BotPullEstimate.pullView),
// its mobs standing together by the share of the hunters' damage by area
// skills: the share given (a solo readiness read at the bot's vitals), else
// the hunters' survival read of that pull (TargetMatchup.soloSurvival).
function pulledMob(picked, profiles, areaShare = null) {
    const pull = Number(picked.pull) || 1;
    if (!(pull > 1)) return picked;
    const share = areaShare ?? (profiles?.length
        ? Number(TargetMatchup.soloSurvival(profiles, BotPullEstimate.pullView(picked, pull)).areaShare) || 0 : 0);
    return BotPullEstimate.pullView(picked, pull, share);
}

// roundProfiles: the solo round's matchup profiles (resolveSolo), so its
// fights read one set of species verdicts (they are kept per profile array);
// without them the fight builds its own. round: the solo round's carry
// (resolveSolo; {} at its start), so its fights share one setup: the
// inventory copy they spend from (with the shot supply drawn from it), the
// fight profile while it holds (ColdCombatProfile.heldFightProfile) and its
// hits' stat sources; each fight leaves its own there. scanOnly: the target scan
// alone (the mob and the bot's readiness for it, as hot reads them at its target
// scan, before its walk), returned as { target } or a refusal; target: that scan's
// answer, which the fight then takes instead of scanning again.
function resolveFight({ state, spot, targetNpcId = 0, rng, timestamp = Date.now(), fightLimitMs = 12000, maxActions = 48,
    roundProfiles = null, round = null, scanOnly = false, target = null }) {
    const fightState = mutableCombatState(state, round);
    let bot;
    if (round) {
        round.held = ColdCombatProfile.heldFightProfile(fightState, timestamp, round.held || null, botCombatStats);
        bot = round.held.profile;
    } else {
        bot = botCombatStats(fightState, timestamp);
    }
    const encounterKey = PveEncounter.key([state], spot);
    const pending = PveEncounter.read(state.stats?.pveEncounter, encounterKey, timestamp);
    const shot = round?.inventory && fightState.inventory === round.inventory && round.shot !== undefined ? round.shot
        : coldShotSupply(fightState, timestamp);
    const matchupProfiles = pending ? null : roundProfiles || TargetMatchup.coldProfiles(bot, fightState, timestamp, { shot });
    // A continued fight's mob is the fight's own copy: its self buffs
    // (ColdMobAction.buffColdMob) reach the save only with the slice's mobFight.
    const picked = target?.picked || (pending?.mob && { ...pending.mob }) || ColdCombatProfile.npcForSpot(spot, rng, { preferredNpcId: targetNpcId,
        ...soloPickOptions(state), pull: true, matchupProfiles }) || {
        level: Number(spot.avgLevel || bot.level), maxHp: Math.max(1, Number(spot.mob?.hp || 1)),
        pAtk: Math.max(1, Number(spot.mob?.damage || 1)), pAtkRnd: 0, pDef: 1, mDef: 1,
        accur: 1, evasion: 0, critical: 0, atkSpd: 253, mAtk: 1, castSpd: 333
    };
    if (picked.avoided) return { avoided: true, reason: picked.reason };
    // Readiness keeps the margin the spawn-group verdict gave the rolled pull
    // (a size of the group's mix the hunter survives); helpers, aggressive
    // neighbours and minions beyond it come regardless.
    // The share of the bot's damage by area skills: a pull it wears down
    // together keeps its mobs standing together (BotPullEstimate.pullView).
    let areaShare = target?.areaShare || 0, petNear = target?.petNear || null;
    if (!target && !pending && !picked.aggressiveInterruption) {
        // A full-health route verdict cannot admit the next mob after a win
        // depleted the owner. Keep the same damage margin with the HP/MP that
        // remain now; pending fights and aggressive interruptions still run.
        // The pet is the one beside the bot now (TargetMatchup.servitorProfile:
        // alive with the HP it has left, or one to raise), not the round's.
        petNear = TargetMatchup.servitorProfile(bot, state, timestamp);
        const readiness = EncounterReadiness.evaluateAtVitals(
            matchupProfiles,
            state.vitals?.hp ?? Infinity,
            state.vitals?.mp ?? Infinity,
            petNear,
            picked,
            Number(picked.usualPull) || 1
        );
        areaShare = Number(readiness.survival.areaShare) || 0;
        // Below its rest line a bot sits whatever the mob, as it would after a fight.
        const now = { hp: state.vitals?.hp ?? bot.maxHp, maxHp: bot.maxHp, mp: state.vitals?.mp ?? bot.maxMp, maxMp: bot.maxMp };
        const combat = state.stats?.coldCombat;
        if (!readiness.ready || needsRest(state, now, { pet: coldPetView(bot, combat?.summon, now, combat?.cooldowns, timestamp) })) {
            return { avoided: true, needsRest: true, reason: 'solo_recovery_needed' };
        }
    }
    if (scanOnly) return { target: { picked, areaShare, petNear } };
    const vitals = {
        hp: clamp(Number(state.vitals?.hp ?? bot.maxHp), 0, bot.maxHp),
        mp: clamp(Number(state.vitals?.mp ?? bot.maxMp), 0, bot.maxMp),
        maxHp: bot.maxHp, maxMp: bot.maxMp
    };
    const soloFighter = buildColdFighter(state, timestamp, null, {
        state: fightState, profile: bot, role: BotRoles.combatRoleFor(fightState), vitals,
        readyAt: Number(pending?.botReadyAt || 0), soulCrystalMark: pending?.soulCrystalMark || null, shot,
        // Its hate and its pet's on the mob (mobHolder); one the mob came at
        // first (an aggressive interruption) has engaged the bot.
        hate: Number(pending?.ownerHate ?? (picked.aggressiveInterruption ? NpcHate.ENGAGE_HATE : 0)),
        petHate: Number(pending?.petHate || 0),
        // A monster's damage over time still running from the last slice (ColdMobAction.addDot).
        dots: (pending?.botDots || []).map((dot) => ({ ...dot })), statSources: round?.statSources || null
    });
    const allies = [soloFighter];
    let mobReadyAt = Number(pending?.mobReadyAt || 0);
    let time = 0;
    // A pull is counted once, when its fight starts; a continued fight keeps its saved view.
    // A won fight reports the kills it paid (`killsPaid`) for the spot share.
    const mob = pending ? picked : pulledMob(picked, matchupProfiles, picked.aggressiveInterruption ? null : areaShare);
    // The bot that pulls a melee monster strikes while it closes in; one that
    // came at the bot first (an aggressive interruption) strikes at once. A
    // pet takes the mob where it stands: the mob walks only when it first
    // turns on the owner (mobFar: the rest of that walk, fight time).
    let mobFar = Number(pending?.mobFar || 0);
    if (!pending && !picked.aggressiveInterruption) {
        if (petNear) mobFar = ColdCombatProfile.openingMs(bot, mob);
        else mobReadyAt = ColdCombatProfile.openingMs(bot, mob);
    }
    const mobFight = coldMobFight(mob, pending?.mobFight);
    const pullMobs = pending ? 0 : Number(picked.pull || 1);
    let areaPullHits = 0;
    let mobHp = pending?.hp ?? mob.maxHp;
    let actions = 0;
    let overhitContext = null;
    // The mob's damage to the bot before any heal (the spot table's damage taken per kill).
    let taken = 0, spellTaken = 0, petTaken = 0;

    const ws = WorldDataNative.current();
    const resistPairs = mobFight.hasSkills && mobFight.npcId > 0 ? ws.world.npcColdResistPairs(mobFight.npcId) : EMPTY_STR;
    const id = state.characterId, petId = `pet:${id ?? ''}`;
    let hasUnloadedSaved = Boolean(state.stats?.coldCombat?.summon?.active);
    let bundle = ColdClassPolicy.coldFightProfile(soloFighter.profile);
    const useLocal = fightScratchBusy;
    if (!useLocal) fightScratchBusy = true;
    try {
        const cf = useLocal ? new Float64Array(66) : sCfgF64, ci = useLocal ? new Int32Array(14) : sCfgI32;
        const vf = useLocal ? new Float64Array(27) : sVulnsF64, sf = useLocal ? new Float64Array(55) : sStateF64, si = useLocal ? new Int32Array(38) : sStateI32;
        for (;;) {
            bundle = ColdClassPolicy.coldFightProfile(soloFighter.profile);
            const { botSkillMobRes, mobBotRes, mobPetRes } = packSoloConfig(bundle, soloFighter, mob, mobFight, timestamp, fightLimitMs, maxActions, timestamp + time, resistPairs, cf, ci, vf, useLocal);
            const selfIds = bundle.cached.skillSelfIds, nSk = selfIds.length;
            const botCds = nSk ? (!useLocal && nSk <= sBotCds.length ? sBotCds.subarray(0, nSk) : new Float64Array(nSk)) : EMPTY_F64;
            for (let i = 0; i < nSk; i++) botCds[i] = Number(soloFighter.cooldowns[selfIds[i]] || 0);
            let hots = null, hotsBuf = EMPTY_F64;
            for (const e of soloFighter.profile.effects || []) {
                if (e?.hot && Number.isFinite(e.hot.nextAt) && e.hot.intervalMs > 0) (hots ||= []).push(e);
            }
            if (hots) {
                hotsBuf = new Float64Array(hots.length * 5);
                for (let i = 0; i < hots.length; i++) {
                    const e = hots[i];
                    hotsBuf.set([Number(e.hot.heal || 0), Number(e.hot.count || 0), e.hot.intervalMs, e.hot.nextAt, Number(e.expiresAt || 0)], i * 5);
                }
            }
            const { mCdIds, mCdUntils, mBuffs, bDots } = packFightState(soloFighter, mob, mobFight, sf, si, id, petId, time, mobHp, mobReadyAt, mobFar);
            const mDots = packDots(mobFight.dots), initPotUntil = coldPotionRuns(soloFighter), prevShots = soloFighter.shotActions, sh = soloFighter.shot;
            sf[40] = initPotUntil;
            if (soloFighter.pace) sf.set([soloFighter.pace.at, soloFighter.pace.hp, soloFighter.pace.mobHp, soloFighter.pace.healed], 44);
            sf.set([taken, spellTaken, petTaken], 48);
            si.set([actions | 0, soloFighter.charges | 0, sh ? sh.left | 0 : 0,
                !sh || sh.left <= 0 ? 0 : sh.soulshot ? 1 : sh.blessedSpiritshot ? 3 : 2,
                prevShots | 0, soloFighter.summonActions | 0, (soloFighter.summonDeaths || 0) | 0, soloFighter.potionsUsed | 0]);
            si.set([soloFighter.skillUses | 0, soloFighter.heals | 0, areaPullHits | 0,
                (si[13] | (hasUnloadedSaved ? 2 : 0) | (soloFighter.pace ? 16 : 0) | (sh && sh.left <= 0 ? 64 : 0)) | 0, -1], 10);
            const dyn = ws.runSoloFight(ws.coldWorld, bundle.nativeBotSkills, cf, ci, vf, botSkillMobRes, mobBotRes, mobPetRes,
                sf, si, botCds, mCdIds, mCdUntils, mBuffs, hotsBuf, bDots.keys, bDots.f64, mDots.keys, mDots.f64, customFightRng(rng));
            time = sf[12]; vitals.hp = sf[13]; vitals.mp = sf[14]; soloFighter.readyAt = sf[15]; mobHp = sf[16];
            mobReadyAt = sf[17]; mobFar = sf[18]; soloFighter.chargeExpiresAt = sf[35] > 0 ? sf[35] : null;
            soloFighter.hate = sf[36]; soloFighter.petHate = sf[37]; taken = sf[48]; spellTaken = sf[49]; petTaken = sf[50];
            actions = si[0]; soloFighter.charges = si[1]; soloFighter.summonActions = si[5]; soloFighter.summonDeaths = si[6];
            soloFighter.potionsUsed = si[7]; soloFighter.skillUses = si[10]; soloFighter.heals = si[11]; areaPullHits = si[12];
            soloFighter.potionHot = si[9] > 0 ? { heal: sf[41], remaining: si[9], intervalMs: sf[42], nextAt: sf[43] } : null;
            if (sf[40] > initPotUntil) soloFighter.potionUntil = sf[40];
            if (si[8] > 0) {
                HealingPotionStock.debitColdPotion(fightState.inventory, { selfId: si[8] });
                soloFighter.drunkPotions = { ...(soloFighter.drunkPotions || {}), [si[8]]: Number(soloFighter.drunkPotions?.[si[8]] || 0) + 1 };
            }
            if (sh && si[4] > prevShots) {
                sh.left = si[2]; fightState.inventory[sh.key].amount = Number(fightState.inventory[sh.key].amount) - (si[4] - prevShots) * sh.perAction;
                soloFighter.shotActions = si[4];
            }
            for (let i = 0; i < nSk; i++) if (botCds[i] > 0) soloFighter.cooldowns[selfIds[i]] = botCds[i];
            if (hots) for (let i = 0; i < hots.length; i++) { hots[i].hot.count = hotsBuf[i * 5 + 1]; hots[i].hot.nextAt = hotsBuf[i * 5 + 3]; }
            if (si[13] & 16) soloFighter.pace = { at: sf[44], hp: sf[45], mobHp: sf[46], healed: sf[47] };
            syncSummonBack(soloFighter, sf, si);
            soloFighter.dots = unpackDots(dyn.botDotKeys, dyn.botDotF64);
            flushSoloDiagnostics(si, bundle.modeData.classProfile.role || 'unknown');
            const stop = si[15];
            if (stop !== 0 || (mobHp > 0 && vitals.hp > 0)) syncMobFightBack(mob, mobFight, sf, si, dyn, id, petId);
            if (stop === 2) continue;
            if (stop === 3) { soloFighter.shot = sh ? coldShotSupply(fightState, sh.timestamp) : null; continue; }
            if (stop === 1) {
                hasUnloadedSaved = false;
                const hit = coldBotTurn(soloFighter, { allies, mob, mobFight, mobHp, at: timestamp + time, time, rng });
                mobReadyAt = Math.max(mobReadyAt, mobFight.heldUntil);
                if (hit === WAITED) actions -= 1;
                if (hit && hit !== WAITED) {
                    soloFighter.hate = addHate(soloFighter.hate, hit.damage);
                    const targetHpBeforeHit = mobHp, struck = hit.struck;
                    if (struck > 1) areaPullHits += 1;
                    mobHp -= Math.max(0, hit.damage) * struck;
                    if (mobHp <= 0) {
                        overhitContext = invoke('GameServer/Progression/OverhitReward').contextForHit({
                            attacker: { characterId: id }, skill: hit.skill, targetHpBeforeHit,
                            targetMaxHp: mob.maxHp / Number(mob.pull || 1), finalDamage: hit.damage,
                            encounterId: mob.selfId || targetNpcId, timestamp: timestamp + time
                        });
                        taken += settleColdTails(soloFighter);
                        break;
                    }
                }
                continue;
            }
            if ((si[13] & 32) && vitals.hp > 0 && BotRoles.isNecromancer(soloFighter.profile?.classId) && !soloFighter.summon) {
                startColdCorpseSummon(soloFighter, timestamp + time, soloFighter.cooldowns);
            }
            if (si[14] >= 0) {
                overhitContext = invoke('GameServer/Progression/OverhitReward').contextForHit({
                    attacker: { characterId: id }, skill: bundle.cached.coldRecords[si[14]], targetHpBeforeHit: sf[51],
                    targetMaxHp: mob.maxHp / Number(mob.pull || 1), finalDamage: sf[52],
                    encounterId: mob.selfId || targetNpcId, timestamp: sf[53]
                });
            }
            break;
        }
    } finally { if (!useLocal) fightScratchBusy = false; }

    let won = mobHp <= 0;
    let flight = null;
    if (round && !won && vitals.hp > 0 && coldDangerMoment(soloFighter, mob, mobHp, { rng, time, at: timestamp + time,
        profiles: matchupProfiles || roundProfiles || TargetMatchup.coldProfiles(bot, fightState, timestamp, { shot }) }) === 'flee') {
        flight = runColdFleeNative(ws, bundle, soloFighter, mob, mobFight, resistPairs, { time, mobReadyAt, mobFar, timestamp, rng, mobHp });
        taken += flight.taken;
        spellTaken += flight.spellTaken;
        petTaken += flight.petTaken;
        mobHp = flight.mobHp;
        won = mobHp <= 0;
    }
    if (round) Object.assign(round, { inventory: fightState.inventory, shot: soloFighter.shot, statSources: soloFighter.statSources });

    const died = vitals.hp <= 0;
    const baseDebug = {
        actions, durationMs: time, skillUses: soloFighter.skillUses, shotActions: soloFighter.shotActions,
        heals: soloFighter.heals, musicUses: soloFighter.musicUses, summonUses: soloFighter.summonUses,
        summonActions: soloFighter.summonActions, petTaken, petHeals: soloFighter.petHeals || 0,
        summonDeaths: soloFighter.summonDeaths || 0, petWaits: soloFighter.petWaits || 0, potionsUsed: soloFighter.potionsUsed,
        drunkPotions: soloFighter.drunkPotions || null, mobSelfId: mob.selfId || null,
        pullMobs, areaPullHits, damageTaken: taken, spellTaken
    };
    const baseResult = {
        won, fled: !!flight && !died, runMs: flight?.runMs || 0, died,
        maxHp: vitals.maxHp, mp: Math.max(0, vitals.mp), maxMp: vitals.maxMp,
        cooldowns: soloFighter.cooldowns, potionUntil: soloFighter.potionUntil,
        charges: died ? 0 : soloFighter.charges, chargeExpiresAt: died ? null : soloFighter.chargeExpiresAt,
        effects: soloFighter.profile.effects
    };
    if (!won) {
        return {
            ...baseResult, hp: Math.max(0, vitals.hp), exp: 0, sp: 0, adena: 0, loot: [], inventory: fightState.inventory,
            // A slice with no turn of the bot's never loaded its pet: the saved one stays.
            summon: soloFighter.summon || soloFighter.state.stats?.coldCombat?.summon || null,
            encounter: !died && !flight ? PveEncounter.save(pending, encounterKey, mob, mobHp, timestamp + time, {
                soulCrystalMark: soloFighter.soulCrystalMark || null,
                botReadyAt: Math.max(0, soloFighter.readyAt - time), mobReadyAt: Math.max(0, mobReadyAt - time),
                mobFight: coldMobFightSave(mobFight, time),
                ...(soloFighter.dots.length ? { botDots: soloFighter.dots.map((dot) => ({ ...dot, next: dot.next - time })) } : {}),
                // The two hates and the mob's walk, whole numbers, for a bot that fights
                // beside a pet, alive or not: the next pet comes to the hate left.
                ...(PetTankRule.binds(bot) ? { ownerHate: Math.round(soloFighter.hate), petHate: Math.round(soloFighter.petHate),
                    ...(mobFar > 0 ? { mobFar: Math.round(mobFar) } : {}) } : {})
            }) : null,
            debug: { ...baseDebug, timedOut: !died && !flight }
        };
    }

    ColdSoulCrystal.outcome(soloFighter, mob, rng, { at: timestamp + time });
    // Every mob of the pull is a kill; the last hit decides the overhit.
    const pulled = Number(mob.pull || 1);
    const rewards = ColdKillRewards.roll({
        spot,
        kills: Array.from({ length: pulled }, (_, index) => ({ npcSelfId: mob.selfId,
            overhitContext: index === pulled - 1 ? overhitContext : null })),
        killerLevel: Number(state.level || bot.level), rng,
        spoiler: BotRoles.isSpoiler(state) ? ColdKillRewards.spoilerFor(state, soloFighter.profile) : null
    });
    const kill = rewards.progression.at(-1);
    const gained = ColdKillRewards.scaledProgression(pulled === 1 ? kill : {
        exp: sumProp(rewards.progression, 'exp'), sp: sumProp(rewards.progression, 'sp')
    }, { rates: ProgressionRates.profile(), profile: soloFighter.profile, timestamp });

    return {
        ...baseResult, hp: died ? 0 : vitals.hp, exp: gained.exp, sp: gained.sp, adena: rewards.adena,
        loot: rewards.loot.flatMap(({ drops, spoil }) => [...drops, ...spoil]),
        // The fight's profile, for the heals between fights (resolveSolo); not stored.
        profile: bot, inventory: soloFighter.state.inventory, soulCrystals: soloFighter.soulCrystals || [],
        // A fight won before the bot's first turn never loaded its pet: the saved one stays.
        summon: soloFighter.summon === undefined ? soloFighter.state.stats?.coldCombat?.summon ?? null : soloFighter.summon,
        // The killing action ends after the kill: its swing or cast (resolveSolo's floor per kill).
        debug: { ...baseDebug, timedOut: false, overhit: kill.overhit, killsPaid: pulled, killMs: Math.max(time, soloFighter.readyAt) }
    };
}

function chooseHeal(profile, allies, mp, cooldowns, time, caster) {
    const injured = allies.filter((ally) => ally.vitals.hp > 0 && ally.vitals.hp / Math.max(1, ally.vitals.maxHp) < PartyHealPolicy.HEAL_BELOW)
        .sort((a, b) => (a.vitals.hp / a.vitals.maxHp) - (b.vitals.hp / b.vitals.maxHp))[0];
    if (!injured) return null;
    const emergency = PartyHealPolicy.emergency(injured.vitals.maxHp - injured.vitals.hp, injured.vitals.maxHp);
    const running = (injured.profile.effects || []).filter((effect) => Number(effect.expiresAt) > time);
    const skill = (profile.skills || []).filter((candidate) => {
        if (candidate.passive || Number(candidate.mp || 0) > mp || Number(cooldowns[candidate.selfId] || 0) > time) return false;
        const semantic = C4SkillRules.resolveCached(candidate);
        return [C4SkillRules.HEAL, C4SkillRules.HEAL_PERCENT, C4SkillRules.HEAL_HOT, C4SkillRules.HOT].includes(semantic.skillType)
            && ['self', 'party', 'ally', 'friendly'].includes(semantic.target)
            && (semantic.target !== 'ally' || caster === injured || Number(caster?.state.clanId) > 0
                && Number(caster.state.clanId) === Number(injured.state.clanId))
            && (!semantic.hot || !BotSkillIntent.equivalentIn(running, semantic, candidate.selfId, candidate.level, emergency))
            && (semantic.target !== 'self' || caster?.vitals.hp > 0 && caster.vitals.hp < caster.vitals.maxHp * 0.7);
    }).sort((a, b) => {
        const score = sk => {
            const sem = C4SkillRules.resolveCached(sk);
            return PartyHealPolicy.score({
                missingHp: injured.vitals.maxHp - injured.vitals.hp, maxHp: injured.vitals.maxHp,
                power: sem.hot?.heal ?? coldDirectHeal(injured, sk, sem, {}, time),
                cost: Number(sk.mp || 0), castMs: Number(sk.hitTime || 0), periodic: !!sem.hot, ticks: sem.hot?.count,
                recipients: ['party', 'ally'].includes(sem.target) ? allies.filter(f => f.vitals.hp > 0 && f.vitals.hp < f.vitals.maxHp * 0.7).length : 1
            });
        };
        return score(b) - score(a);
    })[0];
    return skill ? { skill, target: C4SkillRules.resolveCached(skill).target === 'self' ? caster : injured } : null;
}

function coldDirectHeal(target, skill, semantic, boost, at) {
    const power = semantic.healPower ?? skill.power;
    if (semantic.skillType === C4SkillRules.HEAL_PERCENT) return target.vitals.maxHp * Number(power || 0) / 100;
    const receivedMultiplier = semantic.skillType === C4SkillRules.HEAL_STATIC ? 1
        : ColdCombatProfile.statMultiplier(target.profile, 'gainHpMul', at);
    return Formulas.calcHealAmount(power, boost) * receivedMultiplier;
}

// A loaded spiritshot (`shot`) strengthens the heals hot strengthens.
function applyAllyHeal(caster, allies, heal, shot = null, at = Number(caster.now || Date.now())) {
    const semantic = C4SkillRules.resolve(heal.skill);
    const boost = shot?.spiritshot && C4SkillRules.shotBoostsHeal(semantic.skillType)
        ? { spiritshot: true, blessedSpiritshot: shot.blessedSpiritshot } : {};
    const targets = semantic.target === 'self' ? [caster] : semantic.target === 'party' ? allies
        : semantic.target === 'ally' ? allies.filter(f => f === caster || Number(caster.state.clanId) > 0
            && Number(caster.state.clanId) === Number(f.state.clanId)) : [heal.target];
    const helped = [];
    for (const ally of targets.filter(f => f.vitals.hp > 0)) {
        if (semantic.hot) {
            // A heal over time lands by the store's stack rule, as hot: a
            // stronger running member of its family refuses it, the rest give way.
            const effect = { id: heal.skill.selfId, level: heal.skill.level, key: semantic.effect,
                type: 'buff', casterId: caster.state.characterId, createdAt: at,
                expiresAt: at + semantic.hot.count * semantic.hot.intervalMs,
                stackFamily: semantic.stackFamily || null, stackOrder: semantic.stackOrder ?? null,
                hot: { ...semantic.hot, nextAt: at + semantic.hot.intervalMs } };
            ally.profile.effects = replaceColdBuff(ally.profile.effects, effect, at);
            if (semantic.skillType !== C4SkillRules.HEAL_HOT) continue;
        }
        const before = ally.vitals.hp;
        const amount = coldDirectHeal(ally, heal.skill, semantic, boost, at);
        ally.vitals.hp = Math.min(ally.vitals.maxHp, before + Math.max(0, amount));
        if (ally !== caster && invoke('GameServer/Social/CombatHelpPolicy').meaningfulHeal(before, ally.vitals.hp, ally.vitals.maxHp)) {
            helped.push({ sourceId: ally.state.characterId, targetId: caster.state.characterId, type: 'healed' });
        }
    }
    return helped;
}

function applyPartyHotTicks(fighter, at) {
    if (fighter.vitals.hp <= 0) return;
    for (const effect of fighter.profile.effects || []) {
        const hot = effect.hot;
        if (!hot || !Number.isFinite(hot.nextAt) || !(hot.intervalMs > 0)) continue;
        const ticks = Math.max(0, Math.min(hot.count, Math.floor((Math.min(at, effect.expiresAt) - hot.nextAt) / hot.intervalMs) + 1));
        fighter.vitals.hp = Math.min(fighter.vitals.maxHp, fighter.vitals.hp + ticks * Number(hot.heal || 0));
        hot.count -= ticks;
        hot.nextAt += ticks * hot.intervalMs;
    }
}

// partyProfiles: a hunting round's party matchup profiles (BackgroundPartyResolver
// partyRound): the pick takes only the mobs the party may fight, judged by its
// strength together, the set its round's walk and share read.
function resolvePartyFight({ members, spot, targetNpcId = 0, rng = Math.random, timestamp = Date.now(), encounter = null,
    partyId = '', encounterKey: sharedEncounterKey = null, sharedEncounter = false, partyProfiles = null }) {
    const encounterKey = sharedEncounterKey || PveEncounter.key(members, spot, partyId);
    const pending = PveEncounter.read(encounter, encounterKey, timestamp, { maxSlices: sharedEncounter ? 1000 : PveEncounter.MAX_SLICES });
    const fighters = members.map((state) => buildColdFighter(state, timestamp, pending));
    const matchupProfiles = pending ? [] : partyProfiles || fighters.filter(f => f.vitals.hp > 0)
        .flatMap(f => TargetMatchup.coldProfiles(f.profile, f.state, timestamp, { shot: f.shot }));
    const persistedRaid = sharedEncounter
        ? coldRaidEncounterProfile(pending, spot, targetNpcId)
        : { mob: pending?.mob || null, hp: Number(pending?.hp), upgraded: false };
    // The saved mob is copied as the solo fight's (resolveFight); a new one is
    // the whole pull of its spawn group, as a solo fight meets it (pulledMob;
    // the party's verdict admitted that pull size: npcForSpot's allowed).
    const picked = (persistedRaid.mob && { ...persistedRaid.mob }) || ColdCombatProfile.npcForSpot(spot, rng, {
        preferredNpcId: targetNpcId, matchupProfiles, soloSafety: !!partyProfiles, allowRaid: sharedEncounter, pull: true
    }) || {
        level: Number(spot.avgLevel || 1), maxHp: Math.max(1, Number(spot.mob?.hp || 1)),
        pAtk: Math.max(1, Number(spot.mob?.damage || 1)), pAtkRnd: 0, pDef: 1, mDef: 1,
        accur: 1, evasion: 0, critical: 0, atkSpd: 253
    };
    if (picked.avoided) return { avoided: true, reason: picked.reason, members: fighters, won: false };
    const mob = persistedRaid.mob ? picked : pulledMob(picked, matchupProfiles);
    const mobFight = coldMobFight(mob, pending?.mobFight);
    let mobHp = persistedRaid.mob
        ? (persistedRaid.hp ?? mob.maxHp)
        : (pending?.hp ?? mob.maxHp);
    let mobReadyAt = Number(pending?.mobReadyAt || 0);
    let time = 0;
    let actions = 0;
    let overhitContext = null;
    const fightLimitMs = PveEncounter.PARTY_SLICE_MS;
    // A raid slice represents the whole expedition's time, not 96 actions
    // shared between every party. Keep a finite per-member allowance; unusually
    // fast rotations that still exhaust it resume at their actual covered time.
    const actionLimit = sharedEncounter ? Math.max(96, 32 * Math.min(Expedition.MAX_MEMBERS, fighters.length)) : 96;
    const raidControlCapacity = coldRaidControlCapacity(fighters, mob);
    const Help = invoke('GameServer/Social/CombatHelpPolicy');
    const help = new Map();
    let lastVictim = null;
    let lastKiller = null;
    const rescued = helper => {
        if (lastVictim && helper !== lastVictim.fighter && time - lastVictim.at < Help.THREAT_MS
            && Help.injured(lastVictim.fighter.vitals.hp, lastVictim.fighter.vitals.maxHp)) {
            const sourceId = lastVictim.fighter.state.characterId, targetId = helper.state.characterId;
            help.set(`${sourceId}:${targetId}:helped_in_combat`, { sourceId, targetId, type: 'helped_in_combat' });
        }
    };

    while (mobHp > 0 && fighters.some((fighter) => fighter.vitals.hp > 0) && time < fightLimitMs && actions < actionLimit) {
        const alive = fighters.filter((fighter) => fighter.vitals.hp > 0);
        const next = alive.sort((a, b) => a.readyAt - b.readyAt)[0];
        const nextSummon = alive
            .filter((fighter) => fighter.summon?.active && Number.isFinite(Number(fighter.summonReadyAt)))
            .sort((a, b) => a.summonReadyAt - b.summonReadyAt)[0];
        const ownerReadyAt = next ? next.readyAt : Number.POSITIVE_INFINITY;
        const summonReadyAt = nextSummon ? Number(nextSummon.summonReadyAt) : Number.POSITIVE_INFINITY;
        const summonActs = nextSummon && summonReadyAt <= ownerReadyAt && summonReadyAt <= mobReadyAt;
        const botActs = !summonActs && next && ownerReadyAt <= mobReadyAt;
        time = summonActs ? summonReadyAt : botActs ? ownerReadyAt : mobReadyAt;
        if (time >= fightLimitMs) { time = fightLimitMs; break; }
        fighters.forEach((fighter) => { applyColdPotionTicks(fighter, time); applyPartyHotTicks(fighter, timestamp + time); });
        // Damage over time (ColdMobAction.dotDamage); a party member's own
        // poison ends with the slice (only the monster's effects are saved).
        for (const fighter of fighters) {
            if (fighter.vitals.hp > 0) fighter.vitals.hp -= dotDamage(fighter, time, fighter.vitals.hp);
        }
        const dotDealt = dotDamage(mobFight, time, mobHp);
        mobHp -= dotDealt;
        // A DoT adds its caster's hate, tick by tick (hot EffectTicker -> ReceivedHit).
        if (dotDealt > 0) {
            const dotter = fighters.find((fighter) => fighter.state.characterId === mobFight.dotBy);
            if (dotter) dotter.hate = addHate(dotter.hate, dotDealt);
        }
        if (!fighters.some((fighter) => fighter.vitals.hp > 0)) break;
        actions += 1;

        if (summonActs) {
            nextSummon.now = timestamp + time;
            if (Number(nextSummon.summon.expiresAt || 0) <= nextSummon.now) {
                dropSummon(nextSummon);
                continue;
            }
            const petHit = summonDamage(nextSummon, mob, rng);
            mobHp -= petHit;
            nextSummon.petHate = addHate(nextSummon.petHate, petHit);
            nextSummon.summonActions += 1;
            nextSummon.summonReadyAt = time + summonAttackDelay(nextSummon.summon);
            if (mobHp <= 0) { lastKiller = nextSummon; rescued(nextSummon); break; }
        }
        else if (botActs) {
            next.actions += 1;
            const hit = coldBotTurn(next, { allies: fighters, mob, mobFight, mobHp, at: timestamp + time, time, rng, party: true,
                hunt: !sharedEncounter && !spot.raidBoss, help });
            mobReadyAt = Math.max(mobReadyAt, mobFight.heldUntil);
            if (hit === WAITED) { actions -= 1; next.actions -= 1; }
            if (!hit || hit === WAITED) continue;
            next.hate = addHate(next.hate, hit.damage);
            const targetHpBeforeHit = mobHp;
            // Each mob of a pull an area skill strikes takes the full hit, as solo's.
            mobHp -= Math.max(0, hit.damage) * hit.struck;
            if (mobHp <= 0) {
                overhitContext = invoke('GameServer/Progression/OverhitReward').contextForHit({
                    attacker: { characterId: next.state.characterId },
                    skill: hit.skill,
                    targetHpBeforeHit,
                    targetMaxHp: mob.maxHp / Number(mob.pull || 1),
                    finalDamage: hit.damage,
                    encounterId: mob.selfId || targetNpcId,
                    timestamp: timestamp + time
                });
                lastKiller = next; rescued(next);
                break;
            }
        } else {
            // A living tank holds the mob, as the hot tank takes it back with
            // Aggression (FollowingState); otherwise the most hated member.
            const targets = fighters.filter((fighter) => fighter.vitals.hp > 0);
            const tank = targets.find((fighter) => fighter.role === 'tank');
            const alonePet = targets.length === 1 && !!petTarget(targets[0]);
            let target = tank || (alonePet ? targets[0] : NpcHate.mostHated(targets));
            if (!target && targets.length) {
                target = targets[Math.floor(rng() * targets.length)];
                target.hate = NpcHate.ENGAGE_HATE;
            }
            const bossPAtk = Number(mob.raidBossPAtk || mob.pAtk);
            let delayMs = mobAttackMs(mob);
            if (target) {
                // The member its aggro holds takes it, a summoner too: a pet
                // tanks only for a member left alone, who fights solo (the
                // hot SummonerTactics, BotClassPolicy.modeFor; coldBotTurn).
                const options = { time, at: timestamp + time, rng, mobHp, pAtk: bossPAtk };
                const { action, pet } = targets.length === 1 ? strikeSide(target, mob, mobFight, options)
                    : { action: coldMobAction(mob, mobFight, target, options), pet: false };
                if (!action) {
                    actions -= 1;
                    mobReadyAt = mobStandsUntil(target, time);
                    continue;
                }
                delayMs = action.delayMs;
                const before = target.vitals.hp;
                if (!pet) target.vitals.hp = Math.max(0, before - action.damage);
                mobHp = Math.max(0, mobHp - (action.reflected || 0));
                if (target.vitals.hp < before) lastVictim = { fighter: target, at: time };
                if (mobHp <= 0) {
                    lastKiller = target;
                    rescued(target);
                    break;
                }
            }
            const raidPressure = coldRaidMinionPressure(mob, mobHp, raidControlCapacity);
            if (raidPressure.pAtk > 0) {
                const addTargets = fighters.filter((fighter) => fighter.vitals.hp > 0 && fighter !== tank);
                const addTarget = addTargets[Math.floor(rng() * addTargets.length)] || target;
                if (addTarget && hitSucceeds(mob.accur, addTarget.profile.evasion, rng)) {
                    const at = timestamp + time;
                    const bow = mob.weaponKind === 'Weapon.Bow';
                    const damage = HitRules.melee(CombatantView.view({ ...attackerView(mob), pAtk: raidPressure.pAtk }),
                        defenderView(addTarget.profile, at, addTarget),
                        { bow, spreadRng: rng, modifier: mobHitModifier(mob, addTarget, at) }, rng).damage;
                    // The aggregate attack includes bows in mixed minion groups.
                    const meleeShare = mob.raidMinionMeleeShare ?? Number(!bow);
                    const meleeDamage = Math.round(damage * meleeShare);
                    const hit = HitRules.meleeReflection(meleeDamage, ColdCombatProfile.hitStatAdd(addTarget, 'reflectDam', at),
                        addTarget.profile.maxHp, false);
                    const before = addTarget.vitals.hp;
                    addTarget.vitals.hp = Math.max(0, before - (damage - meleeDamage + hit.damage));
                    mobHp -= Math.min(hit.reflected, remainingRaidMinionHp(mob, mobHp));
                    if (addTarget.vitals.hp < before) lastVictim = { fighter: addTarget, at: time };
                }
            }
            mobReadyAt += delayMs;
        }
        if (sharedEncounter && fighters.filter(f => f.vitals.hp <= 0
            && !Expedition.helper(Expedition.memberMarker(f.state), f.state)).some((fighter, index) =>
            invoke('GameServer/Bot/Population/RaidCasualtyPolicy').disposition(fighter.state, { previousDamageCasualties: index,
                remainingHpRatio: mobHp / Math.max(1, mob.maxHp) }) !== 'continue')) break;
    }

    // Survivors' tails (settleColdTails): a won fight's DoTs tick out; an
    // unfinished one drops its members' (only the monster's effects are saved).
    fighters.filter((fighter) => fighter.vitals.hp > 0)
        .forEach((fighter) => mobHp <= 0 ? settleColdTails(fighter) : applyColdPotionTicks(fighter, Number.MAX_SAFE_INTEGER));

    const crystalRule = invoke('GameServer/Items/SoulCrystalProgression').catalog.npcs[mob.selfId];
    if (mobHp <= 0 && lastKiller && crystalRule) {
        const alive = fighters.filter(f => f.vitals.hp > 0);
        let recipients = crystalRule.absorbType === 'LAST_HIT' ? [lastKiller] : alive;
        if (crystalRule.absorbType === 'PARTY_ONE_RANDOM' && recipients.length) recipients = [recipients[Math.floor(rng() * recipients.length)]];
        const roll = rng();
        for (const fighter of recipients) ColdSoulCrystal.outcome(fighter, mob, roll, { boss: crystalRule.maxStage > 10, requiredMark: lastKiller.soulCrystalMark, at: timestamp + time });
    }
    return {
        won: mobHp <= 0,
        timedOut: mobHp > 0 && fighters.some((fighter) => fighter.vitals.hp > 0),
        encounter: mobHp > 0 && (sharedEncounter || fighters.every(fighter => fighter.vitals.hp > 0))
            ? PveEncounter.save(pending, encounterKey, mob, mobHp, timestamp, {
                mobReadyAt: Math.max(0, mobReadyAt - time),
                mobFight: coldMobFightSave(mobFight, time),
                soulCrystalMarks: Object.fromEntries(fighters.filter(f => f.soulCrystalMark).map(f => [f.state.characterId,f.soulCrystalMark])),
                readyAt: Object.fromEntries(fighters.map(f => [f.state.characterId, Math.max(0, f.readyAt - time)])),
                hate: Object.fromEntries(fighters.filter(f => f.vitals.hp > 0 && f.hate > 0).map(f => [f.state.characterId, f.hate])),
                petHate: Object.fromEntries(fighters.filter(f => f.vitals.hp > 0 && f.petHate > 0).map(f => [f.state.characterId, Math.round(f.petHate)]))
            }) : null,
        members: fighters,
        help: [...help.values()],
        debug: {
            actions, actionLimit, actionBound: actions >= actionLimit && time < fightLimitMs && mobHp > 0, durationMs: time,
            skillUses: sumProp(fighters, 'skillUses'), musicUses: sumProp(fighters, 'musicUses'),
            recharges: sumProp(fighters, 'recharges'), summonUses: sumProp(fighters, 'summonUses'),
            summonActions: sumProp(fighters, 'summonActions'), potionsUsed: sumProp(fighters, 'potionsUsed'),
            mobSelfId: mob.selfId || null,
            // Every mob of the pull is a kill (resolveFight's killsPaid).
            ...(mobHp <= 0 ? { killsPaid: Number(mob.pull || 1) } : {}),
            remainingHp: Math.max(0, mobHp), raidControlCapacity, raidProfileUpgraded: persistedRaid.upgraded,
            raidMinionPressure: coldRaidMinionPressure(mob, mobHp, raidControlCapacity), overhitContext
        }
    };
}

// The safety options of a solo fight's pick (resolveFight): judged for the
// bot alone and, while it recovers from deaths, up to the lower target level.
function soloPickOptions(state) {
    return { soloSafety: true,
        maxTargetLevel: SpotRiskPolicy.recoveryFor(state)?.levelPenalty > 0 ? LevelingRoutes.targetLevelForState(state) : null };
}

// Each spawn group of the spot and the share of its spawns the bot may fight
// alone (BotTargetMatchup.speciesPulls under the pick's options; 0 for one it
// may not hunt), once per round: a solo hunter takes only the pulls it
// survives, so a spot's other mobs neither feed its kills nor
// widen its round. Null for a spot without spawn groups or with none the
// verdict knows (the fight then takes the spot's own mob: resolveFight).
// profiles: the round's (roundProfiles), else built here.
function admittedShares(state, spot, timestamp, profiles = roundProfiles(state, timestamp)) {
    return TargetMatchup.spotShares(profiles, spot, soloPickOptions(state));
}
// A round on a spot that admits none of the bot's fights (admittedShares, or the
// pick's own refusal on a spot without spawn groups): it stands, and the first
// such round of a stay raises its ground (debug.unhuntable, read by
// BotLifeState.prepareResolve): the plan that holds the bot there cannot stand.
const NO_PREY = 'no_safe_solo_target';
// Raised only when the route's own view refuses the spot too (readyProfiles: the
// pet raised, its HP and the MP whole, the shots it carries): a bot short only of
// what a rest or a summon gives back would get the same spot again. Self-buffs are
// not read: the route judges its spots unbuffed. Entries of a spot without spawn
// groups are its species, one each (as npcForSpot reads them).
// A solo bot on ground its route admits once it is whole, at a round with no
// fight it may take: it gets ready. C4: a summoner raises its pet before it
// engages, so a summoner with none casts it out of the fight when its MP and
// reuse allow (ensureColdSummon, as a raid's preparation); a living pet its
// owner can heal now is healed, as between fights. Else the rest that changes
// what the gate reads: the soonest summon's MP and reuse, the reuse of its pet
// heal, a pet that only its own regeneration makes whole (restMs; 0: no rest helps). patch: the round's, its
// vitals and coldCombat written in place. Returns { acted, restMs, summonUses,
// petCasts, ms }.
function getReady(state, patch, profile, timestamp) {
    const out = { acted: false, restMs: 0, summonUses: 0, petCasts: 0, ms: 0 };
    const combat = patch.stats.coldCombat;
    const living = combat?.summon?.active && Number(combat.summon.expiresAt || Infinity) > timestamp ? combat.summon : null;
    const skills = !living && BotRoles.isSummoner(profile) ? ColdCombatProfile.summonSkills(profile) : [];
    if (skills.length) {
        const fighter = raidPreparationFighters([{ ...state, vitals: patch.vitals, inventory: patch.inventory || state.inventory,
            stats: patch.stats }], timestamp)[0];
        if (ensureColdSummon(fighter, timestamp, fighter.cooldowns)) {
            patch.vitals.mp = fighter.vitals.mp;
            patch.inventory = fighter.state.inventory;
            patch.stats.coldCombat = { ...(combat || ColdCombatProfile.seedSnapshot(fighter.state, timestamp)),
                cooldowns: fighter.cooldowns, summon: fighter.summon };
            return { ...out, acted: true, summonUses: fighter.summonUses, ms: Number(fighter.readyAt) || 0 };
        }
        // The soonest summon: each waits for its MP (a rest to whole MP) and its reuse.
        const mp = Number(patch.vitals.mp) || 0;
        const actor = ColdClassPolicy.actorFor(profile, { hp: patch.vitals.hp, mp, cooldowns: combat?.cooldowns || {}, time: timestamp });
        let mpRest = null;
        out.restMs = Math.min(...skills.map(skill => Math.max(
            Number(skill.mp || 0) > mp ? (mpRest ??= estimateRestMs(state, patch.vitals, { requireMana: true })) : 0,
            actor.skillReadyInMs(actor.skillset.fetchSkill(skill.selfId)))));
        return out;
    }
    if (!living) return out;
    const summon = { ...living }, cooldowns = { ...(combat.cooldowns || {}) };
    const healed = coldHealBetweenFights(profile, patch.vitals, cooldowns, timestamp, summon, { solo: false });
    if (healed.petCasts > 0) {
        patch.stats.coldCombat = { ...combat, summon, cooldowns };
        return { ...out, acted: true, petCasts: healed.petCasts, ms: healed.ms };
    }
    const petView = coldPetView(profile, summon, patch.vitals, cooldowns, timestamp);
    if (!RestPolicy.petRested(petView)) out.restMs = petRestMs(profile, summon, patch.vitals, timestamp);
    else if (petView?.healable && PetHealRule.wantsHeal(summon.hp, summon.maxHp)) {
        // A heal it owns on its reuse: it sits until the reuse ends.
        const actor = ColdClassPolicy.actorFor(profile, { hp: patch.vitals.hp, mp: patch.vitals.mp, cooldowns, time: timestamp });
        const heal = PetHealRule.choose(actor, { anyReuse: true });
        out.restMs = heal ? actor.skillReadyInMs(heal) : 0;
    }
    return out;
}
function routeRefuses(state, spot, timestamp, profiles) {
    const ground = spot.npcEntries?.length ? spot : { npcEntries: (spot.npcSelfIds || []).map(selfId => ({ selfId, count: 1 })) };
    return TargetMatchup.admitsNone(TargetMatchup.spotShares(TargetMatchup.readyProfiles(profiles, state, timestamp), ground,
        soloPickOptions(state)));
}

// The matchup profiles of a solo round, at the round's start: its fights and
// its admitted spawns judge by them (a summon raised mid-round counts from
// the next round; each fight's readiness still reads the HP and MP left).
// An array, with the species verdicts kept on it (BotTargetMatchup), serves
// the next rounds (a hunt window's) while what coldProfiles reads is the
// same: the fight profile by value (its kit parts are the stored kit's own
// objects: by identity), whether the state has a bag, the kind of shot (a
// matchup profile's shot is read for its kind alone: channels, profileKey,
// readyProfiles) and the servitor beside it by value (sameData, as heldSolo).
// The readers' caches on it (verdicts, ColdCombatProfile's views) read the
// clock's active effects and night, so it serves only from its build to the
// first of its effects' expiry or the day's turn after. At most
// ROUND_PROFILES, newest last.
const ROUND_PROFILES = 8;
const heldRounds = [];
function roundProfiles(state, timestamp, profile = botCombatStats(state, timestamp)) {
    const bag = !!state.inventory;
    const shot = bag ? coldShotSupply(state, timestamp) : undefined;
    const now = Date.now(), kind = TargetMatchup.shotKind(shot);
    for (let at = heldRounds.length - 1; at >= 0; at--) {
        const held = heldRounds[at];
        if (now < held.from || now >= held.until || held.bag !== bag || held.kind !== kind || !sameFightProfile(held.profile, profile)
            || !TargetMatchup.sameData(held.servitor, TargetMatchup.servitorProfile(held.profile, state, timestamp))) continue;
        if (Diagnostics.active()) Diagnostics.count('round_profiles', 'held', 'hit');
        return held.profiles;
    }
    const servitor = TargetMatchup.servitorProfile(profile, state, timestamp);
    const profiles = TargetMatchup.coldProfiles(profile, state, timestamp, { shot, servitor });
    let until = now + GameTime.msUntilTransition(now);
    for (const each of profiles) {
        for (const effect of each.effects || []) {
            const end = Number(effect?.expiresAt);
            if (end > now && end < until) until = end;
        }
    }
    heldRounds.push({ profile: { ...profile }, bag, kind, servitor, profiles, from: now, until });
    if (heldRounds.length > ROUND_PROFILES) heldRounds.shift();
    if (Diagnostics.active()) Diagnostics.count('round_profiles', 'held', 'built');
    return profiles;
}
// Two fight profiles (ColdCombatProfile.fightProfile) equal: the same fields,
// each the same value, the kit's shared objects the same ones, effects by value.
function sameFightProfile(held, profile) {
    const keys = Object.keys(profile);
    if (keys.length !== Object.keys(held).length) return false;
    for (const key of keys) {
        if (!Object.hasOwn(held, key)) return false;
        if (Object.is(held[key], profile[key])) continue;
        if (key !== 'effects' || !TargetMatchup.sameData(held[key], profile[key])) return false;
    }
    return true;
}

// The spot's monsters a solo bot may fight: its density times the admitted
// share of its spawns (admittedShares; all of them without one).
function admittedDensity(spot, shares) {
    const density = Number(spot.density) || 1;
    if (!shares) return density;
    let total = 0, admitted = 0;
    for (const [entry, share] of shares) {
        const count = Math.max(1, Number(entry.count) || 1);
        total += count;
        admitted += count * share;
    }
    return total > 0 ? density * admitted / total : density;
}

// Solo fights per hour: the walk from a kill
// to the next mob, at runSpd: the mean distance to the nearest of the density
// monsters a bot may fight (admittedDensity) spread over the area its spawns
// cover (SpotService spawnArea; without one the SPOT_CELL_SIZE square of the
// spot, SpotService.cellAt), 1 / (2 sqrt(density / area)). The spot table
// generator reads the same rule.
// reach: the bot walks only until the mob is in its range
// (ColdCombatProfile.attackReach: a bow or a spell strikes from afar).
function soloWalkMs(density, runSpd, area = SPOT_CELL_SIZE * SPOT_CELL_SIZE, reach = 0) {
    const spacing = Math.max(0, Math.sqrt(Math.max(1, Number(area) || SPOT_CELL_SIZE * SPOT_CELL_SIZE))
        / (2 * Math.sqrt(Math.max(1, Number(density) || 1))) - Math.max(0, Number(reach) || 0));
    return Math.round(spacing / Math.max(1, Number(runSpd) || 1) * 1000);
}

// a cold solo bot kills at most its share of what the spot's spawns give
// back during the round: the mobs per hour (SpotService, from the respawns)
// of the spawns it may fight (shares: admittedShares; all without) times the
// round's hours, split among the bots on the spot. Null when the spot has no
// production table (raids, rooms, older profiles) or its production is 0: a
// respawn of 0 means no respawn data, not an empty spot.
function soloShareMobs(spot, elapsedMs, hunters, shares = null) {
    let rows = 0, production = 0, admitted = 0;
    for (const entry of spot?.npcEntries || []) {
        if (!Number.isFinite(entry.production)) continue;
        rows += 1;
        production += entry.production;
        admitted += entry.production * (shares ? shares.get(entry) ?? 0 : 1);
    }
    if (!rows || spot.raidBoss === true || production <= 0) return null;
    return admitted * elapsedMs / 3600000 / Math.max(1, Number(hunters) || 1);
}

// The wait before the next solo hunt cycle, from a roll in [0, 1). No situation waits for
// it (a round ends at the first one it crosses, resolveSolo): it bounds one round's work,
// its fights and their actions, in one turn of the thread that runs it.
function huntCycleDelayMs(roll) {
    return 30000 + Math.round(roll * 90000);
}

const BackgroundResolver = {
    soloWalkMs,
    soloShareMobs,
    admittedShares,
    roundProfiles,
    admittedDensity,
    travelRecord,
    huntCycleDelayMs,
    combat: { chooseSkill, chooseChargeSkill, coldChargeState, expireCharges, addCharges, consumeCharges,
        spendSkill, settleCharges, attackDamage,
        chooseHeal, applyAllyHeal, applyPartyHotTicks, actionDelayMs, hitSucceeds, coldRaidControlCapacity, coldRaidMinionPressure,
        coldRaidEncounterProfile, coldMobFight, coldMobFightSave, coldMobAction, strikeSide, ownerWaitsForPet },
    resolveDeathRecovery,
    resolveRest,
    resolvePartyFight: options => countedBuilds('fight', 'party', resolvePartyFight, options),
    needsRest,
    staleShopping,
    estimateRestMs,
    // Between-fight heals (the pet's, then the bot's own): tests and the offline hunt model.
    coldHealBetweenFights,
    healPartyPetsBetweenFights,
    petViewForState,
    // A solo bot's own buffs before a fight: the offline hunt model prices their casting time.
    castSoloBuffs,
    prepareRaidParty,
    castHuntPartyBuffs,
    effectiveSkillPower,
    // The offline hunt tables (scripts/hunt-tables) measure a rotation against a dummy target.
    resolveFight,
    // spotHunters: the bots on the spot, from the caller's occupancy.
    // lastFight: the bot's next act waits for the engaged fight: the round starts no new one (PveEncounter.holdsTrip).
    resolveSolo({ state, spot, targetNpcId = 0, lastFight = false, elapsedMs = 60000, spotHunters = 1, rng = Math.random, timestamp = Date.now() }) {
        if (!state) return soloEarly({}, timestamp + 60000, { reason: 'missing_state_or_spot' });
        const traveling = state.activity === 'traveling';
        const karmaBlocks = traveling && Karma.closesTowns(state.stats?.karma)
            && !['hunting', 'grouped'].includes(state.stats?.travel?.arrivalActivity) && state.stats?.travel?.townName !== Karma.TOWN_NAME;
        if (traveling && !karmaBlocks) {
            const travelResult = resolveTravel(state, timestamp);
            if (travelResult) return travelResult;
        }
        const raidSupply = state.stats?.raidSupplyPreparation ? require('./RaidSupplyPolicy').held(state, timestamp) : null;
        const gate = (karmaBlocks || raidSupply || state.stats?.supplyErrand
            || state.activity === 'shopping' || state.activity === 'merchant' || state.activity === 'crafting')
            ? bgAddon.coldResBgSoloPreGate({
                botName: String(state.name || ''), activity: String(state.activity || ''),
                hp: Number(state.vitals?.hp) || 0, karmaBlocksTown: karmaBlocks,
                raidSupplyExpiresAt: raidSupply ? Number(raidSupply.expiresAt) : undefined,
                hasSupplyErrand: Boolean(state.stats?.supplyErrand),
                supplyErrandExpiresAt: Number(state.stats?.supplyErrand?.expiresAt || 0),
                supplyErrandNativeMeeting: Boolean(state.stats?.supplyErrand?.meetingToken && state.stats?.tradeMeeting),
                hasMarketReturn: Boolean(state.stats?.marketReturn),
                currentRegion: strOpt(state.currentRegion), homeRegion: strOpt(state.homeRegion), hasSpot: Boolean(spot), timestamp
            }) : null;
        if (gate) {
            const patch = { activity: gate.patchActivity || state.activity };
            if (gate.clearTravel) patch.stats = { ...(state.stats || {}), travel: null };
            else if (gate.clearSupplyErrand) patch.stats = { ...(state.stats || {}), supplyErrand: null, lastReason: gate.lastReason };
            else if (gate.useSpotOnRecovery) {
                patch.spotId = spot.id; patch.currentRegion = gate.regionOut ?? state.currentRegion;
                patch.loc = { ...spot.center }; patch.stats = { ...(state.stats || {}) };
            } else if (gate.action === 'supply_errand') patch.stats = { ...(state.stats || {}) };
            return {
                patch, events: gate.eventType ? [{ type: gate.eventType, summary: gate.eventSummary, weight: gate.eventWeight }] : [],
                materialize: emptyMat(), nextResolveAt: gate.nextResolveAt, ...(gate.eventWait ? { eventWait: gate.eventWait } : {}),
                debug: gate.includeFightsWins ? { reason: gate.debugReason, fights: 0, wins: 0 }
                    : gate.debugReason ? { reason: gate.debugReason } : { activity: gate.debugActivity }
            };
        }
        const reportedHp = Number(state.vitals?.hp);
        if (state.activity === 'dead' || (Number.isFinite(reportedHp) && reportedHp <= 0)) return resolveDeathRecovery(state, timestamp, timestamp - elapsedMs);
        if (state.activity === 'resting') return resolveRest(state, elapsedMs, timestamp);

        const continuing = PveEncounter.read(state.stats?.pveEncounter, PveEncounter.key([state], spot), timestamp);
        const floor = continuing ? null : SurvivalFloor.forState(state, timestamp);
        if (floor?.action === 'rest') {
            const resting = resolveRest(state, elapsedMs, timestamp, { requireMana: true });
            resting.debug.reason = 'survival_no_mp';
            return resting;
        }
        if (floor?.action === 'unload') return soloEarly({}, timestamp + 30000, { reason: `survival_${floor.reason}`, fights: 0, wins: 0 });
        const clanDuty = invoke('GameServer/Bot/Population/ClanPartyDuty');
        if (clanDuty.released(state)) return clanDuty.release(state, timestamp);
        if (clanDuty.waiting(state)) return clanDuty.hold(state, timestamp);
        const RaidSoloBoundary = invoke('GameServer/Bot/Population/RaidSoloBoundary');
        if (RaidSoloBoundary.blocked(state, spot, targetNpcId)) {
            const cleared = RaidSoloBoundary.clear(state);
            return soloEarly({ activity: 'hunting', spotId: cleared.spotId, stats: cleared.stats }, timestamp + 30000,
                { reason: 'solo_raid_forbidden', fights: 0, wins: 0 });
        }
        if (!spot) return soloEarly({}, timestamp + 60000, { reason: 'missing_spot' });

        const currentGround = state.spotId && String(state.spotId) === String(spot.id)
            ? spot : { id: state.spotId || null, name: state.currentRegion || null, area: state.area || state.stats?.area || null };
        const currentHuntingGround = LevelingRoutes.groundVerdict(currentGround, state);
        const huntingGround = !currentHuntingGround.allowed ? currentHuntingGround : LevelingRoutes.groundVerdict(spot, state);
        if (!huntingGround.allowed) {
            return soloEarly({ activity: 'hunting', stats: { ...(state.stats || {}), lastReason: huntingGround.reason } },
                timestamp + 30000, { reason: huntingGround.reason, spotId: spot.id, fights: 0, wins: 0 });
        }

        const roundStartSeed = timestamp - elapsedMs, roundProfile = botCombatStats(state, roundStartSeed);
        const profiles = roundProfiles(state, roundStartSeed, roundProfile), admitted = admittedShares(state, spot, roundStartSeed, profiles);
        const { roundStart, walkMs, fights, share = null, shareMobs, actionBudget } = bgAddon.coldResBgSoloRoundPlan({
            spotDensity: Number(spot.density) || 1, spawnArea: spot.spawnArea == null ? undefined : Number(spot.spawnArea),
            raidBoss: spot.raidBoss === true, hasShares: Boolean(admitted), runSpd: Number(roundProfile.runSpd || RUN_SPEED) || RUN_SPEED,
            attackReach: ColdCombatProfile.attackReach(roundProfile), elapsedMs, spotHunters: Number(spotHunters) || 1,
            hasShareSpotMatch: String(state.stats?.coldShare?.spotId) === String(spot.id),
            prevCarry: Number(state.stats?.coldShare?.carry) || 0, timestamp,
            entries: (spot.npcEntries || []).map((entry) => ({ count: Number(entry.count) || 1,
                production: Number.isFinite(entry.production) ? entry.production : undefined, share: admitted ? (admitted.get(entry) ?? 0) : undefined }))
        });
        const clock = ColdClock.open(roundStart);
        let noPrey = !continuing && TargetMatchup.admitsNone(admitted);
        const events = [], materialize = emptyMat();
        const patch = {
            vitals: { hp: Math.max(0, Number(state.vitals?.hp ?? roundProfile.maxHp)), maxHp: roundProfile.maxHp,
                mp: Math.max(0, Number(state.vitals?.mp ?? roundProfile.maxMp)), maxMp: roundProfile.maxMp },
            activity: 'hunting',
            // A prior recovery deadline must not reschedule a new hunt in the
            // past. A fight that needs recovery below assigns a fresh deadline.
            stats: { ...(state.stats || {}), restUntil: null, pveEncounter: continuing }, spotId: spot.id
        };
        // C4 regeneration goes on while the bot fights and stands and walks, its pet's
        // with it: each action advances the round's clock in its posture (ColdClock.advance)
        // and the body it returns is the round's (its vitals; its pet in stats).
        const roundRates = ColdClock.rates(state, roundProfile, roundStart);
        const body = () => ({ vitals: patch.vitals, stats: patch.stats });
        const wear = (next) => { patch.vitals = next.vitals; patch.stats = next.stats; };
        // A rest inside the round (ColdClock.sit, RestPolicy.restOver's need read at the
        // sit): one that ends by the round's bound stands the bot up to hunt on (true);
        // past it the bot rests on (restUntil, the rest step).
        const seat = (sat) => {
            patch.vitals = sat.body.vitals;
            patch.stats = { ...(sat.body.stats || {}), restUntil: sat.up ? null : sat.restUntil };
            patch.activity = sat.up ? 'hunting' : 'resting';
            return sat.up;
        };

        const st = {
            wins: 0, died: false, combatActions: 0, shotActions: 0, skillUses: 0, heals: 0, gapHeals: 0,
            petHeals: 0, musicUses: 0, summonUses: 0, summonActions: 0, potionsUsed: 0, drunkPotions: {},
            damageTaken: 0, spellTaken: 0, petTaken: 0, summonDeaths: 0, foughtNpcIds: [], killedNpcs: {},
            attemptedFights: 0, pulls: 0, pullMobs: 0, areaPullHits: 0, mobsKilled: 0, shareCut: 0, walkedMs: 0, buffCasts: 0
        };
        const soulCrystals = [], round = {};
        let completedFights = 0, petWaits = 0, buffsTried = false, slotLimit = null, refused = 0;
        const held = () => materialize.items.length ? RoundLoot.addTo(patch.inventory || state.inventory, materialize.items) : patch.inventory || state.inventory;
        const keep = (loot) => {
            if (!loot?.length) return [];
            slotLimit ??= InventoryLimits.forState(state, roundProfile);
            const picked = RoundLoot.keep(held(), loot, slotLimit, roundProfile.maxLoad);
            refused += picked.refused;
            return picked.kept;
        };
        const level = Number(state.level || 1), nextLevelExp = Number(DataCache.experience?.[level]);
        let start = null, facts = null, marks = null, bound = timestamp, ended = null;
        const roundEnds = () => {
            if (Number(state.exp || 0) + materialize.exp >= nextLevelExp && ProgressionCap.levelForExperience(
                ProgressionCap.applyAward(state.exp, materialize.exp).totalExp, level) > level) return 'level';
            const Situations = invoke('GameServer/Bot/Situations');
            start ||= Situations.roundFacts(state);
            const now = { spent: st.shotActions + st.potionsUsed, items: materialize.items.length, adena: materialize.adena };
            const was = marks || { spent: 0, items: 0, adena: 0 };
            const moved = { supply: now.spent !== was.spent, bag: now.items !== was.items, money: now.adena !== was.adena || now.items !== was.items };
            marks = now;
            const adenaItems = materialize.items.reduce((sum, item) => Number(item.selfId) === 57 ? sum + Number(item.amount || 0) : sum, 0);
            facts = Situations.roundFacts({ ...state, inventory: moved.supply || moved.bag ? held() : state.inventory,
                adena: Number(state.adena || 0) + materialize.adena + adenaItems,
                stats: { ...(state.stats || {}), fightsWon: Number(state.stats?.fightsWon || 0) + st.wins } }, facts || start, moved);
            return Situations.roundCrossing(state.stats, start, facts);
        };
        const drinkToRest = (profile, resting, pet) => {
            const use = invoke('GameServer/Bot/Economy/EquipmentIncomeRoute').spotUseOf({ ...state, stats: patch.stats || state.stats });
            const drank = coldRestPotions(profile, patch.vitals, patch.stats, patch.inventory || state.inventory,
                clock.at, { resting, pet, shared: state.inventory, use });
            if (!drank.count) return 0;
            patch.inventory = drank.bag;
            patch.stats.coldCombat = { ...patch.stats.coldCombat, potionUntil: drank.until };
            st.potionsUsed += drank.count;
            for (const [selfId, count] of Object.entries(drank.drunk)) st.drunkPotions[selfId] = Number(st.drunkPotions[selfId] || 0) + count;
            if (Diagnostics.active()) Diagnostics.count('cold_fight', 'potion', 'rest', drank.count);
            return drank.ms;
        };
        const recordGapHeal = (healed, gap = true) => {
            wear(ColdClock.advance(clock, body(), healed.ms, 'standing', roundRates));
            st.heals += healed.casts;
            if (gap) st.gapHeals += healed.casts;
            st.petHeals += healed.petCasts;
            st.skillUses += healed.casts + healed.petCasts;
        };

        for (let i = 0; i < fights && !noPrey; i++) {
            if (i > 0 && (clock.at >= timestamp || st.combatActions >= actionBudget)) break;
            const engaged = i === 0 && !!continuing;
            if (lastFight && !engaged) break;
            if (st.mobsKilled + 1 > shareMobs && !engaged) {
                st.shareCut = Math.max(1, Math.ceil((timestamp - clock.at) / Math.max(1, walkMs)));
                break;
            }
            const curState = () => ({ ...state, vitals: patch.vitals, inventory: patch.inventory || state.inventory,
                stats: { ...(state.stats || {}), ...(patch.stats || {}) } });
            let target = null;
            if (!engaged) {
                const buffed = buffsTried ? null : castSoloBuffs(curState(), clock.at, roundProfile);
                if (buffed) {
                    buffsTried = buffed.buffCasts === 0;
                    applySoloBuffs(patch, buffed, clock.at);
                    wear(ColdClock.advance(clock, body(), buffed.durationMs, 'standing', roundRates));
                    st.buffCasts += buffed.buffCasts;
                }
                target = resolveFight({ state: curState(), spot, targetNpcId, rng, timestamp: clock.at, roundProfiles: profiles, round, scanOnly: true });
                if (!target.avoided) { wear(ColdClock.advance(clock, body(), walkMs, 'moving', roundRates)); st.walkedMs += walkMs; }
            }
            const fightState = curState();
            const result = target?.avoided ? target : countedBuilds('fight', 'solo', resolveFight, { state: fightState, spot,
                targetNpcId, rng, timestamp: clock.at, fightLimitMs: Math.max(1, timestamp - clock.at),
                maxActions: actionBudget - st.combatActions, roundProfiles: profiles, round, target: target?.target });
            if (result.avoided) {
                patch.stats.lastReason = result.reason;
                noPrey = result.reason === NO_PREY;
                if (result.needsRest) {
                    const cooldowns = { ...(patch.stats.coldCombat?.cooldowns || {}) };
                    const healed = coldHealBetweenFights(roundProfile, patch.vitals, cooldowns, clock.at, null, { wait: true });
                    if (healed.casts) {
                        patch.stats.coldCombat = { ...(patch.stats.coldCombat || ColdCombatProfile.seedSnapshot(fightState, clock.at)), cooldowns };
                        recordGapHeal(healed);
                        continue;
                    }
                    const drinkMs = drinkToRest(roundProfile, true, coldPetView(roundProfile, patch.stats.coldCombat?.summon, patch.vitals,
                        patch.stats.coldCombat?.cooldowns, clock.at));
                    events.push({ type: 'rest', weight: 2, summary: `${state.name || 'Bot'} sat down before another fight near ${spot.name}`,
                        meta: { spotId: spot.id, reason: result.reason } });
                    if (seat(ColdClock.sit(clock, body(), Math.max(soloRestMs(fightState, patch.vitals, { refused: true }), drinkMs),
                        timestamp, state, roundRates))) continue;
                }
                break;
            }
            st.attemptedFights += 1;
            if (result.won || result.died || result.fled) completedFights += 1;
            Object.assign(patch.vitals, { hp: result.hp, maxHp: result.maxHp, mp: result.mp, maxMp: result.maxMp });
            patch.inventory = result.inventory || patch.inventory || state.inventory;
            soulCrystals.push(...(result.soulCrystals || []));
            patch.stats = {
                ...(patch.stats || state.stats || {}), pveEncounter: result.encounter || null,
                coldCombat: {
                    ...(patch.stats?.coldCombat || ColdCombatProfile.seedSnapshot(fightState, timestamp)),
                    effects: result.effects || patch.stats?.coldCombat?.effects || [], cooldowns: result.cooldowns || {},
                    ...(result.potionUntil ? { potionUntil: result.potionUntil } : {}),
                    charges: result.charges || 0, chargeExpiresAt: result.chargeExpiresAt || null, summon: result.died ? null : (result.summon || null)
                }
            };
            materialize.exp += result.exp; materialize.sp += result.sp; materialize.adena += result.adena;
            materialize.items.push(...keep(result.loot));
            const rDbg = result.debug || {}, foughtMs = Math.max(Number(rDbg.durationMs || 0), Number(rDbg.killMs || 0));
            st.combatActions += Number(rDbg.actions || 0);
            petWaits += Number(rDbg.petWaits || 0);
            for (const k of SUM_KEYS) st[k] += Number(rDbg[k] || 0);
            if (rDbg.pullMobs > 0) { st.pulls += 1; st.pullMobs += rDbg.pullMobs; }
            for (const [selfId, count] of Object.entries(rDbg.drunkPotions || {})) {
                st.drunkPotions[selfId] = Number(st.drunkPotions[selfId] || 0) + Number(count);
            }
            if (result.won) {
                st.wins += 1;
                const paid = Math.max(1, Number(rDbg.killsPaid) || 1);
                st.mobsKilled += paid;
                if (Number(rDbg.mobSelfId) > 0) {
                    st.foughtNpcIds.push(Number(rDbg.mobSelfId));
                    st.killedNpcs[rDbg.mobSelfId] = (st.killedNpcs[rDbg.mobSelfId] || 0) + paid;
                }
            }
            if (result.died) {
                st.died = true; patch.activity = 'dead'; patch.deathCount = (state.stats?.deaths || 0) + 1;
                events.push({ type: 'death', summary: `${state.name || 'Bot'} died near ${spot.name}`, weight: 4,
                    meta: { spotId: spot.id, fights: i + 1, killer: Number(rDbg.mobSelfId) || 0 } });
                ColdClock.advance(clock, body(), foughtMs, 'standing', roundRates);
                bound = clock.at;
                break;
            }
            wear(ColdClock.advance(clock, body(), foughtMs, 'standing', roundRates));
            if (result.won && result.profile) {
                const shooter = round.shot ? { shot: round.shot, state: { ...fightState, inventory: round.inventory || patch.inventory }, shotActions: 0 } : null;
                recordGapHeal(coldHealBetweenFights(result.profile, patch.vitals, patch.stats.coldCombat.cooldowns, clock.at, patch.stats.coldCombat.summon, { shooter }));
                if (shooter) { round.shot = shooter.shot; st.shotActions += shooter.shotActions; }
            }
            if (result.won) ended = roundEnds();
            if (ended) { bound = clock.at; break; }

            const hpPct = patch.vitals.hp / Math.max(1, patch.vitals.maxHp || patch.vitals.hp);
            const mpPct = patch.vitals.mp / Math.max(1, patch.vitals.maxMp || patch.vitals.mp || 1);
            const summonLeft = patch.stats.coldCombat?.summon, fightProfile = result.profile || (result.fled ? roundProfile : null);
            const petView = coldPetView(fightProfile, summonLeft, patch.vitals, patch.stats.coldCombat?.cooldowns, clock.at);
            let resting = result.fled || (!patch.stats.pveEncounter && needsRest(fightState, patch.vitals, { pet: petView }));
            if (resting && !result.fled && fightProfile) {
                const healed = coldHealBetweenFights(fightProfile, patch.vitals, patch.stats.coldCombat.cooldowns, clock.at, null, { wait: true });
                if (healed.casts) { recordGapHeal(healed); resting = needsRest(fightState, patch.vitals, { pet: petView }); }
            }
            const drinkMs = result.won || resting ? drinkToRest(fightProfile || roundProfile, resting, petView) : 0;
            if (resting) {
                if (Diagnostics.active() && !RestPolicy.petRested(petView)) Diagnostics.count('cold_fight', 'pet', 'rest');
                wear(ColdClock.advance(clock, body(), Math.round(result.runMs || 0), 'moving', roundRates));
                events.push({ type: 'rest', summary: `${state.name || 'Bot'} sat down to recover near ${spot.name}`, weight: 2,
                    meta: { spotId: spot.id, hpPct, mpPct } });
                if (seat(ColdClock.sit(clock, body(), Math.max(soloRestMs(fightState, patch.vitals), drinkMs,
                    RestPolicy.petRested(petView) ? 0 : petRestMs(fightProfile, summonLeft, patch.vitals, clock.at)), timestamp, state, roundRates))) continue;
                break;
            }
            if (rDbg.timedOut) {
                if (patch.stats.pveEncounter?.slices >= PveEncounter.MAX_SLICES) {
                    patch.stats.pveEncounter = null; patch.stats.lastReason = 'pve_encounter_stalled'; completedFights += 1;
                    if (Diagnostics.active()) Diagnostics.count('cold_fight', 'stalled', 'all');
                }
                break;
            }
        }

        const raised = String(state.stats?.emptyGround ?? '') === String(spot.id);
        let unhuntable = noPrey && !raised && routeRefuses(state, spot, timestamp, profiles);
        if (noPrey) patch.stats.lastReason = NO_PREY;
        if (noPrey && !raised && !unhuntable) {
            const ready = getReady(state, patch, roundProfile, clock.at);
            st.summonUses += ready.summonUses; st.petHeals += ready.petCasts; st.skillUses += ready.summonUses + ready.petCasts;
            wear(ColdClock.advance(clock, body(), ready.ms, 'standing', roundRates));
            if (ready.restMs > 0) {
                patch.stats.lastReason = 'solo_recovery_needed';
                events.push({ type: 'rest', weight: 2, summary: `${state.name || 'Bot'} sat down to get ready near ${spot.name}`,
                    meta: { spotId: spot.id, reason: 'solo_recovery_needed' } });
                seat(ColdClock.sit(clock, body(), ready.restMs, timestamp, state, roundRates));
            } else if (!ready.acted) unhuntable = true;
        }
        const combatMs = clock.activeMs, doneAt = ColdClock.end(clock, bound);
        if (patch.activity === 'hunting') wear(ColdClock.advance(clock, body(), doneAt - clock.at, 'standing', roundRates));
        const restUntil = Number(patch.stats?.restUntil || 0);
        const fin = bgAddon.coldResBgSoloRoundFinalize({
            botName: String(state.name || ''), spotName: String(spot.name || ''),
            noPrey, unhuntable, share: share == null ? undefined : share, shareMobs, mobsKilled: st.mobsKilled,
            wins: st.wins, died: st.died, doneAt, restUntil: restUntil > 0 ? restUntil : undefined,
            rngRoll: st.died || restUntil > 0 ? 0 : rng()
        });
        if (fin.emptyGroundAction === 1) patch.stats.emptyGround = String(spot.id);
        else if (fin.emptyGroundAction === 2 && patch.stats.emptyGround != null) patch.stats.emptyGround = null;
        if (fin.carryOut != null) patch.stats.coldShare = { spotId: spot.id, carry: fin.carryOut };
        if (Diagnostics.active()) {
            if (refused > 0) Diagnostics.count('cold_fight', 'loot', 'refused', refused);
            if (patch.stats.pveEncounter) Diagnostics.count('cold_fight', 'continued', 'all');
            if (petWaits > 0) Diagnostics.count('cold_fight', 'pet', 'waits', petWaits);
            if (st.petTaken > 0) Diagnostics.count('cold_fight', 'pet', 'taken', Math.round(st.petTaken));
            if (st.summonDeaths > 0) Diagnostics.count('cold_fight', 'pet', 'deaths', st.summonDeaths);
            if (st.petHeals > 0) Diagnostics.count('cold_fight', 'pet', 'heals', st.petHeals);
        }
        const lootValue = invoke('GameServer/Bot/AI/BotHuntEfficiency').lootValue(materialize.items);
        if (fin.huntEventSummary) {
            events.push({ type: 'hunt', summary: fin.huntEventSummary, weight: fin.huntEventWeight, meta: { spotId: spot.id, wins: st.wins } });
        }
        return {
            patch, events, materialize, soulCrystals, doneAt, nextResolveAt: fin.nextResolveAt,
            debug: {
                ...(noPrey ? { reason: NO_PREY, unhuntable } : {}), elapsedMs, combatMs, seatedMs: clock.seatedMs,
                fights: completedFights, ended, pendingFight: !!patch.stats.pveEncounter, lootValue,
                dropsRolled: materialize.items.length, dropsAwarded: sumProp(materialize.items, 'amount'),
                spotId: spot.id, route: spot.route || null, targetNpcId: Number(targetNpcId) || null,
                targetOnSpot: ColdCombatProfile.spotSpawns(spot, targetNpcId) ? 1 : 0, ...st
            }
        };
    }
};

// Keep pause accounting outside the resolver's many lifecycle early returns.
// Even a missing spot or changed activity must clear a consumed pause.
const resolveSolo = BackgroundResolver.resolveSolo;
BackgroundResolver.resolveSolo = (options = {}) => {
    const timestamp = options.timestamp ?? Date.now();
    const competition = invoke('GameServer/Bot/Population/ColdCompetitionWait').consume(options.state, options.elapsedMs ?? 60000, timestamp);
    const reason = options.state?.stats?.coldCompetition?.action === 'contest' ? 'competition_contest' : 'competition_yield';
    if (competition.waiting) return soloEarly({ stats: { ...options.state?.stats, pveEncounter: null } }, competition.until, { reason, fights: 0, wins: 0 });
    const result = options.state?.stats?.coldCompetition?.wait && competition.state && competition.elapsedMs === 0
        ? soloEarly({ stats: competition.state.stats }, timestamp + 1000, { reason, fights: 0, wins: 0 })
        : countedBuilds('step', 'solo', resolveSolo, { ...options, state: competition.state, elapsedMs: competition.elapsedMs, timestamp });
    if (options.state?.stats?.pveEncounter && !Object.hasOwn(result.debug || {}, 'pendingFight')) {
        result.patch = { ...result.patch, stats: { ...(result.patch?.stats || options.state.stats), pveEncounter: null } };
    }
    if (options.state?.stats?.coldCompetition?.wait) {
        result.patch = { ...result.patch, stats: { ...(result.patch?.stats || competition.state.stats),
            coldCompetition: { ...competition.state.stats.coldCompetition, wait: null } } };
    }
    return result;
};
module.exports = BackgroundResolver;
BackgroundResolver.coldRestRegenPerTick = coldRestRegenPerTick;
