'use strict';
const { speech: botText } = require('../Bot/AI/BotSpeechLanguage');

const { clanIdOf, isBot, isPlayer } = require('./CastleSiege');
const { MIN_CLAN_LEVEL, SIEGE_SUMMONS, contains, position, distance } = require('./Rules');
const { profileFor } = require('./BotSiegeProfiles');
const { fallenHeadquarters } = require('./BotDefense');
const MovementReport = require('./MovementReport');
const { clearTargets, clearOptions } = require('./BotSiegeTargets');

const commandParties = () => invoke('GameServer/Bot/AI/ClanCommandParty');
const companions = () => invoke('GameServer/Bot/AI/PartyCompanionService');
const idOf = session => session.actor.fetchId();
const alive = actor => actor?.fetchIsOnline?.() && !actor.isDead();
const hasGolemSkill = actor => SIEGE_SUMMONS.some(id => invoke('GameServer/Bot/AI/BotSkillCapabilities').learnedSkill(actor, id));
const canClear = (siege, route) => Boolean(route && clearTargets(siege, route).length);

function golemSupplyNotice(members, engineer, backup) {
    const crew = [engineer, backup].filter(Boolean).map(id => members.find(member => idOf(member) === Number(id))?.actor).filter(alive);
    const actor = require('./BotAssault').deploymentEngineer(crew, false) || crew[0];
    return actor && require('./Skills').summonMaterialShortage(actor);
}

function authorized(session) {
    return isPlayer(session?.actor) && !session.characterLeaving && commandParties().authorized(session)
        && invoke('GameServer/Clan/ClanService').findById(clanIdOf(session.actor))?.level >= MIN_CLAN_LEVEL;
}

function parties(session) {
    const clanId = clanIdOf(session.actor);
    const inClan = member => isBot(member.actor) && !member.characterLeaving && clanIdOf(member.actor) === clanId
        && (!member.botSiegeCastleId || member.playerSiegeCastle === member.botSiegeCastleId);
    const main = companions().membersForLeader(session);
    const groups = [{ key: 'main', leader: session, members: [session, ...main.filter(inClan)],
        excluded: main.filter(member => !inClan(member)).map(member => member.actor.fetchName()) }];
    for (const group of session.commandParties?.values() || []) {
        if (!commandParties().current(group) || !group.leaderAssigned || !inClan(group.owner)) continue;
        const members = commandParties().roster(group).filter(inClan);
        groups.push({ key: `p${group.number}`, leader: group.owner, members: [group.owner, ...members.filter(member => member !== group.owner)] });
    }
    return groups.filter(group => group.members.length && group.members[0].actor);
}

function sharesPassage(door, other) {
    return other?.group === door.group && ['outer', 'inner'].includes(door.group)
        && Math.hypot(door.position.locX - other.position.locX, door.position.locY - other.position.locY) <= 180
        && Math.abs(door.position.locZ - other.position.locZ) <= 24;
}

function doorRoute(definition, door, routes, sharedPost = false) {
    const direct = routes.find(entry => entry.door === door.id);
    if (direct) return direct;
    if (!['outer', 'inner'].includes(door.group)) return null;
    for (const route of routes) {
        const leaf = definition.doors.find(entry => entry.id === route.door);
        if (!sharesPassage(door, leaf)) continue;
        if (sharedPost) return route;
        const dx = door.position.locX - leaf.position.locX;
        const dy = door.position.locY - leaf.position.locY;
        const shift = point => point && { ...point, locX: point.locX + dx, locY: point.locY + dy };
        return { ...route, door: door.id, outside: shift(route.outside), strike: shift(route.strike), inside: shift(route.inside) };
    }
    return null;
}

function breachedPassage(siege, route) {
    if (!route || !siege.active()) return null;
    if (siege.doors.get(route.door)?.siegeOpen) return route;
    const door = siege.definition.doors.find(entry => entry.id === route.door);
    const opened = door && siege.definition.doors.find(entry =>
        sharesPassage(door, entry) && siege.doors.get(entry.id)?.siegeOpen);
    return opened ? doorRoute(siege.definition, opened, [route]) : null;
}

function resolve(siege, key, clanId) {
    const profile = profileFor(siege.definition.id);
    const [type, raw] = key.split('-');
    const id = Number(raw);
    const battle = siege.state.battle;
    const defending = siege.commandSide(clanId) === 'defender';
    if (defending && !['door', 'tower', 'artifact', 'teleport', 'flag', 'field'].includes(type)) return null;
    if (type === 'camp' && key === 'camp') {
        const flag = battle?.flags[clanId];
        return flag?.hp > 0 ? { key, label: 'Own headquarters', point: flag.position } : null;
    }
    if (!Number.isSafeInteger(id) || key !== `${type}-${id}`) return null;
    if (defending && type === 'field' && id === fallenHeadquarters(siege))
        return { key, label: 'Pursue surviving attackers', point: battle.flags[id].position };
    if (type === 'guards') {
        // The C4 map disables every action on a destroyed structure.
        const gate = resolve(siege, `door-${id}`, clanId);
        if (!gate?.done || !canClear(siege, gate.route)) return null;
        return { key, label: `${gate.label} guards`, point: gate.point, route: gate.route,
            outer: gate.outer, interior: gate.interior, holdOnly: true };
    }
    if (type === 'yard') {
        const step = profile.steps[id];
        if (!step?.zone || !['courtyard', 'inner_yard'].includes(step.phase)) return null;
        const opened = step.passage ? breachedPassage(siege, step.passage) : entrance(siege);
        if (!opened) return null;
        const zone = step.zone;
        return { key, label: step.phase === 'courtyard' ? 'Courtyard guards' : 'Inner courtyard guards',
            point: zone.point, interior: true, holdOnly: true, passage: step.passage, openPassage: opened,
            route: { door: key, outside: zone.point, defenses: [zone], firingPoints: [opened.inside].filter(Boolean) } };
    }
    if (type === 'door') {
        const door = siege.definition.doors.find(entry => entry.id === id && !entry.invulnerable);
        if (!door) return null;
        const outer = doorRoute(siege.definition, door, profile.approaches, defending);
        const inner = outer ? null : doorRoute(siege.definition, door, profile.steps.flatMap(step => step.gate ? [step.gate] : []), defending);
        if (door.group === 'service' && !outer && !inner
            && !siege.definition.artifacts.some(artifact => artifact.requiredDoors?.includes(id))) return null;
        const target = siege.doors.get(id);
        const group = siege.definition.doors.filter(entry => entry.group === door.group && !entry.invulnerable);
        const leaves = group.filter(entry => sharesPassage(door, entry));
        const sibling = leaves.find(leaf => leaf !== door);
        const paired = leaves.length === 2 && group.filter(entry => sharesPassage(sibling, entry)).length === 2;
        const gate = `${door.group[0].toUpperCase()}${door.group.slice(1)} gate`;
        let label = `${door.group === 'wall' ? 'Wall' : gate} ${group.indexOf(door) + 1}`;
        if (door.group === 'wall' && siege.definition.id === 1) label = id === 19210003 ? 'West wall' : 'East wall';
        if (paired) {
            const passage = leaves.length === group.length ? gate : `${gate} ${group.indexOf(leaves[0]) + 1}`;
            label = `${passage} · Side ${leaves.indexOf(door) + 1}`;
        }
        const opened = breachedPassage(siege, outer || inner);
        const passageId = paired ? siege.definition.doors.indexOf(leaves[0]) + 1 : 0;
        if (defending) {
            const route = outer || inner;
            if (!route) return null;
            return { key, label: opened ? `Breach · ${label}` : label, mapPoint: door.position,
                point: route.defensePoint || route.inside, gate: route, outer: Boolean(outer), wall: door.group === 'wall',
                breach: Boolean(opened), holdOnly: true, passageId, passageOpen: paired && Boolean(opened) };
        }
        return { key, label, mapPoint: door.position,
            point: (outer || inner)?.outside || door.position, target, route: outer || inner, outer: Boolean(outer),
            wall: door.group === 'wall', interior: Boolean(inner || door.interior || ['inner', 'service'].includes(door.group)),
            holdPoint: opened?.inside,
            done: target?.isDead(), passageId,
            passageOpen: paired && siege.active() && leaves.some(leaf => siege.doors.get(leaf.id)?.siegeOpen) };
    }
    if (type === 'tower') {
        const tower = siege.definition.towers.find(entry => entry.id === id);
        if (!tower) return null;
        if (defending && battle?.towers[id] === 0) return null;
        const step = profile.steps.find(entry => entry.tower?.id === id);
        const post = (defending && profile.crystalRooms?.[id]?.post) || step?.tower.point || tower.position;
        const artifact = siege.definition.lifeTowers.length && siege.definition.artifacts.find(({ position }) =>
            siege.guardTower(position.locX, position.locY, position.locZ) === id);
        let label = defending ? `Crystal ${id}` : `Tower ${id}`;
        if (artifact) label += siege.definition.artifacts.length === 1 ? ' · Near seal artifact' : ` · Near artifact ${artifact.npcId}`;
        return { key, label, point: post, mapPoint: tower.position, towerPost: post,
            passage: step?.passage, openPassage: breachedPassage(siege, step?.passage),
            interior: true, done: battle?.towers[id] === 0, holdOnly: defending,
            target: [...siege.objects].find(actor => actor.siegeType === type && actor.siegeKey === id) };
    }
    const rivalFlag = type === 'flag' && id !== clanId && battle?.flags[id];
    if (rivalFlag?.hp > 0 && (!defending || siege.isAttacker(id))) {
        return { key, label: `Rival headquarters ${id}`, point: rivalFlag.position,
            target: [...siege.objects].find(actor => actor.siegeType === type && actor.siegeKey === id) };
    }
    if (type === 'artifact' || defending && type === 'teleport') {
        const artifact = siege.definition.artifacts.find(entry => entry.npcId === id);
        const step = profile.steps.find(entry => entry.seal && (entry.artifact || siege.definition.artifacts[0].npcId) === id);
        if (type === 'teleport') return step?.teleportApproach && { key,
            label: siege.definition.artifacts.length === 1 ? 'Teleport approach' : `Teleport approach · ${id}`,
            point: step.teleportApproach, holdOnly: true };
        if (artifact) return { key, label: siege.definition.artifacts.length === 1 ? 'Seal artifact' : `Seal artifact ${id}`,
            point: step?.anchor || artifact.position, mapPoint: artifact.position,
            passage: step?.passage, openPassage: breachedPassage(siege, step?.passage),
            interior: true, holdOnly: true };
    }
    return null;
}

function entrance(siege, group) {
    if (!siege.active()) return null;
    const profile = profileFor(siege.definition.id);
    for (const [id, door] of siege.doors) {
        if (!door.siegeOpen) continue;
        const definition = siege.definition.doors.find(entry => entry.id === id);
        if (group && definition?.group !== group) continue;
        const route = definition && doorRoute(siege.definition, definition, profile.approaches);
        if (route) return route;
    }
    return null;
}

function targets(siege, clanId) {
    const fallen = siege.commandSide(clanId) === 'defender' && fallenHeadquarters(siege);
    return ['camp', ...siege.definition.doors.map(door => `door-${door.id}`),
        ...[...siege.doors].filter(([, door]) => door.isDead()).map(([id]) => `guards-${id}`),
        ...profileFor(siege.definition.id).steps.flatMap((step, index) =>
            ['courtyard', 'inner_yard'].includes(step.phase) ? [`yard-${index}`] : []),
        ...siege.definition.towers.map(tower => `tower-${tower.id}`),
        ...siege.definition.artifacts.map(artifact => `artifact-${artifact.npcId}`),
        ...siege.definition.artifacts.map(artifact => `teleport-${artifact.npcId}`),
        ...Object.keys(siege.state.battle?.flags || {}).map(id => `flag-${id}`), ...(fallen ? [`field-${fallen}`] : [])]
        .map(key => resolve(siege, key, clanId)).filter(Boolean);
}

function stopAssignment(session) {
    const bot = session.actor;
    for (const key of ['siegeDestination', 'siegeMoveAgainAt', 'siegeApproach', 'siegeTowerApproach',
        'siegeFocusId', 'siegeMonsterId', 'siegeBuffApproach', 'siegeSupportFailures', 'siegePvpFocus', 'siegeGuardClaim', 'siegeClearMove', 'siegeClearFailures',
        'siegeDefensePost', 'siegeSortieRoute', 'siegeFlagExit']) {
        delete session[key];
    }
    if (session.lastDecision?.action?.startsWith('siege_')) delete session.lastDecision;
    if (!bot || session.characterLeaving) return;
    invoke('GameServer/Bot/AI/BotPvpTactics').stop(session, bot);
}

function joinField(session) {
    session.siegeEnteredField = true;
    if (session.supplyErrandPhase || session.companionShopping?.kind === 'player_resource_purchase') return;
    const bot = session.actor;
    if (session.plan === 'shopping') {
        invoke('GameServer/Bot/AI/States/ShoppingState').endCompanionErrand(session, bot);
    } else {
        invoke('GameServer/Bot/AI/BotTownTravel').interruptEscape(session, bot);
        bot.automation.abortMovement(bot);
    }
}

function release(siege, session) {
    if (session.playerSiegeCastle !== siege.definition.id) return;
    require('./BotSiegeMovement').reset(session);
    if (isBot(session.actor)) {
        stopAssignment(session);
        const clanId = clanIdOf(session.actor);
        siege.dismissBotSiegeSummons({ clanId, memberIds: [idOf(session)] });
    }
    for (const key of ['playerSiegeCastle', 'botSiegeCastleId', 'botSiegeParty', 'siegeDeadAt', 'siegeTravel', 'siegeMarch',
        'siegeReturning', 'siegeEnteredField', 'siegeAssemblyPoint']) {
        delete session[key];
    }
}

function removeContext(siege, clanId, context) {
    for (const session of context.sessions.keys()) release(siege, session);
    siege.playerSieges.delete(clanId);
}

function nearestBattle(battles, actor) {
    const here = position(actor);
    return battles.find(battle => contains(here, battle.definition.battlefield))
        || battles.reduce((nearest, battle) => distance(here, battle.definition.herald.position) <
            distance(here, nearest.definition.herald.position) ? battle : nearest);
}

function saveOrders(store, updates) {
    store.saveSiegeOrders(Array.from(updates, ([battle, state]) => [battle.definition.id, state]));
    for (const [battle, state] of updates) battle.state = state;
}

// Earlier saves could assign the same party to several castles. Resolve that choice
// before completing or releasing its order so a discarded order cannot take over.
function reconcileOrders(battles, commander) {
    if (battles.length < 2) return;
    const clanId = clanIdOf(commander.actor);
    const claims = new Map();
    for (const battle of battles) {
        const plan = currentPlan(battle, clanId);
        if (plan?.leaderId !== idOf(commander)) continue;
        const keys = new Set([...plan.active.flatMap(order => order.groups), ...(plan.pendingReleases || [])]);
        for (const key of keys) {
            if (!claims.has(key)) claims.set(key, []);
            claims.get(key).push(battle);
        }
    }
    const updates = new Map();
    const unresolved = new Set();
    let groups;
    for (const [key, candidates] of claims) {
        let keep = candidates[0];
        if (candidates.length > 1) {
            groups ??= parties(commander);
            const group = groups.find(group => group.key === key);
            if (!group) {
                unresolved.add(key);
                continue;
            }
            keep = nearestBattle(candidates, group.leader.actor);
        }
        for (const battle of candidates) {
            if (battle === keep && !battle.state.playerPlans[clanId].pendingReleases?.includes(key)) continue;
            if (!updates.has(battle)) updates.set(battle, structuredClone(battle.state));
            dropGroups(updates.get(battle).playerPlans[clanId], [key]);
        }
    }
    if (updates.size) saveOrders(battles[0].store, updates);
    return unresolved;
}

function partyBattle(battles, commander, group) {
    if (battles.length === 1) return battles[0];
    const clanId = clanIdOf(commander.actor);
    return battles.find(battle => {
        const plan = currentPlan(battle, clanId);
        return plan?.leaderId === idOf(commander) && plan.active.some(order => order.groups.includes(group.key));
    }) || nearestBattle(battles, group.leader.actor);
}

function updateClear(siege, clanId, context, order, previous) {
    const objective = resolve(siege, order.target, clanId);
    const targets = clearTargets(siege, objective?.route);
    const choices = new Map();
    for (const key of order.groups) for (const member of context.groups.get(key)?.members || []) {
        if (!isBot(member.actor) || !alive(member.actor)) continue;
        const at = Date.now();
        const failed = (member.siegeClearFailures || []).filter(point => at < point.until);
        const move = member.siegeClearMove;
        const path = member.lastPathfinding;
        if (move && path?.routeUsable === false && path.at >= move.at && path.requestedTo
            && distance(move.to, path.requestedTo) <= 16) {
            failed.push({ ...move.to, until: at + 30000 });
            delete member.siegeClearMove;
        }
        member.siegeClearFailures = failed;
        choices.set(member, clearOptions(member.actor, targets, failed));
    }
    const waiting = targets.length > 0 && choices.size > 0 && ![...choices.values()].some(options => options.length);
    const prior = previous?.clears.get(order.run);
    const waitingSince = waiting ? prior?.waitingSince ?? Date.now() : null;
    let notified = prior?.notified || false;
    // A silence or a short recovery of MP can temporarily rule out an
    // otherwise capable caster. Give that party time before calling the clan.
    const readyToCall = waiting && (Date.now() - waitingSince >= 6000
        || ![...choices.keys()].some(member => invoke('GameServer/Bot/AI/BotRoles').isRanged(member.actor)));
    if (readyToCall && !notified) {
        const speaker = choices.keys().next().value.actor;
        const text = botText('{0}: {1} defenders out of reach. We need ranged support!', objective.label, targets.length);
        const packet = invoke('GameServer/Network/Response').speak(speaker, { kind: 4, text });
        for (const member of invoke('GameServer/Clan/ClanService').onlineSessions({ id: clanId })) {
            if (isPlayer(member.actor) && member.actor.fetchIsOnline()) member.dataSendToMe(packet);
        }
        notified = true;
    }
    context.clears.set(order.run, { choices, waiting, waitingSince, notified });
}

// Plans saved before defense orders existed belong to the attacking side.
function currentPlan(siege, clanId) {
    const plan = siege.state.playerPlans?.[clanId];
    return plan && (plan.side || 'attacker') === siege.commandSide(clanId) ? plan : null;
}

function sync(siege, session, assembling = false) {
    const clanId = clanIdOf(session.actor);
    const plan = currentPlan(siege, clanId);
    const previous = siege.playerSieges.get(clanId);
    const battles = siege.runtime.commandBattles(clanId);
    if ((assembling ? battles.length > 0 : !battles.includes(siege)) || !authorized(session)) {
        if (previous) removeContext(siege, clanId, previous);
        return;
    }
    const groups = parties(session);
    const active = !assembling && plan?.leaderId === idOf(session) ? plan.active : [];
    const context = { commander: session, side: siege.commandSide(clanId), groups: new Map(), sessions: new Map(), clears: new Map(),
        fieldFormation: previous?.fieldFormation || {},
        attack: { clanId, leaderId: idOf(session), memberIds: [], parties: [], engineers: [] } };
    for (const group of groups) {
        if (!assembling && partyBattle(battles, session, group) !== siege) continue;
        const members = assembling ? group.members.filter(member => !member.supplyErrandPhase
            && member.companionShopping?.kind !== 'player_resource_purchase'
            && (member.siegeAssemblyPoint && previous?.sessions.has(member) || contains(position(member.actor), siege.definition.battlefield))) : group.members;
        if (!members.length) continue;
        const currentIds = members.map(idOf);
        const prior = previous?.groups.get(group.key);
        const ids = prior?.ids.length === currentIds.length && currentIds.every((id, index) => prior.ids[index] === id) ? prior.ids : currentIds;
        const order = active.find(entry => entry.groups.includes(group.key));
        context.groups.set(group.key, { ...group, members, ids, order });
        context.attack.parties.push(ids);
        context.attack.memberIds.push(...ids);
        for (const member of members) {
            if (member.playerSiegeCastle && member.playerSiegeCastle !== siege.definition.id) {
                const last = require('./Runtime').battlefield(member.playerSiegeCastle);
                if (last) release(last, member);
            }
            if (isBot(member.actor) && (assembling || !member.siegeEnteredField || member.siegeAssemblyPoint)) {
                const here = position(member.actor);
                if (contains(here, siege.definition.battlefield)) {
                    if (!member.siegeEnteredField) joinField(member);
                    if (assembling && !member.actor.isDead()) member.siegeAssemblyPoint = here;
                    else delete member.siegeAssemblyPoint;
                }
            }
            if (isBot(member.actor) && (previous?.sessions.get(member)?.run !== order?.run || previous && previous.side !== context.side)) {
                stopAssignment(member);
                const old = previous?.sessions.get(member);
                if (old?.golem && old.run !== order?.run) siege.dismissBotSiegeSummons({ clanId, memberIds: [idOf(member)] });
            }
            member.playerSiegeCastle = siege.definition.id;
            member.botSiegeCastleId = siege.definition.id;
            member.botSiegeParty = ids;
            context.sessions.set(member, { key: group.key, run: order?.run,
                motion: isBot(member.actor) && MovementReport.observe(member, previous?.sessions.get(member)?.motion),
                golem: Boolean(order?.kind === 'golem' && [order.engineer, order.backup].includes(idOf(member))) });
        }
    }
    for (const member of previous?.sessions.keys() || []) if (!context.sessions.has(member)) release(siege, member);
    for (const member of context.fieldFormation.posts?.keys() || []) {
        if (!context.sessions.has(member) || context.sessions.get(member).run) context.fieldFormation.posts.delete(member);
    }
    for (const order of active) if (order.kind === 'clear') updateClear(siege, clanId, context, order, previous);
    siege.playerSieges.set(clanId, context);
}

function completed(siege, clanId, order) {
    const objective = resolve(siege, order.target, clanId);
    if (!objective) return true;
    if (siege.commandSide(clanId) === 'defender') return false;
    if (order.target === 'camp' || order.target.startsWith('flag-') || order.target.startsWith('guards-')) return false;
    if (order.kind === 'hold') return false;
    if (order.kind !== 'clear') return objective.done;
    const route = objective.route;
    return !route || !clearTargets(siege, route).length;
}

function retireOrders(plan, ids, unresolved) {
    plan.active = plan.active.filter(order => {
        if (!ids.has(order.id)) return true;
        // A stopped or completed order must still rule out older orders at other
        // castles if the returning party leader turns out to be at this one.
        for (const key of order.groups) if (unresolved?.has(key)) (plan.pendingReleases ??= []).push(key);
        return false;
    });
}

function finishCompleted(siege, clanId, plan, unresolved) {
    const done = new Set(plan.active.filter(order => completed(siege, clanId, order)).map(order => order.id));
    if (done.size) siege.revise(next => retireOrders(next.playerPlans[clanId], done, unresolved));
}

function tick(siege) {
    const assembling = !siege.active();
    const untilStart = siege.state.startsAt - siege.clock();
    if (assembling && (untilStart <= 0 || untilStart > siege.config.botAssemblyLead)) {
        MovementReport.flush(siege.definition.id, true);
        if (siege.playerSieges.size) stop(siege);
        return;
    }
    const live = new Set();
    const clans = invoke('GameServer/Clan/ClanService');
    const candidates = new Set([siege.state.owner, ...Object.keys(siege.state.registrations).map(Number), ...(siege.state.battle?.formerOwners || [])]);
    for (const clanId of candidates) {
        if (!siege.commandSide(clanId)) continue;
        const leaderId = clans.findById(clanId)?.leaderId;
        const commander = leaderId && siege.world.registeredActorById(leaderId)?.session;
        if (!commander?.actor?.fetchIsOnline?.() || clanIdOf(commander.actor) !== clanId || !authorized(commander)) continue;
        if (assembling && !contains(position(commander.actor), siege.definition.battlefield)) continue;
        live.add(clanId);
        if (!assembling) {
            const unresolved = reconcileOrders(siege.runtime.commandBattles(clanId), commander);
            const plan = currentPlan(siege, clanId);
            if (plan?.leaderId === leaderId) finishCompleted(siege, clanId, plan, unresolved);
        }
        sync(siege, commander, assembling);
    }
    for (const [clanId, context] of siege.playerSieges) if (!live.has(clanId)) removeContext(siege, clanId, context);
    MovementReport.flush(siege.definition.id);
}

function stop(siege) {
    MovementReport.flush(siege.definition.id, true);
    for (const [clanId, context] of siege.playerSieges) removeContext(siege, clanId, context);
}

function dropGroups(plan, keys) {
    for (const order of plan.active) order.groups = order.groups.filter(key => !keys.includes(key));
    plan.active = plan.active.filter(order => order.groups.length);
    if (plan.pendingReleases) {
        plan.pendingReleases = plan.pendingReleases.filter(key => !keys.includes(key));
        if (!plan.pendingReleases.length) delete plan.pendingReleases;
    }
}

function execute(siege, session, action, args) {
    const clanId = clanIdOf(session.actor);
    const side = siege.commandSide(clanId);
    if (!authorized(session) || !side) return 'Only a participating clan leader can issue orders.';
    const battles = siege.runtime.commandBattles(clanId);
    if (!battles.includes(siege)) return 'Orders are available once the siege starts.';
    const unresolved = reconcileOrders(battles, session);
    const current = currentPlan(siege, clanId);
    const leaderId = idOf(session);
    const plan = current?.leaderId === leaderId ? structuredClone(current) : { leaderId, side, sequence: 0, active: [] };
    const groups = new Map(parties(session).map(group => [group.key, group]));
    let assigned;
    let notice;

    if (action === 'now') {
        const [kind, target, scope, engineer, backup] = args;
        const objective = target && resolve(siege, target, clanId);
        const group = groups.get(scope);
        if (!group?.members.some(member => isBot(member.actor)) || !objective || !['attack', 'hold', 'golem', 'clear'].includes(kind))
            return 'Select a party with bots, an order and an objective.';
        if (side === 'defender' && !['hold', 'attack'].includes(kind)) return 'Choose a defense or counterattack order.';
        if (kind === 'attack' && (target === 'camp' || objective.wall || objective.holdOnly)) return 'This objective needs a different order.';
        if (kind === 'clear' && !canClear(siege, objective.route)) return 'Select an approach with surviving defenders.';
        if (kind === 'golem' && (!target.startsWith('door-') || !objective.route
            || ![engineer, ...(backup ? [backup] : [])].every(id => group.members.some(member =>
                String(idOf(member)) === id && isBot(member.actor) && hasGolemSkill(member.actor))) || engineer === backup)) {
            return 'Choose an eligible engineer in this party and a supported gate or wall.';
        }
        if (objective.done && kind !== 'hold' && kind !== 'clear') return 'This objective is already destroyed.';
        if (kind === 'golem') {
            notice = golemSupplyNotice(group.members, engineer, backup);
            if (plan.active.some(order => order.groups.includes(scope) && order.kind === kind && order.target === target
                && order.engineer === Number(engineer) && order.backup === (Number(backup) || null))) {
                return notice || 'Golem deployment is already assigned.';
            }
        }
        const id = ++plan.sequence;
        const order = { id, run: id, kind, target, groups: [scope],
            ...(kind === 'golem' ? { engineer: Number(engineer), backup: Number(backup) || null } : {}) };
        assigned = scope;
        dropGroups(plan, order.groups);
        plan.active.push(order);
    } else {
        const [number, scope] = args;
        const active = plan.active.find(entry => String(entry.id) === number);
        if (action === 'reinforce') {
            if (!active || !groups.get(scope)?.members.some(member => isBot(member.actor))) return 'Select an active order and a party with bots.';
            if (active.groups.includes(scope)) return 'That party is already assigned.';
            assigned = scope;
            dropGroups(plan, [scope]);
            active.groups.push(scope);
        } else if (action === 'release') {
            if (!groups.has(number)) return 'Select a party.';
            dropGroups(plan, [number]);
        } else if (action === 'stop') {
            if (!active) return 'This order is no longer active.';
            retireOrders(plan, new Set([active.id]), unresolved);
        } else return 'Unknown siege order.';
    }
    const updates = new Map();
    for (const battle of battles) {
        const old = battle.state.playerPlans?.[clanId];
        if (battle !== siege && (!assigned || !old?.active.some(order => order.groups.includes(assigned)))) continue;
        const next = structuredClone(battle.state);
        if (battle === siege) (next.playerPlans ??= {})[clanId] = plan;
        else dropGroups(next.playerPlans[clanId], [assigned]);
        updates.set(battle, next);
    }
    saveOrders(siege.store, updates);
    console.info('Siege order :: castle=%d clan=%d %s %s', siege.definition.id, clanId, action, args.join(' '));
    for (const battle of battles) sync(battle, session);
    return notice || { now: 'Order issued.', reinforce: 'Reinforcements assigned.', release: 'Party back on field duty.', stop: 'Order stopped.' }[action];
}

function memberAction(member, order, target, at) {
    const actor = member.actor;
    const prior = member.lastDecision?.action;
    if (!order || !alive(actor)) return prior;
    const cast = actor.attack?.activeCast;
    if (order.kind === 'golem' && [order.engineer, order.backup].includes(idOf(member))) {
        if (SIEGE_SUMMONS.includes(cast?.skill?.fetchSelfId()) && Number.isFinite(cast.landsAt)) {
            return `siege_summon:${Math.max(0, Math.ceil(cast.landsAt - at))}`;
        }
        const summon = actor.summon;
        if (summon && !summon.isDead() && SIEGE_SUMMONS.includes(summon.fetchSummonSkillId())) {
            if (summon.state.fetchCasts() || summon.state.fetchHits()) return 'siege_golem_attacking';
            return summon.state.inMotion() ? 'siege_golem_moving' : 'siege_golem_ready';
        }
    }
    if (prior === 'siege_clearing_approach' || prior === 'siege_returning' || prior?.startsWith('siege_waiting_')) return prior;
    if (target && (actor.state.fetchHits() && member.siegeFocusId === target.fetchId() || cast?.target === target)) {
        return 'siege_attacking_target';
    }
    return actor.state.fetchTowards() ? 'siege_moving_to_target' : prior;
}

function snapshot(siege, session) {
    const clanId = clanIdOf(session.actor);
    if (siege.active() && authorized(session)) reconcileOrders(siege.runtime.commandBattles(clanId), session);
    const side = siege.commandSide(clanId);
    const saved = currentPlan(siege, clanId);
    const plan = saved?.leaderId === idOf(session) ? saved : null;
    const objectives = targets(siege, clanId);
    const at = Date.now();
    const groups = parties(session);
    const materialNotice = plan?.active.filter(order => order.kind === 'golem').map(order => {
        const members = groups.filter(group => order.groups.includes(group.key)).flatMap(group => group.members);
        return golemSupplyNotice(members, order.engineer, order.backup);
    }).find(Boolean);
    return { castle: siege.definition.name, active: siege.active(), registered: Boolean(side), defending: side === 'defender',
        plan, materialNotice, ready: groups.some(group => group.members.some(member => isBot(member.actor))), parties: groups.map(group => {
            const order = plan?.active.find(entry => entry.groups.includes(group.key));
            const target = order && objectives.find(objective => objective.key === order.target)?.target;
            return { key: group.key, leader: group.leader.actor.fetchName(), excluded: group.excluded,
                members: group.members.map(member => ({ id: idOf(member), name: member.actor.fetchName(),
                    loc: position(member.actor), alive: alive(member.actor), engineer: isBot(member.actor) && hasGolemSkill(member.actor),
                    action: alive(member.actor) && isBot(member.actor) && order?.kind === 'clear'
                        && siege.playerSieges.get(clanId)?.clears.get(order.run)?.waiting
                        ? 'siege_waiting_for_ranged' : memberAction(member, order, target, at) })) };
        }),
        targets: objectives.map(({ key, label, point, mapPoint, done, route, wall, holdOnly, passageId, passageOpen }) =>
            ({ key, label, point: mapPoint || point, done, wall, holdOnly, passageId, passageOpen,
                golem: Boolean(route) && key.startsWith('door-'), clear: canClear(siege, route) })) };
}

function canAttackStructure(context, actor, target) {
    const group = context.groups.get(context.sessions.get(actor.session)?.key);
    const order = group?.order;
    return Boolean(order && ['attack', 'golem'].includes(order.kind) && order.target === `${target.siegeType}-${target.siegeKey}`);
}

module.exports = { authorized, execute, snapshot, resolve, entrance, tick, stop, canAttackStructure };
