const { speech: botText } = require('../BotSpeechLanguage');
const FailureLog = require('../../../../FailureLog');
const posture = invoke('GameServer/Actor/Generics/Posture');
const ActorQueries = require('../../../World/ActorSpatialQueries');
const refreshPartyMemberships = require('../../../World/PartyMembershipPublication');
const NpcObjectIndex = require('../../../World/NpcObjectIndex');
const Speech = invoke('GameServer/Bot/AI/BotSpeechTemplates');
const SpeckMath      = invoke('GameServer/SpeckMath');
const World          = invoke('GameServer/World/World');
const GeodataEngine  = invoke('GameServer/Geodata/GeodataEngine');
const SpotService    = invoke('GameServer/Bot/AI/SpotService');
const Karma          = invoke('GameServer/Karma');
const DecisionService = invoke('GameServer/Bot/AI/BotDecisionService');
const PartyAwareness = invoke('GameServer/Bot/AI/PartyAwareness');
const BotTargetScorer = invoke('GameServer/Bot/AI/BotTargetScorer');
const TargetMatchup = invoke('GameServer/Bot/AI/BotTargetMatchup');
const EncounterReadiness = invoke('GameServer/Bot/AI/BotEncounterReadiness');
const BotPullEstimate = invoke('GameServer/Bot/AI/BotPullEstimate');
const BotPvpRisk      = invoke('GameServer/Bot/AI/BotPvpRisk');
const BotRoles        = invoke('GameServer/Bot/AI/BotRoles');
const RestPolicy      = invoke('GameServer/Bot/AI/RestPolicy');
const SoloSelfHeal = invoke('GameServer/Bot/AI/SoloSelfHeal');
const RestPotion = invoke('GameServer/Bot/AI/RestPotion');
const DangerMoment    = invoke('GameServer/Bot/AI/DangerMoment');
const SummonerTactics = invoke('GameServer/Bot/AI/SummonerTactics');
const BotTownTravel  = invoke('GameServer/Bot/AI/BotTownTravel');
const BotSpotTravel  = invoke('GameServer/Bot/AI/BotSpotTravel');
const BotRetreatPlanner = invoke('GameServer/Bot/AI/BotRetreatPlanner');
const EscapePolicy = invoke('GameServer/Bot/AI/BotEscapePolicy');
const BotEmergencyFinisher = invoke('GameServer/Bot/AI/BotEmergencyFinisher');
const BotRaidSafety   = invoke('GameServer/Bot/AI/BotRaidSafety');
const HotActorLodPolicy = invoke('GameServer/Bot/AI/HotActorLodPolicy');
const BotRangedCombatPositioning = invoke('GameServer/Bot/AI/BotRangedCombatPositioning');
const BotHuntingTargetPolicy = invoke('GameServer/Bot/AI/BotHuntingTargetPolicy');
const Diagnostics = invoke('GameServer/Bot/Economy/EconomyDiagnostics');
const TownNpcApproach = invoke('GameServer/Bot/AI/TownNpcApproach');
const TownPathfinder = invoke('GameServer/Bot/AI/TownPathfinder');
const CompanionNavigationRecovery = invoke('GameServer/Bot/AI/CompanionNavigationRecovery');
const HotTownRebuff = invoke('GameServer/Bot/AI/HotTownRebuff');
const TownChatter = invoke('GameServer/Bot/AI/TownChatter');
const LevelingRoutes = invoke('GameServer/Bot/AI/LevelingRoutes');
const HuntingVisibility = invoke('GameServer/Bot/AI/BotHuntingVisibility');
const ItemDisposition = invoke('GameServer/Bot/Economy/ItemDisposition');
const SurvivalFloor = invoke('GameServer/Bot/Population/SurvivalFloor');
const PartyMarketBreak = invoke('GameServer/Bot/Population/PartyMarketBreak');
const DecisionEvents = require('../DecisionEvents');
const MarketListingPolicy = invoke('GameServer/Bot/Economy/MarketListingPolicy');
const ShoppingState = invoke('GameServer/Bot/AI/States/ShoppingState');
const RestingState = invoke('GameServer/Bot/AI/States/RestingState');
const { SPOT_CELL_SIZE } = invoke('GameServer/World/WorldConstants');

const TARGET_STALL_TICKS = 5;
const TARGET_RETRY_COOLDOWN_MS = 15000;
const TARGET_PROGRESS_DISTANCE = 40;
const { EMERGENCY_RETREAT_DISTANCE } = invoke('GameServer/Bot/AI/DangerRule');
const MAX_WALK_SPOT_DISTANCE = SpotService.MAX_WALK_SPOT_DISTANCE;
const MAX_SPOT_RELOCATION_MS = 120000;
const FULL_TARGET_CANDIDATE_LIMIT = 96;
const VISIBLE_TARGET_CANDIDATE_LIMIT = 32;
const LOCAL_TARGET_SEARCH_RADIUS = 2500;
const SHOP_DEPARTURE_RADIUS = 900;

// The square point a bot walks to when it leaves a shop: its identity's offset
// around the town centre, on the square's reachable floor. Probed once a departure.
function shopDepartureTarget(town, bot) {
    const center = { ...town.center };
    center.locZ = GeodataEngine.getHeight(center.locX, center.locY, center.locZ);
    const first = Math.abs(Number(bot.fetchId()) % 16);
    // An offset around the square can land on a counter, stairs or a roof.
    // Keep the spread only on the square's reachable floor, in both directions.
    for (let step = 0; step < 16; step++) {
        const angle = (first + step) * Math.PI / 8;
        const point = {
            locX: Math.round(center.locX + Math.cos(angle) * 160),
            locY: Math.round(center.locY + Math.sin(angle) * 160),
            locZ: center.locZ
        };
        point.locZ = GeodataEngine.getHeight(point.locX, point.locY, point.locZ);
        if (Math.abs(point.locZ - center.locZ) <= 64
            && GeodataEngine.canWalkStraight(center.locX, center.locY, center.locZ, point.locX, point.locY, point.locZ)
            && GeodataEngine.canWalkStraight(point.locX, point.locY, point.locZ, center.locX, center.locY, center.locZ)) {
            return { ...point, town: town.name };
        }
    }
    return { ...center, town: town.name };
}

function leaveShop(session, bot, now = Date.now()) {
    if (!isSoloHunter(session) || !session.pendingFarmDepartureAnnouncement || session.spotRelocation
        || BotTownTravel.hasCombatThreat(session, bot) || bot.state?.fetchCasts?.()) return false;
    if (RestPolicy.needsRest(bot, bot.fetchHp?.() / bot.fetchMaxHp?.(), bot.fetchMp?.() / bot.fetchMaxMp?.(),
        { pet: SummonerTactics.petRestView(bot) })) return false;
    const point = botLocation(bot);
    const town = TownPathfinder.getTown(point);
    if (!town || SpotService.distance2d(point, town.center) <= SHOP_DEPARTURE_RADIUS) return false;
    // Choose a farming destination after clearing the shop, even when no
    // suitable hunt is available yet. Do not wander against the counter wall.
    // One departure per finished visit (pendingFarmDepartureAnnouncement): its
    // point is probed once; a walk that cannot reach it ends the departure.
    let departure = session.shopDeparture;
    if (departure?.ended && departure.town === town.name) return false;
    if (departure?.town !== town.name) departure = session.shopDeparture = { town: town.name, destination: shopDepartureTarget(town, bot) };
    TownNpcApproach.reset(session);
    const navigation = CompanionNavigationRecovery.move(session, bot, departure.destination, 'shop_departure',
        { targetActor: null, arrivalRadius: 160 });
    session.lastDecision = { action: 'leave_shop', reason: navigation.status, town: town.name, at: now };
    if (navigation.status === 'exhausted') {
        // Clearing the shop is optional: hunting chooses its actual trip
        // (including normal gatekeeper recovery).
        session.shopDeparture = { town: town.name, ended: true };
        CompanionNavigationRecovery.clear(session);
        return false;
    }
    return true;
}

function isSoloHunter(session) {
    return session.plan === 'hunting' && session.partyCompanion !== true && !session.followPlayerSession;
}

// When a solo hunter's held selling leaf (its build's sale) takes the bag to town: while
// the sale retry does not hold its goods. A full bag's trip is the build's own
// (stats.cleanupDue, bag_full), never weighed here. The verdict is kept until the bag,
// the life state, the level, the party or the held decision changes, so a tick with
// nothing new costs a few comparisons (a buyer of the goods the sale retry holds is
// read at the next bag change).
function sellTripDue(session, bot) {
    if (!isSoloHunter(session) || session.pendingTownTrip) return null;
    const items = bot.backpack?.fetchItems?.();
    if (!items) return null;
    const life = session.coldLifeState || null;
    const level = Number(bot.fetchLevel?.() || 0);
    const partyId = session.hotBackgroundPartyId || null;
    // The held decision the need reads (its step): its sequence and its leaf.
    const stats = DecisionEvents.statsFor(session);
    const decisionSeq = Number(stats.decisionSeq || 0), activityLeaf = Number(stats.activityLeaf || 0);
    const last = session.sellTripCheck;
    if (last && last.items === items && last.count === items.length && last.life === life
        && last.revision === Number(bot.backpack.inventoryRevision || 0) && last.level === level
        && last.partyId === partyId && last.decisionSeq === decisionSeq && last.activityLeaf === activityLeaf) return last.need;
    const activity = DecisionEvents.held(session)?.network.activity;
    let need = null;
    if (activity?.activity === 'selling') {
        const state = MarketListingPolicy.actorState(session);
        if (partyId) state.partyId = partyId;
        if (!ItemDisposition.saleRetryHolds(state)) need = { reason: 'wish_funding', itemIds: activity.items };
    }
    session.sellTripCheck = { items, count: items.length, life, level, partyId, decisionSeq, activityLeaf,
        revision: Number(bot.backpack.inventoryRevision || 0), need };
    return need;
}

// A sell trip starts the sale retry, as the cold visit's end does, and the
// visit's end (the departure to a spot) writes it again on what the bot could
// not place (ItemDisposition.saleSeen): a bag the town could not empty does not
// send the bot back on its next loot, only on goods or a buyer it has not tried.
// The slots a build chose to destroy at the full bag (stats.bagClear, EconomyContext.bagDecisions),
// destroyed from the live bag as a player destroys an item (Network/Request/TrashItem: Backpack.deleteItem):
// unworn copies of each row's kind and enchant, its named copies when it names them, up to its count.
// A copy the live bag no longer holds is skipped (the body's bag moved since the build read it),
// counted: the decision is then executed only in part (ai.bag_clear_missing).
function destroySlots(session, bot, items) {
    for (const row of items || []) {
        const named = row.objectIds?.length ? new Set(row.objectIds.map(Number)) : null;
        let count = Number(row.count) || 0;
        for (const item of [...bot.backpack.fetchItems()]) {
            if (count <= 0) break;
            if (Number(item.fetchSelfId()) !== Number(row.selfId) || item.fetchEquipped()
                || Number(item.fetchEnchantLevel?.() || 0) !== Number(row.enchant || 0)
                || named && !named.has(Number(item.fetchId()))) continue;
            const amount = Math.min(count, Number(item.fetchAmount()));
            bot.backpack.deleteItem(session, item.fetchId(), amount);
            count -= amount;
        }
        if (count > 0) FailureLog.note('ai.bag_clear_missing', new Error(`bag clear of ${row.selfId}+${row.enchant || 0}: ${count} not in the bag`));
    }
}

function pauseSelling(session, departing = false) {
    const life = session.coldLifeState;
    // A departure after a buff, clan hall or buy-only visit tried no sale.
    if (departing && !session.saleTrip) return;
    session.saleTrip = !departing;
    if (!life || !session.actor?.backpack?.fetchItems) return;
    const seen = ItemDisposition.saleSeen(MarketListingPolicy.actorState(session));
    session.coldLifeState = { ...life, stats: { ...(life.stats || {}), marketSellSeen: seen } };
    refreshPartyMemberships([session], invoke);
}

function isPartyCompanion(session) {
    return session.partyCompanion === true && !!session.followPlayerSession;
}

function startShopping(session, bot, BotAI, reason, townName = null, options = {}) {
    if (isPartyCompanion(session)) {
        session.plan = 'following';
        session.shoppingTarget = undefined;
        session.shoppingDoneAnnounced = false;
        TownChatter.say(session, BotAI, 'shopping-deferred', Speech.lines('town.shopping-deferred'));
        return false;
    }

    const destination = townName ? Object.values(invoke('GameServer/World/TownRespawn').towns)
        .find(town => town.name === townName) : null;
    return BotTownTravel.request(session, bot, BotAI, reason, destination ? { ...options,
        destinationTown: { name: destination.name, x: destination.locX, y: destination.locY, z: destination.locZ }
    } : options);
}

function startWorkshopOrder(session, bot, BotAI, economy) {
    const leaf = economy?.network?.activity;
    if (!isSoloHunter(session) || leaf?.activity !== 'crafting' || leaf.kind !== 'craft'
        || /^resale:/.test(String(leaf.rootKey))
        || BotTownTravel.hasCombatThreat(session, bot) || bot.state?.fetchCasts?.()) return false;
    // The held decision carries the worker's craft plan (the selected dwarf,
    // fee, quantities and funding) through the physical visit.
    const stock = /^stock:(shots|potions|scrolls)$/.test(String(leaf.rootKey));
    const target = stock ? ShoppingState.stockWorkshopTarget(session, bot, economy)
        : economy.personalCraft && ShoppingState.workshopTarget(session, bot, economy.personalCraft);
    if (!target) return false;
    const trip = startShopping(session, bot, BotAI, 'Heading to town for my planned craft order.', target.town);
    if (trip === 'deferred' || trip === false) return false;
    session.shoppingTarget = target;
    session.shoppingServicePhase = 'workshop';
    session.shoppingDoneAnnounced = false;
    return true;
}

// The targets other live solo hunters hold. No index owns session.currentTargetId
// (it has writers in many modules, hot and cold), so this is one pass over the
// sessions; a caller that asks twice in one decision passes the set along.
function claimedTargetIds(session, sessions = invoke('GameServer/Bot/BotManager').sessions || []) {
    const startedAt = performance.now();
    const claimed = new Set();
    for (const otherSession of sessions) {
        if (otherSession === session || !otherSession.actor || !isSoloHunter(otherSession)) continue;
        if (!otherSession.currentTargetId || otherSession.actor.state.fetchDead()) continue;
        claimed.add(Number(otherSession.currentTargetId));
    }
    HotActorLodPolicy.recordSubsystem('claimScan', performance.now() - startedAt, sessions.length);
    return claimed;
}

function limitTargetCandidates(session, bot, candidates) {
    const limit = session.hotActorLod?.tier === 'visible'
        ? VISIBLE_TARGET_CANDIDATE_LIMIT
        : FULL_TARGET_CANDIDATE_LIMIT;
    if (candidates.length <= limit) return candidates;
    Diagnostics.count('target_scan', 'capped', session.hotActorLod?.tier === 'visible' ? 'visible' : 'full');
    return candidates
        .map((npc) => ({ npc, distance: targetDistance(bot, npc) }))
        .sort((first, second) => first.distance - second.distance)
        .slice(0, limit)
        .map((entry) => entry.npc);
}

// The scorer's most frequent refusal among a scan's candidates.
function commonReason(candidates) {
    const counts = new Map();
    for (const { evaluation } of candidates) counts.set(evaluation.reason, (counts.get(evaluation.reason) || 0) + 1);
    let top = 'unknown', most = 0;
    for (const [reason, count] of counts) if (count > most) { top = reason; most = count; }
    return top;
}

function findPreferredMonster(session, bot, radius, options = {}) {
    const scanStartedAt = Date.now();
    const allNearbyNpcs = World.fetchNpcsInRadius(bot.fetchLocX(), bot.fetchLocY(), radius);
    // Target scans read the already held advice; they never prepare an
    // economy context of their own (standalone scans may precede admission).
    // The mob a solo hunt prefers: its gear plan's next hunt, else its hunting leaf's.
    const plannedNpc = isSoloHunter(session) ? invoke('GameServer/Bot/Population/PartyHuntingTarget').soloNpcId(
        DecisionEvents.statsFor(session).equipmentPlan,
        session.heldEconomy?.network.activity || session.activationEconomyDecision?.activity) : 0;
    // Far-visible actors still choose a plausible nearby target, but do not
    // multiply the expensive claim scan by every NPC in a dense spawn cell.
    // Each gate in turn; the one that empties the list is why the scan found nothing.
    const gates = [
        ['no_mob', npc => npc.fetchAttackable() && !npc.isDead()],
        ['protected', npc => BotHuntingTargetPolicy.canHunt(npc) && (!session.playerAutopilot ||
            npc.fetchKind() === 'Monster' && !npc.fetchIsSummon() && !npc.siegeType && !npc.questSpawn?.ownerId && !npc.questSpawn?.questId)],
        ['off_ground', npc => !options.spotOnly || SpotService.containsLocation(options.spotOnly, botLocation(npc))
            || (options.nearbyRadius > 0
                && SpotService.distance2d(botLocation(bot), botLocation(npc)) <= options.nearbyRadius)],
        ['excluded', npc => !options.excludeTargetId || npc.fetchId() !== options.excludeTargetId],
        ['contested', npc => !invoke('GameServer/Bot/AI/HotResourceCompetition').blockedTarget(session, npc)]
    ];
    let eligibleNearbyNpcs = allNearbyNpcs, empty = allNearbyNpcs.length ? null : 'no_mob';
    for (const [gate, keep] of gates) {
        if (empty) break;
        eligibleNearbyNpcs = eligibleNearbyNpcs.filter(keep);
        if (!eligibleNearbyNpcs.length) empty = gate;
    }
    const nearbyNpcs = limitTargetCandidates(session, bot, eligibleNearbyNpcs);
    // The bot stands before each mob and its pack: this scan's idle mobs are all a pull can bring.
    const pack = SpotService.idlePack(allNearbyNpcs);
    const claimedIds = options.claimedIds || claimedTargetIds(session);
    // The spot a point is part of (its cell piece and floor), else its cell.
    const spotIdAt = (actor, spot = SpotService.findCurrentSpot(botLocation(actor))) => spot?.id
        || `${Math.floor(actor.fetchLocX() / SPOT_CELL_SIZE)}_${Math.floor(actor.fetchLocY() / SPOT_CELL_SIZE)}`;
    const currentSpotId = String(session.currentSpot?.id || spotIdAt(bot));
    const partyActors = session.followPlayerSession || session.hotBackgroundPartyId
        ? PartyAwareness.partyActors(session.followPlayerSession || session) : [];
    const matchupProfiles = TargetMatchup.actorProfiles(partyActors.length ? partyActors : [bot]);
    const matchupStats = TargetMatchup.profileStats(matchupProfiles);
    // Actor totals and attack profiles are invariant for this bounded scan.
    const botCombatStats = {
        pAtk: bot.fetchCollectivePAtk?.(),
        mAtk: bot.fetchCollectiveMAtk?.(),
        pDef: bot.fetchCollectivePDef?.(),
        maxHp: bot.fetchMaxHp?.()
    };

    const candidates = nearbyNpcs
        .map((npc) => {
            const claimed = claimedIds.has(Number(npc.fetchId()));
            const npcSpotId = spotIdAt(npc);
            // The target's helpers, aggressive neighbours and minions come with it.
            const pull = SpotService.livePull(npc, pack);
            const matchupTarget = TargetMatchup.targetView(npc, matchupStats);
            const targetMatchup = TargetMatchup.evaluate(matchupProfiles, matchupTarget);
            if (isSoloHunter(session) && partyActors.length <= 1) {
                const canHunt = TargetMatchup.pullVerdict(matchupProfiles, matchupTarget, pull);
                Object.assign(targetMatchup, canHunt);
                // hot_pull:refused: the pulls a hot hunter turns down, by what stood before it (the cold pick's no_safe_solo_target).
                if (!canHunt.eligible) Diagnostics.count('hot_pull', 'refused', pull > 1 ? 'pack' : 'lone');
            }
            const scoreContext = {
                attackable: npc.fetchAttackable(),
                raidEntity: BotRaidSafety.isProtectedRaidEntity(npc),
                dead: npc.isDead(),
                retryCooldown: targetOnCooldown(session, npc.fetchId()),
                botLevel: bot.fetchLevel(),
                minLevelGap: invoke('GameServer/Bot/Economy/EquipmentIncomeRoute').economicHunt(session.coldLifeState || {}) ? -15 : undefined,
                npcLevel: npc.fetchLevel?.() || bot.fetchLevel(),
                distance: targetDistance(bot, npc),
                verticalGap: Math.abs(bot.fetchLocZ() - npc.fetchLocZ()),
                currentSpotId,
                npcSpotId,
                claimed,
                socialAllies: pull - 1,
                solo: isSoloHunter(session) && partyActors.length <= 1,
                botRole: BotRoles.combatRoleFor(bot),
                botOffenseRatio: matchupProfiles.length > 1 ? matchupProfiles.reduce((sum, profile) => sum
                    + (profile.role === 'mage' ? Number(profile.mAtk || 0) / Math.max(1, matchupTarget.mDef || 1)
                        : Number(profile.pAtk || 0) / Math.max(1, matchupTarget.pDef || 1)), 0) : undefined,
                targetMatchup,
                botPAtk: botCombatStats.pAtk,
                botMAtk: botCombatStats.mAtk,
                botPDef: botCombatStats.pDef,
                botMaxHp: botCombatStats.maxHp,
                npcPAtk: npc.fetchPAtk?.() ?? npc.fetchCollectivePAtk?.(),
                npcPDef: matchupTarget.pDef,
                npcMDef: matchupTarget.mDef,
                npcMaxHp: npc.fetchMaxHp?.()
            };
            return {
                npc,
                evaluation: BotTargetScorer.score(scoreContext),
                scoreContext,
                matchupTarget,
                pull,
                claimed
            };
        })
        .filter((candidate) => !options.freeOnly || !candidate.claimed);

    let ranked = BotTargetScorer.rank(candidates);
    // Cold routing can recover on easier ground when the current kit cannot
    // handle level-appropriate mobs. Once all safety gates pass, low-level
    // penalties are relative preferences: a negative score must not send a
    // solo body wandering past a safe visible mob. Economic hunts may already
    // admit the wider level band, so include those candidates in recovery too.
    if (!ranked.length && options.allowEasierTargets && isSoloHunter(session) && !session.hotBackgroundPartyId) {
        // Any deferred errand, including consumable restocking, can leave a
        // kit unable to handle the -15 band. Keep native reward penalties and
        // the full solo survival gate when recovering on easier local mobs.
        const allowTrivialTargets = !!session.deferredOccupation;
        const easier = candidates.filter(candidate => candidate.evaluation.reason === 'level_too_low'
            || candidate.evaluation.eligible && candidate.evaluation.levelGap < BotTargetScorer.MIN_LEVEL_GAP)
            .map(candidate => ({ ...candidate,
                evaluation: BotTargetScorer.score({ ...candidate.scoreContext, minLevelGap: -15, allowTrivialTargets }) }));
        ranked = easier.filter(candidate => candidate.evaluation.eligible && Number.isFinite(candidate.evaluation.score))
            .sort((first, second) => second.evaluation.score - first.evaluation.score);
        for (const candidate of ranked) candidate.evaluation.reasons.push('easier_ground');
    }
    // The planned mob comes first among the fights the bot would take, when it is free
    // and stands on the bot's spot: the cold kill draw prefers it only among its spot's
    // spawns (ColdCombatProfile.killDraw). None of them takeable (claimed, refused, not
    // there), the bot fights the spot's other mobs, as a C4 player farming a drop
    // fights what stands before him rather than wait for his mob.
    const planned = candidate => !candidate.claimed && candidate.scoreContext.npcSpotId === currentSpotId
        && Number(candidate.npc.fetchSelfId?.()) === plannedNpc;
    if (plannedNpc && ranked.some(planned)) ranked = [...ranked.filter(planned), ...ranked.filter(candidate => !planned(candidate))];
    // Prefer a fight we can finish, but retain a visible unready candidate
    // so the caller can recover instead of wandering while exhausted.
    // A solo scan's matchup is the bot's own: readiness reads the same profiles and views.
    const ready = options.readyOnly ? readyRanked(bot, ranked, HuntingVisibility.batch(session, 'solo', bot),
        partyActors.length ? readinessProfiles(bot) : readinessProfiles(bot, matchupProfiles, matchupStats), !partyActors.length) : null;
    const ordered = ready ? ready.ordered : ranked;
    const scan = HuntingVisibility.select(session, 'solo', bot, ordered, candidate => candidate.npc,
        ready ? { start: ready.start, tail: ready.tail } : {});
    session.huntTargetScanPending = scan.pending;
    const readinessCandidate = options.readyOnly ? scan.candidate : null;
    const selected = options.readyOnly && !scan.candidate?.readiness.ready ? null : scan.candidate;
    if (!selected && !empty) {
        empty = !candidates.length ? 'claimed' : !ranked.length ? `ineligible:${commonReason(candidates)}`
            : scan.pending ? undefined : scan.candidate ? 'not_ready' : 'out_of_sight';
    }
    // target_scan:empty:<gate>: a body's scans turning up nothing, once per gate it
    // enters (a stuck body rescans every tick; the count is its streaks, not its ticks).
    // A scan whose sight checks wait for the next batch, and a fight's look for a free
    // mob, end no streak and start none.
    const was = session.huntingTargetScan?.empty || null;
    if (options.freeOnly || empty === undefined) empty = was;
    else if (empty && empty !== was) Diagnostics.count('target_scan', 'empty', empty);
    session.huntingTargetScan = { at: Date.now(), loc: botLocation(bot), radius,
        attackableNpcs: eligibleNearbyNpcs.length, eligibleAttackableNpcs: ranked.length, empty };
    session.lastEncounterReadiness = readinessCandidate ? {
        ...readinessCandidate.readiness,
        targetId: readinessCandidate.npc.fetchId(),
        at: Date.now()
    } : undefined;
    session.lastTargetEvaluation = selected ? {
        targetId: selected.npc.fetchId(),
        targetName: selected.npc.fetchName(),
        // The mobs that come with it (SpotService.livePull): its readiness reads them until the fight.
        pull: selected.pull,
        score: selected.evaluation.score,
        reasons: selected.evaluation.reasons,
        at: Date.now()
    } : null;
    HotActorLodPolicy.recordSubsystem('targetScan', Date.now() - scanStartedAt, nearbyNpcs.length);
    return selected?.npc || null;
}

function targetDistance(bot, target) {
    return new SpeckMath.Point3D(bot.fetchLocX(), bot.fetchLocY(), bot.fetchLocZ())
        .distance(new SpeckMath.Point3D(target.fetchLocX(), target.fetchLocY(), target.fetchLocZ()));
}

function liveCurrentNpcTarget(session, bot, radius = session.huntingSearchRadius || 2500) {
    const targetId = Number(session.currentTargetId || 0);
    if (!targetId) return null;

    const target = NpcObjectIndex.find(World, targetId);
    if (!target || target.fetchAttackable?.() !== true || target.isDead?.() === true || target.state?.fetchDead?.() === true) {
        return null;
    }
    return PartyAwareness.withinCombatHeight(bot, target) && targetDistance(bot, target) <= radius ? target : null;
}

// What the bot has now, once per scan; a pet keeps its own HP (actorProfiles).
function readinessProfiles(bot, profiles = TargetMatchup.actorProfiles([bot]), stats = TargetMatchup.profileStats(profiles)) {
    return { stats, remaining: EncounterReadiness.atVitals(profiles, bot.fetchHp(), bot.fetchMp(),
        profiles.find(profile => profile.servitor === true)) };
}
// The fight the bot would take as it stands: the mob with the pull that comes
// with it (SpotService.livePull, the size pullVerdict judged; a cold fight's
// readiness judges its rolled pull the same way, BackgroundResolver.resolveFight),
// a wounded mob with what is left of it.
// view: the scan's own view of the target, when it was read with these stats.
function encounterReadiness(bot, target, own = readinessProfiles(bot), view = TargetMatchup.targetView(target, own.stats), pull = 1) {
    const fight = BotPullEstimate.pullView(view, pull);
    return EncounterReadiness.evaluate(own.remaining, { ...fight, maxHp: fight.maxHp - view.maxHp + (target.fetchHp?.() ?? view.maxHp) });
}
// The scan's fights, ready ones first, and where the next visibility batch starts
// in that order. The batch resumes where a blocked one stopped (batch.resumeId).
// Before the refused tail: at that mob among the ready ones, or, when it is no
// longer ready, at the first ready mob ranked after it, else at the first refused
// one. Readiness is read up to the batch's checks and the one after it (the next
// resume point); the fights past it stay unread between the ready and the refused,
// so a blocked batch leaves the scan pending and the next tick reads on. Once the
// batches reached the refused tail (batch.inTail) every fight is read and the batch
// goes on at the resume mob's place among the refused, so the ready ones already
// checked are not checked again and the scan ends. tail: where the refused start.
function readyRanked(bot, ranked, batch, own, sameView = false) {
    const resumeAt = batch.resumeId === null ? -1 : ranked.findIndex(candidate => candidate.npc.fetchId() === batch.resumeId);
    const ready = [], refused = [], all = batch.inTail && resumeAt >= 0;
    let start = resumeAt < 0 ? 0 : null, index = 0;
    for (; index < ranked.length && (all || !(start !== null && ready.length > start + batch.checks)); index++) {
        const candidate = ranked[index];
        candidate.readiness = encounterReadiness(bot, candidate.npc, own, sameView ? candidate.matchupTarget : undefined, candidate.pull);
        if (!candidate.readiness.ready) { refused.push(candidate); continue; }
        ready.push(candidate);
        if (!all && start === null && index >= resumeAt) start = ready.length - 1;
    }
    if (all) start = ready.length + Math.max(0, refused.indexOf(ranked[resumeAt]));
    const unread = ranked.slice(index);
    return { ordered: [...ready, ...unread, ...refused], start: start ?? ready.length, tail: ready.length + unread.length };
}

// The pull of the bot's target: the one the scan that chose it counted, else
// the mobs around it now (the scan's own count, SpotService.livePull).
function targetPull(session, npc) {
    const scanned = session.lastTargetEvaluation;
    if (scanned && Number(scanned.targetId) === Number(npc.fetchId()) && scanned.pull > 0) return scanned.pull;
    return SpotService.livePull(npc, SpotService.idlePack(World.fetchNpcsInRadius(npc.fetchLocX(), npc.fetchLocY(),
        LOCAL_TARGET_SEARCH_RADIUS)));
}

function rememberEncounterReadiness(session, target, readiness) {
    session.lastEncounterReadiness = {
        ...readiness,
        targetId: target?.fetchId?.() || null,
        at: Date.now()
    };
}

// readiness: the refused fight's. A bot it refused at its rested line rests to
// a full bar (session.restWhole, RestPolicy.restOver; the next hunting tick
// drops it), else it would stand, be refused and sit again every tick.
function beginVoluntaryRecovery(session, bot, BotAI, readiness = null) {
    session.restWhole = false;
    session.restWhole = !!readiness && RestingState.rested(session, bot);
    if (session.currentTargetId) clearTarget(session, bot, session.currentTargetId);
    // A heal, ready or coming, that beats the rest is cast instead, on its feet (SoloSelfHeal).
    if (isSoloHunter(session) && SoloSelfHeal.healsInsteadOfRest(session, bot)) return;
    TownNpcApproach.reset(session);
    session.lastTargetEvaluation = undefined;
    session.lastCombatDecision = undefined;
    session.lastPvpDecision = undefined;
    session.plan = 'resting';
    session.recoveryLocked = true;
    posture(session, bot, true);
    session.lastDecision = {
        action: 'recover_before_encounter',
        reason: readiness?.reason || 'low_resources',
        hpRatio: readiness?.hpRatio ?? (bot.fetchHp() / Math.max(1, bot.fetchMaxHp())),
        hpNeeded: readiness?.hpNeeded ?? RestPolicy.THRESHOLDS.solo.hp,
        mpRatio: readiness?.mpRatio ?? (bot.fetchMp() / Math.max(1, bot.fetchMaxMp())),
        mpNeeded: readiness?.mpNeeded ?? RestPolicy.THRESHOLDS.solo.mp,
        at: Date.now()
    };
    BotAI.say(session, Speech.line('combat.rest'), { ambient: true, key: 'rest' });
}

function targetOnCooldown(session, targetId) {
    const until = Number(session.targetRetryAfter?.[targetId] || 0);
    if (!until) return false;
    if (Date.now() < until) return true;
    delete session.targetRetryAfter[targetId];
    return false;
}

function botLocation(bot) {
    return { locX: bot.fetchLocX(), locY: bot.fetchLocY(), locZ: bot.fetchLocZ() };
}

// The ground the body stands on (BotRoute.standingSpot, the cold worker's rule): a body
// far from its spot (on the road, in town) stands on none and reads no far ground's verdict.
function currentHuntingGround(session, bot) {
    try {
        return invoke('GameServer/Bot/Population/BotRoute').standingSpot({ spotId: session.currentSpot?.id, loc: botLocation(bot) });
    } catch (error) {
        FailureLog.note('ai.hunting_ground', error);
        return null;
    }
}

function equippedItems(bot) {
    return bot.backpack?.fetchItems?.() || [];
}

function finishWalkRelocation(session, bot, spot) {
    const arrivedSpot = SpotService.findById(spot.id) || spot;
    SpotService.assignSpot(session, arrivedSpot);
    session.initialSpawnCoord = { ...arrivedSpot.center };
    session.spotRelocation = undefined;
    session.townRoutePlan = null;
    session.lastSpotRelocation = { spotId: arrivedSpot.id, method: 'walk', at: Date.now() };
}

function expireSpotRelocation(session, bot, relocation) {
    session.spotRelocation = undefined;
    bot?.state?.setCasts?.(false);
    TownNpcApproach.reset(session);
    session.lastSpotRelocation = {
        spotId: relocation.spotId,
        method: `${relocation.method || 'walk'}_timeout`,
        at: Date.now()
    };
}

// A walk that ended without reaching its spot. Only a confirmed path failure (no
// route there) is the earning spot's situation (spot_unreachable): its mark keeps the
// body (BotDecisionService) and the search off that spot until the decision is
// taken. A timeout (fights on the way) is an execution retry: no mark, no search,
// the next walk bounded by the same relocation timeout.
function failWalkRelocation(session, bot, relocation, reason) {
    if (reason === 'route_unavailable') TownPathfinder.traceWayFailure(bot, session.lastPathfinding);
    expireSpotRelocation(session, bot, relocation);
    if (reason === 'route_unavailable') DecisionEvents.raiseDecision(session, 'spot_unreachable',
        { payload: { spotId: String(relocation.spotId), reason: `walk_${reason}` } });
    session.noTargetTicks = 0;
    session.lastSpotRelocation.method = `walk_${reason}`;
    session.lastDecision = { action: 'search_locally', reason, spotId: relocation.spotId };
}

function walkRouteFailed(session, relocation) {
    const path = session.lastPathfinding;
    return path?.routeUsable === false
        && Number(path.at) >= Number(relocation.lastCommandAt)
        && ['locX', 'locY', 'locZ'].every((key) =>
            path.requestedTo?.[key] === relocation.destination[key]);
}

function expireTimedOutSpotRelocation(session, bot) {
    const relocation = session.spotRelocation;
    if (!relocation) return false;
    const startedAt = Number(relocation.startedAt);
    if (!Number.isFinite(startedAt) || Date.now() - startedAt < MAX_SPOT_RELOCATION_MS) return false;
    if (relocation.method === 'town_gatekeeper') {
        BotSpotTravel.recoverOrDefer(session, bot, 'gatekeeper_route_timeout');
    } else if (relocation.method === 'walk') failWalkRelocation(session, bot, relocation, 'timeout');
    else expireSpotRelocation(session, bot, relocation);
    return true;
}

function issueWalkRelocation(session, bot, relocation) {
    const from = botLocation(bot);
    const previousPath = session.lastPathfinding;
    relocation.lastCommandAt = Date.now();
    bot.moveTo({ from, to: { ...relocation.destination } });
    if (session.lastPathfinding !== previousPath && walkRouteFailed(session, relocation)) {
        failWalkRelocation(session, bot, relocation, 'route_unavailable');
    }
}

function tickSpotRelocation(session, bot) {
    const relocation = session.spotRelocation;
    if (!relocation) return false;
    if (relocation.arrivalPending) return true;
    const targetSpot = SpotService.findById(relocation.spotId);
    if (isSoloHunter(session) && targetSpot && !LevelingRoutes.groundVerdict(targetSpot,
        { level: bot.fetchLevel(), characterId: bot.fetchId() }, { mode: 'solo', equipment: equippedItems(bot) }).allowed) {
        if (BotSpotTravel.cancel(session, bot, 'ground_forbidden')) {
            bot.automation?.abortAll?.(bot);
        }
        return false;
    }
    if (expireTimedOutSpotRelocation(session, bot)) return !!session.spotRelocation;
    if (relocation.method === 'town_gatekeeper') return BotSpotTravel.tick(session, bot);
    if (relocation.method === 'soe_gatekeeper') return true;

    // The walk ends by the arrival rule (BotRoute.arrivedAt) that "stands on its spot"
    // reads, so a body that finished its walk is on its spot for the hold and the hunt.
    const target = SpotService.findById(relocation.spotId) || { id: relocation.spotId, center: relocation.destination };
    if (invoke('GameServer/Bot/Population/BotRoute').arrivedAt(target, botLocation(bot))) {
        finishWalkRelocation(session, bot, target);
        return false;
    }
    if (bot.state.fetchTowards() || session.moveTimer) return true;
    // Worker pathfinding can finish after moveTo returns. Only consume the
    // result for this destination and command, never an old combat route.
    if (walkRouteFailed(session, relocation)) {
        failWalkRelocation(session, bot, relocation, 'route_unavailable');
        return false;
    }
    if (Date.now() - Number(relocation.lastCommandAt || 0) >= 1000) issueWalkRelocation(session, bot, relocation);
    return !!session.spotRelocation;
}

function beginSpotRelocation(session, bot, spot, BotAI, deferredOccupation = null) {
    if (Number(session.townTravelRetryAt || 0) > Date.now()) return;
    const destination = { ...spot.center };
    session.currentTargetId = undefined;
    bot.unselect?.();
    session.noTargetTicks = 0;

    const finishedTownErrands = session.pendingFarmDepartureAnnouncement === true;
    delete session.pendingFarmDepartureAnnouncement;
    delete session.shopDeparture;
    if (finishedTownErrands && isSoloHunter(session)) pauseSelling(session, true);
    const destinationName = invoke('GameServer/Bot/AI/BotChatLocation').describe({ spot });
    TownChatter.say(session, BotAI, finishedTownErrands ? 'town-to-farm' : 'farm-relocation', finishedTownErrands
            ? Speech.lines('town.town-to-farm', { place: destinationName })
            : Speech.lines('town.farm-relocation', { place: destinationName }));

    // A bot with karma never uses SoE or a gatekeeper: it walks.
    const travelDistance = SpotService.distance2d(botLocation(bot), destination);
    if (travelDistance > MAX_WALK_SPOT_DISTANCE && !Karma.closesTowns(bot.fetchKarma?.())) {
        BotSpotTravel.start(session, bot, spot, destination);
        if (session.spotRelocation && deferredOccupation) session.spotRelocation.deferredOccupation = deferredOccupation;
        return;
    }

    // A nearby farming destination is reached on foot. TownPathfinder chooses
    // the measured physical gate whose exit points most directly at the spot.
    session.spotRelocation = {
        mode: 'walk',
        method: 'walk',
        spotId: spot.id,
        destination,
        startedAt: Date.now(),
        lastCommandAt: 0
    };
    if (deferredOccupation) session.spotRelocation.deferredOccupation = deferredOccupation;
    issueWalkRelocation(session, bot, session.spotRelocation);
}

// A body with no spot (fresh, or after it left one) takes the one it stands on. A body
// with a spot keeps it while it chases or searches over a cell border: crossing a line
// is no arrival. Only a walk's or a trip's end moves it (finishWalkRelocation,
// BotSpotTravel), as a far bot holds its spot for its whole hunt; a body off its spot
// with no target walks back to its held spot (BotDecisionService move_to_spot).
function reconcilePhysicalSpot(session, bot) {
    if (session.spotRelocation || session.currentSpot) return;
    const physical = invoke('GameServer/Bot/Population/BotRoute').physicalSpot(botLocation(bot));
    if (physical) SpotService.assignSpot(session, physical);
}

function assignTarget(session, bot, target) {
    const targetId = target.fetchId();
    if (session.currentTargetId !== targetId) {
        session.spoilAttemptedTargetId = undefined;
        session.sweepAttemptedTargetId = undefined;
        session.targetTrackId = targetId;
        session.targetAcquiredAt = Date.now();
        session.targetLastDistance = targetDistance(bot, target);
        session.targetStallTicks = 0;
    }
    session.currentTargetId = targetId;
    bot.select({ id: targetId });
}

function clearTarget(session, bot, targetId, retryCooldown = false) {
    if (session.currentTargetId !== targetId) return false;
    if (retryCooldown) {
        session.targetRetryAfter = session.targetRetryAfter || {};
        session.targetRetryAfter[targetId] = Date.now() + TARGET_RETRY_COOLDOWN_MS;
    }
    session.currentTargetId = undefined;
    session.targetTrackId = undefined;
    session.targetAcquiredAt = undefined;
    session.targetLastDistance = undefined;
    session.targetStallTicks = 0;
    session.spoilAttemptedTargetId = undefined;
    session.sweepAttemptedTargetId = undefined;
    bot.unselect();
    return true;
}

// Low MP sends only a bot that rests for mana away from a fight; a melee
// bot keeps swinging, as it keeps hunting with low MP.
function needsEmergencyRetreat(bot) {
    return RestPolicy.needsRetreat(bot,
        bot.fetchHp() / Math.max(1, bot.fetchMaxHp()),
        bot.fetchMp() / Math.max(1, bot.fetchMaxMp()));
}

function retreatFromThreat(session, bot, threat) {
    posture(session, bot, false);
    clearTarget(session, bot, session.currentTargetId);
    session.plan = 'fleeing';
    session.recoveryLocked = true;
    session.fleeStart = Date.now();
    session.incomingThreatId = undefined;
    session.incomingThreatAt = undefined;
    BotRetreatPlanner.retreat(session, bot, threat, { distance: EMERGENCY_RETREAT_DISTANCE });
}

function targetProgressing(session, bot, target) {
    const targetId = target.fetchId();
    const distance = targetDistance(bot, target);
    if (session.targetTrackId !== targetId) {
        session.targetTrackId = targetId;
        session.targetAcquiredAt = Date.now();
        session.targetLastDistance = distance;
        session.targetStallTicks = 0;
        return true;
    }

    const moving = bot.state.fetchTowards();
    const fighting = bot.state.fetchHits() || bot.state.fetchCasts() || distance <= 180;
    const movedCloser = Number(session.targetLastDistance || Infinity) - distance >= TARGET_PROGRESS_DISTANCE;
    session.targetLastDistance = distance;
    const shouldMeasureStall = moving || distance > 900;
    session.targetStallTicks = fighting || movedCloser || !shouldMeasureStall
        ? 0
        : (session.targetStallTicks || 0) + 1;
    return session.targetStallTicks < TARGET_STALL_TICKS;
}

module.exports = {
    leaveShop,
    startWorkshopOrder,
    sellTripDue,
    pauseSelling,
    findPreferredMonster,
    readinessProfiles,
    limitTargetCandidates,
    claimedTargetIds,
    tickSpotRelocation,
    tick(session, bot, Generics, BotAI) {
        session.deferredOccupation = null;
        // A rest's full bar lives while the bot rests (beginVoluntaryRecovery).
        if (session.restWhole) session.restWhole = false;
        if (session.noHuntingSpotWait) delete session.noHuntingSpotWait;
        if (session.pendingTownTrip) {
            const trip = startShopping(session, bot, BotAI, session.pendingTownTrip.reason);
            if (trip !== 'deferred') return;
        }

        const floor = SurvivalFloor.forActor(bot, session.coldLifeState);
        if (floor?.action === 'rest') {
            TownNpcApproach.reset(session);
            bot.automation.abortAll(bot);
            session.plan = 'resting';
            return;
        }
        // The build's clearing of a full bag (stats.bagClear, EconomyContext.bagDecisions) replaces its town trip: its slots are
        // destroyed now and the bot hunts on (counted bag_clear:hot beside the trips).
        const bagClear = isSoloHunter(session) ? DecisionEvents.statsFor(session).bagClear : null;
        if (bagClear) {
            destroySlots(session, bot, bagClear.items);
            require('../../Situations').note('bag_clear:hot');
            DecisionEvents.replaceStats(session, { ...DecisionEvents.statsFor(session), bagClear: null });
        }
        // The bag's town trip a build decided (stats.cleanupDue, EconomyContext: one rule with
        // the far bot's), held until it starts (a trip deferred by a fight waits in
        // pendingTownTrip) or the live bag no longer needs it (its fact, PartyMarketBreak.bagFact).
        // Like the loot sell trip below and the cold sale visit: the trip starts the sale
        // retry, so a bag that sold nothing heavy hunts on at penalty 1.
        const cleanupDue = isSoloHunter(session) ? DecisionEvents.statsFor(session).cleanupDue : null;
        if (cleanupDue) {
            const bag = MarketListingPolicy.actorState(session);
            const needed = PartyMarketBreak.bagFact(bag) > 0;
            if (needed && !ItemDisposition.saleRetryHolds(bag)) pauseSelling(session);
            const trip = needed ? startShopping(session, bot, BotAI, `Inventory ${cleanupDue.reason}. Heading to town.`, null, { forced: true }) : null;
            const started = trip === 'walk' || trip === 'escape', refused = needed && !started && trip !== 'deferred';
            if (!needed || started || refused || trip === 'deferred' && session.pendingTownTrip)
                DecisionEvents.replaceStats(session, { ...DecisionEvents.statsFor(session), cleanupDue: null });
            // A trip the executor refuses is the build's failed step (goal_failed, as other
            // executors' refusals): its next decision answers it; the tick hunts on.
            if (refused) DecisionEvents.raiseDecision(session, 'goal_failed', { impossible: true });
            if (started) return;
        }

        if (leaveShop(session, bot)) return;

        // 1. Its rebuff answered the Newbie Guide (Bot/AI/Rebuff: its last buff ended, or
        // it reached town): the trip, once, to the guide in reach; none in reach holds
        // the answer done until its next situation.
        if (!session.followPlayerSession) {
            const guide = HotTownRebuff.takeAnswer(session, 'guide') ? HotTownRebuff.nearGuide(bot, BotAI) : null;
            if (guide) {
                const inTown = Math.hypot(bot.fetchLocX() - guide.locX, bot.fetchLocY() - guide.locY) <= HotTownRebuff.GUIDE_CORE_RADIUS;
                session.preBuffLocation = { locX: bot.fetchLocX(), locY: bot.fetchLocY(), locZ: bot.fetchLocZ() };
                session.preBuffPlan = 'hunting';
                session.resumeAfterBuff = { plan: 'hunting', newbieGuide: guide };
                session.plan = 'getting_buffed';
                session.currentTargetId = undefined;
                bot.automation.abortAll(bot);
                TownChatter.say(session, BotAI, 'heading-to-newbie-guide', inTown
            ? Speech.lines('town.heading-to-newbie-guide.in-town')
            : Speech.lines('town.heading-to-newbie-guide.expired'));
                return;
            }
        }

        if (isSoloHunter(session)) {
            const economy = DecisionEvents.held(session);
            if (invoke('GameServer/Clan/ClanConsumableSupply').reviewActorDecision(session, economy.network.activity)) return;
            const wealthCraft = require('../../Economy/HotWealthCraftService');
            if (wealthCraft.canStart(session, economy.network.activity)) {
                wealthCraft.review(session, economy)
                    .catch(error => utils.infoWarn('BotWealth', '%s', error.message));
                return;
            }
            if (startWorkshopOrder(session, bot, BotAI, economy)) return;
            if (economy.network.activity?.activity === 'improving') {
                const state = MarketListingPolicy.actorState(session);
                const improvementService = invoke('GameServer/Bot/Economy/BotImprovementService');
                if (economy.network.activity.improvement?.kind !== 'enchant'
                    && !improvementService.selfCrystallization(economy.network.activity.improvement) && !improvementService.inTown(state)) {
                    const trip = startShopping(session, bot, BotAI, 'Heading to town for my planned improvement.');
                    if (trip !== 'deferred' && trip !== false) return;
                }
                improvementService.reviewHot(session)
                    .catch(error => utils.infoWarn('BotImprovement', '%s', error.message));
            }
            if (economy.network.activity?.activity === 'shopping') {
                // The held shopping leaf is its build's decision (the visit weighed when it
                // chose it: EconomicValuation.visitPays): its trip starts once per decision, no
                // tick weighs it again; who sells what is read at the market, where the visit
                // carries the step out (its arrival is the leaf's own, arrived_town:own) and its
                // end wakes the build (goal_done:visit). A trip a fight defers is asked again.
                const leaf = economy.network.activity;
                const state = invoke('GameServer/Bot/Economy/EconomyContext').stateForActor(bot, session);
                const amount = invoke('GameServer/Bot/Population/ColdEconomyDecision').remainingToOrder(leaf, state);
                // The card's decision (Agenda: its sequence and leaf); a served card keeps it.
                const decision = `${economy.network.decisionSeq ?? ''}:${economy.network.activityLeaf ?? ''}`;
                if (amount > 0 && session.shopTripDecision !== decision) {
                    const trip = startShopping(session, bot, BotAI, 'Heading to town for my next planned purchase.', leaf.town);
                    if (trip !== 'deferred' && trip !== false) { session.shopTripDecision = decision; return; }
                }
            }
        }

        // 2. PK Spotting & Fleeing Check
        const botPt = new SpeckMath.Point3D(bot.fetchLocX(), bot.fetchLocY(), bot.fetchLocZ());
        let spottedPk = null;
        let pkDistance = 99999;

        ActorQueries.near(World, bot, 1500).forEach((user) => {
            const other = user.actor;
            if (other && other !== bot && other.fetchIsOnline() && !other.state.fetchDead() && other.fetchKarma() > 0
                && !BotPvpRisk.sameClan(bot, other)) {
                const dist = new SpeckMath.Point3D(other.fetchLocX(), other.fetchLocY(), other.fetchLocZ()).distance(botPt);
                if (dist < 1500 && dist < pkDistance) {
                    pkDistance = dist;
                    spottedPk = other;
                }
            }
        });

        // One roll per sighting: the same PK seen on the following ticks keeps it.
        if (session.pkSighting?.id !== spottedPk?.fetchId()) {
            session.pkSighting = spottedPk ? { id: spottedPk.fetchId(), at: Date.now() } : null;
        }
        if (spottedPk) {
            const allies = ActorQueries.near(World, bot, 1000).filter((otherSession) => {
                const other = otherSession.actor;
                if (!BotPvpRisk.isCombatAlly(session, otherSession, spottedPk)) return false;
                const dist = new SpeckMath.Point3D(other.fetchLocX(), other.fetchLocY(), other.fetchLocZ()).distance(botPt);
                return dist < 1000;
            });
            const pvpDecision = BotPvpRisk.evaluate({
                ...BotPvpRisk.sighting(session, spottedPk),
                key: ['pk', bot.fetchId(), session.pkSighting.id, session.pkSighting.at],
                hpRatio: bot.fetchHp() / Math.max(1, bot.fetchMaxHp()),
                mpRatio: bot.fetchMp() / Math.max(1, bot.fetchMaxMp()),
                allies: allies.length,
                targetedByThreat: spottedPk.fetchDestId?.() === bot.fetchId(),
                role: BotRoles.inferRole(bot)
            });
            session.lastPvpDecision = {
                ...pvpDecision,
                threatId: spottedPk.fetchId(),
                threatName: spottedPk.fetchName(),
                allies: allies.map((ally) => ally.actor.fetchId()),
                at: Date.now()
            };

            if (pvpDecision.action === 'fight') {
                if (session.spotRelocation) BotSpotTravel.cancel(session, bot, 'pk_combat');
                // Fight back!
                if (session.currentTargetId !== spottedPk.fetchId()) {
                    session.currentTargetId = spottedPk.fetchId();
                    bot.select({ id: spottedPk.fetchId() });
                    
                    if (Math.random() < 0.25) {
                        BotAI.say(session, botText("Everyone, attack the PK! Get {0}!", spottedPk.fetchName()));
                    }
                }
                if (!bot.state.fetchTowards() && !bot.state.fetchHits() && !bot.state.fetchCasts()) {
                    BotAI.executePvPCombat(session, bot, spottedPk, Generics);
                }
                return; // Skip rest of AI tick while fighting back PK!
            } else {
                if (session.spotRelocation) BotSpotTravel.cancel(session, bot, 'pk_flee');
                // Flee in panic!
                if (session.plan !== 'fleeing') {
                    session.plan = 'fleeing';
                    session.fleeStart = Date.now();
                    session.currentTargetId = undefined;
                    
                    const alarmPhrases = [
                        botText("Oh no! PK alert! {0} is near! Run!", spottedPk.fetchName()),
                        botText("Help! Red name {0} is hunting here!", spottedPk.fetchName()),
                        botText("PK! PK spotted! Flee for your lives!"),
                        botText("Ahhh! {0} is going to PK us! Help!", spottedPk.fetchName())
                    ];
                    BotAI.say(session, alarmPhrases[Math.floor(Math.random() * alarmPhrases.length)]);
                    
                    // Stand up if seated
                    posture(session, bot, false);

                    BotRetreatPlanner.retreat(session, bot, spottedPk, {
                        distance: EMERGENCY_RETREAT_DISTANCE
                    });
                }
                return; // Skip rest of AI tick while fleeing!
            }
        }

        // 3. Immediate self-defense outranks recovery. Sitting while a mob is
        // actively hitting the bot only turns the recovery state into a death loop.
        // The danger moment reads the mobs on the bot from the same world scan.
        const threatScan = {};
        const incomingMonster = isSoloHunter(session)
            ? PartyAwareness.npcThreateningActor(session, undefined, threatScan)
            : PartyAwareness.recentIncomingNpc(session);
        if (incomingMonster) {
            invoke('GameServer/Bot/AI/PendingSweep').yieldToDefense(session, bot);
            if (session.spotRelocation) BotSpotTravel.cancel(session, bot, 'incoming_threat');
            if (BotRaidSafety.retreat(session, bot, incomingMonster, { distance: EMERGENCY_RETREAT_DISTANCE })) {
                return;
            }
            const currentGround = currentHuntingGround(session, bot);
            const matchupProfiles = TargetMatchup.actorProfiles([bot]);
            const groundSafety = currentGround
                ? LevelingRoutes.groundVerdict(currentGround, { level: bot.fetchLevel(), characterId: bot.fetchId() }, {
                    mode: 'solo',
                    matchupProfiles,
                    equipment: equippedItems(bot)
                })
                : { allowed: true };
            const moment = groundSafety.allowed ? DangerMoment.take(session, bot, incomingMonster,
                { profiles: matchupProfiles, near: threatScan.near }) : null;
            if (moment === 'drank') return;
            if ((!groundSafety.allowed || (moment ? moment === 'flee' : needsEmergencyRetreat(bot)))
                && EscapePolicy.canRetreatFrom(session, bot, incomingMonster, threatScan.near)) {
                if (groundSafety.allowed && isSoloHunter(session) &&
                    BotEmergencyFinisher.tryFinish(session, bot, incomingMonster, Generics, BotAI)) return;
                retreatFromThreat(session, bot, incomingMonster);
                return;
            }
            assignTarget(session, bot, incomingMonster);
            posture(session, bot, false);
            if (BotRangedCombatPositioning.reposition(session, bot, incomingMonster)) return;
            if (bot.state.fetchTowards() || bot.state.fetchHits() || bot.state.fetchCasts()) return;
            BotAI.executeCombat(session, bot, incomingMonster, Generics);
            return;
        }

        // Expire a stuck walk/SoE transition even when the bot is too weak to
        // leave its recovery state yet. The movement gate below still yields
        // to HP/MP recovery for live relocations.
        expireTimedOutSpotRelocation(session, bot);

        // 4. HP/MP resting check
        const hpRatio = bot.fetchHp() / bot.fetchMaxHp();
        const mpRatio = bot.fetchMp() / bot.fetchMaxMp();
        const liveEncounterTarget = liveCurrentNpcTarget(session, bot);
        const nativeCombatActionInFlight = !!session.currentTargetId && (
            bot.state.fetchTowards() || bot.state.fetchHits() || bot.state.fetchCasts()
        );
        const encounterActionInFlight = !!liveEncounterTarget || nativeCombatActionInFlight;
        // Native attack/cast flags briefly drop between individual swings.
        // A live selected NPC still owns the encounter during that gap, so a
        // critically wounded bot must retreat instead of clearing the target
        // and sitting down in front of it.
        // The danger moment runs mid-swing too: a potion does not wait for the
        // swing flags, which a melee bot re-arms in the same callback.
        const moment = liveEncounterTarget ? DangerMoment.take(session, bot, liveEncounterTarget) : null;
        if (moment === 'drank') return;
        if (liveEncounterTarget && (moment ? moment === 'flee'
            : !nativeCombatActionInFlight && needsEmergencyRetreat(bot))
            && (BotRaidSafety.isProtectedRaidEntity(liveEncounterTarget)
                || EscapePolicy.canRetreatFrom(session, bot, liveEncounterTarget))) {
            if (session.spotRelocation) BotSpotTravel.cancel(session, bot, 'low_resources_in_combat');
            if (BotRaidSafety.retreat(session, bot, liveEncounterTarget, { distance: EMERGENCY_RETREAT_DISTANCE })) {
                return;
            }
            const ground = currentHuntingGround(session, bot);
            const allowed = !ground || LevelingRoutes.groundVerdict(ground, { level: bot.fetchLevel(), characterId: bot.fetchId() }, {
                mode: 'solo', equipment: equippedItems(bot)
            }).allowed;
            if (allowed && isSoloHunter(session) &&
                BotEmergencyFinisher.tryFinish(session, bot, liveEncounterTarget, Generics, BotAI)) return;
            retreatFromThreat(session, bot, liveEncounterTarget);
            return;
        }
        // Match RestingState's role-aware wake policy.  Melee/dps bots are
        // allowed to keep hunting with low MP; otherwise they immediately
        // wake again at full HP and oscillate between hunting and resting.
        // Between fights a solo bot heals itself where that beats sitting.
        if (!encounterActionInFlight && !session.currentTargetId && isSoloHunter(session)
            && SoloSelfHeal.tryBetweenFights(session, bot, Generics)) return;
        // A summoner keeps its pet alive between fights too (PetHealRule), solo or in a party.
        if (!encounterActionInFlight && !session.currentTargetId
            && !bot.state?.fetchCasts?.() && SummonerTactics.healPetBetweenFights(session, bot, Generics)) return;
        // Then a healing potion where the rest it saves pays for it (RestPotion).
        if (!encounterActionInFlight && !session.currentTargetId && isSoloHunter(session)
            && RestPotion.tryBetweenFights(session, bot, () => SummonerTactics.petRestView(bot))) return;
        // A pet it cannot heal now sends it to rest as its own HP would (RestPolicy).
        if (!encounterActionInFlight && RestPolicy.needsRest(bot, hpRatio, mpRatio, { pet: SummonerTactics.petRestView(bot) })) {
            beginVoluntaryRecovery(session, bot, BotAI);
            return;
        }

        if (isSoloHunter(session)) {
            const leaf = DecisionEvents.held(session)?.network.activity;
            if (leaf?.activity === 'selling' && sellTripDue(session, bot)) {
                const closestTown = BotAI.getClosestTown(bot.fetchLocX(), bot.fetchLocY(), bot.fetchLocZ());
                pauseSelling(session);
                const trip = startShopping(session, bot, BotAI, `My bags are full of loot. Heading to ${closestTown.name} to sell and restock.`);
                if (trip !== 'deferred') return;
            }
            const ground = currentHuntingGround(session, bot);
            if (leaf?.activity && leaf.activity !== 'hunting' && !session.currentTargetId
                && !BotTownTravel.inCombat(session, bot)
                && (!ground || LevelingRoutes.groundVerdict(ground, { level: bot.fetchLevel(), characterId: bot.fetchId() }, {
                    mode: 'solo', equipment: equippedItems(bot)
                }).allowed)) {
                session.deferredOccupation = DecisionService.occupationKey(leaf);
                if (session.spotRelocation && session.spotRelocation.deferredOccupation !== session.deferredOccupation
                    && BotSpotTravel.cancel(session, bot, 'selected_occupation')) {
                    bot.automation?.abortAll?.(bot);
                }
                // A purchase not worth its own journey (or a craft awaiting
                // its station) keeps its wish. Earn locally, then recover to
                // safe ground if the expanded search cannot find a fight.
                // A quote refusal is not a
                // failed native transaction and must not reroll every tick.
                session.lastDecision = { action: 'search_locally', reason: 'occupation_deferred', activity: leaf.activity };
            }
        }

        // A hunting-ground relocation owns the movement/combat window. Do not
        // attack starter mobs while walking or casting SoE to a better field.
        // Recovery above intentionally wins so a bot cannot walk while dying.
        if (tickSpotRelocation(session, bot)) return;

        if (isSoloHunter(session)) {
            const currentGround = currentHuntingGround(session, bot);
            const groundSafety = currentGround
                ? LevelingRoutes.groundVerdict(currentGround, { level: bot.fetchLevel(), characterId: bot.fetchId() }, {
                    mode: 'solo',
                    equipment: equippedItems(bot)
                })
                : { allowed: true };
            if (!groundSafety.allowed) {
                if (session.currentTargetId) clearTarget(session, bot, session.currentTargetId);
                // Ground it may not hunt alone: the earning spot's situation, raised once
                // a ground with the ground as its spot mark (the search passes it by
                // until the next answer; main never chooses a spot). It walks to the
                // spot its held decisions name when that is other ground it may hunt,
                // else stands off until the answer comes.
                if (String(session.dangerousGround) !== String(currentGround.id)) {
                    session.dangerousGround = currentGround.id;
                    DecisionEvents.raiseDecision(session, 'spot_dangerous',
                        { payload: { spotId: String(currentGround.id), reason: groundSafety.reason } });
                }
                // With none it asks once more; if that answer names none either it leaves
                // for town (no spot to hunt is no reason to stay on ground it may not hunt).
                // Its raise unanswered (pending), it stands off until the answer.
                const off = DecisionService.offGroundSpot(session, currentGround, held => LevelingRoutes.groundVerdict(held,
                    { level: bot.fetchLevel(), characterId: bot.fetchId() }, { mode: 'solo', equipment: equippedItems(bot) }).allowed);
                const destination = off.spot || null, none = off.ask === 'none';
                session.lastDecision = {
                    action: destination ? 'move_to_spot' : none ? 'leave_for_town' : 'avoid_hunting_ground',
                    reason: groundSafety.reason,
                    spotId: destination?.id || currentGround.id,
                    spotName: destination?.name || currentGround.name
                };
                if (destination) beginSpotRelocation(session, bot, destination, BotAI);
                else if (none) BotTownTravel.request(session, bot, BotAI, 'no_hunting_spot', { announce: false, forced: true });
                return;
            }
            if (session.dangerousGround != null) session.dangerousGround = null;
        }

        if (invoke('GameServer/Bot/AI/PendingSweep').tick(session, bot, Generics, BotAI)) return;

        let huntingDecision;
        if (isSoloHunter(session) && !session.currentTargetId) {
            reconcilePhysicalSpot(session, bot);
            const decision = huntingDecision = DecisionService.suggest(session.botStatus || BotAI.getStatus(session), session);
            if (decision.action === 'move_to_spot' && decision.spot) {
                session.lastDecision = { action: decision.action, reason: decision.reason,
                    spotId: decision.spot.id, spotName: decision.spot.name };
                beginSpotRelocation(session, bot, decision.spot, BotAI, decision.deferredOccupation);
                return;
            }
            // Its ground admits it once its pet is up or whole (BotDecisionService): it
            // raises the pet out of the fight, or sits for the MP or the pet's HP.
            if (decision.action === 'summon' && SummonerTactics.raisePet(session, bot, Generics)) return;
            if (decision.action === 'rest' && (decision.reason === 'ground_needs_rest' || decision.reason === 'no_hunting_spot')) {
                beginVoluntaryRecovery(
                    session,
                    bot,
                    BotAI,
                    decision.reason === 'ground_needs_rest' ? { reason: decision.reason } : null
                );
                if (decision.reason === 'no_hunting_spot' && session.plan === 'resting') {
                    session.noHuntingSpotWait = {
                        activityKey: decision.wait?.activityKey ?? null,
                        decisionSeq: decision.wait?.decisionSeq ?? null,
                        stopFlushed: false
                    };
                }
                return;
            }
        }

        // 5. Hunt/Attack Combat execution
        if (session.currentTargetId) {
            const targetId = session.currentTargetId;
            World.fetchUser(targetId).then((targetActor) => {
                if (session.currentTargetId !== targetId) return;
                if (BotPvpRisk.sameClan(bot, targetActor)) {
                    invoke('GameServer/Bot/AI/BotPvpTactics').stop(session, bot);
                    clearTarget(session, bot, targetId);
                } else if (targetActor && targetActor.fetchIsOnline() && !targetActor.state.fetchDead()) {
                    if (bot.state.fetchTowards() || bot.state.fetchHits() || bot.state.fetchCasts()) {
                        return;
                    }
                    BotAI.executePvPCombat(session, bot, targetActor, Generics);
                } else {
                    clearTarget(session, bot, targetId);
                }
            }).catch(() => {
                World.fetchNpc(targetId).then((npc) => {
                    if (session.currentTargetId !== targetId) return;
                    if (BotRaidSafety.isProtectedRaidEntity(npc)) {
                        clearTarget(session, bot, targetId);
                        session.lastDecision = {
                            action: 'abandon_target',
                            reason: 'raid_entity_protected',
                            targetId,
                            at: Date.now()
                        };
                    } else if (npc.isDead()) {
                        const corpseSkill = SummonerTactics.corpseSummonSkill(bot, npc);
                        if (corpseSkill) {
                            BotAI.executeCombat(session, bot, npc, Generics);
                            return;
                        }
                        if (Math.random() < 0.20) {
                            BotAI.say(session, BotAI.getRandomPhrase('victory'), { ambient: true, key: 'victory' });
                        }
                        clearTarget(session, bot, targetId);
                    } else {
                        if (!PartyAwareness.withinCombatHeight(bot, npc)) {
                            bot.automation?.abortAll?.(bot);
                            clearTarget(session, bot, targetId, true);
                            session.lastDecision = { action: 'abandon_target', reason: 'vertical_gap', targetId };
                            return;
                        }
                        const npcAggroedOnBot = Number(npc.fetchDestId?.() || 0) === Number(bot.fetchId());
                        if (!npcAggroedOnBot && !bot.state.fetchHits() && !bot.state.fetchCasts()
                            && !HuntingVisibility.canSee(bot, npc)) {
                            bot.automation?.abortAll?.(bot);
                            clearTarget(session, bot, targetId, true);
                            session.lastDecision = { action: 'abandon_target', reason: 'target_not_visible', targetId };
                            return;
                        }
                        if (isSoloHunter(session) && !npcAggroedOnBot &&
                            !bot.state.fetchTowards() && !bot.state.fetchHits() && !bot.state.fetchCasts()) {
                            const readiness = encounterReadiness(bot, npc, undefined, undefined, targetPull(session, npc));
                            rememberEncounterReadiness(session, npc, readiness);
                            if (!readiness.ready) {
                                beginVoluntaryRecovery(session, bot, BotAI, readiness);
                                return;
                            }
                        }
                        if (!targetProgressing(session, bot, npc)) {
                            clearTarget(session, bot, targetId, true);
                            session.lastDecision = {
                                action: 'abandon_target',
                                reason: 'no_progress',
                                targetId,
                                retryAfter: session.targetRetryAfter?.[targetId] || null
                            };
                            return;
                        }
                        if (BotRangedCombatPositioning.reposition(session, bot, npc)) return;
                        if (bot.state.fetchTowards() || bot.state.fetchHits() || bot.state.fetchCasts()) {
                            return;
                        }

                        const claimedIds = claimedTargetIds(session);
                        if (claimedIds.has(Number(npc.fetchId()))) {
                            const alternateMonster = findPreferredMonster(session, bot, 2500, {
                                excludeTargetId: npc.fetchId(),
                                freeOnly: true,
                                claimedIds
                            });
                            if (alternateMonster) {
                                assignTarget(session, bot, alternateMonster);
                                BotAI.executeCombat(session, bot, alternateMonster, Generics);
                                return;
                            }
                        }

                        const progression = invoke('GameServer/Items/SoulCrystalProgression');
                        const stats = session.coldLifeState?.stats;
                        const goal = stats?.soulCrystalGoal;
                        const rule = session.questStates?.get(350)?.isStarted() && progression.targetRule(npc);
                        const crystals = rule?.maxStage <= 10 && npc.fetchHp() <= npc.fetchMaxHp() / 2
                            && !npc.fetchSoulCrystalAbsorber?.(bot)
                            ? bot.backpack.fetchItems().filter(item => progression.crystal(item) && item.fetchAmount() > 0) : null;
                        const crystal = crystals?.length === 1 && crystals[0];
                        if (crystal && crystal.fetchAmount() === 1 && progression.crystal(crystal).stage < rule.maxStage
                            && progression.canUse(session, crystal, npc)
                            && (!goal || invoke('GameServer/Bot/Economy/BotSoulCrystal')
                                .canAdvanceActor(bot, goal, crystal.fetchSelfId(), stats.equipmentPlan))) {
                            const itemSkill = invoke('GameServer/Items/C4ItemSkills').resolve(crystal.fetchSelfId());
                            const skill = bot.backpack.buildItemSkill(itemSkill);
                            if (skill && bot.fetchMp() - skill.fetchConsumedMp() >= (goal ? bot.fetchMaxMp() / 4 : 0)
                                && bot.canUseSkill?.(skill) !== false) {
                                bot.select({ id: npc.fetchId() });
                                bot.backpack.useDrainSoulItem(session, crystal.fetchId(), itemSkill, skill);
                                if (bot.state.fetchCasts()) return;
                            }
                        }
                        BotAI.executeCombat(session, bot, npc, Generics);
                    }
                }).catch(() => {
                    clearTarget(session, bot, targetId);
                });
            });
        } else {
            reconcilePhysicalSpot(session, bot);
            const expanded = isSoloHunter(session) && Number(session.noTargetTicks || 0) >= 2 && session.currentSpot;
            const searchRadius = expanded ? Math.ceil(SPOT_CELL_SIZE * Math.SQRT2) : LOCAL_TARGET_SEARCH_RADIUS;
            session.huntingSearchRadius = searchRadius;
            // Prefer unclaimed mobs so solo bots do not form accidental trains.
            const closestMonster = findPreferredMonster(session, bot, searchRadius, {
                readyOnly: isSoloHunter(session),
                allowEasierTargets: isSoloHunter(session),
                spotOnly: expanded ? session.currentSpot : null,
                // Expanding the field scan must retain nearby candidates
                // across grid borders; only distant targets stay on this spot.
                nearbyRadius: LOCAL_TARGET_SEARCH_RADIUS
            });

            if (closestMonster) {
                session.noTargetTicks = 0;
                assignTarget(session, bot, closestMonster);

                if (Math.random() < 0.15) {
                    BotAI.say(session, BotAI.getRandomPhrase('foundTarget', closestMonster.fetchName()), { ambient: true, key: 'target' });
                }
                BotAI.executeCombat(session, bot, closestMonster, Generics);
            } else {
                if (session.huntTargetScanPending) return;
                if (isSoloHunter(session) && session.lastEncounterReadiness?.ready === false) {
                    beginVoluntaryRecovery(session, bot, BotAI, session.lastEncounterReadiness);
                    return;
                }
                session.noTargetTicks = (session.noTargetTicks || 0) + 1;

                if (isPartyCompanion(session)) {
                    session.plan = 'following';
                    session.noTargetTicks = 0;
                    session.lastDecision = {
                        action: 'follow_leader',
                        reason: 'party_hunt_no_targets',
                        spotId: session.currentSpot?.id || null,
                        spotName: session.currentSpot?.name || null
                    };
                    return;
                }

                const decision = huntingDecision || DecisionService.suggest(session.botStatus || BotAI.getStatus(session), session);
                session.lastDecision = {
                    action: decision.action,
                    reason: decision.reason,
                    activity: decision.activity,
                    spotId: decision.spot?.id || null,
                    spotName: decision.spot?.name || null
                };

                if (decision.action === 'move_to_spot' && decision.spot) {
                    beginSpotRelocation(session, bot, decision.spot, BotAI, decision.deferredOccupation);
                    return;
                }

                // Finish the current search walk before choosing another point.
                // Target scans above can still interrupt it for a real encounter.
                if (bot.state.fetchTowards() || bot.state.fetchHits() || bot.state.fetchCasts()) return;

                // Wandering to search for monsters in starting zones if none nearby
                if (Math.random() < 0.50) {
                    if (!session.initialSpawnCoord) {
                        session.initialSpawnCoord = { locX: bot.fetchLocX(), locY: bot.fetchLocY(), locZ: bot.fetchLocZ() };
                    }
                    const baseCoord = session.initialSpawnCoord;
                    
                    // Wander up to 2500 units away from their initial spawn coordinate to hunt!
                    for (let attempt = 0; attempt < HuntingVisibility.CHECKS_PER_SCAN; attempt++) {
                        const wanderX = baseCoord.locX + utils.oneFromSpan(-2500, 2500);
                        const wanderY = baseCoord.locY + utils.oneFromSpan(-2500, 2500);
                        if (!GeodataEngine.canWalkStraight(bot.fetchLocX(), bot.fetchLocY(), bot.fetchLocZ(),
                            wanderX, wanderY, bot.fetchLocZ())) continue;
                        bot.moveTo({ from: botLocation(bot),
                            to: { locX: wanderX, locY: wanderY, locZ: bot.fetchLocZ() } });
                        break;
                    }
                }
            }
        }
    }
};
