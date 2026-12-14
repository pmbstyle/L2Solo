const loadNative = require('../../NativeAddon').createRequiredLoader([
    'clanRaidOpsCombatRole', 'clanRaidOpsPrepCacheKey', 'clanRaidOpsHelperSupplyKey', 'clanRaidOpsSupplyHorizon',
    'clanRaidOpsPlanGroupPruning', 'clanRaidOpsHelperRequiredShots', 'clanRaidOpsResolveHelperCharged',
    'clanRaidOpsScreenOffense', 'clanRaidOpsResolveHelperDischarge', 'clanRaidOpsBuildFinalEstimate'
]);
const Forecast = require('../Bot/Population/RaidCombatAssessment');
const Roles = invoke('GameServer/Bot/AI/BotRoles');
const Items = require('../Item/ItemTemplateIndex');
const Expedition = require('./ClanRaidExpedition');
const Supply = require('../Bot/Population/RaidSupplyPolicy');
const Shots = invoke('GameServer/Inventory/ShotStock');
const Combat = invoke('GameServer/Bot/Population/ColdCombatProfile');
const Offense = require('./ClanRaidOffense');
const num = (v, fallback = 0) => { const p = Number(v); return Number.isFinite(p) ? p : fallback; };

const combatRole = (member) => loadNative().clanRaidOpsCombatRole(
    Boolean(Roles.isPartyMusicFighter(member)), String(Roles.inferRole(member) || '')
);

function estimate(members, spot, cache = new Map(), options = {}) {
    const native = loadNative();
    const timestamp = options.timestamp ?? cache.get('raid_timestamp') ?? Date.now();
    cache.set('raid_timestamp', timestamp);
    const coreIds = options.coreMemberIds;
    const coreIdSet = coreIds ? new Set(coreIds.map(Number)) : null;
    const pruneHelpers = Boolean(coreIds) && options.allowHelpers !== false;
    const npc = Items.find(invoke('GameServer/DataCache').npcs, spot.raidBossTemplateId);
    const core = (member) => !coreIdSet || coreIdSet.has(Expedition.id(member));
    const key = native.clanRaidOpsPrepCacheKey(
        num(options.clanId), members.map((s) => String(s.characterId ?? s.id ?? '')),
        coreIds ? coreIds.map(String) : undefined, pruneHelpers
    );
    let entry = cache.get(key);
    if (!entry || !members.every((member, i) => entry.members[i] === member)) {
        entry = {
            members, activeMembers: members, droppedHelperIds: [], preparation: null,
            roleFor: (member) => !core(member) && combatRole(member) === 'tank' ? 'damage' : combatRole(member)
        };
        cache.set(key, entry);
    }
    const equipment = Forecast.equipmentFailures(members.filter(core), entry.roleFor, cache);
    if (!equipment.length && !entry.preparation) {
        const future = options.clanId > 0 ? members.map((m) => ({ ...m, clanId: options.clanId, stats: { ...m.stats, clanId: options.clanId } })) : members;
        const prepareGroup = (group) => {
            const gk = `raid_group:${options.clanId || 0}:${group.map(Expedition.id).join(',')}`;
            let held = cache.get(gk);
            if (!held || !group.every((m, i) => held.members[i] === m)) {
                held = { members: group, preparation: Forecast.prepared(group.map((m) => future[members.indexOf(m)]), timestamp) };
                cache.set(gk, held);
            }
            return held.preparation;
        };
        if (coreIds) {
            const groups = Expedition.groups({ memberIds: members.map(Expedition.id), coreMemberIds: coreIds })
                .map((ids) => members.filter((m) => ids.includes(Expedition.id(m))));
            const preparations = groups.map(prepareGroup);
            const pruned = native.clanRaidOpsPlanGroupPruning(
                preparations.map((p, i) => ({ ready: p?.ready === true, at: Number(p?.at), memberIds: groups[i].map(Expedition.id) })),
                pruneHelpers, Number(timestamp)
            );
            entry.droppedHelperIds = pruned.droppedHelperIds;
            const dropped = pruned.droppedHelperIds.length ? new Set(pruned.droppedHelperIds) : null;
            entry.activeMembers = dropped ? members.filter((m) => !dropped.has(Expedition.id(m))) : members;
            entry.preparation = {
                states: pruned.keptIndices.flatMap((idx) => preparations[idx].states),
                at: pruned.maxAt, ready: pruned.ready
            };
        } else {
            entry.droppedHelperIds = [];
            entry.activeMembers = members;
            entry.preparation = prepareGroup(members);
        }
        entry.fighters = Forecast.fightersFor(entry.preparation, entry.roleFor).map((fighter) => ({
            ...fighter, ...(core(fighter.state) ? {} : { contribution: 0.65 })
        }));
        entry.offenseFor = Offense.forRaid(entry.fighters, entry.preparation.at, Forecast.attack, { coldReuse: true });
        entry.helpers = entry.fighters.filter((f) => !core(f.state) && f.role !== 'healer');
    }
    const activeMembers = entry.activeMembers || members;
    const fundSupplies = options.fundSupplies !== false;
    const maxFightSeconds = options.maxFightSeconds ?? 720;
    const supplyHorizon = native.clanRaidOpsSupplyHorizon(options.maxFightSeconds == null ? undefined : Number(options.maxFightSeconds));
    const allowHelperDischarge = Boolean(entry.helpers?.length) && pruneHelpers && !Array.isArray(options.unchargedHelperIds);
    if (entry.helpers?.length && Array.isArray(options.unchargedHelperIds)) {
        entry.helpers.forEach((f) => { f.charged = !options.unchargedHelperIds.includes(Expedition.id(f.state)); });
    } else if (entry.helpers?.length && !fundSupplies && !pruneHelpers) {
        entry.helpers.forEach((f) => { f.charged = true; });
    } else if (entry.helpers?.length && !fundSupplies) {
        entry.helpers.forEach((f) => {
            const plan = Shots.planForState(f.state);
            const stock = Number(f.state.inventory?.[plan.selfId]?.amount || 0) + Shots.beginnerAmount(f.state, plan);
            f.charged = plan.perAction > 0 && stock > 0;
        });
    } else if (entry.helpers?.length) {
        const supplyKey = native.clanRaidOpsHelperSupplyKey(
            key, supplyHorizon, entry.helpers.some(Offense.isMage) ? String(npc?.selfId) : undefined
        );
        let held = cache.get(supplyKey);
        if (held?.entry !== entry) {
            const boss = npc && Combat.npcCombatStats(npc);
            const targets = boss ? [boss, ...Forecast.guardProfiles(npc).map((g) => g.profile).filter(Boolean)] : [];
            const plans = entry.helpers.map((f) => {
                const plan = Shots.planForState(f.state);
                const rate = Offense.isMage(f) && boss
                    ? Math.max(...targets.map((t) => Offense.attack(f, t, supplyHorizon, entry.preparation.at, true).rate))
                    : 1000 / Combat.normalAttackMs(f.profile, entry.preparation.at);
                return {
                    id: Expedition.id(f.state), selfId: plan.selfId, perAction: plan.perAction,
                    stock: Number(f.state.inventory?.[plan.selfId]?.amount || 0) + Shots.beginnerAmount(f.state, plan),
                    required: native.clanRaidOpsHelperRequiredShots(rate, supplyHorizon, plan.perAction)
                };
            });
            held = { entry, plans, terms: Supply.supplies(activeMembers, plans, timestamp) };
            cache.set(supplyKey, held);
        }
        const charged = native.clanRaidOpsResolveHelperCharged(
            held.terms.map((s, i) => ({
                perAction: Number(held.plans[i].perAction), available: Number(s.available),
                missing: Number(s.missing), cash: Number(s.cash), reserveCost: Number(s.reserveCost)
            })), allowHelperDischarge
        );
        entry.helpers.forEach((f, i) => { f.charged = charged[i]; });
    }
    const droppedMeta = entry.droppedHelperIds?.length ? { droppedHelperIds: [...entry.droppedHelperIds] } : {};
    let assessment;
    for (let pass = 0; pass <= (allowHelperDischarge ? entry.helpers.length : 0); pass++) {
        let offenseEstimate;
        if (!equipment.length && entry.preparation?.ready) {
            offenseEstimate = npc && Forecast.damageEstimate(
                entry.fighters.filter((f) => f.role !== 'healer'), npc,
                { offenseFor: entry.offenseFor, maxFightSeconds, at: entry.preparation.at }
            );
            const numOrNaN = (v) => (typeof v === 'number' ? v : Number.NaN);
            const sc = offenseEstimate?.complete ? native.clanRaidOpsScreenOffense(
                true, numOrNaN(offenseEstimate.grossDps), numOrNaN(offenseEstimate.regen),
                numOrNaN(offenseEstimate.seconds), numOrNaN(maxFightSeconds)
            ) : null;
            if (sc?.early) {
                return {
                    assessment: {
                        ready: false, reason: sc.reason, reasons: [sc.reason], grossDps: sc.grossDps, regen: sc.regen,
                        ...(sc.seconds !== undefined ? { seconds: sc.seconds } : {}), unchecked: ['defense', 'healing', 'supplies']
                    }, estimate: null, ...droppedMeta
                };
            }
        }
        assessment = Forecast.assessment(activeMembers, spot, {
            ...options, timestamp, preparation: entry.preparation, roleFor: entry.roleFor,
            readinessCache: cache, offenseEstimate, fundSupplies
        });
        if (assessment.ready || !allowHelperDischarge) break;
        const reasons = assessment.reasons || (assessment.reason ? [assessment.reason] : []);
        const nextCharged = native.clanRaidOpsResolveHelperDischarge(
            reasons.map(String), Float64Array.from(coreIdSet || []),
            (assessment.shotPlans || []).map((p) => ({
                id: Number(p.id), perAction: Number(p.perAction), stock: Number(p.stock), required: Number(p.required)
            })),
            (assessment.supplies || []).map((s) => ({
                id: Number(s.id), selfId: Number(s.selfId), available: Number(s.available),
                missing: Number(s.missing), cash: Number(s.cash), reserveOrCost: Number(s.reserveCost ?? s.cost)
            })),
            Float64Array.from(entry.helpers, (h) => Expedition.id(h.state)),
            entry.helpers.map((h) => h.charged !== false), fundSupplies
        );
        if (!nextCharged) break;
        entry.helpers.forEach((h, i) => { h.charged = nextCharged[i]; });
    }
    if (!assessment.ready) return { assessment, estimate: null, ...droppedMeta };
    const defense = assessment.defense, sups = assessment.supplies || [];
    return {
        assessment, ...droppedMeta,
        estimate: native.clanRaidOpsBuildFinalEstimate(
            Number(assessment.seconds), Number(entry.preparation.at), Number(timestamp),
            Number(assessment.grossDps), Number(assessment.regen), Number(assessment.healing),
            Number(defense.maxHp), Number(defense.bossDps), Number(defense.guardDps),
            Float64Array.from(sups, (s) => Number(s.cost)), Float64Array.from(sups, (s) => Number(s.reserveCost))
        )
    };
}

module.exports = { estimate, combatRole };
