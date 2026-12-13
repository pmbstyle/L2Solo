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

const RAID_RESOLVE_INTERVAL_MS = 15000;
// A hunting party resolves again 45-135 s after a fight.
const PARTY_RESOLVE_MIN_MS = 45000;
const PARTY_RESOLVE_SPREAD_MS = 90000;
const PARTY_RESOLVE_MAX_MS = PARTY_RESOLVE_MIN_MS + PARTY_RESOLVE_SPREAD_MS;

function clamp(value, min, max) {
    return Math.max(min, Math.min(max, value));
}

function memberVitals(state) {
    const level = Number(state.level || 1);
    const vitals = state.vitals || {};
    const maxHp = Number(vitals.maxHp || vitals.hp || 100 + level * 35);
    const maxMp = Number(vitals.maxMp || vitals.mp || 50 + level * 18);

    return {
        hp: Number(vitals.hp ?? maxHp),
        maxHp,
        mp: Number(vitals.mp ?? maxMp),
        maxMp
    };
}

// A hunting party's round lives the time behind it as a solo round does
// (BackgroundResolver.resolveSolo, the same walk and share rules): each new mob
// costs the walk to it, each fight its simulated time, at the members' damage
// together (two damage dealers kill a mob in about half the time, as in C4),
// and the gap heals theirs; a rest ends the round (the rest is its own step).
// At most the longest resolve interval: like a solo bot, a party does not
// catch up on a long gap such as a server stop. The mobs it hunts are the ones
// the party may fight, judged by its strength together (the party matchup
// verdict, as its forecast reads it: TargetMatchup.spotShares over the members'
// buffed profiles), so they may hold mobs a member skips alone and leave out
// what is too dangerous for the party. The walk is the shortest of the
// members' (the first to reach a mob engages it) at those mobs' density; the
// kills are at most one hunter's share of their production per member
// (soloShareMobs over the spot's bots), its fraction carried to the next round
// on the spot (stats.coldShare). fights: the CPU bound, one per walk that
// starts in the round, as solo's, 48 actions each. profiles: the pick's (its
// fights take only those mobs). start: the round's clock, budgetMs before its
// step: the party acts together once its latest living member is free (a later
// clock is that member's own last action's end, ColdClock.since), within the
// step's credited hunt and at most PARTY_RESOLVE_MAX_MS of it; its profiles are
// the members' at it.
function partyRound({ party, members, spot, elapsedMs, spotHunters, timestamp }) {
    const start = Math.max(timestamp - Math.min(Math.max(0, elapsedMs), PARTY_RESOLVE_MAX_MS),
        ...members.filter((state) => !(Number(state.vitals?.hp) <= 0)).map((state) => ColdClock.since(state, timestamp)));
    const budgetMs = timestamp - start;
    const profiles = TargetMatchup.stateProfiles(members[0], { capacityStates: members, buffed: true, timestamp: start });
    const admitted = TargetMatchup.spotShares(profiles, spot, { soloSafety: true });
    const density = BackgroundResolver.admittedDensity(spot, admitted);
    let walkMs = Infinity;
    for (const state of members) {
        const profile = ColdCombatProfile.fightProfile(state, start);
        walkMs = Math.min(walkMs, BackgroundResolver.soloWalkMs(density, profile.runSpd || RUN_SPEED,
            spot.spawnArea || undefined, ColdCombatProfile.attackReach(profile)));
    }
    const fights = Math.ceil(budgetMs / Math.max(1, walkMs)) + 1;
    const share = BackgroundResolver.soloShareMobs(spot, budgetMs, spotHunters, admitted);
    const carry = share !== null && String(party.stats?.coldShare?.spotId) === String(spot.id)
        ? Number(party.stats.coldShare.carry) || 0 : 0;
    return { budgetMs, start, walkMs, fights, actions: fights * 48, share, profiles,
        shareMobs: share === null ? Infinity : share * members.length + carry };
}

// kills: the mobs the round killed, every mob of a won pull one. items: the drops each
// member rolled, before the party's loot rule hands them out; limit and maxLoad: its
// bag's slots and carrying load, the C4 pickup rule's (RoundLoot.keep).
function distributeRewards({ members, spot, kills: killCount, defeatedNpcIds = [], overhitContexts = [], rng, timestamp }) {
    const rates = ProgressionRates.profile();
    const levels = members.map((state) => Number(state.level || 1));
    const profiles = members.map((state) => ColdCombatProfile.fightProfile(state, timestamp));
    const spoilerIndex = members.findIndex((state) => BotRoles.isSpoiler(state));
    const kills = Array.from({ length: killCount }, (_, index) => ({
        npcSelfId: defeatedNpcIds[index],
        overhitContext: overhitContexts[index]
    }));
    const rewards = ColdKillRewards.roll({
        spot,
        kills,
        killerLevel: Math.max(...levels),
        rng,
        spoiler: spoilerIndex >= 0 ? ColdKillRewards.spoilerFor(members[spoilerIndex], profiles[spoilerIndex]) : null,
        dropOwners: members.length
    });
    const memberProgression = members.map(() => ({ exp: 0, sp: 0 }));
    rewards.progression.forEach((kill) => {
        PartyRewardMath.sharesForLevels(levels, kill.exp, kill.sp).forEach((share) => {
            const gained = ColdKillRewards.scaledProgression(share, {
                rates, profile: profiles[share.index], timestamp
            });
            memberProgression[share.index].exp += gained.exp;
            memberProgression[share.index].sp += gained.sp;
        });
    });
    const adenaPerMember = Math.floor(rewards.adena / members.length);
    const adenaRemainder = rewards.adena - (adenaPerMember * members.length);
    const loot = members.map(() => []);
    rewards.loot.forEach(({ drops, owner, spoil }) => {
        if (drops.length) loot[owner].push(...drops);
        if (spoilerIndex >= 0) loot[spoilerIndex].push(...spoil.map(item => ({ ...item, partySpoil: true })));
    });

    return members.map((state, index) => ({
        state,
        exp: memberProgression[index].exp,
        sp: memberProgression[index].sp,
        adena: adenaPerMember + (index < adenaRemainder ? 1 : 0),
        items: loot[index],
        limit: InventoryLimits.forState(state, profiles[index]),
        maxLoad: profiles[index].maxLoad
    }));
}

function completedRaidResult(party, members, completed, timestamp) {
    return {
        memberResults: members.map(state => ({ state, result: {
            patch: {}, events: [], memoryEvents: [],
            materialize: { exp: 0, sp: 0, adena: 0, items: [] }, nextResolveAt: timestamp + 30000
        } })), events: [], nextResolveAt: null,
        partyPatch: { status: 'dissolved', nextResolveAt: null, stats: {
            raidEncounter: completed, pveEncounter: null, restUntil: null,
            partyBreakReason: 'raid_defeated', lastResolveAt: timestamp
        } },
        debug: { reason: 'raid_already_defeated', fights: 0, wins: 0,
            raidBossTemplateId: completed.bossTemplateId }
    };
}

// An assembling party (not all on its ground): it steps at its members' latest known
// end, a trip's arrival; with none on its way the members off its ground leave it
// (assemblyAbsent: the party step releases them, party_assembly_timeout). A roster that
// cannot start whoever arrives (short of its objective's minimum, a raid roster missing a
// role) and a raid roster missing anyone break up whole. No poll and no clock: a C4 party
// waits for the members on their way and goes on without the one nothing brings.
// Counted: party:assembly:wait (a step that waits), :end_moved (the end it waited for
// passed and a later one stands), :failed (members released), :done (gathered after a wait),
// :stuck (all on the ground, none on the way, yet not gathered: the party breaks up whole).
let Situations = null;
function assembling(party, members, spot, timestamp, reason, short = false) {
    Situations ||= require('../Situations');
    const wait = short ? { at: null, absent: [] } : Assembly.wait(members, spot, timestamp);
    const absent = wait.at ? [] : !short && wait.absent.length ? wait.absent : members.map(member => Number(member.characterId));
    // A raid roster starts only whole: one member missing ends it (dissolved: every member released).
    const whole = absent.length && (absent.length === members.length || spot.raidBoss === true);
    const before = Number(party.stats?.assemblyAt) || 0;
    if (wait.at) {
        Situations.note('party:assembly:wait');
        if (before && before <= timestamp) Situations.note('party:assembly:end_moved');
    } else Situations.note(short || wait.absent.length ? 'party:assembly:failed' : 'party:assembly:stuck');
    const nextResolveAt = wait.at || (whole ? null : timestamp + 1000);
    return {
        memberResults: members.map(state => ({ state, result: {
            patch: {}, events: [], memoryEvents: [],
            materialize: { exp: 0, sp: 0, adena: 0, items: [] }, nextResolveAt: nextResolveAt || timestamp + 1000
        } })),
        events: [], nextResolveAt,
        ...(absent.length && !whole ? { assemblyAbsent: absent } : {}),
        partyPatch: { ...(whole ? { status: 'dissolved', nextResolveAt: null } : {}),
            stats: { lastResolveAt: timestamp, assemblyAt: wait.at, ...(whole ? { partyBreakReason: Assembly.REASON } : {}) } },
        debug: { reason, fights: 0, wins: 0, spotId: spot.id }
    };
}

const BackgroundPartyResolver = {
    resolveMeetingLifecycle({ party, members, timestamp = Date.now(), episodeId = null, assessRelationship = null }) {
        if (!party || !members?.some(member => member.stats?.tradeMeeting && !member.stats.partyMeeting)) return null;
        // A confirmed hot victory is terminal even if a personal agreement is held.
        if (party.stats?.objective?.sourceKind === 'raid' && party.stats?.raidEncounter?.status === 'defeated') {
            return { ...completedRaidResult(party, members, party.stats.raidEncounter, timestamp), atomic: true };
        }
        // Membership survives a paid personal journey. The roster owner
        // advances finite transitions without replacing the meeting leg.
        const revival = require('./ColdPartyRevival').resolve({ party, members, timestamp, episodeId, assessRelationship });
        if (revival) return revival;
        const idleAt = timestamp + 30000;
        const memberResults = members.map(state => {
            let result;
            if (state.activity === 'dead' || state.vitals.hp <= 0) {
                result = BackgroundResolver.resolveDeathRecovery(state, timestamp, timestamp - ColdClock.step(state, timestamp).elapsedMs);
            } else if (state.activity === 'resting') {
                result = BackgroundResolver.resolveRest(state, ColdClock.step(state, timestamp).elapsedMs, timestamp);
                if (!state.stats?.tradeMeeting && result.patch?.activity === 'hunting')
                    result = { ...result, patch: { ...result.patch, activity: 'grouped' } };
            } else if (state.stats?.tradeMeeting && state.activity === 'traveling') {
                result = BackgroundResolver.resolveSolo({ state, spot: null, timestamp });
            } else {
                result = { patch: {}, events: [], materialize: { exp: 0, sp: 0, adena: 0, items: [] }, nextResolveAt: idleAt };
            }
            return { state, result };
        });
        const nextResolveAt = Math.min(...memberResults.map(({ result }) => Number(result.nextResolveAt) || idleAt));
        return { atomic: true, memberResults, events: [], nextResolveAt,
            partyPatch: { stats: { lastResolveAt: timestamp } },
            debug: { reason: 'party_meeting_lifecycle', fights: 0, wins: 0 } };
    },

    // lastFight: the party's next act waits for the engaged fight: it starts no new one (PveEncounter.holdsTrip).
    // spotHunters: the bots on the spot, from the caller's occupancy (the kill share).
    resolve({ party, members, spot, targetNpcId = 0, lastFight = false, elapsedMs = 60000, spotHunters = 1, rng = Math.random,
        timestamp = Date.now(), episodeId = null, assessRelationship = null, raidOwner = null }) {
        const meeting = BackgroundPartyResolver.resolveMeetingLifecycle({ party, members, timestamp, episodeId, assessRelationship });
        if (meeting) return meeting;
        if (!party || !members?.length || !spot) {
            return {
                memberResults: [],
                events: [],
                partyPatch: {},
                nextResolveAt: timestamp + 60000,
                debug: { reason: 'missing_party_members_or_spot' }
            };
        }
        const signs = require('../../Events/SevenSigns/Ground');
        const signsDenied = signs.verdict(signs.sealFor(spot), members[0], members) === false;
        const signsAccessResult = () => {
            if (signs.registering(party, spot, members, timestamp)) {
                const nextResolveAt = timestamp + 5000;
                return { atomic: true, events: [], nextResolveAt,
                    memberResults: members.map(state => ({ state, result: { patch: {}, events: [], nextResolveAt,
                        materialize: { exp: 0, sp: 0, adena: 0, items: [] } } })),
                    partyPatch: { stats: { signsWaitAt: party.stats?.signsWaitAt ?? timestamp, lastResolveAt: timestamp } },
                    debug: { reason: 'seven_signs_registration', fights: 0, wins: 0 } };
            }
            return { memberResults: members.map(state => ({ state, result: { patch: {}, events: [],
                materialize: { exp: 0, sp: 0, adena: 0, items: [] }, nextResolveAt: timestamp + 1000 } })),
            atomic: true, events: [], nextResolveAt: null, partyPatch: { status: 'dissolved', nextResolveAt: null,
                stats: { partyBreakReason: 'seven_signs_access', lastResolveAt: timestamp } },
            debug: { reason: 'seven_signs_access', fights: 0, wins: 0 } };
        };
        if (signsDenied && !members.some(s => s.vitals?.hp <= 0 || s.activity === 'resting')) {
            return signsAccessResult();
        }
        const materialHunt = Material.isObjective(party.stats?.objective);
        if (materialHunt && !party.stats.pveEncounter && !Material.needs(members, party.stats.objective, party.stats.agreement).length) {
            return { memberResults: members.map(state => ({ state, result: { patch: {}, events: [],
                materialize: { exp: 0, sp: 0, adena: 0, items: [] }, nextResolveAt: timestamp + 1000 } })),
                atomic: true, events: [], nextResolveAt: null, partyPatch: { status: 'dissolved', nextResolveAt: null,
                    stats: { partyBreakReason: 'craft_materials_collected', lastResolveAt: timestamp } },
                debug: { reason: 'craft_materials_collected', fights: 0, wins: 0 } };
        }
        if (materialHunt) targetNpcId = Material.target(party, members);
        const targetOnSpot = ColdCombatProfile.spotSpawns(spot, targetNpcId) ? 1 : 0;
        const raidObjective = spot.raidBoss === true
            && party.stats?.objective?.sourceKind === 'raid'
            && Number(party.stats.objective.raidBossTemplateId || party.stats.objective.npcId)
                === Number(spot.raidBossTemplateId);
        const marked = !!Roster.markerFor(party);
        const admission = marked ? Roster.admission(party, members, spot, { owner: raidOwner, timestamp,
            arrived: Assembly.ready(party, members, spot) }) : null;
        // Sitting is not hunting readiness. A complete, current roster must
        // still run the recovery below; rejecting it here drops every MP/HP
        // tick and leaves preparation permanently waiting for its own rest.
        const recoveringAssembly = admission?.reason === 'party_assembling'
            && members.some(member => member.activity === 'resting') && !party.stats?.raidEncounter?.encounter;
        if (marked && (!admission.ok && !recoveringAssembly || !admission.held && party.stats?.raidEncounter?.status === 'defeated')) {
            const reason = admission.reason || 'raid_roster_not_opened';
            // The owner's snapshot (raidOwner) is read when the party row is published: a
            // roster the members moved past since (a level, a class, a reservation, the
            // composition) is refused on a snapshot behind them. It waits for the next one,
            // which this step's commit publishes (party:assembly:recheck): due at once, its
            // step runs on that row (its publication moves the leader's due, partyPut);
            // refused again on it, or gathering, or short of a member, it waits as any assembly.
            if (!Roster.CANCEL_REASONS.includes(reason) && !['party_assembling', 'raid_roster_incomplete'].includes(reason)
                && party.stats?.rosterRecheck !== reason && !Assembly.wait(members, spot, timestamp).at) {
                (Situations ||= require('../Situations')).note('party:assembly:recheck');
                return { atomic: true, memberResults: members.map(state => ({ state, result: { patch: {}, events: [],
                    materialize: { exp: 0, sp: 0, adena: 0, items: [] }, nextResolveAt: timestamp } })), events: [],
                nextResolveAt: timestamp, partyPatch: { stats: { lastResolveAt: timestamp, rosterRecheck: reason } },
                debug: { reason, fights: 0, wins: 0, spotId: spot.id } };
            }
            // A roster its clan no longer stands behind ends; one not yet gathered or
            // admitted waits as any assembly.
            if (!Roster.CANCEL_REASONS.includes(reason)) return { atomic: true, ...assembling(party, members, spot, timestamp, reason) };
            return { atomic: true, memberResults: members.map(state => ({ state, result: { patch: {}, events: [],
                materialize: { exp: 0, sp: 0, adena: 0, items: [] }, nextResolveAt: null } })), events: [], nextResolveAt: null,
            partyPatch: { status: 'dissolved', stats: { lastResolveAt: timestamp, partyBreakReason: reason } }, debug: { reason, fights: 0, wins: 0 } };
        }
        const raidCombatActive = raidObjective
            && party.stats?.raidEncounter?.status === 'active'
            && !!party.stats.raidEncounter.encounter;

        let raidSnapshot = raidObjective
            ? ColdRaidEncounter.begin(party, spot, targetNpcId, timestamp) : null;
        // A hot victory has already issued its rewards. Complete it before
        // availability, resurrection, assembly, or preparation can reopen it.
        const completed = party.stats?.raidEncounter?.status === 'defeated'
            ? party.stats.raidEncounter : raidSnapshot;
        if (raidObjective && completed?.status === 'defeated') {
            return completedRaidResult(party, members, completed, timestamp);
        }

        if (raidObjective && spot.raidWorldAvailable === false) {
            return { memberResults: members.map(state => ({ state, result: { patch: {}, events: [],
                materialize: { exp: 0, sp: 0, adena: 0, items: [] }, nextResolveAt: timestamp + 1000 } })),
                events: [], nextResolveAt: null, partyPatch: { status: 'dissolved',
                    stats: { ...party.stats, partyBreakReason: 'raid_unavailable' } },
                debug: { reason: 'raid_unavailable', fights: 0, wins: 0 } };
        }
        const revival = !raidCombatActive && require('./ColdPartyRevival').resolve({ party, members, timestamp, episodeId, assessRelationship });
        if (revival) return revival;
        // A cold PvP casualty holds the roster through the ordinary recovery
        // delay. Neither standing regeneration nor the next PvE fight revives it.
        if (!raidCombatActive && members.some(s => s.vitals.hp <= 0)) {
            const memberResults = members.map(state => ({ state, result: state.vitals.hp <= 0
                ? BackgroundResolver.resolveDeathRecovery(state, timestamp, timestamp - ColdClock.step(state, timestamp).elapsedMs)
                : { patch: {}, events: [], materialize: { exp: 0, sp: 0, adena: 0, items: [] }, nextResolveAt: timestamp + 1000 } }));
            const nextResolveAt = Math.max(...memberResults.map(r => r.result.nextResolveAt));
            for (const { state, result } of memberResults) {
                if ((result.patch.vitals?.hp ?? state.vitals.hp) > 0) {
                    result.patch = { ...result.patch, activity: 'resting',
                        stats: { ...(result.patch.stats || state.stats), restUntil: nextResolveAt } };
                }
                result.nextResolveAt = nextResolveAt;
            }
            return { memberResults, events: [], nextResolveAt,
                partyPatch: { stats: { ...party.stats, restUntil: nextResolveAt, lastResolveAt: timestamp } },
                debug: { reason: 'party_pvp_recovery', fights: 0, wins: 0 } };
        }
        // A party shares its hunting cadence.  If even one member is resting,
        // pause the whole group: otherwise the resolver keeps granting fights
        // and draining the exhausted member on every cold tick.
        // Buff completion is not resource readiness. The ordinary party's
        // 18% MP floor can admit an exhausted healer after paid raid buffs,
        // while the clan estimate budgets 85% of maximum mana. Finish the
        // native recovery (95% HP/required MP) before opening a new raid.
        const raidRecovery = marked && raidObjective && !raidCombatActive && !admission?.held && party.stats?.raidPreparation?.status === 'ready'
            && members.some(state => !invoke('GameServer/Bot/AI/RestPolicy').raidReady(state));
        if ((members.some((state) => state.activity === 'resting') || raidRecovery) && !raidCombatActive) {
            const partyRestUntil = Math.max(
                Number(party.stats?.restUntil || 0),
                ...members.map((state) => Number(state.stats?.restUntil || 0))
            );
            const memberResults = members.map((state) => ({
                state,
                result: BackgroundResolver.resolveRest({
                    ...state,
                    activity: 'resting',
                    // A party sits down together.  Members already ready do
                    // not wake and consume solo capacity while the healer is
                    // still recovering.
                    stats: { ...(state.stats || {}), restUntil: partyRestUntil || null }
                    // Seated over its own credited time: a member whose clock is later lived the rest.
                }, ColdClock.step(state, timestamp).elapsedMs, timestamp, { party: true, hunt: !raidObjective })
            }));
            const resting = memberResults.filter(({ result }) => result.patch.activity === 'resting').length;
            const nextRestUntil = resting
                ? Math.max(...memberResults.map(({ result }) => Number(result.patch.stats?.restUntil || 0)))
                : null;
            const synchronizedMemberResults = resting
                ? memberResults.map(({ state, result }) => ({
                    state,
                    result: {
                        ...result,
                        patch: {
                            ...result.patch,
                            activity: 'resting',
                            stats: { ...(result.patch.stats || {}), restUntil: nextRestUntil }
                        },
                        // A ready member is still waiting for the group. Do
                        // not claim it returned to hunting until the shared
                        // party recovery actually completes.
                        events: (result.events || []).filter((event) => event.type !== 'recovered'),
                        nextResolveAt: nextRestUntil
                    }
                }))
                : memberResults.map(({ state, result }) => ({
                    state,
                    result: {
                        ...result,
                        patch: { ...result.patch, activity: 'grouped' },
                        nextResolveAt: timestamp + (signsDenied ? 1000 : raidObjective ? RAID_RESOLVE_INTERVAL_MS : 45000)
                    }
                }));

            return {
                memberResults: synchronizedMemberResults,
                events: [],
                partyPatch: {
                    cohesion: Number(party.cohesion || 0.65),
                    risk: Number(party.risk || 0.25),
                    stats: {
                        ...(party.stats || {}),
                        rests: Number(party.stats?.rests || 0) + 1,
                        restUntil: nextRestUntil,
                        lastResolveAt: timestamp
                    }
                },
                nextResolveAt: resting ? nextRestUntil : timestamp + (signsDenied ? 1000 : raidObjective ? RAID_RESOLVE_INTERVAL_MS : 45000),
                debug: {
                    activity: resting > 0 ? 'resting' : 'recovered',
                    fights: 0,
                    wins: 0,
                    losses: 0,
                    deaths: 0,
                    resting,
                    dropsRolled: 0,
                    dropsAwarded: 0,
                    spotId: spot.id,
                    route: spot.route || null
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
        const assemblyMembers = raidCombatActive || admission?.held
            ? members.filter(member => !admission?.held || Number(member.vitals?.hp) > 0).map((member) => ({ ...member, activity: 'grouped' }))
            : members;
        // Never remote combat, nor a member's physical spot rewritten: the party gathers first.
        if (understaffed || raidRosterIncomplete || !Assembly.ready(party, assemblyMembers, spot)) {
            return assembling(party, members, spot, timestamp, understaffed ? 'clan_party_understaffed'
                : raidRosterIncomplete ? raidComposition.reason : 'party_assembling', understaffed || raidRosterIncomplete);
        }
        if (party.stats?.assemblyAt) (Situations ||= require('../Situations')).note('party:assembly:done');

        if (party.stats?.objective?.opportunisticRaid || require('../../RaidBoss/GrandBossRules').isGrandBoss(spot)) {
            // Travel/rest are simulated; this roster opens its encounter only
            // as native actors, including actual adds, healing and shot use.
            // Main's raid director activates it (the members turn hot) or
            // dissolves it (the members are released, each with its own due),
            // at the latest when the expedition expires: the wait's end.
            const expiresAt = Number(party.stats.objective.expiresAt);
            const nextResolveAt = expiresAt > timestamp ? expiresAt : timestamp + 10000;
            return { memberResults: members.map(state => ({ state, result: { patch: {}, events: [],
                materialize: { exp: 0, sp: 0, adena: 0, items: [] }, nextResolveAt,
                eventWait: 'raid_wait_native_activation' } })),
                atomic: true, events: [], partyPatch: { stats: { assemblyAt: null, rosterRecheck: null } }, nextResolveAt,
                debug: { reason: 'raid_wait_native_activation', fights: 0, wins: 0 } };
        }
        if (raid && !raidCombatActive) {
            const preparation = BackgroundResolver.prepareRaidParty(members, timestamp);
            const previous = party.stats?.raidPreparation || {};
            const firstPreparation = previous.status !== 'ready';
            // Preparation is a real phase, not free work hidden inside the
            // opening combat slice. Any cast, recovery need, or first ready
            // assessment commits before the boss can act.
            if (preparation.casts > 0 || preparation.needsRest || firstPreparation) {
                const status = preparation.ready ? 'ready' : 'preparing';
                return {
                    memberResults: preparation.memberResults,
                    events: [],
                    partyPatch: { stats: {
                        raidPreparation: {
                            status,
                            startedAt: Number(previous.startedAt || timestamp),
                            updatedAt: timestamp,
                            readyAt: preparation.ready ? timestamp : null,
                            passes: Number(previous.passes || 0) + 1,
                            buffCasts: Number(previous.buffCasts || 0) + preparation.buffCasts,
                            musicCasts: Number(previous.musicCasts || 0) + preparation.musicCasts,
                            summonCasts: Number(previous.summonCasts || 0) + preparation.summonCasts,
                            chargeCasts: Number(previous.chargeCasts || 0) + preparation.chargeCasts,
                            remainingBuffs: preparation.remainingBuffs,
                            remainingMusic: preparation.remainingMusic
                        },
                        raidEncounter: raidSnapshot,
                        assemblyAt: null,
                        rosterRecheck: null,
                        restUntil: preparation.restUntil,
                        lastResolveAt: timestamp
                    } },
                    nextResolveAt: preparation.nextResolveAt,
                    debug: {
                        reason: preparation.ready ? 'raid_prepared' : 'raid_preparing',
                        fights: 0,
                        wins: 0,
                        raidBossTemplateId: raidSnapshot.bossTemplateId,
                        buffCasts: preparation.buffCasts,
                        musicUses: preparation.musicCasts,
                        summonUses: preparation.summonCasts,
                        chargeCasts: preparation.chargeCasts
                    }
                };
            }
        }

        const alreadyFailed = raid && members.filter(member => member.vitals.hp <= 0
            && !require('../../Clan/ClanRaidExpedition').helper(party, member)).some((member, index) =>
            require('./RaidCasualtyPolicy').disposition(member, { previousDamageCasualties: index,
                remainingHpRatio: Number(raidSnapshot?.hp) / Math.max(1, Number(raidSnapshot?.maxHp || 1)) }) !== 'continue');
        const round = raid ? null : partyRound({ party, members, spot, elapsedMs, spotHunters, timestamp });
        const fightBudget = raid ? Number(!alreadyFailed) : round.fights;
        let fights = 0;
        let attemptedFights = 0;
        let pending = raid
            ? raidSnapshot?.encounter || null
            : PveEncounter.read(party.stats?.pveEncounter, PveEncounter.key(members, spot, party.partyId), timestamp);
        let wins = 0;
        const overhitContexts = [];
        let losses = 0;
        let combatActions = 0;
        let combatMs = 0;
        let raidActionBound = false;
        let skillUses = 0;
        let heals = 0;
        let petHeals = 0;
        let musicUses = 0;
        let recharges = 0;
        let summonUses = 0;
        let summonActions = 0;
        let potionsUsed = 0;
        const defeatedNpcIds = [];
        let avoidedReason = null;
        const combatHelp = new Map();
        const memberShotActions = new Map();
        // The bottles each member drank (BackgroundResolver.startColdPotion):
        // the save debits them from its stored stock, as the solo round's.
        const memberPotions = new Map();
        const memberSoulCrystals = new Map();
        const helperRecoveries = raidCombatActive && admission?.held
            ? require('../../Clan/ClanRaidHelperRecovery').recover(party, members, timestamp) : new Map();
        // The round's clock (ColdClock, from round.start): each buff, fight and pet
        // heal is stamped at its own moment; a fight begun before the step's timestamp
        // runs to its end (doneAt, the members' next clock). A raid's slices stay at
        // the step's timestamp: the shared boss's leases are stamped by it.
        const clock = ColdClock.open(round ? round.start : timestamp);
        // C4 regeneration goes on while the members fight and stand (x1.1, their
        // standing passives) and walk (x0.7), their pets' with them: one pair of rates
        // per member per round, read at its start. A dead member does not.
        const ratesById = new Map(members.map((state) => [state.characterId,
            ColdClock.rates(state, ColdCombatProfile.fightProfile(state, clock.at), clock.at)]));
        // A raid's slices are the boss fight's own: its members regenerate only up to it.
        const huntRates = round ? ratesById : new Map();
        // Each living member stood from its own clock to the round's start (one whose
        // clock is earlier waited for the latest); a raid's to the step's timestamp.
        // Within the step's credited time: a wait cut from it (ColdCompetitionWait) is
        // not hunted. A raid fight under way holds its members' vitals.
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
        // Raid preparation casts its own buffs; an ordinary hunt casts them between fights.
        const huntBuffs = raid || pending ? null : BackgroundResolver.castHuntPartyBuffs(combatMembers, clock.at);
        if (huntBuffs) combatMembers = huntBuffs.members;
        // A party rests between fights, never in one, as hot (HotBackgroundParty:
        // no target, nothing incoming): a member below its line, or a summoner
        // for a pet it cannot heal (RestPolicy), sends it to rest at a fight's end.
        const restsNow = (state, resolved, vitals) => !raid && BackgroundResolver.needsRest(state, vitals, { party: true,
            pet: BackgroundResolver.petViewForState(resolved, vitals, clock.at) });
        const alive = (member) => Number(member.vitals?.hp || 0) > 0;
        // The party sits together at the clock's moment to its slowest living member's
        // rest (resolveRest at the locked line, the rest step's rule), seated up to the
        // round's bound (ColdClock.sitAll): one that ends inside the round stands it up
        // there to hunt on; past it the party rests on to restUntil, the one deadline.
        let restUntil = null;
        const sitDown = () => {
            const needMs = Math.max(0, ...combatMembers.filter(alive).map((member) =>
                (Number(BackgroundResolver.resolveRest(member, 0, clock.at, { party: true, hunt: true }).patch.stats.restUntil) || 0) - clock.at));
            const sat = ColdClock.sitAll(clock, combatMembers, needMs, timestamp, huntRates, { party: true });
            combatMembers = sat.members;
            if (!sat.up) restUntil = sat.restUntil;
            return sat.up;
        };
        // A won fight ends the round at its end when it crossed a member's shot or bottle
        // lines (Situations.roundCrossing on its running bag, as the solo round's): the
        // only situation a member's state shows mid-round, its loot, exp and adena being
        // rolled at the round's end. Read only for a member the fight spent from.
        // Returns the situation's name, null to go on.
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
        // The step's bound, or the end of the fight a round ends at (ended: what ended it there).
        let bound = timestamp, ended = null;
        let mobsKilled = 0;
        for (let i = 0; i < fightBudget; i++) {
            if (lastFight && !pending) break;
            // The first fight starts in any round; a new mob needs a whole one of the share and its walk.
            if (round && i > 0 && (clock.at >= timestamp || combatActions >= round.actions)) {
                // cold_fight:party:action_bound: a round its CPU bound cut before its time.
                if (clock.at < timestamp && Diagnostics.active()) Diagnostics.count('cold_fight', 'party', 'action_bound');
                break;
            }
            if (round && !pending && mobsKilled + 1 > round.shareMobs) break;
            const walkMs = round && !pending ? round.walkMs : 0;
            // The walk to the mob first: the fight starts at its end.
            combatMembers = ColdClock.advanceAll(clock, combatMembers, walkMs, 'moving', huntRates);
            const encounter = BackgroundResolver.resolvePartyFight({
                members: combatMembers,
                spot,
                targetNpcId,
                rng,
                timestamp: clock.at,
                encounter: pending,
                partyId: party.partyId,
                encounterKey: raidSnapshot?.key || null,
                sharedEncounter: raid,
                partyProfiles: round?.profiles || null
            });
            if (encounter.avoided) {
                avoidedReason = encounter.reason;
                break;
            }
            // No mob to walk to, no walk.
            combatMs += walkMs;
            attemptedFights += 1;
            pending = encounter.encounter || null;
            if (raid) {
                for (const member of combatMembers) {
                    if (alive(member)) raidParticipants.add(Number(member.characterId));
                }
                raidSnapshot = ColdRaidEncounter.record(party, raidSnapshot, encounter, timestamp, raidParticipants);
            }
            if (encounter.won || !pending) fights += 1;
            for (const help of encounter.help || []) combatHelp.set(`${help.sourceId}:${help.targetId}:${help.type}`, help);
            combatActions += Number(encounter.debug?.actions || 0);
            raidActionBound ||= raid && encounter.debug?.actionBound === true;
            // A kill costs at least its killing action, as solo's: the swing or
            // cast that killed ends after the kill (the members' actions end by then).
            const foughtMs = Math.max(Number(encounter.debug?.durationMs || 0),
                encounter.won ? Math.max(0, ...encounter.members.map(member => Number(member.readyAt) || 0)) : 0);
            combatMs += foughtMs;
            // The fight's end: the gap's heals and the members' saves are its moments.
            const foughtAt = clock.at + foughtMs;
            let healedMs = 0;
            skillUses += encounter.members.reduce((sum, member) => sum + Number(member.skillUses || 0), 0);
            heals += encounter.members.reduce((sum, member) => sum + Number(member.heals || 0), 0);
            recharges += encounter.debug?.recharges || 0;
            musicUses += encounter.members.reduce((sum, member) => sum + Number(member.musicUses || 0), 0);
            summonUses += Number(encounter.debug?.summonUses || 0);
            summonActions += Number(encounter.debug?.summonActions || 0);
            potionsUsed += Number(encounter.debug?.potionsUsed || 0);
            // A won fight's gap: the summoners heal their pets (PetHealRule), before the members are saved.
            if (encounter.won && !raid) {
                const healed = BackgroundResolver.healPartyPetsBetweenFights(encounter.members, foughtAt);
                combatMs += healed.ms;
                healedMs = healed.ms;
                skillUses += healed.petCasts;
            }
            petHeals += encounter.members.reduce((sum, member) => sum + Number(member.petHeals || 0), 0);
            for (const member of encounter.members) {
                const id = Number(member.state.characterId);
                memberShotActions.set(id, (memberShotActions.get(id) || 0) + Number(member.shotActions || 0));
                if (member.drunkPotions) {
                    const drunk = memberPotions.get(id) || {};
                    for (const [selfId, count] of Object.entries(member.drunkPotions)) {
                        drunk[selfId] = Number(drunk[selfId] || 0) + Number(count);
                    }
                    memberPotions.set(id, drunk);
                }
                if (member.soulCrystals?.length) {
                    const outcomes = memberSoulCrystals.get(id) || [];
                    outcomes.push(...member.soulCrystals);
                    memberSoulCrystals.set(id, outcomes);
                }
            }
            combatMembers = encounter.members.map((member) => ({
                ...member.state,
                vitals: { ...member.vitals },
                stats: {
                    ...(member.state.stats || {}),
                    coldCombat: {
                        ...(member.state.stats?.coldCombat || ColdCombatProfile.seedSnapshot(member.state, foughtAt + healedMs)),
                        effects: member.profile.effects || member.state.stats?.coldCombat?.effects || [],
                        cooldowns: member.cooldowns,
                        // The bottle it drank runs on: the next one waits for it (coldPotionRuns).
                        ...(member.potionUntil ? { potionUntil: member.potionUntil } : {}),
                        charges: member.charges || 0,
                        chargeExpiresAt: member.chargeExpiresAt || null
                    }
                }
            }));
            // The members stood through the fight and the gap's heals (the clock to their end).
            combatMembers = ColdClock.advanceAll(clock, combatMembers, foughtMs, 'standing', huntRates);
            combatMembers = ColdClock.advanceAll(clock, combatMembers, healedMs, 'standing', huntRates);
            if (encounter.won) {
                wins += 1;
                // Every mob of the pull is a kill the share pays, as solo's; the last hit decides the overhit.
                const paid = Math.max(1, Number(encounter.debug?.killsPaid) || 1);
                mobsKilled += paid;
                for (let kill = 1; kill <= paid; kill++) {
                    if (Number(encounter.debug?.mobSelfId) > 0) defeatedNpcIds.push(Number(encounter.debug.mobSelfId));
                    overhitContexts.push(kill === paid ? encounter.debug?.overhitContext || null : null);
                }
            }
            else if (!pending) losses += 1;
            if (encounter.won && round) ended = linesCrossed(encounter.members);
            // A member's death ends the hunt round there too: its respawn is due at once.
            if (round && !ended && combatMembers.some((member) => Number(member.vitals?.hp || 0) <= 0)) ended = 'death';
            if (ended) {
                bound = clock.at;
                break;
            }
            // A 15 s slice is a work bound, not the end of the party's
            // hunting time. Resume the same mob while this round still has
            // time and actions. The loop checks both before the next slice.
            if (round && pending && foughtMs > 0 && pending.slices < PveEncounter.MAX_SLICES) continue;
            if (!encounter.won || combatMembers.some((member) => Number(member.vitals?.hp || 0) <= 0)) break;
            // The party sits at its fight's end; past the round it rests on from there.
            if (combatMembers.some((member) => restsNow(member, member, member.vitals)) && !sitDown()) break;
        }
        // The slice bound gives the fight up, before the members' rest is read.
        if (!raid && pending && pending.slices >= PveEncounter.MAX_SLICES) {
            pending = null;
            fights += 1;
            losses += 1;
        }
        // A party below its line at its round's end sits there, as at a fight's end.
        if (!restUntil && !pending && combatMembers.some((member) => alive(member) && restsNow(member, member, member.vitals))) sitDown();
        // A party that does not rest on stands to its round's end.
        const doneAt = ColdClock.end(clock, bound);
        if (!restUntil) combatMembers = ColdClock.advanceAll(clock, combatMembers, doneAt - clock.at, 'standing', huntRates);

        const rewards = distributeRewards({ members, spot, kills: mobsKilled, defeatedNpcIds, overhitContexts, rng, timestamp });
        const memberResults = [];
        const events = [];
        let deaths = 0;
        let resting = 0;

        // Large parties can have more than 64 directed pairs. Unrecorded pairs
        // remain eligible next resolve; committed pairs are skipped by cooldown.
        const helpEvents = invoke('GameServer/Social/ColdCombatHelpMemory').eventsFor([...combatHelp.values()],
            episodeId, timestamp, assessRelationship, id => members.find(m => Number(m.characterId) === id));
        const HuntActivity = require('../../Social/SharedHuntActivity');
        const noLosses = losses === 0 && combatMembers.every(member => Number(member.vitals?.hp) > 0);
        const aliveHunt = !raid && noLosses;
        const huntActivity = HuntActivity.coldProgress(party.stats?.recommendationHunt, members,
            aliveHunt ? Math.min(Math.max(0, elapsedMs), PARTY_RESOLVE_MAX_MS, combatMs) : 0, timestamp);
        const huntEvents = wins > 0 && noLosses
            ? invoke('GameServer/Social/SharedHuntMemory').eventsForGroup(members.map(member => Number(member.characterId)),
                episodeId, timestamp, assessRelationship, id => members.find(m => Number(m.characterId) === id),
                (source, target) => huntActivity.pending[HuntActivity.pairKey(source, target)]) : [];
        const memoryEvents = [...helpEvents, ...huntEvents].slice(0, 64);
        HuntActivity.consumeCold(huntActivity, memoryEvents);
        // Native attack/cast times remain fractional; durable deadlines are
        // integral milliseconds and must never resume before the slice ends.
        const raidNextResolveAt = Math.ceil(timestamp + (raidActionBound
            ? Math.max(1000, Math.min(RAID_RESOLVE_INTERVAL_MS, combatMs)) : RAID_RESOLVE_INTERVAL_MS));

        rewards.forEach(({ state, exp, sp, adena, items }, index) => {
            const recovery = helperRecoveries.get(state.characterId);
            if (recovery) {
                memberResults.push({ state, result: { ...recovery, materialize: { exp: 0, sp: 0, adena, items } } });
                return;
            }
            const resolved = combatMembers[index] || state;
            const vitals = resolved.vitals || memberVitals(state);
            const hp = Math.max(0, Number(vitals.hp || 0));
            const mp = Math.max(0, Number(vitals.mp || 0));
            let activity = 'grouped';
            let deathCount = state.stats?.deaths || 0;

            if (hp <= 0) {
                activity = 'dead';
                const newlyDead = Number(state.vitals?.hp) > 0;
                deathCount += Number(newlyDead);
                deaths += Number(newlyDead);
                if (newlyDead) events.push({
                    characterId: state.characterId,
                    type: 'death',
                    summary: `${state.name || 'Bot'} died while grouped near ${spot.name}`,
                    weight: 4,
                    meta: { partyId: party.partyId, spotId: spot.id, fights, wins }
                });
            } else {
                if (!pending && restsNow(state, resolved, vitals)) {
                    activity = 'resting';
                    resting += 1;
                }
            }

            memberResults.push({
                state,
                result: {
                    patch: {
                        activity,
                        spotId: spot.id,
                        deathCount,
                        inventory: resolved.inventory || state.inventory,
                        vitals: {
                            hp,
                            maxHp: vitals.maxHp,
                            mp,
                            maxMp: vitals.maxMp
                        },
                        stats: {
                            ...(resolved.stats || {}),
                            ...(raid ? { restUntil: null } : {}),
                            ...(avoidedReason ? { lastReason: avoidedReason } : {}),
                            coldCombat: hp <= 0 ? {
                                ...(resolved.stats?.coldCombat || {}),
                                charges: 0,
                                chargeExpiresAt: null,
                                summon: null
                            } : resolved.stats?.coldCombat,
                            partyHistory: PartyAffinity.recordRun(state, members)
                        }
                    },
                    events: [],
                    memoryEvents: memoryEvents.filter(event => event.sourceId === Number(state.characterId)),
                    materialize: { exp, sp, adena, items },
                    soulCrystals: memberSoulCrystals.get(Number(state.characterId)) || [],
                    // Every member and its party share the time this slice
                    // actually covered, including an action-limited rotation;
                    // a hunt round resumes at its own end (doneAt).
                    doneAt,
                    nextResolveAt: raid ? raidNextResolveAt : ended ? doneAt : doneAt + PARTY_RESOLVE_MIN_MS + Math.round(rng() * PARTY_RESOLVE_SPREAD_MS),
                    debug: {
                        partyId: party.partyId,
                        partyRoster: members.map(member => Number(member.characterId)).sort((a, b) => a - b).join(','),
                        fights,
                        wins,
                        losses,
                        ended,
                        dropsRolled: items.length,
                        dropsAwarded: items.reduce((sum, item) => sum + Number(item.amount || 0), 0),
                        spotId: spot.id,
                        route: spot.route || null,
                        aggregate: true,
                        targetNpcId: Number(targetNpcId) || null,
                        targetOnSpot,
                        defeatedNpcIds: [...defeatedNpcIds],
                        // A party resolve represents one shared encounter.  Its
                        // leader may be replaced or leave while the resulting
                        // state updates are persisted, so use the stable local
                        // result order to nominate exactly one aggregate owner.
                        populationTelemetryOwner: index === 0,
                        shotActions: memberShotActions.get(Number(state.characterId)) || 0,
                        drunkPotions: memberPotions.get(Number(state.characterId)) || null,
                        // The worker delivers member results, not the outer
                        // aggregate. Carry combat totals on this owner only.
                        ...(index === 0 ? { combatActions, skillUses, heals, recharges, musicUses, partyBuffCasts: huntBuffs?.buffCasts || 0 } : {})
                    }
                }
            });
        });

        // A drop goes only to a member whose running bag takes it (RoundLoot.keep, the C4 pickup rule).
        const pickup = { bags: combatMembers.map((member) => member.inventory), takes: (state, bag, item) => {
            const { limit, maxLoad } = rewards[members.indexOf(state)];
            return RoundLoot.keep(bag, [item], limit, maxLoad).refused === 0;
        } };
        const lootDistribution = PartyAgreement.allocate(memberResults, party.stats?.agreement,
            { rng, needScore: PartyGoalPolicy.itemNeed, ...pickup }) || PartyLootAllocator.transferGearDrops(memberResults, pickup);
        // cold_fight:loot:refused: the drops left on the ground at a full bag, as the solo round's.
        if (lootDistribution.refused > 0 && Diagnostics.active()) Diagnostics.count('cold_fight', 'loot', 'refused', lootDistribution.refused);
        let distributedMemberResults = lootDistribution.memberResults;
        let partyRestUntil = null;

        // The combat result can make one party member exhausted.  Convert the
        // whole group to one recovery event immediately, rather than letting
        // its next ordinary hunt tick discover the rest state 45-135 seconds
        // later and then poll all members every 30 seconds.
        if (restUntil) {
            const restResults = distributedMemberResults.map(({ state, result }) => ({
                state,
                result: result.patch.activity === 'dead'
                    ? result
                    : (() => {
                        const rest = BackgroundResolver.resolveRest({
                            ...state,
                            activity: 'resting',
                            vitals: result.patch.vitals,
                            stats: { ...(state.stats || {}), ...(result.patch.stats || {}) }
                            // Seated already on the round's clock: the rest step's activity and events only.
                        }, 0, doneAt, { party: true, hunt: true });
                        // The fights have already completed before the party
                        // decides to rest. Keep their rewards (and any gear
                        // redistribution) while replacing only the next
                        // lifecycle state with recovery.
                        return {
                            ...result,
                            patch: {
                                ...result.patch,
                                ...rest.patch,
                                stats: { ...(result.patch.stats || {}), ...(rest.patch.stats || {}) }
                            },
                            events: [...(result.events || []), ...(rest.events || [])],
                            nextResolveAt: rest.nextResolveAt,
                            debug: { ...(result.debug || {}), rest: rest.debug }
                        };
                    })()
            }));
            partyRestUntil = restUntil;
            distributedMemberResults = restResults.map(({ state, result }) => ({
                state,
                result: result.patch.activity === 'dead'
                    ? { ...result, nextResolveAt: partyRestUntil }
                    : {
                        ...result,
                        patch: {
                            ...result.patch,
                            activity: 'resting',
                            stats: { ...(result.patch.stats || {}), restUntil: partyRestUntil }
                        },
                        nextResolveAt: partyRestUntil
                    }
            }));
        }

        if (wins > 0) {
            events.push({
                characterId: party.leaderId,
                type: 'party_hunt',
                summary: `Party ${party.partyId} won ${wins} fights near ${spot.name}`,
                weight: wins >= 6 ? 3 : 2,
                meta: { partyId: party.partyId, spotId: spot.id, fights, wins, losses }
            });
        }
        lootDistribution.transfers.forEach((transfer) => {
            events.push({
                characterId: transfer.to.characterId,
                type: 'party_gear_share',
                summary: `${transfer.from.name || 'A party member'} gave ${transfer.item.name || `Item ${transfer.item.selfId}`} to ${transfer.to.name || 'a party member'} who needed it`,
                weight: 2,
                meta: {
                    partyId: party.partyId,
                    fromCharacterId: transfer.from.characterId,
                    itemId: transfer.item.selfId
                }
            });
        });
        const casualties = combatMembers.filter(member => Number(member.vitals?.hp) <= 0
            && !require('../../Clan/ClanRaidExpedition').helper(party, member));
        const remainingHpRatio = Number(raidSnapshot?.hp || 0) / Math.max(1, Number(raidSnapshot?.maxHp || 1));
        const raidFailed = raid && raidSnapshot?.status !== 'defeated' && casualties.some((member, index) =>
            require('./RaidCasualtyPolicy').disposition(member, { previousDamageCasualties: index, remainingHpRatio }) !== 'continue');
        const raidDefeated = raid && raidSnapshot?.status === 'defeated';
        if (raidFailed) {
            // A death ends this clan's attempt. Persist the actual remaining
            // HP for retry policy, then reset the shared boss to full health
            // before another clan or retry can begin.
            raidSnapshot = ColdRaidEncounter.fail(party, raidSnapshot, timestamp, 'party_death');
            pending = null;
            fights += 1;
            losses += 1;
            events.push({
                characterId: party.leaderId,
                type: 'raid_failed',
                summary: `Party ${party.partyId} failed its raid near ${spot.name}`,
                weight: 4,
                meta: {
                    partyId: party.partyId,
                    spotId: spot.id,
                    raidBossTemplateId: Number(spot.raidBossTemplateId),
                    remainingHpRatio: raidSnapshot?.remainingHpRatio,
                    reason: 'party_death'
                }
            });
        }
        // Member telemetry must describe actual completed encounters, including withdrawals.
        for (const entry of distributedMemberResults) {
            entry.result.debug.fights = fights;
            entry.result.debug.losses = losses;
            entry.result.debug.pendingFight = !!pending;
            if (raid) {
                entry.result.debug.raidBossTemplateId = Number(spot.raidBossTemplateId);
                entry.result.debug.raidDefeated = raidSnapshot?.status === 'defeated';
                entry.result.debug.raidFailed = raidSnapshot?.status === 'failed';
                entry.result.debug.raidRemainingHpRatio = raidSnapshot?.remainingHpRatio ?? null;
                entry.result.debug.raidWinnerPartyId = raidSnapshot?.winnerPartyId || null;
            }
        }
        const cohesionDelta = !fights ? 0 : wins >= losses ? 0.015 : -0.035;
        const riskDelta = !fights ? 0 : deaths > 0 ? 0.05 : losses > wins ? 0.02 : -0.01;

        return {
            ...(materialHunt ? { atomic: true } : {}),
            // A round whose spot admitted none of the party's fights (no mob its members
            // may take): the spot's emptiness, marked on the party by its step (spot_empty).
            ...(!raid && !attemptedFights && avoidedReason ? { unhuntable: true } : {}),
            memberResults: distributedMemberResults,
            events,
            ...((raidFailed || raidDefeated) && raidParticipants.size ? { raidOutcome: {
                bossName: spot.name, participantIds: raidDefeated ? raidSnapshot.combatParticipantIds : [...raidParticipants],
                ...(raidDefeated ? { winningParticipantIds: [...raidParticipants] } : {})
            } } : {}),
            partyPatch: {
                ...(raidFailed || raidDefeated ? { status: 'dissolved', nextResolveAt: null } : {}),
                cohesion: clamp(Number(party.cohesion || 0.65) + cohesionDelta, 0.1, 1),
                risk: clamp(Number(party.risk || 0.25) + riskDelta, 0.05, 0.95),
                stats: {
                    ...(raidFailed || raidDefeated ? { partyBreakReason: raidDefeated ? 'raid_defeated' : 'raid_failed' } : {}),
                    ...(lootDistribution.agreement ? { agreement: lootDistribution.agreement } : {}),
                    ...(materialHunt ? { materialTargetNpcId: targetNpcId } : {}),
                    pveEncounter: raid ? null : pending,
                    // Whole mobs left unused stay for the other hunters (resolveSolo's carry).
                    ...(round?.share != null ? { coldShare: { spotId: spot.id, carry: (left => Math.round((left < 0 ? left : left % 1)
                        * 1000) / 1000)(round.shareMobs - mobsKilled) } } : {}),
                    recommendationHunt: huntActivity,
                    ...(raid ? { raidEncounter: { ...raidSnapshot, participantIds: [...raidParticipants] } } : {}),
                    ...(marked && attemptedFights > 0 ? { raidAdmission: admission.proof } : {}),
                    assemblyAt: null,
                    rosterRecheck: null,
                    fightsResolved: Number(party.stats?.fightsResolved || 0) + fights,
                    fightsWon: Number(party.stats?.fightsWon || 0) + wins,
                    deaths: Number(party.stats?.deaths || 0) + deaths,
                    rests: Number(party.stats?.rests || 0) + resting,
                    restUntil: partyRestUntil,
                    lastResolveAt: timestamp,
                    ...(raidFailed ? {
                        partyBreakReason: 'raid_failed'
                    } : raidDefeated ? {
                        partyBreakReason: 'raid_defeated'
                    } : {})
                }
            },
            nextResolveAt: raidFailed || raidDefeated
                ? null
                : partyRestUntil || (raid ? raidNextResolveAt : ended ? doneAt : doneAt + PARTY_RESOLVE_MIN_MS + Math.round(rng() * PARTY_RESOLVE_SPREAD_MS)),
            debug: {
                fights,
                attemptedFights,
                pendingFight: !!pending,
                wins,
                losses,
                deaths,
                raidFailed,
                raidRemainingHpRatio: raidSnapshot?.remainingHpRatio ?? null,
                resting,
                dropsRolled: rewards.reduce((sum, reward) => sum + reward.items.length, 0),
                dropsAwarded: rewards.reduce((sum, reward) => sum + reward.items.reduce((itemSum, item) => itemSum + Number(item.amount || 0), 0), 0),
                spotId: spot.id,
                route: spot.route || null,
                combatActions,
                skillUses,
                heals,
                petHeals,
                musicUses,
                recharges,
                partyBuffCasts: huntBuffs?.buffCasts || 0,
                summonUses,
                summonActions,
                potionsUsed,
                targetNpcId: Number(targetNpcId) || null,
                targetOnSpot,
                raidBossTemplateId: raid ? Number(spot.raidBossTemplateId) : null,
                raidDefeated: raidSnapshot?.status === 'defeated',
                raidWinnerPartyId: raidSnapshot?.winnerPartyId || null,
                defeatedNpcIds
            }
        };
    }
};

const resolveParty = BackgroundPartyResolver.resolve;
BackgroundPartyResolver.resolve = (options = {}) => {
    const timestamp = options.timestamp ?? Date.now();
    const competition = ColdCompetitionWait.consumeParty(options.party, options.members || [], options.elapsedMs ?? 60000, timestamp);
    const hadWait = [options.party, ...(options.members || [])].some(state => state?.stats?.coldCompetition?.wait);
    const paused = competition.waiting || (hadWait && competition.elapsedMs === 0);
    const members = competition.members || options.members || [];
    const result = paused ? {
        memberResults: members.map(state => ({ state, result: { patch: {}, events: [],
            materialize: { exp: 0, sp: 0, adena: 0, items: [] }, nextResolveAt: competition.until || timestamp + 1000 } })),
        events: [], partyPatch: {}, nextResolveAt: competition.until || timestamp + 1000,
        debug: { reason: options.party?.stats?.coldCompetition?.action === 'yield' ? 'competition_yield' : 'competition_contest', fights: 0, wins: 0 }
    } : resolveParty({ ...options, party: competition.party, members, elapsedMs: competition.elapsedMs, timestamp });
    if (options.party?.stats?.pveEncounter && !Object.hasOwn(result.debug || {}, 'pendingFight')) {
        result.partyPatch = { ...result.partyPatch, stats: { ...(result.partyPatch?.stats || options.party.stats), pveEncounter: null } };
    }
    if (competition.waiting) return result;
    if (competition.party !== options.party) result.partyPatch = { ...result.partyPatch,
        stats: { ...(result.partyPatch?.stats || competition.party.stats), coldCompetition: competition.party.stats.coldCompetition } };
    const cleared = new Map(members.filter((state, index) => state !== options.members?.[index]).map(state => [state.characterId, state]));
    result.memberResults = (result.memberResults || []).map(entry => {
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
