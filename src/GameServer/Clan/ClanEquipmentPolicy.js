const loadNative = require('../../NativeAddon').createRequiredLoader([
    'clanEquipIsAcquisitionPlan', 'clanEquipRouteFor', 'clanEquipPlanPriority', 'clanEquipSlotMatches',
    'clanEquipPriority', 'clanEquipGoalKey', 'clanEquipHasHigherRankInSlot', 'clanEquipSelectTargetMember',
    'clanEquipNormalizeAssigned', 'clanEquipGoalStatus'
]);
const { rankOf: rankFor } = invoke('GameServer/Bot/AI/GearGradeRule');

const PLAN_STATUSES = new Set(['active', 'component_ready', 'ready_to_craft']);
const num = (v, fallback = 0) => { const p = Number(v); return Number.isFinite(p) ? p : fallback; };
const memberId = (m) => num(m?.characterId ?? m?.id);
const hasTarget = (plan) => num(plan?.target?.selfId) > 0 && num(plan?.target?.slot) > 0;
const memberRole = (m, opts = {}) => typeof opts.roleFor === 'function' ? String(opts.roleFor(m) || 'dps') : String(m?.stats?.role || m?.party?.role || 'dps');
const equippedItems = (m) => (Array.isArray(m?.stats?.equipment) && m.stats.equipment.length)
    ? m.stats.equipment : Object.values(m?.inventory || {}).filter((item) => item?.equipped);
const itemSlots = (item) => Array.isArray(item?.equippedSlots) && item.equippedSlots.length
    ? item.equippedSlots.map((s) => num(s) | 0) : (num(item?.slot ?? item?.etc?.slot) > 0 ? [num(item?.slot ?? item?.etc?.slot) | 0] : []);
const itemRank = (item) => rankFor(item?.rank ?? item?.etc?.rank ?? item?.template?.rank);
const packEquipped = (m) => equippedItems(m).map((item) => ({ slots: itemSlots(item), rank: itemRank(item) >>> 0 }));

const isAcquisitionPlan = (plan) => loadNative().clanEquipIsAcquisitionPlan(String(plan?.status || ''), num(plan?.target?.selfId), num(plan?.target?.slot));
const routeFor = (plan) => loadNative().clanEquipRouteFor(String(plan?.strategy || ''));
const planPriority = (plan) => loadNative().clanEquipPlanPriority(String(plan?.status || ''), num(plan?.expectedEffort, num(plan?.expectedKills)));
const slotMatches = (left, right) => loadNative().clanEquipSlotMatches(left | 0, right | 0);
const equipmentPriority = (member, plan, options = {}) => loadNative().clanEquipPriority(
    packEquipped(member), num(plan?.target?.slot) | 0, String(plan?.grade || 'none'), String(plan?.status || ''), memberRole(member, options)
);
const goalKey = (clanId, member, plan) => loadNative().clanEquipGoalKey(num(clanId), memberId(member), num(plan?.target?.selfId), num(plan?.target?.slot));

function targetFulfilled(member, goal, equippedSlotsFor, itemRankFor = null) {
    const itemId = num(goal?.target?.itemId), slot = num(goal?.target?.slot), item = member?.inventory?.[String(itemId)];
    if (!itemId || !slot || typeof equippedSlotsFor !== 'function') return false;
    const acq = member?.stats?.clanEquipmentAcquisition;
    const rec = acq?.goalKey && acq.goalKey === goal.goalKey && Number(acq.itemId) === itemId ? acq : null;
    const comp = goal.target.componentRequirement || rec || require('../Bot/AI/EquipmentAcquisitionProgress').componentRequirement(member?.stats?.equipmentPlan, itemId);
    if (comp && Number(item?.amount || 0) >= Number(comp.amount)) return true;
    if (item?.equipped && equippedSlotsFor(item, item.slot).some((s) => slotMatches(s, slot))) return true;
    const cat = typeof itemRankFor === 'function' ? itemRankFor(itemId) : null;
    const targetRank = itemRank(item) || (cat && typeof cat === 'object' ? itemRank(cat) : rankFor(cat));
    return targetRank ? loadNative().clanEquipHasHigherRankInSlot(packEquipped(member), slot | 0, targetRank >>> 0) : false;
}

function selectTargetMember(members = [], plans = new Map(), previousGoal = null, options = {}) {
    const prevId = num(previousGoal?.target?.memberId);
    const sel = loadNative().clanEquipSelectTargetMember(members.map((member, index) => {
        const id = memberId(member), plan = plans.get(id);
        return {
            index: index >>> 0, memberId: id, level: num(member?.level),
            eligiblePool: member?.phase === 'cold' && (!member?.partyId || id === prevId),
            targetSelfId: num(plan?.target?.selfId), targetSlotRaw: num(plan?.target?.slot),
            planStatus: String(plan?.status || ''),
            planEffort: num(plan?.expectedEffort, num(plan?.expectedKills)),
            targetSlot: num(plan?.target?.slot) | 0, targetGrade: String(plan?.grade || 'none'),
            role: memberRole(member, options), equipped: packEquipped(member)
        };
    }), prevId, previousGoal?.status === 'completed', Boolean(options.previousFulfilled));
    if (!sel) return null;
    const member = members[sel.index], plan = plans.get(memberId(member));
    return sel.preserved
        ? { member, plan, priority: sel.priority, preserved: true }
        : { member, plan, priority: sel.priority, rotated: sel.rotated, previousMemberId: sel.previousMemberId ?? null };
}

function buildGoal(clan, selection, previousGoal = null, timestamp = Date.now(), options = {}) {
    if (!selection?.member || !selection?.plan) return null;
    const { member, plan } = selection, memberIdValue = memberId(member), itemId = num(plan.target?.selfId);
    const sameTarget = previousGoal?.type === 'equipment' && num(previousGoal.target?.memberId) === memberIdValue
        && num(previousGoal.target?.itemId) === itemId && num(previousGoal.target?.slot) === num(plan.target?.slot);
    const route = routeFor(plan), npcId = num(plan.next?.npcId), telemetry = member.stats?.targetCombat || {};
    const combat = num(telemetry.targetNpcId) === npcId ? telemetry : telemetry.populationTargets?.[String(npcId)] || {};
    const matIds = new Set([...(plan.materials || []).map((r) => r.selfId), ...Object.keys(plan.componentRecipes || {}), ...(plan.crystalPreparation?.materials || []).map((r) => r.selfId)]);
    const progressSnapshot = { npcId, kills: num(combat.targetKills), materials: Object.fromEntries([...matIds].map((id) => [id, num(member.inventory?.[id]?.amount)])) };
    const oldP = previousGoal?.progressSnapshot;
    const progressed = sameTarget && oldP?.materials && (
        npcId > 0 && npcId === num(oldP.npcId) && progressSnapshot.kills > num(oldP.kills)
        || Object.entries(progressSnapshot.materials).some(([id, amount]) => amount > num(oldP.materials?.[id]))
    );
    const raidFailure = require('./ClanRaidFailurePolicy').carriedFailure(previousGoal, plan, sameTarget);
    const compReq = require('../Bot/AI/EquipmentAcquisitionProgress').componentRequirement(plan);
    const rawAssigned = Array.isArray(options.assignedMemberIds) && options.assignedMemberIds.length
        ? Float64Array.from(options.assignedMemberIds, (v) => num(v)) : new Float64Array(0);
    return {
        type: 'equipment',
        target: {
            memberId: memberIdValue, memberName: String(member.name || ''), memberLevel: num(member.level),
            itemId, itemName: String(plan.target?.name || `Item ${itemId}`), slot: num(plan.target?.slot),
            grade: String(plan.grade || 'none'), strategy: String(plan.strategy || 'unknown'),
            ...(compReq ? { componentRequirement: compReq } : {})
        },
        required: 1, progress: 0,
        plan: {
            kind: route, sourceId: num(plan.next?.npcId) || null, sourceKind: plan.next?.sourceKind || plan.next?.kind || null,
            raidBoss: plan.next?.raidBoss === true, raidBossTemplateId: num(plan.next?.raidBossTemplateId) || null,
            expectedKills: Math.max(0, num(plan.expectedKills)), expectedEffort: Math.max(0, num(plan.expectedEffort, num(plan.expectedKills))),
            beneficiaryId: memberIdValue, selectedAt: timestamp, reasonCode: `clan_equipment_${route}`
        },
        assignedMemberIds: loadNative().clanEquipNormalizeAssigned(rawAssigned, memberIdValue),
        partyId: null, catastrophicFailures: sameTarget ? num(previousGoal.catastrophicFailures) : 0,
        ...(raidFailure ? { raidFailure } : {}),
        status: loadNative().clanEquipGoalStatus(String(plan.status || '')),
        reasonCodes: [`clan_equipment_${route}`], goalKey: goalKey(clan.id, member, plan),
        priorityScore: num(selection.priority), beneficiaryRole: String(options.roleFor?.(member) || member?.stats?.role || 'dps'),
        createdAt: sameTarget ? num(previousGoal.createdAt, timestamp) : timestamp,
        progressAt: sameTarget && !progressed ? num(previousGoal.progressAt || previousGoal.createdAt, timestamp) : timestamp,
        progressSnapshot, updatedAt: timestamp
    };
}

module.exports = { PLAN_STATUSES, buildGoal, goalKey, hasTarget, isAcquisitionPlan, equipmentPriority, planPriority, routeFor, selectTargetMember, targetFulfilled };
