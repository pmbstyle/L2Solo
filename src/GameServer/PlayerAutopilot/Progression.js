const Economy = require('../Bot/Economy/EconomyContext');
const Events = require('../Bot/AI/DecisionEvents');
const Coordinator = require('../Bot/Population/ColdSimulationCoordinator');
const Market = require('./Market');
const Party = require('./Party');
const ClanRecruitment = require('./ClanRecruitment');

function review(run, now) {
    const session = run.session, actor = session.actor;
    if (run.planning || run.nextReview > now) return;
    const { physicalInventory, ...state } = Economy.stateForActor(actor, session);
    const level = state.level, equipmentRevision = actor.backpack.equipmentRevision;
    const partyId = session.hotBackgroundPartyId;
    run.nextReview = now + 60000;
    run.planning = Coordinator.requestAutopilotPlan(state, run.goal.permissions).then(result => {
        if (run.reason) return;
        if (!result || level !== actor.fetchLevel() || equipmentRevision !== actor.backpack.equipmentRevision ||
            partyId !== session.hotBackgroundPartyId) {
            run.nextReview = Date.now() + 5000;
            return;
        }
        if (result.error) throw Error(result.error);
        const card = require('../Bot/Population/ColdEconomyDecision').compact(result.card);
        run.wish = card.activity;
        // The physical player executes purchases against their own wallet. Hunting,
        // travel, combat and recovery consume the regular hot body's decision.
        const activity = run.wish?.activity === 'hunting' ? run.wish :
            { activity: 'hunting', spotId: result.huntSpot?.spotId };
        const view = Events.receive(session, card, { shots: result.shots,
            statsPacket: { ...result.budget, equipmentPlan: result.equipmentPlan, huntSpot: result.huntSpot } });
        view.activity = view.network.activity = activity;
        run.nextMarketCheck = 0;
    }).catch(error => {
        if (!run.reason) utils.infoWarn('Autopilot', 'planning for %d: %s', run.id, error.message);
    }).finally(() => { run.planning = null; });
}

function tick(run) {
    const session = run.session, actor = session.actor;
    if (!actor.isDead()) {
        const now = Date.now();
        review(run, now);
        if (Market.tick(run)) {
            Party.leave(run);
            return;
        }
        Party.search(run, now);
        ClanRecruitment.tick(run, now);
    } else run.marketVisit = null;
    invoke('GameServer/Bot/BotAI').tick(session);
    const relocation = session.spotRelocation;
    if (actor.isDead()) run.activity = 'Waiting to restart in town';
    else if (relocation) run.activity = 'Travelling to ' +
        (invoke('GameServer/Bot/AI/SpotService').findById(relocation.spotId)?.name || 'hunting ground');
    else if (session.hotBackgroundPartyId) run.activity = 'In party with ' +
        invoke('GameServer/Bot/AI/HotBackgroundParty').leader(session).actor.fetchName();
    else if (session.plan === 'resting') run.activity = 'Resting';
    else if (session.plan === 'hunting') {
        const target = session.currentTargetId && require('../World/NpcObjectIndex').find(invoke('GameServer/World/World'), session.currentTargetId);
        run.activity = target ? 'Hunting ' + target.fetchName() : 'Looking for a monster';
    } else run.activity = String(session.plan || 'Hunting').replaceAll('_', ' ');
}

module.exports = { tick };
