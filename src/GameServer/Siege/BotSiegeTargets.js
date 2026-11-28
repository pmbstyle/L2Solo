'use strict';

const World = invoke('GameServer/World/World');
const Siege = require('./Runtime');
const { position, distance, contains, rivalHeadquarters, SIEGE_SUMMONS } = require('./Rules');
const Threats = invoke('GameServer/Bot/AI/BotPvpThreats');
const Risk = invoke('GameServer/Bot/AI/BotPvpRisk');
const Arena = invoke('GameServer/World/ArenaCombatRules');
const Geo = invoke('GameServer/Geodata/GeodataEngine');
const Roles = invoke('GameServer/Bot/AI/BotRoles');
const guardHitWindowMs = 10000;
const claimLifetimeMs = 4000;
const guardAttackers = 2;
const flagDefenseRange = 1050;
const supportRoles = new Set(['mage', 'buffer', 'healer']);
const wallPosts = new WeakMap();
const online = actor => actor?.fetchIsOnline();
const alive = actor => online(actor) && !actor.state.fetchDead();
const sees = (from, to) => Geo.hasLineOfSight(from.locX, from.locY, from.locZ, to.locX, to.locY, to.locZ);

function wallGuards(siege, route) {
    const posts = route?.counterfire;
    if (!posts?.length) return [];
    let slots = wallPosts.get(posts);
    if (!slots) {
        slots = new Map();
        for (const [key, , locX, locY, locZ] of siege.definition.guards) {
            const origin = { locX, locY, locZ };
            const visible = posts.filter(post => locZ - post.locZ >= 160
                && Math.hypot(locX - post.locX, locY - post.locY) <= 850 && sees(post, origin));
            if (visible.length) slots.set(key, visible);
        }
        wallPosts.set(posts, slots);
    }
    return [...slots].flatMap(([key, points]) => {
        const guard = siege.guards.get(key);
        return guard && !guard.isDead() ? [{ guard, points }] : [];
    });
}

function threatensAssault(guard, attack, protectedActors, at) {
    const victim = guard.state.fetchCombats() ? guard.fetchCombatTarget() : null;
    if (victim && (attack.memberIds.includes(victim.fetchId()) || protectedActors.includes(victim))) return true;
    const hit = guard.siegeLastHit;
    return Boolean(hit && at - hit.at <= guardHitWindowMs && attack.memberIds.includes(hit.memberId));
}

function claimGuard(session, guard, at) {
    if (guard?.siegeType === 'guard') session.siegeGuardClaim = { id: guard.fetchId(), until: at + claimLifetimeMs };
    else delete session.siegeGuardClaim;
}

function guardAssignments(attack, at, session) {
    const counts = new Map();
    for (const id of attack.memberIds) {
        const ally = World.registeredActorById(id)?.session;
        if (!ally?.actor || ally === session || !ally.botSiegeParty || ally.actor.isDead()) continue;
        const cast = ally.actor.attack?.activeCast;
        const claim = ally.siegeGuardClaim;
        const guardId = cast ? (cast.target?.siegeType === 'guard' ? cast.target.fetchId() : null)
            : claim?.until >= at ? claim.id : null;
        if (guardId) counts.set(guardId, (counts.get(guardId) || 0) + 1);
    }
    return counts;
}

function selectGuard(session, attack, candidates, at) {
    if (candidates.length < 2) return candidates[0];
    const counts = guardAssignments(attack, at, session);
    const focusId = session.siegeGuardClaim?.id || session.siegeFocusId;
    const rank = candidates.map(candidate => {
        const id = candidate.guard.fetchId();
        const attackers = counts.get(id) || 0;
        return { candidate, id, attackers, busy: attackers >= guardAttackers, focused: id === focusId };
    });
    rank.sort((a, b) => Number(a.busy) - Number(b.busy)
        || Number(b.candidate.threatening) - Number(a.candidate.threatening)
        || (a.busy && b.busy ? a.attackers - b.attackers : 0)
        || Number(b.focused) - Number(a.focused)
        || a.candidate.distance - b.candidate.distance || a.id - b.id);
    return rank[0].candidate;
}

function onRoute(from, waypoint, target, width = 220) {
    const dx = waypoint.locX - from.locX, dy = waypoint.locY - from.locY;
    const lengthSquared = dx * dx + dy * dy;
    if (!lengthSquared) return distance(from, target) <= width;
    const portion = Math.max(0, Math.min(1, ((target.locX - from.locX) * dx + (target.locY - from.locY) * dy) / lengthSquared));
    return distance(target, { locX: from.locX + portion * dx, locY: from.locY + portion * dy,
        locZ: from.locZ + portion * (waypoint.locZ - from.locZ) }) <= width;
}

function selectRival(siege, session, bot, at, { reactOnly = false, reach = 950, contact = 0, interruptGolem = true, post, toward } = {}) {
    const from = position(bot);
    if (!siege.participant(bot) || Threats.inPeace(bot)) return null;
    const nearby = World.actorSessionsNear(from, reach);
    const clanId = bot.fetchClanId();
    const allies = nearby.filter(other => other.actor?.fetchClanId() === clanId
        && other.botSiegeCastleId === siege.definition.id && alive(other.actor));
    const counts = new Map();
    for (const ally of allies) {
        const claim = ally.siegePvpFocus;
        if (ally !== session && claim?.until >= at) counts.set(claim.id, (counts.get(claim.id) || 0) + 1);
    }
    const defenders = [session, ...allies.filter(ally => ally !== session
        && (!reactOnly || ally.botSiegeParty === session.botSiegeParty))];
    const candidates = [];
    for (const other of nearby) {
        const actor = other.actor;
        if (!alive(actor) || actor.fetchClanId() === clanId) continue;
        const id = actor.fetchId();
        const attacked = defenders.some(ally => {
            const hit = ally.pvpAggressors?.get(id);
            return hit && at - hit.at <= Threats.MEMORY_MS;
        });
        const opponent = Siege.enemies(bot, actor);
        if (!opponent && !(attacked && (actor.fetchPvpFlag() > 0 || actor.fetchKarma() > 0
            || Threats.canDefendWhileChaotic(session, actor, at)))) continue;
        const to = position(actor);
        const range = distance(from, to);
        const summoning = interruptGolem && opponent && SIEGE_SUMMONS.includes(actor.attack?.activeCast?.skill?.fetchSelfId());
        const busy = (counts.get(id) || 0) >= 4;
        if (toward && (busy || range > contact && (distance(to, toward) >= distance(from, toward)
            || !onRoute(from, toward, to, 300)))) continue;
        if (reactOnly && !attacked && !summoning && !(opponent && contact > 0 && range <= contact)) continue;
        if (Risk.sameParty(session, other) || Threats.inPeace(actor) || !Arena.canInteract(bot, actor)
            || Threats.protectedTarget(session, actor, at)) continue;
        if (range > reach || post && distance(to, post) > flagDefenseRange
            || !contains(to, siege.definition.battlefield) || !sees(from, to)) continue;
        candidates.push({ actor, attacked, summoning, range, busy,
            priority: supportRoles.has(Roles.inferRole(actor)), hpAndCp: actor.fetchHp() + (actor.fetchCp() || 0),
            focused: session.siegePvpFocus?.id === id });
    }
    candidates.sort((a, b) => Number(b.summoning) - Number(a.summoning)
        || Number(a.busy) - Number(b.busy) || Number(b.priority) - Number(a.priority) || Number(b.attacked) - Number(a.attacked)
        || Number(b.focused) - Number(a.focused) || a.hpAndCp - b.hpAndCp || a.range - b.range || a.actor.fetchId() - b.actor.fetchId());
    return candidates[0]?.actor;
}

function movableParties(attack) {
    return attack.parties.filter(group => !group.includes(attack.leaderId) && !group.some(id => attack.engineers.includes(id)));
}

function raidingParty(attack) {
    if (attack.parties.length < 3) return null;
    const reserve = new Set(attack.reserve);
    return movableParties(attack)
        .sort((a, b) => Number(b.every(id => reserve.has(id))) - Number(a.every(id => reserve.has(id))) || b.length - a.length)[0];
}

function flagAssaultObjective(siege, attack) {
    const home = siege.state.battle?.flags[attack.clanId];
    const camp = home?.position || attack.camp;
    const [rival] = rivalHeadquarters(siege.state, attack.clanId).sort((a, b) =>
        (camp ? distance(camp, a.destination) - distance(camp, b.destination) : 0) || a.clanId - b.clanId);
    if (rival) return rival;
    for (const [id, flag] of Object.entries(siege.state.battle?.flags || {})) {
        const clanId = Number(id);
        if (clanId === attack.clanId || flag.hp !== 0) continue;
        if (World.actorSessionsNear(flag.position, 550).some(({ actor }) => alive(actor)
            && actor.fetchClanId() === clanId && siege.participant(actor) && !Threats.inPeace(actor)
            && distance(position(actor), flag.position) <= 550)) {
            return { clanId, destination: flag.position, sweep: true };
        }
    }
    return null;
}

function flagRaidOrder(siege, attack, party, at) {
    const rival = flagAssaultObjective(siege, attack);
    if (rival?.sweep) return rival;
    if (rival) {
        for (const target of siege.objects) {
            if (target.siegeType === 'flag' && target.siegeKey === rival.clanId) return { ...rival, target };
        }
        return rival;
    }
    const home = siege.state.battle?.flags[attack.clanId];
    if (!home) return null;
    const own = [...siege.objects].find(flag => flag.siegeType === 'flag' && flag.siegeKey === attack.clanId);
    const raiders = party && !siege.outerBreached() && party === raidingParty(attack);
    const reinforced = party && siege.flagReinforcements.get(attack.clanId)?.partyId === party[0];
    const underFire = own?.siegeLastHitAt != null && at - own.siegeLastHitAt <= 20000;
    if (home.hp > 0 && (reinforced || raiders && underFire)) return { destination: home.position };

    return null;
}

function updateFlagReinforcements(siege, attack, at) {
    const orders = siege.flagReinforcements;
    const home = siege.state.battle.flags[attack.clanId];
    if (!home?.hp || attack.parties.length < 3) {
        orders.delete(attack.clanId);
        return;
    }
    const nearby = World.actorSessionsNear(home.position, flagDefenseRange)
        .filter(({ actor }) => online(actor) && distance(position(actor), home.position) <= flagDefenseRange);
    const defenders = nearby.filter(({ actor }) => actor.fetchClanId() === attack.clanId && attack.memberIds.includes(actor.fetchId()));
    const enemies = nearby.filter(({ actor }) => alive(actor) && actor.fetchClanId() !== attack.clanId
        && (siege.participant(actor) || defenders.some(session => {
            const hit = session.pvpAggressors?.get(actor.fetchId());
            return hit && at - hit.at <= Threats.MEMORY_MS;
        })));
    const losses = defenders.filter(({ actor }) => actor.state.fetchDead()).length;
    const ready = defenders.filter(({ actor }) => alive(actor) && actor.fetchHp() >= actor.fetchMaxHp() * 0.35).length;
    const flag = [...siege.objects].find(npc => npc.siegeType === 'flag' && npc.siegeKey === attack.clanId);
    const underFire = flag?.siegeLastHitAt != null && at - flag.siegeLastHitAt <= 12000;
    const order = orders.get(attack.clanId);
    if (enemies.length < 2 || enemies.length < ready || !(underFire || losses >= 2)) {
        if (order && at >= order.until) orders.delete(attack.clanId);
        return;
    }
    const raiders = raidingParty(attack);
    const candidates = movableParties(attack).filter(party => party !== raiders).map(party => {
        const living = party.map(id => World.registeredActorById(id)?.actor).filter(alive);
        const travel = Math.min(...living.map(actor => distance(position(actor), home.position)));
        return { partyId: party[0], living: living.length, travel };
    }).filter(candidate => candidate.living > 0);
    const assigned = candidates.find(candidate => candidate.partyId === order?.partyId);
    const available = candidates.filter(candidate => candidate.travel > 500).sort((a, b) => b.living - a.living || a.travel - b.travel);
    const partyId = assigned?.partyId ?? available[0]?.partyId;
    if (partyId) orders.set(attack.clanId, { partyId, until: at + 30000 });
    else orders.delete(attack.clanId);
}

module.exports = { threatensAssault, claimGuard, guardAssignments, selectGuard, onRoute, selectRival, wallGuards,
    flagAssaultObjective, flagRaidOrder, updateFlagReinforcements };
