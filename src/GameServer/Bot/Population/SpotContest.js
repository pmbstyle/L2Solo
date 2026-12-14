'use strict';
const Visible = require('../../Social/VisibleStrength');
const PeopleKnowledge = require('../../Social/PeopleKnowledge');
const Config = require('./PopulationConfig');
const PvpAggression = require('../../Social/PvpAggression');
const TendencyRoll = require('../AI/TendencyRoll');
const Situations = require('../Situations');
const Trace = require('../DecisionTrace');

const loadNative = require('../../../NativeAddon').createRequiredLoader([
    'botSpotContestSpawnShare',
    'botSpotContestTargetPressure',
    'botSpotContestGrievance',
    'botSpotContestRun'
]);
const addon = loadNative();
const defaultRoll = TendencyRoll.roll;

const MAX_PEERS = 4;
const MAX_DISPLACED = 8;
const EVENT_TTL_MS = 10000;
const CROWDED = 2;
const GEAR_SLOTS = new Set([7, 14, 10, 15]);
const WEAPON_SLOTS = new Set([7, 14]);

function spawnShare(spot, npcId) {
    const rows = spot?.npcEntries || [];
    const selfIds = new Float64Array(rows.length);
    const counts = new Float64Array(rows.length);
    for (let i = 0; i < rows.length; i++) {
        selfIds[i] = Number(rows[i].selfId);
        counts[i] = Number(rows[i].count);
    }
    return addon.botSpotContestSpawnShare(selfIds, counts, Number(npcId));
}

function targetPressure(spot, npcId, demand, untargeted, capacityForSpot) {
    const { count, total } = spawnShare(spot, npcId);
    const cap = count && total ? Number(capacityForSpot(spot)) : 0;
    return addon.botSpotContestTargetPressure(count, total, cap, Number(demand), Number(untargeted));
}

function packMember(s) {
    const inv = [];
    const entries = s?.inventory && typeof s.inventory === 'object' ? Object.values(s.inventory) : [];
    for (const item of entries) {
        const slots = (Array.isArray(item?.equippedSlots) ? item.equippedSlots : item?.equipped ? [item.slot] : []).map(Number);
        if (!slots.some(sl => GEAR_SLOTS.has(sl))) continue;
        const worn = (item.instances || []).find(i => i.equipped && WEAPON_SLOTS.has(Number(i.slot)));
        inv.push({
            slots, rank: String(item.rank || ''), enchant: Number(item.enchant || 0),
            hasWornWeaponEnchant: Boolean(worn), wornWeaponEnchant: Number(worn?.enchant || 0)
        });
    }
    const summon = s?.stats?.coldCombat?.summon;
    return {
        characterId: Number(s?.characterId || 0), activity: String(s?.activity || ''), hasSpotId: Boolean(s?.spotId),
        hp: Number(s?.vitals?.hp), maxHp: Number(s?.vitals?.maxHp), coldPvpUntil: Number(s?.stats?.coldPvp?.until || 0),
        summonActive: Boolean(summon?.active), summonExpiresAt: Number(summon?.expiresAt || 0), inventory: inv
    };
}

function packUnit(u) {
    return {
        key: String(u.key), id: Number(u.id), name: String(u.name ?? ''),
        partyId: u.partyId ? String(u.partyId) : undefined,
        partyRevision: u.partyRevision !== undefined && u.partyRevision !== null ? Number(u.partyRevision) : undefined,
        size: Number(u.size), level: Number(u.level), hunters: Number(u.hunters),
        holds: u.holds ? String(u.holds) : undefined,
        npcId: Number(u.npcId), hot: Boolean(u.hot),
        revision: Number(u.state?.simulation?.revision || 0),
        karma: Number(u.state?.stats?.karma || 0),
        flagUntil: Number(u.state?.stats?.coldPvp?.flagUntil || 0),
        members: u.hot ? [] : (u.members || []).map(packMember)
    };
}

function packRel(r) {
    const f = r.effective || r.personal;
    return [
        Number(r.revision || 0), Number(r.sourceClanId || 0), Number(r.targetClanId || 0),
        String(r.disposition ?? ''), Boolean(r.personal), Boolean(f),
        Number(f?.affinity), Number(f?.trust), Number(f?.hostility), Number(f?.fear),
        String(r.clanSocial?.selfDiscipline?.stage || ''), r.war?.mutual === true
    ];
}

function contest({ spot, npcId, arriving, standing = [], untargeted = 0, at, step, memory, personaFor,
    ownSide = Visible.stateSide, capacityForSpot, pvp = false }) {
    const peers = standing.filter(unit => Number(unit.npcId) === Number(npcId) && unit.key !== arriving.key);
    const demand = arriving.hunters + peers.reduce((n, unit) => n + unit.hunters, 0);
    const { count, total } = spawnShare(spot, npcId);
    const spotCapacity = count && total ? Number(capacityForSpot(spot)) : undefined;
    const { pressure } = spotCapacity !== undefined
        ? addon.botSpotContestTargetPressure(count, total, spotCapacity, Number(demand), Number(untargeted))
        : { pressure: 0 };
    if (!(pressure > 1)) {
        Situations.note('spot:arrival:checked');
        return { action: 'coexist', pressure };
    }
    const unitAt = idx => (idx < 0 ? arriving : peers[idx]);
    const personas = new Map();
    const out = addon.botSpotContestRun(
        String(spot.id), Number(npcId), Number(untargeted), Number(at), Number(step), Boolean(pvp),
        PvpAggression.normalize(Config.pvpAggression),
        count, total, spotCapacity, packUnit(arriving), peers.map(packUnit),
        (aId, bId) => {
            const ab = memory.assess({ id: aId }, { id: bId }, {}, at);
            const ba = memory.assess({ id: bId }, { id: aId }, {}, at);
            return ab?.ready && ba?.ready ? [...packRel(ab), ...packRel(ba)] : null;
        },
        idx => {
            const p = personaFor(unitAt(idx).state);
            personas.set(idx, p);
            if (!p) return null;
            const t = p.traits || {};
            return [t.sociability ?? undefined, t.commitment ?? undefined, t.caution ?? undefined,
                t.ambition ?? undefined, t.assertiveness ?? undefined, t.empathy ?? undefined, t.resilience ?? undefined];
        },
        ownSide === Visible.stateSide ? undefined : idx => {
            const s = ownSide(unitAt(idx).members, at);
            return [s.look?.weapon ?? 0, s.look?.glow ?? 0, s.look?.body ?? 0, Number(s.people || 0), Number(s.strength ?? s.people ?? 0)];
        },
        Config.knowledgeErrorsEnabled === false ? undefined : idx => PeopleKnowledge.uncertainty(unitAt(idx).state, personas.get(idx)),
        TendencyRoll.roll === defaultRoll ? undefined : (...parts) => TendencyRoll.roll(...parts)
    );
    for (const note of out.notes) Situations.note(note);
    if (out.reason && Trace.on()) {
        Trace.record({
            kind: 'raise', name: 'spot_contested', spot: String(spot.id), bot: arriving.id,
            outcome: out.action, reason: out.reason, displaced: out.traceDisplaced,
            ...(out.traceTargetId !== undefined ? { target: out.traceTargetId } : {})
        });
    }
    if (out.action === 'coexist') return { action: 'coexist', pressure: out.pressure };
    if (out.action === 'avoid') return { action: 'avoid', pressure: out.pressure, reason: out.reason, spotId: out.spotId };
    const mapParticipant = p => ({ ...p, partyId: p.partyId ?? null });
    return {
        action: 'stay', pressure: out.pressure, reason: out.reason, displaced: out.displaced || [],
        ...(out.peerIdx !== undefined ? { peer: peers[out.peerIdx] } : {}),
        ...(out.event ? { event: { ...out.event, spotId: spot.id, actor: mapParticipant(out.event.actor), peer: mapParticipant(out.event.peer) } } : {})
    };
}

function grievance({ victim, by, step, at }) {
    const g = addon.botSpotContestGrievance(Number(victim), Number(by), Number(step), Number(at));
    return { key: g.key, sourceId: g.sourceId, targetId: g.targetId, kind: g.kind, type: g.eventType, at: g.at };
}

module.exports = { contest, grievance, targetPressure, MAX_PEERS, MAX_DISPLACED, EVENT_TTL_MS, CROWDED };
