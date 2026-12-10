const World = invoke('GameServer/World/World');
const Actors = require('../World/ActorSpatialQueries');
const PartyRewards = require('../Actor/PartyRewardMath');
const Economy = require('../Bot/Economy/EconomyContext');
const Parties = require('../Bot/Population/BackgroundPartyState');
const Life = require('../Bot/Population/BotLifeState');
const Guests = require('../Bot/Population/HotPartyGuests');
const Config = require('../Bot/Population/PopulationConfig');
const Composition = require('../Bot/Population/BackgroundPartyComposition');
const Goals = require('../Bot/Population/PartyGoalCalculation');
const Floor = require('../Bot/Population/FloorAwareActivationPolicy');

const SEARCH_INTERVAL_MS = 15000;

const location = actor => ({ ...Actors.point(actor), locZ: actor.fetchLocZ() });
const distance = (a, b) => Math.hypot(a.locX - b.locX, a.locY - b.locY);
const hot = () => invoke('GameServer/Bot/AI/HotBackgroundParty');

function liveState(session) {
    const actor = session.actor;
    const { physicalInventory, ...state } = Economy.stateForActor(actor, session);
    return { ...state, phase: 'hot', vitals: { hp: actor.fetchHp(), maxHp: actor.fetchMaxHp(),
        mp: actor.fetchMp(), maxMp: actor.fetchMaxMp() } };
}

function sharesExperience(levels) {
    return PartyRewards.validMemberIndexes(levels).length === levels.length;
}

function leave(run) {
    const session = run.session;
    if (!Guests.detach(session)) return;
    World.refreshPartyMemberships([session]);
    run.nextPartySearch = Date.now() + SEARCH_INTERVAL_MS;
    run.nextReview = 0;
}

function validate(run) {
    const { session } = run;
    if (!session.hotBackgroundPartyId) return;
    const members = hot().roster(session);
    if (members.includes(session) && members.some(member => !member.playerAutopilot) &&
        sharesExperience(members.map(member => member.actor.fetchLevel()))) return;
    leave(run);
    session.currentTargetId = undefined;
    session.actor.unselect();
    session.actor.automation.abortAll(session.actor);
}

function readyToJoin(run, actor) {
    const session = run.session;
    return !run.reason && session.actor === actor && !session.characterLeaving && !actor.isDead()
        && !session.hotBackgroundPartyId && session.plan === 'hunting' && !session.currentTargetId
        && !session.pvpDefense && !session.spotRelocation && !session.pendingActorTeleport && !session.activeTrade
        && !run.trip && !run.unloadRetry && !run.marketVisit && !run.marketTrade && !run.bufferVisit && !run.buffPurchase
        && !actor.state.fetchHits() && !actor.state.fetchCasts();
}

function leaderFor(party, at) {
    const leader = Actors.byId(World, party.leaderId);
    if (!leader?.actor || leader.hotBackgroundPartyId !== party.partyId || leader.actor.isDead()) return null;
    const loc = location(leader.actor);
    if (distance(at, loc) > Config.activationRadius || !Floor.evaluateCandidate({ loc }, { playerLoc: at }).accepted) return null;
    return leader;
}

function admit(party, state, members, now) {
    if (members.length < party.memberIds.length || members.some(member => !member || member.vitals?.hp <= 0)) return false;
    const maxSize = Math.min(9, Config.partyMaxSize);
    if (!Composition.selectRecruits(members, [state], { maxSize }).length) return false;
    return !!Goals.recruitCheck(party, [...members, state], { timestamp: now });
}

function attach(run, actor, party, roster) {
    if (!sharesExperience([...roster.map(member => member.actor.fetchLevel()), actor.fetchLevel()]) ||
        !Guests.attach(party, run.session)) return false;
    invoke('GameServer/Bot/AI/PartyCompanionService').cancelGroundPickup(run.session);
    actor.automation.abortAll(actor);
    actor.unselect();
    World.refreshPartyMemberships([run.session]);
    return true;
}

async function findParty(run, actor, now) {
    const at = location(actor), state = liveState(run.session);
    const Lifecycle = invoke('GameServer/Bot/Population/HotPartyLifecycle');
    const nearby = Actors.near(World, at, Config.activationRadius, session => session.hotBackgroundPartyId && !session.playerAutopilot);
    nearby.sort((a, b) => distance(at, location(a.actor)) - distance(at, location(b.actor)));
    for (const session of nearby) {
        const party = Parties.find(session.hotBackgroundPartyId);
        if (party?.status !== 'hot' || party.leaderId !== session.actor.fetchId() || Lifecycle.pending.has(party.partyId) ||
            !Guests.acceptsGuests(party) || !leaderFor(party, at)) continue;
        const roster = hot().roster(session);
        if (roster.length < Config.partyMaxSize && admit(party, state, roster.map(liveState), now) &&
            attach(run, actor, party, roster)) return;
    }

    const candidates = new Map();
    for (const member of await Life.coldNear(at, Config.activationRadius, 100)) {
        const party = Parties.find(member.party?.partyId);
        if (party?.status !== 'active' || candidates.has(party.partyId) || !Guests.acceptsGuests(party)) continue;
        const leader = Life.cachedState(party.leaderId);
        if (leader?.loc && distance(at, leader.loc) <= Config.activationRadius) candidates.set(party.partyId, { party, loc: leader.loc });
    }
    for (const { party } of [...candidates.values()].sort((a, b) => distance(at, a.loc) - distance(at, b.loc))) {
        if (!readyToJoin(run, actor)) return;
        if (Parties.find(party.partyId) !== party || Lifecycle.pending.has(party.partyId) ||
            party.memberIds.length >= Config.partyMaxSize) continue;
        const members = party.memberIds.map(id => Life.cachedState(id));
        if (!admit(party, state, members, now)) continue;
        const result = await Lifecycle.activate(party.partyId, 'near_player', { playerLoc: location(actor), raidFanout: false });
        if (!result.ok || !readyToJoin(run, actor)) return;
        const current = Parties.find(party.partyId);
        if (!Guests.acceptsGuests(current) || current.memberIds.join(',') !== party.memberIds.join(',')) return;
        const leader = leaderFor(current, location(actor));
        if (leader) attach(run, actor, current, hot().roster(leader));
        return;
    }
}

function search(run, now) {
    const { session } = run, actor = session.actor;
    if (!run.goal.permissions.joinParty || run.partySearch || run.nextPartySearch > now || !readyToJoin(run, actor)) return;
    if (!Config.enabled || !Config.backgroundPartyEnabled) return;
    run.nextPartySearch = now + SEARCH_INTERVAL_MS;
    run.partySearch = findParty(run, actor, now).catch(error => {
        if (!run.reason) utils.infoWarn('Autopilot', 'party search for %d: %s', run.id, error.message);
    }).finally(() => { run.partySearch = null; });
}

module.exports = { leave, search, validate };
