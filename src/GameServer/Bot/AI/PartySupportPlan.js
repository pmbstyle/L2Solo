'use strict';

// Session-local preferences. Actor identity prevents a recycled ID, leader
// change or reconnect from applying another group's orders.
const assignments = new WeakMap();
const leaders = new WeakSet();
const planner = () => invoke('GameServer/Bot/AI/BotSupportPlanner');
const capabilities = () => invoke('GameServer/Bot/AI/BotSkillCapabilities');
const roles = () => invoke('GameServer/Bot/AI/BotRoles');
const skillId = skill => Number(skill?.fetchSelfId?.());
const loadout = () => invoke('GameServer/Bot/AI/PartyBuffLoadout');

function rules(provider, target) {
    const state = assignments.get(provider);
    if (!state || !provider.session?.partyCompanion || provider.session.followPlayerSession?.actor !== state.owner) return;
    return state.targets.get(target);
}

function preference(provider, target, skill) {
    return rules(provider, target)?.get(skillId(skill));
}

function forget(session) {
    assignments.delete(session.actor);
    const leader = session.followPlayerSession;
    if (leader && leaders.has(leader.actor)) {
        for (const peer of invoke('GameServer/Bot/AI/PartyCompanionService').membersForLeader(leader)) {
            assignments.get(peer.actor)?.targets.delete(session.actor);
        }
    }
}

function canHeal(provider, members) {
    const role = roles().inferRole(provider);
    return role === 'healer' || (role === 'buffer' && !members.some(actor => roles().isHealer(actor)));
}

function available(provider) {
    const skills = planner().learnedBuffs(provider).map(skill => ({
        skill, kind: ['party', 'ally'].includes(skill.fetchTargetKind()) ? 'a' : 'b'
    }));
    const role = roles().inferRole(provider);
    if (['buffer', 'healer'].includes(role)) {
        for (const skill of capabilities().healSkills(provider)) skills.push({ skill, kind: 'h' });
    }
    if (role === 'healer') {
        for (const skill of capabilities().manaSkills(provider)) skills.push({ skill, kind: 'm' });
    }
    return skills;
}

function members(session) {
    return [session, ...invoke('GameServer/Bot/AI/PartyCompanionService').membersForLeader(session)]
        .map(s => s.actor).filter(Boolean);
}

function snapshot(session) {
    const actors = members(session);
    const providers = actors.slice(1);
    const rows = actors.map(actor => ({ id: actor.fetchId(), name: actor.fetchName(),
        level: actor.fetchLevel(), classId: actor.fetchClassId() }));
    const choices = planner().desiredLoadout(actors.map(actor => ({ actor, leader: actor === session.actor })), providers).chosen;
    const living = actors.filter(a => !a.isDead());
    const plan = [];
    for (const provider of providers) {
        const skills = available(provider);
        if (!skills.length) continue;
        const autoHeal = canHeal(provider, living);
        const fallbackGroup = roles().inferRole(provider) === 'buffer';
        const heals = actors.map(target => {
            const options = { target, fallbackGroup, manualOnly: !autoHeal };
            return new Set([options, { ...options, emergency: true }, { ...options, group: true }]
                .map(mode => capabilities().selectHealSkill(provider, mode)).filter(Boolean));
        });
        for (const { skill, kind } of skills) {
            const entry = { provider: actors.indexOf(provider), id: skillId(skill), level: skill.fetchLevel(),
                kind, assigned: 0, allowed: 0, manual: 0 };
            const casts = choices.filter(c => c.provider === provider && c.skill === skill);
            for (const [i, target] of actors.entries()) {
                if (kind === 'm' && target === provider) continue;
                if (!loadout().canTarget(target, skill.fetchSemantic()?.effect)) continue;
                if (skill.fetchTargetKind() === 'ally' && !capabilities().allied(provider, target)) continue;
                const setting = preference(provider, target, skill);
                const bit = 1 << i;
                entry.allowed |= bit;
                const automatic = kind === 'h' ? heals[i].has(skill)
                    : kind === 'm' ? roles().needsPartyManaRecovery(target)
                    : casts.some(c => c.recipients.includes(target));
                if (setting ?? automatic) entry.assigned |= bit;
                if (setting === true) entry.manual |= bit;
            }
            plan.push(entry);
        }
    }
    if (plan.length > 256) throw new Error('Support list exceeds the party window limit');
    return { actors, rows, plan, pages: 1, total: actors.length };
}

function setOrder(session, provider, target, id, enabled) {
    leaders.add(session.actor);
    let state = assignments.get(provider);
    if (state?.owner !== session.actor) {
        state = { owner: session.actor, targets: new WeakMap() };
        assignments.set(provider, state);
    }
    let orders = state.targets.get(target);
    if (!orders) state.targets.set(target, orders = new Map());
    orders.set(id, enabled);
}

// Persist only explicit orders. The live plan also contains automatic choices
// that depend on the present encounter, skill ranks and equipment.
function savedOrders(session, main) {
    const orders = [];
    const actors = [session.actor, ...main.map(member => member.actor)];
    for (const { actor: provider } of main) {
        for (const target of actors) {
            for (const [id, enabled] of rules(provider, target) || []) {
                orders.push({ providerId: provider.fetchId(), targetId: target.fetchId(), skillId: id, enabled });
            }
        }
    }
    return orders;
}

function reset(session, providers) {
    for (const provider of providers) assignments.delete(provider);
    leaders.delete(session.actor);
    planner().invalidatePartyActionCache();
}

function restoreOrders(session, main, orders) {
    const actors = new Map([session, ...main].map(({ actor }) => [Number(actor.fetchId()), actor]));
    const providers = main.map(member => member.actor);
    const learned = new Map();
    const pending = [];
    for (const order of orders) {
        const provider = actors.get(order.providerId);
        const target = actors.get(order.targetId);
        if (!provider || provider === session.actor || !target) continue;
        if (!learned.has(provider)) {
            learned.set(provider, new Map(available(provider).map(({ skill, kind }) => [skillId(skill), kind])));
        }
        const kind = learned.get(provider).get(order.skillId);
        if (!kind || (kind === 'm' && provider === target)) continue;
        pending.push({ provider, target, order });
    }
    reset(session, providers);
    for (const { provider, target, order } of pending) {
        setOrder(session, provider, target, order.skillId, order.enabled);
    }
    return pending.length;
}

function update(session, published, args) {
    if (!published) return 'Refresh support first.';
    const actors = members(session);
    if (actors.length !== published.actors.length || actors.some((a, i) => a !== published.actors[i])) {
        return 'Party changed. Check assignments.';
    }
    if (!args) {
        reset(session, actors.slice(1));
        return 'Automatic support restored.';
    }
    if (args.length !== 3 || !args.slice(0, 2).every(v => /^(0|[1-9]\d{0,2})$/.test(v))
        || !['0','1'].includes(args[2])) return 'Invalid assignment.';
    const entry = published.plan[Number(args[0])];
    const target = actors[Number(args[1])];
    if (!entry || !target || !(entry.allowed & (1 << Number(args[1])))) return 'Unavailable target.';
    const provider = actors[entry.provider];
    const current = available(provider).find(({skill, kind}) => kind === entry.kind && skillId(skill) === entry.id
        && skill.fetchLevel() === entry.level);
    if (!current) return 'Skills changed. Check assignments.';
    if (args[2] === '1') {
        const { skill } = current;
        if (!loadout().canTarget(target, skill.fetchSemantic()?.effect)
            || (skill.fetchTargetKind() === 'ally' && !capabilities().allied(provider, target))) return 'Unavailable target.';
        // Only one explicit provider per equivalent buff slot.
        if (entry.kind === 'b' || entry.kind === 'a') {
            const family = s => loadout().family(s.fetchSemantic().effect, s.fetchSemantic().stackFamily);
            for (const peer of actors.slice(1)) {
                const previous = rules(peer, target);
                if (!previous) continue;
                for (const buff of planner().learnedBuffs(peer)) {
                    if (previous.get(skillId(buff)) && family(buff) === family(skill)) previous.delete(skillId(buff));
                }
            }
        }
    }
    setOrder(session, provider, target, entry.id, args[2] === '1');
    planner().invalidatePartyActionCache();
    return '';
}

module.exports = { preference, snapshot, update, forget, canHeal, savedOrders, restoreOrders };
