const Forecast = require('../Bot/Population/RaidCombatAssessment');
const Roles = invoke('GameServer/Bot/AI/BotRoles');
const Items = require('../Item/ItemTemplateIndex');
const Expedition = require('./ClanRaidExpedition');
const Supply = require('../Bot/Population/RaidSupplyPolicy');
const Shots = invoke('GameServer/Inventory/ShotStock');
const Combat = invoke('GameServer/Bot/Population/ColdCombatProfile');
const Offense = require('./ClanRaidOffense');
const SUPPLY_FAILURE_REASONS = new Set(['raid_shot_reserve', 'raid_supplies_unavailable', 'raid_consumables_funds']);

// Clan composition is owned by ClanRaidPolicy. Its healers and caster buffers
// spend mana on support; music fighters and the tank retain their native hits.
function combatRole(member) {
    if (Roles.isPartyMusicFighter(member)) return 'damage';
    const role = Roles.inferRole(member);
    return role === 'tank' ? 'tank' : ['healer', 'buffer'].includes(role) ? 'healer' : 'damage';
}

function estimate(members, spot, cache = new Map(), options = {}) {
    const timestamp = options.timestamp ?? cache.get('raid_timestamp') ?? Date.now();
    cache.set('raid_timestamp', timestamp);
    const coreIds = options.coreMemberIds;
    const coreIdSet = coreIds ? new Set(coreIds.map(Number)) : null;
    const pruneHelpers = Boolean(coreIds) && options.allowHelpers !== false;
    const npc = Items.find(invoke('GameServer/DataCache').npcs, spot.raidBossTemplateId);
    const core = member => !coreIdSet || coreIdSet.has(Expedition.id(member));
    const key = `raid_preparation:${options.clanId || 0}:${members.map(s => s.characterId ?? s.id).join(',')}:${coreIds?.join(',') || ''}:${pruneHelpers ? 1 : 0}`;
    let entry = cache.get(key);
    // The job's roster snapshots are immutable. Repeated recruitment pages
    // and bosses share one preparation and its native fight profiles.
    if (!entry || !members.every((member, i) => entry.members[i] === member)) {
        entry = {
            members,
            activeMembers: members,
            droppedHelperIds: [],
            preparation: null,
            roleFor: member => !core(member) && combatRole(member) === 'tank' ? 'damage' : combatRole(member)
        };
        cache.set(key, entry);
    }
    const equipment = Forecast.equipmentFailures(members.filter(core), entry.roleFor, cache);
    if (!equipment.length && !entry.preparation) {
        // Prospective recruits are evaluated as future clan members; original
        // snapshots/proof rows remain untouched and admission checks real joins.
        const future = options.clanId > 0 ? members.map(member => ({ ...member, clanId: options.clanId,
            stats: { ...member.stats, clanId: options.clanId } })) : members;
        const prepareGroup = group => {
            const groupKey = `raid_group:${options.clanId || 0}:${group.map(Expedition.id).join(',')}`;
            let held = cache.get(groupKey);
            if (!held || !group.every((member, i) => held.members[i] === member)) {
                held = { members: group, preparation: Forecast.prepared(group.map(member => future[members.indexOf(member)]), timestamp) };
                cache.set(groupKey, held);
            }
            return held.preparation;
        };
        if (coreIds) {
            const groups = Expedition.groups({ memberIds: members.map(Expedition.id), coreMemberIds: coreIds })
                .map(ids => members.filter(member => ids.includes(Expedition.id(member))));
            const preparations = groups.map(prepareGroup);
            const coreReady = preparations[0]?.ready === true;
            // A failing helper group must not veto an expedition whose core party is ready;
            // drop unready helper groups during planning while keeping strict checks for committed rosters.
            const readyPreparations = coreReady && pruneHelpers
                ? preparations.filter((p, index) => index === 0 || p.ready)
                : preparations;
            entry.droppedHelperIds = coreReady && pruneHelpers
                ? groups.flatMap((group, index) => index > 0 && !preparations[index].ready ? group.map(Expedition.id) : [])
                : [];
            const dropped = entry.droppedHelperIds.length ? new Set(entry.droppedHelperIds) : null;
            entry.activeMembers = dropped
                ? members.filter(member => !dropped.has(Expedition.id(member)))
                : members;
            entry.preparation = {
                states: readyPreparations.flatMap(p => p.states),
                at: readyPreparations.length ? Math.max(...readyPreparations.map(p => p.at)) : timestamp,
                ready: coreReady && (pruneHelpers || preparations.every(p => p.ready))
            };
        } else {
            entry.droppedHelperIds = [];
            entry.activeMembers = members;
            entry.preparation = prepareGroup(members);
        }
        entry.fighters = Forecast.fightersFor(entry.preparation, entry.roleFor).map(fighter => ({ ...fighter,
            ...(core(fighter.state) ? {} : { contribution: .65 }) }));
        entry.offenseFor = Offense.forRaid(entry.fighters, entry.preparation.at, Forecast.attack, { coldReuse: true });
        // Helpers without an affordable reserve still contribute ordinary
        // uncharged attacks. Their poverty never vetoes the main party.
        entry.helpers = entry.fighters.filter(f => !core(f.state) && f.role !== 'healer');
    }
    const activeMembers = entry.activeMembers || members;
    const fundSupplies = options.fundSupplies !== false;
    const maxFightSeconds = options.maxFightSeconds ?? 720;
    const supplyHorizon = Math.max(1, Number(maxFightSeconds) || 720);
    const allowHelperDischarge = Boolean(entry.helpers?.length) && pruneHelpers && !Array.isArray(options.unchargedHelperIds);
    if (entry.helpers?.length && Array.isArray(options.unchargedHelperIds)) {
        entry.helpers.forEach(f => { f.charged = !options.unchargedHelperIds.includes(Expedition.id(f.state)); });
    } else if (entry.helpers?.length && !fundSupplies && !pruneHelpers) {
        entry.helpers.forEach(f => { f.charged = true; });
    } else if (entry.helpers?.length && !fundSupplies) {
        entry.helpers.forEach(f => {
            const plan = Shots.planForState(f.state);
            const stock = Number(f.state.inventory?.[plan.selfId]?.amount || 0) + Shots.beginnerAmount(f.state, plan);
            f.charged = plan.perAction > 0 && stock > 0;
        });
    } else if (entry.helpers?.length) {
        const supplyKey = `raid_helper_supply:${key}:${supplyHorizon}:${entry.helpers.some(Offense.isMage) ? npc?.selfId : ''}`;
        let held = cache.get(supplyKey);
        if (held?.entry !== entry) {
            const boss = npc && Combat.npcCombatStats(npc);
            const targets = boss ? [boss,...Forecast.guardProfiles(npc).map(guard=>guard.profile).filter(Boolean)] : [];
            const plans = entry.helpers.map(f => {
                const plan = Shots.planForState(f.state);
                const actions = Offense.isMage(f) && boss ? Math.max(...targets.map(target =>
                    Offense.attack(f, target, supplyHorizon, entry.preparation.at, true).rate)) * supplyHorizon
                    : supplyHorizon * 1000 / Combat.normalAttackMs(f.profile, entry.preparation.at);
                return { id: Expedition.id(f.state), selfId: plan.selfId, perAction: plan.perAction,
                    stock: Number(f.state.inventory?.[plan.selfId]?.amount || 0) + Shots.beginnerAmount(f.state, plan),
                    required: Math.ceil(actions * plan.perAction * 1.3) };
            });
            held = { entry, plans, terms: Supply.supplies(activeMembers, plans, timestamp) };
            cache.set(supplyKey, held);
        }
        const hasContention = allowHelperDischarge && held.terms.some(s => s.available < s.missing);
        entry.helpers.forEach((f, index) => {
            const plan = held.plans[index];
            const s = held.terms[index];
            if (hasContention) {
                f.charged = plan.perAction > 0 && (!s.missing || s.cash > 0
                    && !(s.available >= s.missing && s.cash < s.reserveCost));
                return;
            }
            f.charged = plan.perAction > 0 && (!s.missing || s.available >= s.missing && s.cash >= s.reserveCost);
        });
    }
    const droppedMeta = entry.droppedHelperIds?.length ? { droppedHelperIds: [...entry.droppedHelperIds] } : {};
    // Like random target selection, screen damage/duration before the full
    // defensive/healing/market pass. Reuse this exact offense on a viable boss.
    const screenOffense = () => {
        if (equipment.length || !entry.preparation?.ready) return { offenseEstimate: undefined };
        const offenseEstimate = npc && Forecast.damageEstimate(
            entry.fighters.filter(f => f.role !== 'healer'), npc,
            { offenseFor: entry.offenseFor, maxFightSeconds, at: entry.preparation.at });
        if (offenseEstimate?.complete && Number.isFinite(offenseEstimate.grossDps) && Number.isFinite(offenseEstimate.regen)) {
            const { grossDps, regen, seconds } = offenseEstimate;
            const reason = grossDps <= regen * 1.5 ? 'raid_damage_below_regeneration'
                : !Number.isFinite(seconds) || seconds > maxFightSeconds ? 'raid_fight_too_long' : null;
            if (reason) return { early: { assessment: { ready: false, reason, reasons: [reason], grossDps, regen,
                ...(Number.isFinite(seconds) ? { seconds } : {}), unchecked: ['defense', 'healing', 'supplies'] }, estimate: null, ...droppedMeta } };
        }
        return { offenseEstimate };
    };
    let assessment;
    for (let pass = 0; pass <= (allowHelperDischarge ? entry.helpers.length : 0); pass++) {
        const screened = screenOffense();
        if (screened.early) return screened.early;
        assessment = Forecast.assessment(activeMembers, spot, { ...options, timestamp,
            preparation: entry.preparation, roleFor: entry.roleFor, readinessCache: cache,
            offenseEstimate: screened.offenseEstimate, fundSupplies });
        if (assessment.ready || !allowHelperDischarge) break;
        const reasons = assessment.reasons || (assessment.reason ? [assessment.reason] : []);
        if (!reasons.length || reasons.some(reason => !SUPPLY_FAILURE_REASONS.has(reason))) break;
        const coreShotFailure = (assessment.shotPlans || []).some(plan => (
            coreIdSet.has(plan.id) && (!plan.perAction || !fundSupplies && plan.stock < plan.required)
        ));
        const coreSupplyFailure = (assessment.supplies || []).some(supply => (
            coreIdSet.has(supply.id) && (supply.available < supply.missing
                || supply.missing > 0 && supply.available >= supply.missing
                    && supply.cash < (supply.reserveCost ?? supply.cost))
        ));
        if (coreShotFailure || coreSupplyFailure) break;
        const failingHelperIds = new Set();
        for (const plan of assessment.shotPlans || []) {
            if (!coreIdSet.has(plan.id) && (!plan.perAction || !fundSupplies && plan.stock < plan.required)) {
                failingHelperIds.add(plan.id);
            }
        }
        const contendedShotIds = new Set();
        for (const supply of assessment.supplies || []) {
            if (coreIdSet.has(supply.id)) continue;
            if (supply.missing > 0 && supply.available >= supply.missing
                && supply.cash < (supply.reserveCost ?? supply.cost)) {
                failingHelperIds.add(supply.id);
                if (supply.available > 0) contendedShotIds.add(supply.selfId);
            } else if (supply.available < supply.missing && !failingHelperIds.has(supply.id)
                && !contendedShotIds.has(supply.selfId)) {
                contendedShotIds.add(supply.selfId);
                failingHelperIds.add(supply.id);
            }
        }
        let downgraded = false;
        for (const helper of entry.helpers) {
            if (helper.charged !== false && failingHelperIds.has(Expedition.id(helper.state))) {
                helper.charged = false;
                downgraded = true;
            }
        }
        if (!downgraded) break;
    }
    if (!assessment.ready) return { assessment, estimate: null, ...droppedMeta };
    const defense = assessment.defense;
    return { assessment, ...droppedMeta, estimate: {
        fightSeconds: assessment.seconds,
        preparationSeconds: Math.max(90, (entry.preparation.at - timestamp) / 1000), recoverySeconds: 60,
        successChance: .95, damagePerSecond: assessment.grossDps, regenerationPerSecond: assessment.regen,
        healingBudget: assessment.healing, healingPerSecond: assessment.healing / assessment.seconds,
        tankSurvivalSeconds: defense.maxHp / Math.max(1, defense.bossDps + defense.guardDps),
        supplyCost: (assessment.supplies || []).reduce((sum, s) => sum + s.cost, 0),
        supplyReserveCost: (assessment.supplies || []).reduce((sum, s) => sum + s.reserveCost, 0)
    } };
}

module.exports = { estimate, combatRole };
