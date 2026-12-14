const loadNative = require('../../../NativeAddon').createRequiredLoader([
    'botPopPartyResRoundStart', 'botPopPartyResRoundBudget', 'botPopPartyResAssessAssembly',
    'botPopPartyResRaidFlags', 'botPopPartyResAdmissionGate', 'botPopPartyResSyncRest',
    'botPopPartyResAssemblyGate', 'botPopPartyResFinalizeRound'
]);
const addon = loadNative();
const PveEncounter = require('./ColdPveEncounter');
const Assembly = require('./PartyHuntingAssembly');
const ColdCompetitionWait = require('./ColdCompetitionWait');
const Material = require('./CraftMaterialParty');
const Roster = require('../../Clan/ClanRaidRoster');
const PartyAgreement = require('./PartyAgreement');
const PartyGoalPolicy = require('./PartyGoalPolicy');
const PartySpotRiskPolicy = require('./PartySpotRiskPolicy');
const ProgressionRates = invoke('GameServer/ProgressionRates');
const BackgroundResolver = invoke('GameServer/Bot/Population/BackgroundResolver');
const ColdCombatProfile = invoke('GameServer/Bot/Population/ColdCombatProfile');
const ColdKillRewards = invoke('GameServer/Bot/Population/ColdKillRewards');
const PartyAffinity = invoke('GameServer/Bot/Population/BackgroundPartyAffinity');
const PartyLootAllocator = invoke('GameServer/Bot/Population/PartyLootAllocator');
const PartyRewardMath = invoke('GameServer/Actor/PartyRewardMath');
const BotRoles = invoke('GameServer/Bot/AI/BotRoles');
const RoundLoot = invoke('GameServer/Bot/Population/RoundLoot');
const InventoryLimits = invoke('GameServer/Inventory/InventoryLimits');
const TargetMatchup = invoke('GameServer/Bot/AI/BotTargetMatchup');
const ClanRaidPolicy = invoke('GameServer/Clan/ClanRaidPolicy');
const ColdRaidEncounter = require('./ColdRaidEncounter');
const { RUN_SPEED } = require('./ColdTrip');
const ColdClock = require('./ColdClock');
const Diagnostics = require('../Economy/EconomyDiagnostics');

// A hunting party resolves again 45-135 s after a fight.
const PARTY_RESOLVE_MIN_MS = 45000;
const PARTY_RESOLVE_SPREAD_MS = 90000;
const PARTY_RESOLVE_MAX_MS = PARTY_RESOLVE_MIN_MS + PARTY_RESOLVE_SPREAD_MS;

const idleResults = (members, nextResolveAt, extra = null) => members.map((state) => ({
    state,
    result: { patch: {}, events: [], materialize: { exp: 0, sp: 0, adena: 0, items: [] }, nextResolveAt, ...(extra || {}) }
}));

const dissolvedResult = (members, memberNextResolveAt, reason, partyStats, extra = null) => {
    const { omitPartyNextResolveAt, ...rest } = extra || {};
    return {
        ...rest,
        memberResults: idleResults(members, memberNextResolveAt),
        events: [],
        nextResolveAt: null,
        partyPatch: { status: 'dissolved', ...(omitPartyNextResolveAt ? {} : { nextResolveAt: null }),
            stats: { ...partyStats, partyBreakReason: reason } },
        debug: { reason, fights: 0, wins: 0 }
    };
};

const memberVitals = (state) => {
    const level = Number(state.level || 1), v = state.vitals || {};
    const maxHp = Number(v.maxHp || v.hp || 100 + level * 35);
    const maxMp = Number(v.maxMp || v.mp || 50 + level * 18);
    return { hp: Number(v.hp ?? maxHp), maxHp, mp: Number(v.mp ?? maxMp), maxMp };
};

// A hunting party's round lives the time behind it as a solo round does.
function partyRound({ party, members, spot, elapsedMs, spotHunters, timestamp }) {
    const livingSince = members.filter((s) => !(Number(s.vitals?.hp) <= 0)).map((s) => Number(ColdClock.since(s, timestamp)));
    const { start, budgetMs } = addon.botPopPartyResRoundStart(Number(timestamp), Number(elapsedMs), livingSince);
    const profiles = TargetMatchup.stateProfiles(members[0], { capacityStates: members, buffed: true, timestamp: start });
    const admitted = TargetMatchup.spotShares(profiles, spot, { soloSafety: true });
    const density = BackgroundResolver.admittedDensity(spot, admitted);
    let walkMs = Infinity;
    for (const state of members) {
        const profile = ColdCombatProfile.fightProfile(state, start);
        walkMs = Math.min(walkMs, BackgroundResolver.soloWalkMs(density, profile.runSpd || RUN_SPEED,
            spot.spawnArea || undefined, ColdCombatProfile.attackReach(profile)));
    }
    const share = BackgroundResolver.soloShareMobs(spot, budgetMs, spotHunters, admitted);
    const { fights, actions, shareMobs } = addon.botPopPartyResRoundBudget(
        budgetMs, walkMs, share != null ? Number(share) : undefined, members.length >>> 0,
        String(party.stats?.coldShare?.spotId) === String(spot.id), Number(party.stats?.coldShare?.carry) || 0
    );
    return { budgetMs, start, walkMs, fights, actions, share, profiles, shareMobs };
}

function distributeRewards({ members, spot, kills: killCount, defeatedNpcIds = [], overhitContexts = [], rng, timestamp }) {
    const rates = ProgressionRates.profile();
    const levels = members.map((state) => Number(state.level || 1));
    const profiles = members.map((state) => ColdCombatProfile.fightProfile(state, timestamp));
    const spoilerIndex = members.findIndex((state) => BotRoles.isSpoiler(state));
    const kills = Array.from({ length: killCount }, (_, index) => ({ npcSelfId: defeatedNpcIds[index], overhitContext: overhitContexts[index] }));
    const rewards = ColdKillRewards.roll({
        spot, kills, killerLevel: Math.max(...levels), rng,
        spoiler: spoilerIndex >= 0 ? ColdKillRewards.spoilerFor(members[spoilerIndex], profiles[spoilerIndex]) : null,
        dropOwners: members.length
    });
    const memberProgression = members.map(() => ({ exp: 0, sp: 0 }));
    rewards.progression.forEach((kill) => {
        PartyRewardMath.sharesForLevels(levels, kill.exp, kill.sp).forEach((share) => {
            const gained = ColdKillRewards.scaledProgression(share, { rates, profile: profiles[share.index], timestamp });
            memberProgression[share.index].exp += gained.exp;
            memberProgression[share.index].sp += gained.sp;
        });
    });
    const adenaPerMember = Math.floor(rewards.adena / members.length);
    const adenaRemainder = rewards.adena - (adenaPerMember * members.length);
    const loot = members.map(() => []);
    rewards.loot.forEach(({ drops, owner, spoil }) => {
        if (drops.length) loot[owner].push(...drops);
        if (spoilerIndex >= 0) loot[spoilerIndex].push(...spoil.map((item) => ({ ...item, partySpoil: true })));
    });
    return members.map((state, index) => ({
        state, exp: memberProgression[index].exp, sp: memberProgression[index].sp,
        adena: adenaPerMember + (index < adenaRemainder ? 1 : 0), items: loot[index],
        limit: InventoryLimits.forState(state, profiles[index]), maxLoad: profiles[index].maxLoad
    }));
}

function completedRaidResult(party, members, completed, timestamp) {
    return {
        memberResults: idleResults(members, timestamp + 30000, { memoryEvents: [] }),
        events: [], nextResolveAt: null,
        partyPatch: { status: 'dissolved', nextResolveAt: null, stats: {
            raidEncounter: completed, pveEncounter: null, restUntil: null,
            partyBreakReason: 'raid_defeated', lastResolveAt: timestamp
        } },
        debug: { reason: 'raid_already_defeated', fights: 0, wins: 0, raidBossTemplateId: completed.bossTemplateId }
    };
}

let Situations = null;
function assembling(party, members, spot, timestamp, reason, short = false) {
    Situations ||= require('../Situations');
    const wait = short ? { at: null, absent: [] } : Assembly.wait(members, spot, timestamp);
    const assessed = addon.botPopPartyResAssessAssembly(
        spot.raidBoss === true, members.map((m) => Number(m.characterId)),
        wait.at ? Number(wait.at) : undefined, (wait.absent || []).map(Number),
        Number(party.stats?.assemblyAt) || 0, Number(timestamp), Boolean(short)
    );
    Situations.note(assessed.note);
    if (assessed.noteEndMoved) Situations.note('party:assembly:end_moved');
    return {
        memberResults: idleResults(members, assessed.memberNextResolveAt, { memoryEvents: [] }),
        events: [], nextResolveAt: assessed.nextResolveAt ?? null,
        ...(assessed.hasAssemblyAbsent ? { assemblyAbsent: assessed.absent } : {}),
        partyPatch: { ...(assessed.whole ? { status: 'dissolved', nextResolveAt: null } : {}),
            stats: { lastResolveAt: timestamp, assemblyAt: assessed.assemblyAt ?? null, ...(assessed.whole ? { partyBreakReason: Assembly.REASON } : {}) } },
        debug: { reason, fights: 0, wins: 0, spotId: spot.id }
    };
}

const BackgroundPartyResolver = {
    resolveMeetingLifecycle({ party, members, timestamp = Date.now(), episodeId = null, assessRelationship = null }) {
        if (!party || !members?.some((member) => member.stats?.tradeMeeting && !member.stats.partyMeeting)) return null;
        if (party.stats?.objective?.sourceKind === 'raid' && party.stats?.raidEncounter?.status === 'defeated') {
            return { ...completedRaidResult(party, members, party.stats.raidEncounter, timestamp), atomic: true };
        }
        const revival = require('./ColdPartyRevival').resolve({ party, members, timestamp, episodeId, assessRelationship });
        if (revival) return revival;
        const idleAt = timestamp + 30000;
        const memberResults = members.map((state) => {
            let result;
            if (state.activity === 'dead' || state.vitals.hp <= 0) {
                result = BackgroundResolver.resolveDeathRecovery(state, timestamp, timestamp - ColdClock.step(state, timestamp).elapsedMs);
            } else if (state.activity === 'resting') {
                result = BackgroundResolver.resolveRest(state, ColdClock.step(state, timestamp).elapsedMs, timestamp);
                if (!state.stats?.tradeMeeting && result.patch?.activity === 'hunting') {
                    result = { ...result, patch: { ...result.patch, activity: 'grouped' } };
                }
            } else if (state.stats?.tradeMeeting && state.activity === 'traveling') {
                result = BackgroundResolver.resolveSolo({ state, spot: null, timestamp });
            } else {
                result = { patch: {}, events: [], materialize: { exp: 0, sp: 0, adena: 0, items: [] }, nextResolveAt: idleAt };
            }
            return { state, result };
        });
        const nextResolveAt = Math.min(...memberResults.map(({ result }) => Number(result.nextResolveAt) || idleAt));
        return { atomic: true, memberResults, events: [], nextResolveAt, partyPatch: { stats: { lastResolveAt: timestamp } },
            debug: { reason: 'party_meeting_lifecycle', fights: 0, wins: 0 } };
    },

    resolve({ party, members, spot, targetNpcId = 0, lastFight = false, elapsedMs = 60000, spotHunters = 1, rng = Math.random,
        timestamp = Date.now(), episodeId = null, assessRelationship = null, raidOwner = null }) {
        const meeting = BackgroundPartyResolver.resolveMeetingLifecycle({ party, members, timestamp, episodeId, assessRelationship });
        if (meeting) return meeting;
        if (!party || !members?.length || !spot) {
            return { memberResults: [], events: [], partyPatch: {}, nextResolveAt: timestamp + 60000, debug: { reason: 'missing_party_members_or_spot' } };
        }
        const signs = require('../../Events/SevenSigns/Ground');
        const signsDenied = signs.verdict(signs.sealFor(spot), members[0], members) === false;
        const signsAccessResult = () => {
            if (signs.registering(party, spot, members, timestamp)) {
                const nextResolveAt = timestamp + 5000;
                return { atomic: true, events: [], nextResolveAt, memberResults: idleResults(members, nextResolveAt),
                    partyPatch: { stats: { signsWaitAt: party.stats?.signsWaitAt ?? timestamp, lastResolveAt: timestamp } },
                    debug: { reason: 'seven_signs_registration', fights: 0, wins: 0 } };
            }
            return dissolvedResult(members, timestamp + 1000, 'seven_signs_access', { lastResolveAt: timestamp }, { atomic: true });
        };
        if (signsDenied && !members.some((s) => s.vitals?.hp <= 0 || s.activity === 'resting')) return signsAccessResult();
        const materialHunt = Material.isObjective(party.stats?.objective);
        if (materialHunt && !party.stats.pveEncounter && !Material.needs(members, party.stats.objective, party.stats.agreement).length) {
            return dissolvedResult(members, timestamp + 1000, 'craft_materials_collected', { lastResolveAt: timestamp }, { atomic: true });
        }
        if (materialHunt) targetNpcId = Material.target(party, members);
        const targetOnSpot = ColdCombatProfile.spotSpawns(spot, targetNpcId) ? 1 : 0;
        const rawObjBossId = party.stats?.objective?.raidBossTemplateId || party.stats?.objective?.npcId;
        const { raidObjective, raidCombatActive } = addon.botPopPartyResRaidFlags(
            spot.raidBoss === true, spot.raidBossTemplateId != null ? Number(spot.raidBossTemplateId) : undefined,
            String(party.stats?.objective?.sourceKind || ''), rawObjBossId != null ? Number(rawObjBossId) : undefined,
            String(party.stats?.raidEncounter?.status || ''), Boolean(party.stats?.raidEncounter?.encounter)
        );
        const marked = !!Roster.markerFor(party);
        const admission = marked ? Roster.admission(party, members, spot, {
            owner: raidOwner, timestamp, arrived: Assembly.ready(party, members, spot)
        }) : null;
        if (marked) {
            const admReason = admission?.reason || 'raid_roster_not_opened';
            const inCancel = Roster.CANCEL_REASONS.includes(admReason);
            const needWait = (!admission.ok || (!admission.held && party.stats?.raidEncounter?.status === 'defeated'))
                && !inCancel && !['party_assembling', 'raid_roster_incomplete'].includes(admReason)
                && party.stats?.rosterRecheck !== admReason;
            const gate = addon.botPopPartyResAdmissionGate(
                true, Boolean(admission.ok), Boolean(admission.held),
                admission.reason ? String(admission.reason) : undefined, inCancel,
                members.some((member) => member.activity === 'resting'), Boolean(party.stats?.raidEncounter?.encounter),
                String(party.stats?.raidEncounter?.status || ''), String(party.stats?.rosterRecheck || ''),
                needWait ? Boolean(Assembly.wait(members, spot, timestamp).at) : false
            );
            if (gate.action === 'recheck') {
                (Situations ||= require('../Situations')).note('party:assembly:recheck');
                return { atomic: true, memberResults: idleResults(members, timestamp), events: [], nextResolveAt: timestamp,
                    partyPatch: { stats: { lastResolveAt: timestamp, rosterRecheck: gate.reason } },
                    debug: { reason: gate.reason, fights: 0, wins: 0, spotId: spot.id } };
            }
            if (gate.action === 'assembling') return { atomic: true, ...assembling(party, members, spot, timestamp, gate.reason) };
            if (gate.action === 'cancel_dissolved') {
                return dissolvedResult(members, null, gate.reason, { lastResolveAt: timestamp }, { atomic: true, omitPartyNextResolveAt: true });
            }
        }

        let raidSnapshot = raidObjective ? ColdRaidEncounter.begin(party, spot, targetNpcId, timestamp) : null;
        const completed = party.stats?.raidEncounter?.status === 'defeated' ? party.stats.raidEncounter : raidSnapshot;
        if (raidObjective && completed?.status === 'defeated') return completedRaidResult(party, members, completed, timestamp);
        if (raidObjective && spot.raidWorldAvailable === false) {
            return dissolvedResult(members, timestamp + 1000, 'raid_unavailable', party.stats || {}, { omitPartyNextResolveAt: true });
        }
        const revival = !raidCombatActive && require('./ColdPartyRevival').resolve({ party, members, timestamp, episodeId, assessRelationship });
        if (revival) return revival;
        if (!raidCombatActive && members.some((s) => s.vitals.hp <= 0)) {
            const memberResults = members.map((state) => ({ state, result: state.vitals.hp <= 0
                ? BackgroundResolver.resolveDeathRecovery(state, timestamp, timestamp - ColdClock.step(state, timestamp).elapsedMs)
                : { patch: {}, events: [], materialize: { exp: 0, sp: 0, adena: 0, items: [] }, nextResolveAt: timestamp + 1000 } }));
            const nextResolveAt = Math.max(...memberResults.map((r) => r.result.nextResolveAt));
            for (const { state, result } of memberResults) {
                if ((result.patch.vitals?.hp ?? state.vitals.hp) > 0) {
                    result.patch = { ...result.patch, activity: 'resting', stats: { ...(result.patch.stats || state.stats), restUntil: nextResolveAt } };
                }
                result.nextResolveAt = nextResolveAt;
            }
            return { memberResults, events: [], nextResolveAt,
                partyPatch: { stats: { ...party.stats, restUntil: nextResolveAt, lastResolveAt: timestamp } },
                debug: { reason: 'party_pvp_recovery', fights: 0, wins: 0 } };
        }

        const raidRecovery = marked && raidObjective && !raidCombatActive && !admission?.held && party.stats?.raidPreparation?.status === 'ready'
            && members.some((state) => !invoke('GameServer/Bot/AI/RestPolicy').raidReady(state));
        if ((members.some((state) => state.activity === 'resting') || raidRecovery) && !raidCombatActive) {
            const partyRestUntil = Math.max(Number(party.stats?.restUntil || 0), ...members.map((state) => Number(state.stats?.restUntil || 0)));
            const memberResults = members.map((state) => ({
                state,
                result: BackgroundResolver.resolveRest({
                    ...state, activity: 'resting', stats: { ...(state.stats || {}), restUntil: partyRestUntil || null }
                }, ColdClock.step(state, timestamp).elapsedMs, timestamp, { party: true, hunt: !raidObjective })
            }));
            const sync = addon.botPopPartyResSyncRest(
                memberResults.map(({ result }) => String(result.patch.activity || '')),
                memberResults.map(({ result }) => Number(result.patch.stats?.restUntil || 0)),
                Number(timestamp), Boolean(signsDenied), Boolean(raidObjective),
                Number(party.cohesion || 0.65), Number(party.risk || 0.25), Number(party.stats?.rests || 0)
            );
            const restUntilOut = sync.nextRestUntil ?? null;
            const synchronizedMemberResults = sync.isResting
                ? memberResults.map(({ state, result }) => ({ state, result: {
                    ...result,
                    patch: { ...result.patch, activity: 'resting', stats: { ...(result.patch.stats || {}), restUntil: restUntilOut } },
                    events: (result.events || []).filter((event) => event.type !== 'recovered'),
                    nextResolveAt: restUntilOut
                } }))
                : memberResults.map(({ state, result }) => ({ state, result: {
                    ...result, patch: { ...result.patch, activity: 'grouped' }, nextResolveAt: sync.nextResolveAt
                } }));
            return {
                memberResults: synchronizedMemberResults, events: [],
                partyPatch: { cohesion: sync.cohesion, risk: sync.risk, stats: {
                    ...(party.stats || {}), rests: sync.rests, restUntil: restUntilOut, lastResolveAt: timestamp
                } },
                nextResolveAt: sync.nextResolveAt,
                debug: {
                    activity: sync.debugActivity, fights: 0, wins: 0, losses: 0, deaths: 0, resting: sync.restingCount,
                    dropsRolled: 0, dropsAwarded: 0, spotId: spot.id, route: spot.route || null
                }
            };
        }
        if (signsDenied) return signsAccessResult();

        const raid = raidObjective;
        const previousRaid = party.stats?.raidEncounter;
        const raidParticipants = new Set(raid && previousRaid?.status === 'active'
            && previousRaid.raidInstanceId === raidSnapshot?.raidInstanceId
            && Number(raidSnapshot?.resetAt || 0) <= Number(previousRaid.updatedAt || 0)
            ? previousRaid.participantIds : []);
        const raidComposition = raid ? (party.stats?.objective?.opportunisticRaid
            ? require('./OpportunisticRaidPolicy').composition(members) : ClanRaidPolicy.composition(members)) : null;
        const understaffed = !admission?.held && party.stats?.objective?.clanGoalKey
            && members.length < Math.max(2, Number(party.stats.objective.minPartySize) || 3);
        const raidRosterIncomplete = raid && !admission?.held && !raidComposition.ready;
        const assemblyReady = !(understaffed || raidRosterIncomplete) && Assembly.ready(party, raidCombatActive || admission?.held
            ? members.filter((m) => !admission?.held || Number(m.vitals?.hp) > 0).map((m) => ({ ...m, activity: 'grouped' })) : members, spot);
        const assemblyGate = addon.botPopPartyResAssemblyGate(
            Boolean(raid), Boolean(admission?.held), Boolean(party.stats?.objective?.clanGoalKey),
            members.length >>> 0, Number(party.stats?.objective?.minPartySize || 0),
            Boolean(raidComposition?.ready), String(raidComposition?.reason || ''),
            Boolean(assemblyReady), Boolean(party.stats?.objective?.opportunisticRaid),
            assemblyReady && !party.stats?.objective?.opportunisticRaid && Boolean(require('../../RaidBoss/GrandBossRules').isGrandBoss(spot)),
            Number(party.stats?.objective?.expiresAt), Number(timestamp)
        );
        if (assemblyGate.action === 'assembling') return assembling(party, members, spot, timestamp, assemblyGate.reason, assemblyGate.short);
        if (party.stats?.assemblyAt) (Situations ||= require('../Situations')).note('party:assembly:done');
        if (assemblyGate.action === 'native_wait') {
            return {
                memberResults: idleResults(members, assemblyGate.nextResolveAt, { eventWait: 'raid_wait_native_activation' }),
                atomic: true, events: [], partyPatch: { stats: { assemblyAt: null, rosterRecheck: null } },
                nextResolveAt: assemblyGate.nextResolveAt, debug: { reason: 'raid_wait_native_activation', fights: 0, wins: 0 }
            };
        }
        if (raid && !raidCombatActive) {
            const preparation = BackgroundResolver.prepareRaidParty(members, timestamp);
            const previous = party.stats?.raidPreparation || {};
            if (preparation.casts > 0 || preparation.needsRest || previous.status !== 'ready') {
                return {
                    memberResults: preparation.memberResults, events: [],
                    partyPatch: { stats: {
                        raidPreparation: {
                            status: preparation.ready ? 'ready' : 'preparing',
                            startedAt: Number(previous.startedAt || timestamp), updatedAt: timestamp,
                            readyAt: preparation.ready ? timestamp : null, passes: Number(previous.passes || 0) + 1,
                            buffCasts: Number(previous.buffCasts || 0) + preparation.buffCasts,
                            musicCasts: Number(previous.musicCasts || 0) + preparation.musicCasts,
                            summonCasts: Number(previous.summonCasts || 0) + preparation.summonCasts,
                            chargeCasts: Number(previous.chargeCasts || 0) + preparation.chargeCasts,
                            remainingBuffs: preparation.remainingBuffs, remainingMusic: preparation.remainingMusic
                        },
                        raidEncounter: raidSnapshot, assemblyAt: null, rosterRecheck: null,
                        restUntil: preparation.restUntil, lastResolveAt: timestamp
                    } },
                    nextResolveAt: preparation.nextResolveAt,
                    debug: {
                        reason: preparation.ready ? 'raid_prepared' : 'raid_preparing', fights: 0, wins: 0,
                        raidBossTemplateId: raidSnapshot.bossTemplateId, buffCasts: preparation.buffCasts,
                        musicUses: preparation.musicCasts, summonUses: preparation.summonCasts, chargeCasts: preparation.chargeCasts
                    }
                };
            }
        }

        const alreadyFailed = raid && members.filter((m) => m.vitals.hp <= 0
            && !require('../../Clan/ClanRaidExpedition').helper(party, m)).some((m, index) =>
            require('./RaidCasualtyPolicy').disposition(m, {
                previousDamageCasualties: index, remainingHpRatio: Number(raidSnapshot?.hp) / Math.max(1, Number(raidSnapshot?.maxHp || 1))
            }) !== 'continue');
        const round = raid ? null : partyRound({ party, members, spot, elapsedMs, spotHunters, timestamp });
        const fightBudget = raid ? Number(!alreadyFailed) : round.fights;
        let fights = 0, attemptedFights = 0, wins = 0, losses = 0, combatActions = 0, combatMs = 0;
        let raidActionBound = false, skillUses = 0, heals = 0, petHeals = 0, musicUses = 0;
        let recharges = 0, summonUses = 0, summonActions = 0, potionsUsed = 0;
        let avoidedReason = null, bound = timestamp, ended = null, mobsKilled = 0, restUntil = null;
        let pending = raid ? raidSnapshot?.encounter || null : PveEncounter.read(party.stats?.pveEncounter, PveEncounter.key(members, spot, party.partyId), timestamp);
        const overhitContexts = [], defeatedNpcIds = [];
        const combatHelp = new Map(), memberShotActions = new Map(), memberPotions = new Map(), memberSoulCrystals = new Map();
        const helperRecoveries = raidCombatActive && admission?.held
            ? require('../../Clan/ClanRaidHelperRecovery').recover(party, members, timestamp) : new Map();
        const clock = ColdClock.open(round ? round.start : timestamp);
        const ratesById = new Map(members.map((s) => [s.characterId, ColdClock.rates(s, ColdCombatProfile.fightProfile(s, clock.at), clock.at)]));
        const huntRates = round ? ratesById : new Map();
        const creditedFrom = timestamp - Math.max(0, elapsedMs);
        let combatMembers = members.map((state) => {
            if (helperRecoveries.has(state.characterId)) return { ...state, vitals: { ...state.vitals, hp: 0 } };
            if (raid && pending) return { ...state, vitals: { ...state.vitals } };
            const { profile, standing } = ratesById.get(state.characterId);
            const vitals = { hp: Math.max(0, Number(state.vitals?.hp ?? profile.maxHp)), maxHp: profile.maxHp,
                mp: Math.max(0, Number(state.vitals?.mp ?? profile.maxMp)), maxMp: profile.maxMp };
            if (!(vitals.hp > 0)) return { ...state, vitals };
            return { ...state, ...ColdClock.regen({ vitals, stats: state.stats }, clock.at - Math.max(creditedFrom, ColdClock.since(state, timestamp)), standing, profile) };
        });
        const huntBuffs = raid || pending ? null : BackgroundResolver.castHuntPartyBuffs(combatMembers, clock.at);
        if (huntBuffs) combatMembers = huntBuffs.members;
        const restsNow = (state, resolved, vitals) => !raid && BackgroundResolver.needsRest(state, vitals, {
            party: true, pet: BackgroundResolver.petViewForState(resolved, vitals, clock.at)
        });
        const alive = (member) => Number(member.vitals?.hp || 0) > 0;
        const sitDown = () => {
            const needMs = Math.max(0, ...combatMembers.filter(alive).map((member) =>
                (Number(BackgroundResolver.resolveRest(member, 0, clock.at, { party: true, hunt: true }).patch.stats.restUntil) || 0) - clock.at));
            const sat = ColdClock.sitAll(clock, combatMembers, needMs, timestamp, huntRates, { party: true });
            combatMembers = sat.members;
            if (!sat.up) restUntil = sat.restUntil;
            return sat.up;
        };
        Situations ||= require('../Situations');
        const lineStart = new Map(), lineFacts = new Map();
        const linesCrossed = (fought) => {
            for (let index = 0; index < fought.length; index++) {
                const member = fought[index], state = members[index];
                if (!(member.shotActions > 0) && !member.drunkPotions) continue;
                const id = state.characterId;
                if (!lineStart.has(id)) lineStart.set(id, Situations.roundFacts(state));
                const facts = Situations.roundFacts({ ...state, inventory: member.state.inventory },
                    lineFacts.get(id) || lineStart.get(id), { supply: true });
                lineFacts.set(id, facts);
                const name = Situations.roundCrossing(state.stats, lineStart.get(id), facts);
                if (name) return name;
            }
            return null;
        };
        for (let i = 0; i < fightBudget; i++) {
            if (lastFight && !pending) break;
            if (round && i > 0 && (clock.at >= timestamp || combatActions >= round.actions)) {
                if (clock.at < timestamp && Diagnostics.active()) Diagnostics.count('cold_fight', 'party', 'action_bound');
                break;
            }
            if (round && !pending && mobsKilled + 1 > round.shareMobs) break;
            const walkMs = round && !pending ? round.walkMs : 0;
            combatMembers = ColdClock.advanceAll(clock, combatMembers, walkMs, 'moving', huntRates);
            const encounter = BackgroundResolver.resolvePartyFight({
                members: combatMembers, spot, targetNpcId, rng, timestamp: clock.at, encounter: pending,
                partyId: party.partyId, encounterKey: raidSnapshot?.key || null, sharedEncounter: raid, partyProfiles: round?.profiles || null
            });
            if (encounter.avoided) { avoidedReason = encounter.reason; break; }
            combatMs += walkMs;
            attemptedFights += 1;
            pending = encounter.encounter || null;
            if (raid) {
                for (const member of combatMembers) if (alive(member)) raidParticipants.add(Number(member.characterId));
                raidSnapshot = ColdRaidEncounter.record(party, raidSnapshot, encounter, timestamp, raidParticipants);
            }
            if (encounter.won || !pending) fights += 1;
            for (const help of encounter.help || []) combatHelp.set(`${help.sourceId}:${help.targetId}:${help.type}`, help);
            combatActions += Number(encounter.debug?.actions || 0);
            raidActionBound ||= raid && encounter.debug?.actionBound === true;
            const foughtMs = Math.max(Number(encounter.debug?.durationMs || 0),
                encounter.won ? Math.max(0, ...encounter.members.map((m) => Number(m.readyAt) || 0)) : 0);
            combatMs += foughtMs;
            const foughtAt = clock.at + foughtMs;
            let healedMs = 0;
            skillUses += encounter.members.reduce((sum, m) => sum + Number(m.skillUses || 0), 0);
            heals += encounter.members.reduce((sum, m) => sum + Number(m.heals || 0), 0);
            recharges += encounter.debug?.recharges || 0;
            musicUses += encounter.members.reduce((sum, m) => sum + Number(m.musicUses || 0), 0);
            summonUses += Number(encounter.debug?.summonUses || 0);
            summonActions += Number(encounter.debug?.summonActions || 0);
            potionsUsed += Number(encounter.debug?.potionsUsed || 0);
            if (encounter.won && !raid) {
                const healed = BackgroundResolver.healPartyPetsBetweenFights(encounter.members, foughtAt);
                combatMs += healed.ms;
                healedMs = healed.ms;
                skillUses += healed.petCasts;
            }
            petHeals += encounter.members.reduce((sum, m) => sum + Number(m.petHeals || 0), 0);
            for (const member of encounter.members) {
                const id = Number(member.state.characterId);
                memberShotActions.set(id, (memberShotActions.get(id) || 0) + Number(member.shotActions || 0));
                if (member.drunkPotions) {
                    const drunk = memberPotions.get(id) || {};
                    for (const [selfId, count] of Object.entries(member.drunkPotions)) drunk[selfId] = Number(drunk[selfId] || 0) + Number(count);
                    memberPotions.set(id, drunk);
                }
                if (member.soulCrystals?.length) {
                    const outcomes = memberSoulCrystals.get(id) || [];
                    outcomes.push(...member.soulCrystals);
                    memberSoulCrystals.set(id, outcomes);
                }
            }
            combatMembers = encounter.members.map((member) => ({
                ...member.state, vitals: { ...member.vitals },
                stats: { ...(member.state.stats || {}), coldCombat: {
                    ...(member.state.stats?.coldCombat || ColdCombatProfile.seedSnapshot(member.state, foughtAt + healedMs)),
                    effects: member.profile.effects || member.state.stats?.coldCombat?.effects || [],
                    cooldowns: member.cooldowns, ...(member.potionUntil ? { potionUntil: member.potionUntil } : {}),
                    charges: member.charges || 0, chargeExpiresAt: member.chargeExpiresAt || null
                } }
            }));
            combatMembers = ColdClock.advanceAll(clock, combatMembers, foughtMs, 'standing', huntRates);
            combatMembers = ColdClock.advanceAll(clock, combatMembers, healedMs, 'standing', huntRates);
            if (encounter.won) {
                wins += 1;
                const paid = Math.max(1, Number(encounter.debug?.killsPaid) || 1);
                mobsKilled += paid;
                for (let kill = 1; kill <= paid; kill++) {
                    if (Number(encounter.debug?.mobSelfId) > 0) defeatedNpcIds.push(Number(encounter.debug.mobSelfId));
                    overhitContexts.push(kill === paid ? encounter.debug?.overhitContext || null : null);
                }
            } else if (!pending) losses += 1;
            if (encounter.won && round) ended = linesCrossed(encounter.members);
            if (round && !ended && combatMembers.some((m) => Number(m.vitals?.hp || 0) <= 0)) ended = 'death';
            if (ended) { bound = clock.at; break; }
            if (round && pending && foughtMs > 0 && pending.slices < PveEncounter.MAX_SLICES) continue;
            if (!encounter.won || combatMembers.some((m) => Number(m.vitals?.hp || 0) <= 0)) break;
            if (combatMembers.some((m) => restsNow(m, m, m.vitals)) && !sitDown()) break;
        }
        if (!raid && pending && pending.slices >= PveEncounter.MAX_SLICES) { pending = null; fights += 1; losses += 1; }
        if (!restUntil && !pending && combatMembers.some((m) => alive(m) && restsNow(m, m, m.vitals))) sitDown();
        const doneAt = ColdClock.end(clock, bound);
        if (!restUntil) combatMembers = ColdClock.advanceAll(clock, combatMembers, doneAt - clock.at, 'standing', huntRates);

        const rewards = distributeRewards({ members, spot, kills: mobsKilled, defeatedNpcIds, overhitContexts, rng, timestamp });
        const helpEvents = invoke('GameServer/Social/ColdCombatHelpMemory').eventsFor([...combatHelp.values()],
            episodeId, timestamp, assessRelationship, (id) => members.find((m) => Number(m.characterId) === id));
        const HuntActivity = require('../../Social/SharedHuntActivity');
        const noLosses = losses === 0 && combatMembers.every((m) => Number(m.vitals?.hp) > 0);
        const huntActivity = HuntActivity.coldProgress(party.stats?.recommendationHunt, members,
            !raid && noLosses ? Math.min(Math.max(0, elapsedMs), PARTY_RESOLVE_MAX_MS, combatMs) : 0, timestamp);
        const huntEvents = wins > 0 && noLosses
            ? invoke('GameServer/Social/SharedHuntMemory').eventsForGroup(members.map((m) => Number(m.characterId)),
                episodeId, timestamp, assessRelationship, (id) => members.find((m) => Number(m.characterId) === id),
                (source, target) => huntActivity.pending[HuntActivity.pairKey(source, target)]) : [];
        const memoryEvents = [...helpEvents, ...huntEvents].slice(0, 64);
        HuntActivity.consumeCold(huntActivity, memoryEvents);

        const casualties = combatMembers.filter((m) => Number(m.vitals?.hp) <= 0 && !require('../../Clan/ClanRaidExpedition').helper(party, m));
        const remainingHpRatio = Number(raidSnapshot?.hp || 0) / Math.max(1, Number(raidSnapshot?.maxHp || 1));
        const raidFailed = raid && raidSnapshot?.status !== 'defeated' && casualties.some((m, index) =>
            require('./RaidCasualtyPolicy').disposition(m, { previousDamageCasualties: index, remainingHpRatio }) !== 'continue');
        const raidDefeated = raid && raidSnapshot?.status === 'defeated';
        if (raidFailed) { raidSnapshot = ColdRaidEncounter.fail(party, raidSnapshot, timestamp, 'party_death'); pending = null; }
        const memberRngs = rewards.map((_, i) => (!helperRecoveries.has(members[i].characterId) && !raid && !ended ? Number(rng()) : 0));
        const fin = addon.botPopPartyResFinalizeRound({
            raid: Boolean(raid), raidActionBound: Boolean(raidActionBound), combatMs: Number(combatMs),
            timestamp: Number(timestamp), doneAt: Number(doneAt), ended: ended ? String(ended) : undefined,
            attemptedFights: Number(attemptedFights), avoidedReason: avoidedReason ? String(avoidedReason) : undefined,
            fights: Number(fights), wins: Number(wins), losses: Number(losses), pendingFight: Boolean(pending),
            restUntil: restUntil ? Number(restUntil) : undefined, partyCohesion: Number(party.cohesion || 0.65),
            partyRisk: Number(party.risk || 0.25), partyFightsResolved: Number(party.stats?.fightsResolved || 0),
            partyFightsWon: Number(party.stats?.fightsWon || 0), partyDeaths: Number(party.stats?.deaths || 0),
            partyRests: Number(party.stats?.rests || 0), roundHasShare: round?.share != null,
            roundShareMobs: round?.share != null ? Number(round.shareMobs) : 0, mobsKilled: Number(mobsKilled),
            raidFailed: Boolean(raidFailed), raidDefeated: Boolean(raidDefeated),
            members: rewards.map(({ state, items }, index) => {
                const resolved = combatMembers[index] || state, isHelper = helperRecoveries.has(state.characterId);
                const rv = resolved.vitals || memberVitals(state), fv = state.vitals || {};
                const preHp = Math.max(0, Number(rv.hp || 0));
                return {
                    characterId: Number(state.characterId), initialHp: Number(state.vitals?.hp),
                    initialDeaths: Number(state.stats?.deaths || 0), level: Number(state.level || 1),
                    hasResolvedVitals: Boolean(resolved.vitals),
                    resolvedMaxHp: resolved.vitals?.maxHp != null ? Number(resolved.vitals.maxHp) : undefined,
                    resolvedHpOr: Number(resolved.vitals?.hp || 0),
                    resolvedMaxMp: resolved.vitals?.maxMp != null ? Number(resolved.vitals.maxMp) : undefined,
                    resolvedMpOr: Number(resolved.vitals?.mp || 0), fallbackHp: fv.hp != null ? Number(fv.hp) : undefined,
                    fallbackMaxHp: Number(fv.maxHp || 0), fallbackHpOr: Number(fv.hp || 0),
                    fallbackMp: fv.mp != null ? Number(fv.mp) : undefined, fallbackMaxMp: Number(fv.maxMp || 0),
                    fallbackMpOr: Number(fv.mp || 0),
                    needsRest: !isHelper && !pending && preHp > 0 ? Boolean(restsNow(state, resolved, rv)) : false,
                    isHelperRecovery: isHelper, dropsRolled: items.length,
                    dropsAwarded: items.reduce((sum, item) => sum + Number(item.amount || 0), 0), rngRoll: memberRngs[index]
                };
            })
        });

        const events = [];
        const memberResults = rewards.map(({ state, exp, sp, adena, items }, index) => {
            const recovery = helperRecoveries.get(state.characterId);
            if (recovery) return { state, result: { ...recovery, materialize: { exp: 0, sp: 0, adena, items } } };
            const resolved = combatMembers[index] || state, mOut = fin.memberOutputs[index];
            if (mOut.newlyDead) {
                events.push({ characterId: state.characterId, type: 'death',
                    summary: `${state.name || 'Bot'} died while grouped near ${spot.name}`,
                    weight: 4, meta: { partyId: party.partyId, spotId: spot.id, fights, wins } });
            }
            const dropsRolled = items.length, dropsAwarded = items.reduce((sum, item) => sum + Number(item.amount || 0), 0);
            return { state, result: {
                patch: {
                    activity: mOut.activity, spotId: spot.id, deathCount: mOut.deathCount,
                    inventory: resolved.inventory || state.inventory,
                    vitals: { hp: mOut.hp, maxHp: mOut.maxHp, mp: mOut.mp, maxMp: mOut.maxMp },
                    stats: {
                        ...(resolved.stats || {}), ...(raid ? { restUntil: null } : {}),
                        ...(avoidedReason ? { lastReason: avoidedReason } : {}),
                        coldCombat: mOut.clearColdCombat ? { ...(resolved.stats?.coldCombat || {}), charges: 0, chargeExpiresAt: null, summon: null }
                            : resolved.stats?.coldCombat,
                        partyHistory: PartyAffinity.recordRun(state, members)
                    }
                },
                events: [], memoryEvents: memoryEvents.filter((event) => event.sourceId === Number(state.characterId)),
                materialize: { exp, sp, adena, items }, soulCrystals: memberSoulCrystals.get(Number(state.characterId)) || [],
                doneAt, nextResolveAt: mOut.nextResolveAt,
                debug: {
                    partyId: party.partyId, partyRoster: fin.partyRoster, fights: fin.fights, wins: fin.wins, losses: fin.losses,
                    ended, dropsRolled, dropsAwarded, spotId: spot.id, route: spot.route || null, aggregate: true,
                    targetNpcId: Number(targetNpcId) || null, targetOnSpot, defeatedNpcIds: [...defeatedNpcIds],
                    populationTelemetryOwner: index === 0, shotActions: memberShotActions.get(Number(state.characterId)) || 0,
                    drunkPotions: memberPotions.get(Number(state.characterId)) || null,
                    ...(index === 0 ? { combatActions, skillUses, heals, recharges, musicUses, partyBuffCasts: huntBuffs?.buffCasts || 0 } : {})
                }
            } };
        });

        const pickup = { bags: combatMembers.map((m) => m.inventory),
            takes: (state, bag, item) => { const { limit, maxLoad } = rewards[members.indexOf(state)]; return RoundLoot.keep(bag, [item], limit, maxLoad).refused === 0; } };
        const lootDistribution = PartyAgreement.allocate(memberResults, party.stats?.agreement, { rng, needScore: PartyGoalPolicy.itemNeed, ...pickup })
            || PartyLootAllocator.transferGearDrops(memberResults, pickup);
        if (lootDistribution.refused > 0 && Diagnostics.active()) Diagnostics.count('cold_fight', 'loot', 'refused', lootDistribution.refused);
        let distributedMemberResults = lootDistribution.memberResults;
        const partyRestUntil = fin.partyRestUntil ?? null;
        if (restUntil) {
            distributedMemberResults = distributedMemberResults.map(({ state, result }) => ({
                state,
                result: result.patch.activity === 'dead' ? { ...result, nextResolveAt: partyRestUntil } : (() => {
                    const rest = BackgroundResolver.resolveRest({ ...state, activity: 'resting', vitals: result.patch.vitals,
                        stats: { ...(state.stats || {}), ...(result.patch.stats || {}) } }, 0, doneAt, { party: true, hunt: true });
                    return {
                        ...result,
                        patch: { ...result.patch, ...rest.patch, activity: 'resting',
                            stats: { ...(result.patch.stats || {}), ...(rest.patch.stats || {}), restUntil: partyRestUntil } },
                        events: [...(result.events || []), ...(rest.events || [])],
                        nextResolveAt: partyRestUntil, debug: { ...(result.debug || {}), rest: rest.debug }
                    };
                })()
            }));
        }

        if (wins > 0) events.push({ characterId: party.leaderId, type: 'party_hunt',
            summary: `Party ${party.partyId} won ${wins} fights near ${spot.name}`,
            weight: fin.partyHuntWeight, meta: { partyId: party.partyId, spotId: spot.id, fights, wins, losses } });
        lootDistribution.transfers.forEach((transfer) => events.push({
            characterId: transfer.to.characterId, type: 'party_gear_share',
            summary: `${transfer.from.name || 'A party member'} gave ${transfer.item.name || `Item ${transfer.item.selfId}`} to ${transfer.to.name || 'a party member'} who needed it`,
            weight: 2, meta: { partyId: party.partyId, fromCharacterId: transfer.from.characterId, itemId: transfer.item.selfId }
        }));
        if (raidFailed) events.push({
            characterId: party.leaderId, type: 'raid_failed', summary: `Party ${party.partyId} failed its raid near ${spot.name}`,
            weight: 4, meta: { partyId: party.partyId, spotId: spot.id, raidBossTemplateId: Number(spot.raidBossTemplateId),
                remainingHpRatio: raidSnapshot?.remainingHpRatio, reason: 'party_death' }
        });
        for (const entry of distributedMemberResults) {
            entry.result.debug.fights = fin.fights;
            entry.result.debug.losses = fin.losses;
            entry.result.debug.pendingFight = !!pending;
            if (raid) {
                entry.result.debug.raidBossTemplateId = Number(spot.raidBossTemplateId);
                entry.result.debug.raidDefeated = raidSnapshot?.status === 'defeated';
                entry.result.debug.raidFailed = raidSnapshot?.status === 'failed';
                entry.result.debug.raidRemainingHpRatio = raidSnapshot?.remainingHpRatio ?? null;
                entry.result.debug.raidWinnerPartyId = raidSnapshot?.winnerPartyId || null;
            }
        }
        const outerNextResolveAt = fin.dissolved ? null
            : partyRestUntil || (raid ? fin.raidNextResolveAt : ended ? doneAt : doneAt + PARTY_RESOLVE_MIN_MS + Math.round(rng() * PARTY_RESOLVE_SPREAD_MS));

        return {
            ...(materialHunt ? { atomic: true } : {}), ...(fin.unhuntable ? { unhuntable: true } : {}),
            memberResults: distributedMemberResults, events,
            ...((raidFailed || raidDefeated) && raidParticipants.size ? { raidOutcome: {
                bossName: spot.name, participantIds: raidDefeated ? raidSnapshot.combatParticipantIds : [...raidParticipants],
                ...(raidDefeated ? { winningParticipantIds: [...raidParticipants] } : {})
            } } : {}),
            partyPatch: {
                ...(fin.dissolved ? { status: 'dissolved', nextResolveAt: null } : {}),
                cohesion: fin.cohesion, risk: fin.risk,
                stats: {
                    ...(fin.partyBreakReason ? { partyBreakReason: fin.partyBreakReason } : {}),
                    ...(lootDistribution.agreement ? { agreement: lootDistribution.agreement } : {}),
                    ...(materialHunt ? { materialTargetNpcId: targetNpcId } : {}),
                    pveEncounter: raid ? null : pending,
                    ...(fin.coldShareCarry != null ? { coldShare: { spotId: spot.id, carry: fin.coldShareCarry } } : {}),
                    recommendationHunt: huntActivity,
                    ...(raid ? { raidEncounter: { ...raidSnapshot, participantIds: [...raidParticipants] } } : {}),
                    ...(marked && attemptedFights > 0 ? { raidAdmission: admission.proof } : {}),
                    assemblyAt: null, rosterRecheck: null, fightsResolved: fin.fightsResolved, fightsWon: fin.fightsWon,
                    deaths: fin.partyDeathsTotal, rests: fin.partyRestsTotal, restUntil: partyRestUntil, lastResolveAt: timestamp
                }
            },
            nextResolveAt: outerNextResolveAt,
            debug: {
                fights: fin.fights, attemptedFights, pendingFight: !!pending, wins: fin.wins, losses: fin.losses, deaths: fin.deaths,
                raidFailed, raidRemainingHpRatio: raidSnapshot?.remainingHpRatio ?? null, resting: fin.resting,
                dropsRolled: fin.dropsRolled, dropsAwarded: fin.dropsAwarded, spotId: spot.id, route: spot.route || null,
                combatActions, skillUses, heals, petHeals, musicUses, recharges, partyBuffCasts: huntBuffs?.buffCasts || 0,
                summonUses, summonActions, potionsUsed, targetNpcId: Number(targetNpcId) || null, targetOnSpot,
                raidBossTemplateId: raid ? Number(spot.raidBossTemplateId) : null,
                raidDefeated: raidSnapshot?.status === 'defeated', raidWinnerPartyId: raidSnapshot?.winnerPartyId || null, defeatedNpcIds
            }
        };
    }
};

const resolveParty = BackgroundPartyResolver.resolve;
BackgroundPartyResolver.resolve = (options = {}) => {
    const timestamp = options.timestamp ?? Date.now();
    const competition = ColdCompetitionWait.consumeParty(options.party, options.members || [], options.elapsedMs ?? 60000, timestamp);
    const hadWait = [options.party, ...(options.members || [])].some((state) => state?.stats?.coldCompetition?.wait);
    const paused = competition.waiting || (hadWait && competition.elapsedMs === 0);
    const members = competition.members || options.members || [];
    const result = paused ? {
        memberResults: idleResults(members, competition.until || timestamp + 1000), events: [], partyPatch: {},
        nextResolveAt: competition.until || timestamp + 1000,
        debug: { reason: options.party?.stats?.coldCompetition?.action === 'yield' ? 'competition_yield' : 'competition_contest', fights: 0, wins: 0 }
    } : resolveParty({ ...options, party: competition.party, members, elapsedMs: competition.elapsedMs, timestamp });
    if (options.party?.stats?.pveEncounter && !Object.hasOwn(result.debug || {}, 'pendingFight')) {
        result.partyPatch = { ...result.partyPatch, stats: { ...(result.partyPatch?.stats || options.party.stats), pveEncounter: null } };
    }
    if (competition.waiting) return result;
    if (competition.party !== options.party) {
        result.partyPatch = { ...result.partyPatch, stats: { ...(result.partyPatch?.stats || competition.party.stats), coldCompetition: competition.party.stats.coldCompetition } };
    }
    const cleared = new Map(members.filter((state, index) => state !== options.members?.[index]).map((state) => [state.characterId, state]));
    result.memberResults = (result.memberResults || []).map((entry) => {
        const state = cleared.get(entry.state.characterId);
        return !state ? entry : { ...entry, result: { ...entry.result, patch: { ...entry.result.patch,
            stats: { ...(entry.result.patch?.stats || state.stats), coldCompetition: state.stats.coldCompetition } } } };
    });
    return result;
};
const resolveWithCompetition = BackgroundPartyResolver.resolve;
BackgroundPartyResolver.resolve = (options = {}) => PartySpotRiskPolicy.record(
    options.party, resolveWithCompetition(options), options.timestamp ?? Date.now());
Object.assign(BackgroundPartyResolver, { PARTY_RESOLVE_MIN_MS, PARTY_RESOLVE_SPREAD_MS });
module.exports = BackgroundPartyResolver;
