'use strict';

const { contains, distance, position, SIEGE_SUMMONS } = require('./Rules');
const Barriers = require('./Barriers');
const { onFieldSide } = require('./BotSiegeProfiles');
const { openedApproach } = require('./BotAttackPlan');
const Roles = invoke('GameServer/Bot/AI/BotRoles');
const wallPositions = new WeakMap();
const fallbackPosts = new WeakMap();
const garrisonRoutes = new WeakMap();
const sortieRoutes = new WeakMap();
const sortieEntries = new WeakMap();
const sortieOrders = new WeakMap();
const fieldOrders = new WeakMap();
const watches = new WeakMap();
const flankReports = new WeakMap();
const sightRadius = 1500;
const warningThreshold = 3;
const contactMemoryMs = 10000;

// Leave a lookout on every approach the perimeter parties can cover, including
// the main gate, so shifting the mobile force does not blind the next report.
function lookoutGate(siege, profile, order, member) {
    if (profile.approaches.length < 2 || !Roles.isRanged(member)) return;
    const at = siege.clock();
    let watch = watches.get(siege);
    if (watch?.owner !== order.clanId || watch.ends !== order.until || at >= watch.refresh) {
        const life = invoke('GameServer/Bot/Population/BotLifeState');
        const perimeter = order.parties.filter((_, i) => order.parties.length < 3 || i !== order.parties.length - 2).flat();
        const ranged = perimeter.filter(id => Roles.isRanged(life.cachedState(id) || siege.world.registeredActorById(id)?.actor));
        watch = { owner: order.clanId, ends: order.until, refresh: at + 10000,
            ids: ranged.slice(0, profile.approaches.length) };
        watches.set(siege, watch);
    }
    const index = watch.ids.indexOf(member.characterId || member.fetchId());
    if (index >= 0) return profile.approaches[index];
}

function flankPressure(siege, route, mainGate, at) {
    const geo = invoke('GameServer/Geodata/GeodataEngine');
    const witnesses = [];
    const targets = [];
    for (const { actor } of siege.world.actorSessionsNear(route.outside, sightRadius * 2)) {
        if (!actor?.fetchIsOnline() || actor.isDead()) continue;
        const role = siege.participant(actor);
        if (role === 'defender') witnesses.push(position(actor));
        if (role === 'attacker') {
            const summoning = SIEGE_SUMMONS.includes(actor.attack?.activeCast?.skill?.fetchSelfId());
            targets.push({ point: position(actor), weight: summoning ? warningThreshold : 1 });
        }
    }
    for (const guard of siege.guards.values()) {
        if (!guard.isDead()) witnesses.push(position(guard));
    }
    for (const engine of siege.summons) {
        const owner = engine.ownerSession?.actor;
        if (owner && !engine.isDead() && siege.participant(owner) === 'attacker') {
            targets.push({ point: position(engine), weight: warningThreshold });
        }
    }
    const wall = siege.doors.get(route.door);
    const underFire = siege.definition.doors.some(door => (door.id === route.door || mainGate && door.group === 'outer')
        && at - (siege.doors.get(door.id)?.siegeLastHitAt ?? -Infinity) < contactMemoryMs);
    let score = underFire ? warningThreshold : 0;
    for (const { point, weight } of targets) {
        if (distance(point, route.outside) > sightRadius || !onFieldSide(route, point, wall?.siegeDoor?.position)) continue;
        if (witnesses.some(w => distance(point, w) <= sightRadius && geo.hasLineOfSight(
            w.locX, w.locY, w.locZ, point.locX, point.locY, point.locZ))) score += weight;
    }
    return score;
}

function threatenedGate(siege, profile, order) {
    const routes = profile.approaches;
    if (routes.length < 2 || !siege.active()) return;
    const at = siege.clock();
    let report = flankReports.get(siege);
    if (report?.owner !== order.clanId || report.ends !== order.until) {
        report = { owner: order.clanId, ends: order.until, next: at, lastSeen: -Infinity };
        flankReports.set(siege, report);
    }
    if (at < report.next) return report.gate;
    report.next = at + 2000;
    const scores = routes.map((route, index) => flankPressure(siege, route, index === 0, at));
    const high = Math.max(...scores);
    const current = scores[routes.indexOf(report.gate)] || 0;
    if (current >= warningThreshold) report.lastSeen = at;
    else if (at - report.lastSeen >= contactMemoryMs) report.gate = undefined;
    const lead = routes[scores.indexOf(high)];
    if (high < warningThreshold || lead === report.gate || (current >= warningThreshold && high < current + 2)) {
        report.candidate = undefined;
    } else if (report.candidate === lead) {
        report.gate = lead;
        report.lastSeen = at;
        report.candidate = undefined;
    } else report.candidate = lead;
    return report.gate;
}

function firingSlots(castle, gate) {
    const geo = invoke('GameServer/Geodata/GeodataEngine');
    const approach = gate.firingPoints?.[0] || gate.outside;
    const field = [gate.strike, gate.outside, gate.bridgeEntry, ...(gate.defenses || []).map(zone => zone.rally),
        ...(gate.firingPoints || gate.counterfire || [])].filter(Boolean);
    const ranked = [];
    for (const [, , x, y, z] of castle.guards) {
        if (z <= gate.outside.locZ + 96 || Math.hypot(x - gate.outside.locX, y - gate.outside.locY) > 850) continue;
        for (const dx of [-32, 0, 32]) for (const dy of [-32, 0, 32]) {
            const floor = geo.straightMoveEnd(x, y, z, x + dx, y + dy, z);
            if (!floor.reached || Math.abs(floor.locZ - z) > 32 || !geo.getCellData(floor.locX, floor.locY, floor.locZ).nswe) continue;
            const { locX, locY, locZ } = floor;
            const coverage = field.filter(target => Math.hypot(locX - target.locX, locY - target.locY) <= 900
                && geo.hasLineOfSight(locX, locY, locZ, target.locX, target.locY, target.locZ)).length;
            if (coverage) ranked.push({ point: { locX, locY, locZ }, coverage });
        }
    }
    ranked.sort((a, b) => b.coverage - a.coverage || distance(a.point, approach) - distance(b.point, approach));
    const positions = [];
    for (const { point, coverage } of ranked) {
        if (coverage < ranked[0].coverage - 1) break;
        if (positions.every(other => distance(point, other) >= 32)) positions.push(point);
    }
    return positions;
}

function battlement(castle, gate, member, order) {
    const mask = Barriers.closedMask(castle.id);
    let cached = wallPositions.get(gate);
    if (!cached || cached.until !== order.until || cached.clanId !== order.clanId) {
        cached = { clanId: order.clanId, until: order.until, assigned: new Map() };
        wallPositions.set(gate, cached);
    }
    if (cached.mask !== mask) {
        cached.positions = firingSlots(castle, gate);
        cached.mask = mask;
    }
    if (!cached.positions.length) return;
    const id = member.characterId || member.fetchId();
    if (!cached.assigned.has(id)) cached.assigned.set(id, cached.assigned.size);
    return cached.positions[cached.assigned.get(id) % cached.positions.length];
}

function hasRoute(from, to, budget) {
    const geo = invoke('GameServer/Geodata/GeodataEngine');
    const coords = [from.locX, from.locY, from.locZ, to.locX, to.locY, to.locZ];
    if (geo.canWalkStraight(...coords)) return true;
    const path = geo.findPath(...coords, budget);
    return path?.length > 0 && distance(path.at(-1), to) < 48;
}

// The rear drop is a one-way exit. A recalled squad must approach the
// castle entrance instead of trying to climb back up that drop.
function exitToFlag(siege, profile, gate, flag, budget, field = siege.state.battle.flags[flag.siegeKey]?.position) {
    const mask = Barriers.closedMask(siege.definition.id);
    let cache = sortieRoutes.get(siege);
    if (cache?.mask !== mask) {
        cache = { mask, flags: new WeakMap() };
        sortieRoutes.set(siege, cache);
    }
    if (cache.flags.has(flag)) return cache.flags.get(flag);
    const rear = !openedApproach(siege) && profile.rearExit;
    const points = rear ? [...rear] : [gate.inside, gate.outside, gate.bridgeEntry].filter(Boolean);
    if (field && points.at(-1) !== field) points.push(field);
    const route = field && points.every((point, i) => !i || hasRoute(points[i - 1], point, budget)
        && (rear || hasRoute(point, points[i - 1], budget))) ? points : null;
    cache.flags.set(flag, route);
    return route;
}

function marchFrom(siege, actor, exit, inner, budget) {
    const from = position(actor);
    const last = sortieEntries.get(actor);
    if (last?.exit === exit && distance(from, last.from) < 12) return last.route && { ...last.route };
    let index = 0;
    if (!contains(from, siege.definition.castleGrounds)) {
        for (let i = 1; i < exit.length; i++) {
            if (distance(from, exit[i]) < distance(from, exit[index])) index = i;
        }
    }
    // A returning casualty behind an intact inner gate cannot join. When it
    // opens, the stair landing breaks up the long search from the rear hall.
    const entry = exit[index];
    let route;
    if (hasRoute(from, entry, budget) && hasRoute(entry, from, budget)) {
        route = { points: exit, index };
    } else if (!index && inner && hasRoute(from, inner.outside, budget) && hasRoute(inner.outside, from, budget)
        && hasRoute(inner.outside, entry, budget) && hasRoute(entry, inner.outside, budget)) {
        route = { points: [inner.outside, ...exit], index: 0 };
    }
    sortieEntries.set(actor, { from, exit, route });
    return route && { ...route };
}

function fieldMarch(siege, profile, actor, exit, home, field, budget) {
    const walk = exit && marchFrom(siege, actor, exit, innerGate(profile), budget);
    if (walk) return walk;
    if (exit && contains(position(actor), siege.definition.castleGrounds)) {
        const entry = garrisonRoute(siege, actor, { kind: 'advance', point: exit[0] });
        if (entry?.kind === 'teleporter') return { points: exit, index: 0, viaTeleporter: true };
    }
    const post = garrisonRoute(siege, actor, { kind: 'advance', point: field });
    if (!post) return null;
    return { points: [home, field], index: 1, viaTeleporter: post.kind === 'teleporter' };
}

function selectSortie(siege, profile, order, members, previous) {
    const gate = openedApproach(siege) || profile.approaches[0];
    const home = gate.inside;
    const ready = members.filter(s => !s.actor.isDead() && s.actor.fetchHp() >= s.actor.fetchMaxHp() * 0.5
        && !contains(position(s.actor), siege.definition.residence.mass.bounds));
    if (!home || ready.length < 3) return;
    const rear = order.parties.length - 1;
    const holding = order.parties[rear].some(id => {
        const actor = siege.world.registeredActorById(id)?.actor;
        if (!actor || actor.isDead()) return false;
        const assigned = defensePost(siege, profile, order, rear, actor);
        const post = reachablePost(siege, profile, actor, assigned);
        return distance(position(actor), post.point) < 750;
    });
    if (!holding) return;
    const hostile = actor => actor && !actor.isDead() && siege.participant(actor) === 'attacker';
    const nearby = (point, radius) => siege.world.actorSessionsNear(point, radius)
        .filter(s => hostile(s.actor) && distance(position(s.actor), point) <= radius);
    if (nearby(home, 1000).length || [...siege.artifacts].some(altar => nearby(position(altar), 1000).length)
        || profile.steps.some(step => step.gate && nearby(step.gate.outside, 1000).length)
        || profile.steps.some(step => step.tower && siege.state.battle.towers[step.tower.id] !== 0 && nearby(step.tower.point, 850).length)) return;
    for (const flag of siege.objects) {
        if (flag.siegeType !== 'flag' || flag.isDead() || !siege.isAttacker(flag.siegeKey)) continue;
        const budget = 100000;
        const guards = nearby(position(flag), 800).length;
        if (guards > 2) continue;
        if (previous?.target === flag) {
            if (ready.filter(s => previous.routes.has(s.actor.fetchId())).length >= 3) return previous;
            continue;
        }
        const exit = exitToFlag(siege, profile, gate, flag, budget);
        const field = siege.state.battle.flags[flag.siegeKey]?.position;
        if (!field) continue;
        const routes = new Map();
        for (const { actor } of ready) {
            const route = fieldMarch(siege, profile, actor, exit, home, field, budget);
            if (route) routes.set(actor.fetchId(), { ...route, castleId: siege.definition.id,
                rearExit: exit && exit[0] === profile.rearExit?.[0],
                until: order.until, teleport: actor.teleportSequence });
        }
        if (routes.size >= 3) return { target: flag, destination: field, clanId: flag.siegeKey, routes };
    }
}

function sortie(siege, profile, order, group, members, at) {
    if (!siege.active() || group !== 1 || order.parties.length < 4) return;
    if (!siege.outerBreached() && threatenedGate(siege, profile, order)) return;
    const cached = sortieOrders.get(siege);
    const mask = Barriers.closedMask(siege.definition.id);
    const last = cached?.owner === order.clanId && cached.ends === order.until
        && (cached.mask === mask || cached.raid?.target.isDead()) ? cached : null;
    const previous = last?.raid;
    if (previous) for (const { actor } of members) {
        const id = actor.fetchId();
        if (actor.isDead() || previous.routes.get(id)?.teleport !== actor.teleportSequence) previous.routes.delete(id);
    }
    if (previous?.target.isDead() && siege.state.battle.flags[previous.clanId]?.hp === 0) {
        previous.sweepUntil ??= at + 90000;
        if (at < previous.sweepUntil && previous.routes.size) {
            if (!previous.sweep || at >= last.until || previous.focus?.isDead()) {
                previous.sweep = true;
                const squad = members.filter(s => previous.routes.has(s.actor.fetchId()) && !s.actor.isDead());
                previous.focus = require('./BotSiegeTargets').sortieFocus(siege, squad, at, previous.focus);
                last.until = at + 1500;
            }
            return previous;
        }
    } else if (last && at < last.until && !previous?.target.isDead()) return previous;
    const raid = selectSortie(siege, profile, order, members, previous);
    sortieOrders.set(siege, { owner: order.clanId, ends: order.until, mask, until: at + 1500, raid });
    return raid;
}

function innerGate(profile) {
    return profile.inner || profile.steps.find(step => step.gate?.inside)?.gate;
}

function fallenHeadquarters(siege) {
    if (!siege.active()) return;
    const battle = siege.state.battle;
    const flags = Object.entries(battle.flags);
    if (flags.some(([id, flag]) => flag.hp > 0 && siege.isAttacker(Number(id)))) return;
    // Older saves have the native zero-HP flag record but no last-fall marker.
    const fallen = battle.lastFallenFlag ?? (!battle.takeover && flags.find(([, flag]) => flag.hp === 0)?.[0]);
    if (battle.flags[fallen]?.hp === 0 && siege.isAttacker(Number(fallen))) return Number(fallen);
}

function fieldPursuit(siege, profile, order, actor, at, party) {
    const fallen = fallenHeadquarters(siege);
    const key = party || siege;
    if (!fallen) {
        fieldOrders.delete(key);
        return;
    }
    const flag = siege.state.battle.flags[fallen];
    const mask = Barriers.closedMask(siege.definition.id);
    let raid = fieldOrders.get(key);
    if (!raid || raid.fallen !== fallen || raid.until !== order.until || raid.owner !== order.clanId || raid.mask !== mask) {
        raid = { fallen, until: order.until, owner: order.clanId, mask, next: at, routes: new Map(), destination: flag.position };
        fieldOrders.set(key, raid);
        if (!party) sortieOrders.delete(siege);
    }
    if (at >= raid.next || raid.focus?.isDead()) {
        raid.next = at + 1500;
        const defenders = (party || order.parties.flat()).map(id => siege.world.registeredActorById(id)?.session)
            .filter(s => s?.actor && !s.actor.isDead());
        raid.focus = require('./BotSiegeTargets').sortieFocus(siege, defenders, at, raid.focus);
        const field = siege.definition.battlefield;
        const [x1, y1, , x2, y2] = field.bounds || field;
        const center = { locX: (x1 + x2) / 2, locY: (y1 + y2) / 2, locZ: flag.position.locZ };
        raid.contact = raid.focus || siege.world.actorSessionsNear(center, Math.hypot(x2 - x1, y2 - y1) / 2)
            .map(s => s.actor).filter(a => !a.isDead() && siege.participant(a) === 'attacker' && contains(position(a), field))
            .sort((a, b) => distance(position(a), flag.position) - distance(position(b), flag.position))[0];
    }
    if (!raid.contact) {
        raid.routes.clear();
        return;
    }
    const id = actor.fetchId();
    const direct = contains(position(raid.contact), siege.definition.castleGrounds)
        || !contains(position(actor), siege.definition.castleGrounds);
    let route = raid.routes.get(id);
    if (!route || route.teleport !== actor.teleportSequence || route.direct !== direct) {
        const budget = profile.pathMaxNodes || 18000;
        const gate = openedApproach(siege) || profile.approaches[0];
        const exit = direct ? null : exitToFlag(siege, profile, gate, raid, budget, gate.bridgeEntry || gate.outside);
        const march = direct ? { points: [], index: 0 }
            : fieldMarch(siege, profile, actor, exit, gate.inside, flag.position, budget);
        if (!march) {
            raid.routes.delete(id);
            return;
        }
        route = { ...march, direct, castleId: siege.definition.id, until: order.until, teleport: actor.teleportSequence };
        raid.routes.set(id, route);
    }
    return raid;
}

function defensePost(siege, profile, order, group, member) {
    const battle = siege.state.battle;
    const halls = profile.steps.filter(step => step.phase === 'seal_hall');
    const unsealed = halls.filter(step => !battle?.seals?.[step.artifact]);
    const choices = unsealed.length ? unsealed : halls;
    const hall = choices[group % choices.length];
    const open = openedApproach(siege);
    if (open) {
        const exposed = choices.filter(step => siege.innerBreachedFor(step.artifact));
        if (exposed.length) return { kind: 'artifact', point: exposed[group % exposed.length].zone.point };
    }
    // Goddard has a separate inner approach to each hall.
    const doors = siege.definition.artifacts.find(a => a.npcId === hall.artifact)?.requiredDoors;
    const inner = innerGate(profile) || profile.steps.find(step => doors?.includes(step.gate?.door))?.gate;
    if (inner && order.parties.length === 1) return { kind: 'inner_gate', point: inner.inside || inner.outside };
    if (order.parties.length >= 3 && group === order.parties.length - 2) {
        const tower = profile.steps.find(step => step.tower && battle?.towers?.[step.tower.id] !== 0)?.tower;
        if (tower) return { kind: 'crystal', point: tower.point };
    }
    // The second line is retreating from the outer wall. Its side of the
    // still-closed inner gate is the courtyard, including the stair landing.
    if (open && group > 0 && inner) return { kind: 'inner_gate', point: inner.outside };
    const gate = open || lookoutGate(siege, profile, order, member) || threatenedGate(siege, profile, order) || profile.approaches[0];
    if (!open && Roles.isRanged(member)) {
        const point = battlement(siege.definition, gate, member, order);
        if (point) return { kind: 'wall', point };
    }
    return { kind: open ? 'breach' : 'gate', point: gate.inside || profile.steps[0].zone.point };
}

function orderedPost(siege, objective, member) {
    if (objective.gate) {
        if (!objective.breach && objective.outer && Roles.isRanged(member)) {
            const point = battlement(siege.definition, objective.gate, member,
                { clanId: member.fetchClanId(), until: siege.state.endsAt });
            if (point) return { kind: 'wall', point };
        }
        return { kind: objective.breach ? 'breach' : objective.outer ? 'gate' : 'inner_gate', point: objective.point };
    }
    return { kind: objective.towerPost ? 'crystal' : objective.key.split('-')[0], point: objective.point };
}

// Respawn and the loss of a crystal can put the assigned post on the far
// side of a closed inner gate. Check the actual floors before diverting.
function reachablePost(siege, profile, actor, post) {
    const gate = innerGate(profile);
    const door = gate && siege.doors.get(gate.door);
    if (!door || door.siegeOpen || door.isDead() || !siege.active()) return post;
    const here = position(actor);
    const side = point => distance(point, gate.inside) < distance(point, gate.outside) ? gate.inside : gate.outside;
    const near = side(here);
    if (near === side(post.point)) return post;

    const mask = Barriers.closedMask(siege.definition.id);
    let cached = fallbackPosts.get(actor);
    // A teleport may put the same actor on another floor on the same side.
    if (cached?.gate !== gate || cached.mask !== mask || cached.goal !== post.point || cached.near !== near
        || distance(here, cached.from) > 512) {
        const budget = profile.pathMaxNodes || 18000;
        const divert = !hasRoute(here, post.point, budget) && hasRoute(here, near, budget);
        cached = { gate, mask, goal: post.point, near, from: here, divert };
        fallbackPosts.set(actor, cached);
    }
    return cached.divert ? { kind: 'inner_gate', point: near } : post;
}

// Walk normally whenever possible. Otherwise use a reachable castle NPC whose
// advertised landing has a walking route to the post with the same gates closed.
function garrisonRoute(siege, actor, post) {
    if (!siege.active() || siege.participant(actor) !== 'defender') return post;
    const here = position(actor);
    const goal = post.point;
    const geo = invoke('GameServer/Geodata/GeodataEngine');
    if (geo.canWalkStraight(here.locX, here.locY, here.locZ, goal.locX, goal.locY, goal.locZ)) return post;
    const mask = Barriers.closedMask(siege.definition.id);
    let last = garrisonRoutes.get(actor);
    if (last?.siege !== siege || last.mask !== mask || distance(last.goal, goal) > 24
        || last.teleport !== actor.teleportSequence || last.takeover !== siege.state.battle.takeover
        || last.station?.npc.siegeRemoved || (!last.walk && !last.station && distance(last.from, here) > 128)) {
        const budget = 100000;
        last = { siege, mask, goal, from: here, takeover: siege.state.battle.takeover,
            teleport: actor.teleportSequence, walk: hasRoute(here, goal, budget) };
        if (!last.walk) {
            const choices = [];
            for (const npc of siege.objects) {
                if (npc.siegeKey !== 'teleporter' || npc.siegeRemoved || npc.isDead()) continue;
                const point = position(npc);
                for (const [routeId, , locX, locY, locZ, fare] of npc.castleRoutes || []) {
                    if (fare) continue;
                    const exit = { locX, locY, locZ };
                    choices.push({ kind: 'teleporter', npc, point, exit, routeId,
                        cost: distance(here, point) + distance(exit, goal) });
                }
            }
            choices.sort((a, b) => a.cost - b.cost);
            const access = new Map();
            last.station = choices.find(({ npc, point, exit }) => {
                if (!access.has(npc)) access.set(npc, hasRoute(here, point, budget));
                return access.get(npc) && hasRoute(exit, goal, budget);
            });
        }
        garrisonRoutes.set(actor, last);
    }
    return last.station || (last.walk ? post : null);
}

function garrisonPost(siege, profile, actor, post) {
    const routed = garrisonRoute(siege, actor, post);
    if (routed) return routed;
    if (siege.active() && siege.participant(actor) === 'defender'
        && !contains(position(actor), siege.definition.castleGrounds)) {
        const gate = openedApproach(siege) || profile.approaches[0];
        if (gate?.outside) return { kind: 'gate', point: gate.outside };
    }
    return reachablePost(siege, profile, actor, post);
}

module.exports = { defensePost, orderedPost, reachablePost, garrisonPost, garrisonRoute, sortie, fallenHeadquarters, fieldPursuit };
