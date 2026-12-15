const loadNative = require('../../NativeAddon').createRequiredLoader([
    'clanSvcEqOrderUniqueIds', 'clanSvcEqOrderMarketMembers', 'clanSvcEqOrderOfferBudget',
    'clanSvcEqOrderValidateCreate', 'clanSvcEqOrderValidateEdit', 'clanSvcEqOrderDeliverySummary', 'clanSvcEqOrderPlanFor'
]);
const ItemTemplateIndex = require('../Item/ItemTemplateIndex');
const Database = invoke('Database');
const DataCache = invoke('GameServer/DataCache');
const MarketOpportunity = invoke('GameServer/Bot/Economy/MarketOpportunity');
const PurchaseFunding = invoke('GameServer/Bot/Economy/PurchaseFunding');
const GearAcquisitionPlanner = invoke('GameServer/Bot/AI/GearAcquisitionPlanner');
const SpotService = invoke('GameServer/Bot/AI/SpotService');
const LifeState = invoke('GameServer/Bot/Population/BotLifeState');
const PartyLootAllocator = invoke('GameServer/Bot/Population/PartyLootAllocator');
const OrderCrafting = require('./ClanOrderCrafting');

const ORDER_KIND = 'gather_item';
const STRATEGIES = Object.freeze(['auto', 'farm', 'market', 'craft']);
const DELIVERY_BATCH_SIZE = 8;

function number(value, fallback = 0) {
    const parsed = Number(value);
    return Number.isFinite(parsed) ? parsed : fallback;
}

const rawNum = (value) => (value === undefined ? NaN : Number(value));
const toIds = (values) => (Array.isArray(values) && values.length ? Float64Array.from(values, Number) : new Float64Array(0));

function uniqueIds(values = []) {
    return Array.isArray(values) && values.length ? loadNative().clanSvcEqOrderUniqueIds(Float64Array.from(values, Number)) : [];
}

function itemTemplate(itemId) {
    return ItemTemplateIndex.find(DataCache.items, itemId) || null;
}

function itemSnapshot(item) {
    if (!item) return null;
    return {
        itemId: Number(item.selfId),
        itemName: String(item.template?.name || `Item ${item.selfId}`),
        itemKind: String(item.template?.kind || ''),
        itemPrice: Math.max(0, Math.floor(number(item.template?.price)))
    };
}

function actionTypeForGoal(goal) {
    if (goal?.policy?.strategy === 'craft' && !['completed', 'paused'].includes(goal.status)) {
        return goal.plan?.kind === 'farm' ? 'party' : 'goal_plan';
    }
    if (!goal || ['completed', 'paused', 'blocked'].includes(String(goal.status))) return null;
    if (goal.plan?.kind === 'market') return 'market';
    if (goal.plan?.kind === 'farm') return 'party';
    if (goal.plan?.delivery?.kind === 'best_upgrade') return 'goal_plan';
    return null;
}

function orderMembers(clan, order) {
    const roster = uniqueIds(clan?.state?.memberIds || []);
    const requested = uniqueIds(order?.memberIds || []);
    if (!requested.length) return roster;
    const rosterSet = new Set(roster);
    return requested.filter((id) => rosterSet.has(id));
}

function memberState(clan, memberIds) {
    const selected = (clan?.members || []).filter((member) => memberIds.includes(Number(member.characterId ?? member.id)));
    const levels = selected.map((member) => Math.max(1, number(member.level, 1)));
    return {
        characterId: selected[0]?.characterId || memberIds[0] || 0,
        name: selected[0]?.name || 'Clan operation',
        level: levels.length ? Math.round(levels.reduce((sum, level) => sum + level, 0) / levels.length) : 1,
        stats: { role: 'tank' },
        inventory: {}
    };
}

// The cold members who may buy for the clan's market goal, richest first
// (ClanMarketService buys with the first one that finds an offer).
function marketMembers(clan, memberIds = null) {
    const members = clan?.members || [];
    if (!members.length) return [];
    const packed = members.map((m, index) => ({
        index, characterId: number(m.characterId), isCold: m.phase === 'cold', adena: number(m.adena)
    }));
    return loadNative().clanSvcEqOrderMarketMembers(packed, memberIds?.length ? Float64Array.from(memberIds, Number) : undefined)
        .map((index) => members[index]);
}

// What one member may buy for the clan: in its town (Giran without one),
// never from its own records, within what it may spend
// (PurchaseFunding.payable, as its errand's buyer pays) and `cap`.
function memberOffer(state, itemId, cap = Infinity) {
    return MarketOpportunity.bestOffer(itemId, {
        town: state.currentRegion || 'Giran',
        budget: Math.min(PurchaseFunding.payable(state,
            invoke('GameServer/Bot/Economy/BotAfkMarketService').buyOrderEscrow(state.characterId), { free: true }), cap),
        buyerCharacterId: state.characterId,
        accept: candidate => !candidate.conditional && candidate.custodyPolicy !== 1
    });
}

async function warehouseProgress(clanId, itemId) {
    const rows = await Database.fetchClanWarehouseItems(clanId);
    return rows
        .filter((row) => Number(row.selfId) === Number(itemId))
        .reduce((sum, row) => sum + Math.max(0, number(row.amount)), 0);
}

function equipmentOrder(order) {
    const item = itemTemplate(order?.itemId);
    return !!item && PartyLootAllocator.equipmentDrop({
        selfId: number(order.itemId),
        kind: item.template?.kind || ''
    });
}

async function clanMemberStates(clan) {
    const ids = uniqueIds(clan?.state?.memberIds || []);
    const states = await Promise.all(ids.map((id) => LifeState.findByCharacterId(id)));
    return states.filter(Boolean);
}

async function deliveryContext(order, clan) {
    const warehouseAmount = await warehouseProgress(clan.id, order.itemId);
    const isEquipment = equipmentOrder(order);
    let deliveries = [], states = [];
    if (isEquipment) {
        [deliveries, states] = await Promise.all([
            number(order.id) > 0
                ? Database.fetchPlayerManagedClanOrderDeliveries({ clanId: clan.id, orderId: order.id, itemId: order.itemId })
                : Promise.resolve([]),
            clanMemberStates(clan)
        ]);
    }
    const item = isEquipment ? itemTemplate(order.itemId) : null;
    const summary = loadNative().clanSvcEqOrderDeliverySummary({
        isEquipment,
        orderAmount: number(order.amount),
        warehouseAmount,
        deliveries: deliveries.map((d) => ({
            characterId: number(d.characterId), characterName: String(d.characterName || ''),
            amount: number(d.amount), createdAt: number(d.createdAt)
        })),
        candidates: states.map((s) => ({
            characterId: number(s.characterId), name: String(s.name || ''),
            role: String(s.party?.role || s.stats?.role || ''), level: number(s.level, 1),
            phase: String(s.phase || ''), partyId: String(s.party?.partyId || ''),
            score: PartyLootAllocator.recipientScore(s, {
                selfId: number(order.itemId),
                name: String(order.itemName || item?.template?.name || `Item ${order.itemId}`),
                kind: String(item?.template?.kind || '')
            }, new Map())
        }))
    });
    return {
        ...summary,
        recipients: summary.recipients.map((r) => ({ ...r, memberId: r.memberId ?? null, level: r.level ?? null, deliveredAt: r.deliveredAt ?? null })),
        nextRecipient: summary.nextRecipient ? { ...summary.nextRecipient, memberId: summary.nextRecipient.memberId ?? null } : null
    };
}

async function deliverAvailable(order, clan) {
    if (!equipmentOrder(order) || number(order.id) <= 0) return { delivered: 0, code: 'warehouse_delivery_not_required' };
    let delivered = 0;
    let lastCode = 'warehouse_no_stock';
    while (delivered < DELIVERY_BATCH_SIZE) {
        const delivery = await deliveryContext(order, clan);
        if (delivery.deliveredAmount >= number(order.amount)) {
            return { delivered, code: delivered > 0 ? 'clan_order_delivered' : 'goal_completed' };
        }
        if (delivery.warehouseAmount <= 0 || !delivery.nextRecipient?.memberId) {
            return { delivered, code: delivered > 0 ? 'clan_order_delivered' : delivery.status };
        }
        const state = await LifeState.findByCharacterId(delivery.nextRecipient.memberId);
        if (!state) return { delivered, code: 'no_equipment_beneficiary' };
        const copyIndex = delivery.deliveredAmount;
        const transfer = await Database.transferClanWarehouseToMember({
            clanId: clan.id,
            characterId: state.characterId,
            selfId: order.itemId,
            amount: 1,
            goalKey: `player-order:${number(order.id)}:delivery:${copyIndex}:${number(state.characterId)}`,
            expectedSimulationRevision: number(state.simulation?.revision)
        });
        lastCode = String(transfer?.code || 'warehouse_transfer_failed');
        if (!transfer?.ok) return { delivered, code: lastCode };
        invoke('GameServer/Bot/AI/BotClanChat').onWithdrawal(state, transfer);
        if (lastCode !== 'warehouse_withdraw_already_applied') {
            const refreshed = await LifeState.refreshInventory({
                ...state,
                simulation: {
                    ...(state.simulation || {}),
                    revision: number(transfer.simulationRevision, number(state.simulation?.revision))
                }
            }, { equip: true });
            await LifeState.upsertState(refreshed, 'clan_order_delivery');
            delivered += Math.max(0, number(transfer.amount));
        }
    }
    return { delivered, code: 'clan_order_delivered' };
}

function planFor(order, clan, progress, options = {}) {
    const orderAmount = number(order.amount);
    if (Math.max(0, orderAmount - progress) <= 0) return { kind: 'warehouse', reasonCode: 'goal_completed', selectedAt: Date.now() };
    const members = orderMembers(clan, order);
    const requested = STRATEGIES.includes(String(order.strategy)) ? String(order.strategy) : 'auto';
    const avoid = String(options.avoidPlan || '');
    let offer = options.offer || null;
    if (!offer && options.offer !== null && requested !== 'farm' && avoid !== 'market') {
        const { budget } = loadNative().clanSvcEqOrderOfferBudget(number(order.maxUnitPrice), number(order.budget), number(order.spent));
        if (budget > 0) {
            for (const m of marketMembers(clan, members)) {
                offer = memberOffer(LifeState.cachedState(m.characterId) || m, order.itemId, budget);
                if (offer) break;
            }
        }
    }
    let rawSources = [], selectedLevels = [], fallbackLevel = 1;
    if (requested !== 'market' && options.source !== null) {
        if (options.source) rawSources = [options.source];
        else {
            const state = memberState(clan, members);
            fallbackLevel = state.level;
            rawSources = GearAcquisitionPlanner.sourceForItem(order.itemId, SpotService.ensureIndexed(), state);
            selectedLevels = (clan?.members || []).filter((m) => members.includes(number(m.characterId ?? m.id))).map((m) => number(m.level));
        }
    }
    const out = loadNative().clanSvcEqOrderPlanFor({
        orderAmount, progress, strategy: requested, avoidPlan: avoid,
        orderMaxUnitPrice: number(order.maxUnitPrice), orderBudget: number(order.budget), orderSpent: number(order.spent),
        offerExplicitNull: options.offer === null, offerPrice: offer ? number(offer.price) : undefined,
        sourceExplicitNull: options.source === null,
        sources: rawSources.map((s) => ({
            npcId: number(s.npcId), npcName: String(s.npcName || ''),
            spotId: s.spotId ? String(s.spotId) : undefined, npcLevel: number(s.npcLevel || s.spotLevel)
        })),
        selectedLevels, fallbackLevel, nowMs: Date.now()
    });
    return out.kind === 'farm' ? { ...out, sourceSpotId: out.sourceSpotId ?? null } : out;
}

async function buildGoal(order, clan, options = {}) {
    const delivery = await deliveryContext(order, clan);
    const progress = delivery.deliveredAmount;
    const acquisitionProgress = delivery.kind === 'best_upgrade'
        ? Math.min(number(order.amount), progress + delivery.warehouseAmount)
        : progress;
    let plan = order.strategy === 'craft' && acquisitionProgress < number(order.amount)
        ? await OrderCrafting.planFor(order, clan, number(order.amount) - acquisitionProgress, options)
        : planFor(order, clan, acquisitionProgress, options);
    if (delivery.kind === 'best_upgrade' && progress < number(order.amount)) {
        if (!delivery.nextRecipient) {
            plan = { ...plan, kind: 'prepare', reasonCode: 'no_equipment_beneficiary', selectedAt: Date.now(),
                ...(plan.craft ? { craft: { ...plan.craft, stage: 'blocked' } } : {}) };
        } else if (acquisitionProgress >= number(order.amount)) {
            plan = { kind: 'prepare', reasonCode: 'warehouse_delivery_pending', selectedAt: Date.now(),
                ...(order.plan?.craft ? { craft: { ...order.plan.craft, stage: 'delivery' } } : {}) };
        }
    }
    plan.delivery = delivery;
    const completed = progress >= number(order.amount);
    const blocked = !completed && plan.kind === 'prepare' && plan.reasonCode !== 'warehouse_delivery_pending';
    return {
        type: 'item',
        ...(order.strategy === 'craft' ? { goalKey: `player-order:${order.id}:craft` } : {}),
        controlledBy: 'player',
        orderId: number(order.id) || null,
        orderRevision: number(order.revision) || null,
        target: {
            itemId: number(order.itemId),
            itemName: String(order.itemName || `Item ${order.itemId}`),
            ...(delivery.nextRecipient ? {
                memberId: delivery.nextRecipient.memberId,
                memberName: delivery.nextRecipient.memberName,
                memberLevel: delivery.nextRecipient.level
            } : {}),
            ...(plan.sourceId ? { npcId: plan.sourceId, npcName: plan.sourceName, sourceLevel: plan.sourceLevel } : {})
        },
        required: number(order.amount),
        progress: Math.min(number(order.amount), progress),
        plan,
        policy: {
            strategy: String(order.strategy || 'auto'),
            maxUnitPrice: number(order.maxUnitPrice),
            budget: number(order.budget),
            spent: number(order.spent)
        },
        assignedMemberIds: orderMembers(clan, order),
        partyId: null,
        catastrophicFailures: number(clan?.state?.goal?.catastrophicFailures),
        status: completed ? 'completed' : blocked ? 'blocked' : 'executing',
        reasonCodes: [plan.reasonCode].filter(Boolean),
        createdAt: number(order.id) > 0 && number(clan?.state?.goal?.orderId) === number(order.id)
            ? number(clan.state.goal.createdAt, Date.now())
            : Date.now(),
        updatedAt: Date.now()
    };
}

async function ensureMarketDemand(clanId, order, goal) {
    if (!['auto', 'market'].includes(String(order.strategy)) || goal.status === 'completed') return null;
    const warehouseAmount = goal.plan?.delivery?.kind === 'best_upgrade'
        ? number(goal.plan.delivery.warehouseAmount)
        : 0;
    const amount = Math.max(0, number(goal.required) - number(goal.progress) - warehouseAmount);
    const maxPrice = Math.max(1, number(order.maxUnitPrice));
    const goalKey = `player-order:${number(order.id)}:${number(order.itemId)}`;
    if (amount <= 0) {
        const fulfilled = await Database.upsertClanMarketDemand({
            clanId,
            itemId: order.itemId,
            amount: 1,
            maxPrice,
            goalKey,
            status: 'fulfilled'
        });
        if (fulfilled.ok) {
            await LifeState.syncClanMarketDemandSignal({
                clanId,
                itemId: order.itemId,
                amount: 1,
                maxPrice,
                goalKey,
                status: 'fulfilled'
            });
        }
        return fulfilled;
    }
    const demand = await Database.upsertClanMarketDemand({
        clanId,
        itemId: order.itemId,
        amount,
        maxPrice,
        goalKey,
        status: 'open'
    });
    if (demand.ok) {
        await LifeState.syncClanMarketDemandSignal({
            clanId,
            itemId: order.itemId,
            amount,
            maxPrice,
            goalKey,
            status: 'open'
        });
    }
    return demand;
}

async function create(clan, payload = {}, options = {}) {
    if (!clan || String(clan.state?.mode || '') !== 'player_managed') {
        return { ok: false, code: 'target_not_player_managed' };
    }
    const itemId = Number(payload.itemId);
    const item = itemSnapshot(itemTemplate(itemId));
    const strategy = String(payload.strategy || 'auto');
    const v = loadNative().clanSvcEqOrderValidateCreate({
        hasItem: Boolean(item), itemId: rawNum(payload.itemId), itemName: item?.itemName || '',
        itemPrice: item?.itemPrice || 0, amountRaw: rawNum(payload.amount), strategy,
        hasCraftRecipe: strategy === 'craft' && OrderCrafting.recipesForItem(itemId).length > 0,
        availableMemberIds: toIds(clan.state.memberIds || []), payloadMemberIds: toIds(payload.memberIds || []),
        maxUnitPriceRaw: rawNum(payload.maxUnitPrice), budgetRaw: rawNum(payload.budget)
    });
    if (!v.ok) return { ok: false, code: v.code };
    const draft = {
        id: 0, revision: 1, clanId: clan.id, kind: ORDER_KIND, status: 'active',
        itemId: v.itemId, itemName: v.itemName, amount: v.amount, strategy: v.strategy,
        maxUnitPrice: v.maxUnitPrice, budget: v.budget, spent: 0, memberIds: v.memberIds
    };
    const goal = await buildGoal(draft, clan, options);
    const created = await Database.createPlayerManagedClanOrder({
        ...draft,
        goal,
        actionType: actionTypeForGoal(goal)
    });
    if (!created.ok) return created;
    await LifeState.statesByIds(clan.state.memberIds);
    const nextGoal = { ...created.goal, orderId: created.order.id, orderRevision: created.order.revision };
    await ensureMarketDemand(clan.id, created.order, nextGoal);
    if (nextGoal.plan?.delivery?.kind === 'best_upgrade' && number(nextGoal.plan.delivery.warehouseAmount) > 0) {
        return syncProgress(clan, 0, 'clan_order_delivery');
    }
    return { ...created, goal: nextGoal };
}

async function current(clanId) {
    const rows = await Database.fetchPlayerManagedClanOrders({
        clanId,
        status: ['active', 'paused', 'blocked'],
        limit: 1
    });
    return rows[0] || null;
}

async function resolveClan(clan, options = {}) {
    if (!clan || String(clan.state?.mode || '') !== 'player_managed') {
        return { ok: true, skipped: true, reason: 'target_not_player_managed' };
    }
    const order = await current(clan.id);
    if (!order) return { ok: true, skipped: true, reason: 'player_order_missing', goal: null };
    if (order.status === 'paused') return { ok: true, skipped: true, reason: 'player_order_paused', goal: clan.state?.goal || null };
    const delivery = await deliverAvailable(order, clan);
    const goal = await buildGoal(order, clan, {
        ...options,
        avoidPlan: order.strategy === 'auto' && String(options.reasonCode || '') === 'market_no_offer'
            ? 'market'
            : options.avoidPlan
    });
    const updated = await Database.updatePlayerManagedClanOrderProgress({
        clanId: clan.id,
        orderId: order.id,
        expectedRevision: order.revision,
        goal,
        reasonCode: delivery.delivered > 0 ? 'clan_order_delivered' : options.reasonCode || ''
    });
    if (!updated.ok) return updated;
    await ensureMarketDemand(clan.id, updated.order, updated.goal);
    const assignment = order.strategy === 'craft' ? await OrderCrafting.assign(clan, updated.order, updated.goal) : null;
    return { ok: true, changed: order.strategy !== 'craft', assignment,
        order: updated.order, goal: updated.goal, reason: assignment?.code || updated.goal.plan?.reasonCode };
}

async function syncProgress(clan, spentDelta = 0, reasonCode = '', retry = 0) {
    const order = await current(clan.id);
    if (!order || order.status === 'paused') return { ok: false, code: 'clan_order_not_active' };
    const delivery = await deliverAvailable(order, clan);
    const goal = await buildGoal({ ...order, spent: number(order.spent) + Math.max(0, number(spentDelta)) }, clan);
    const updated = await Database.updatePlayerManagedClanOrderProgress({
        clanId: clan.id,
        orderId: order.id,
        expectedRevision: order.revision,
        goal,
        spentDelta,
        reasonCode: delivery.delivered > 0 ? 'clan_order_delivered' : reasonCode
    });
    if (updated.code === 'clan_order_revision_conflict' && retry < 2) {
        return syncProgress(clan, spentDelta, reasonCode, retry + 1);
    }
    if (updated.ok) await ensureMarketDemand(clan.id, updated.order, updated.goal);
    return updated;
}

function orderSettings(order) {
    return {
        itemId: number(order.itemId), amount: number(order.amount), strategy: String(order.strategy),
        maxUnitPrice: number(order.maxUnitPrice), budget: number(order.budget),
        memberIds: uniqueIds(Array.isArray(order.memberIds) ? order.memberIds : []),
        paused: order.paused === true || order.status === 'paused'
    };
}

async function edit(clan, orderId, payload = {}, options = {}) {
    if (!clan || clan.state?.mode !== 'player_managed') return { ok: false, code: 'target_not_player_managed' };
    const order = await current(clan.id);
    if (!order || number(order.id) !== number(orderId)) return { ok: false, code: 'clan_order_not_active' };
    const nextStrategy = String(payload.strategy ?? order.strategy), exp = payload.expectedSettings;
    const v = loadNative().clanSvcEqOrderValidateEdit({
        orderRevision: number(order.revision), orderItemId: number(order.itemId), orderAmount: number(order.amount),
        orderStrategy: String(order.strategy), orderMaxUnitPrice: number(order.maxUnitPrice),
        orderBudget: number(order.budget), orderSpent: number(order.spent),
        orderMemberIds: Array.isArray(order.memberIds) ? order.memberIds.map(Number) : [],
        orderPaused: order.paused === true || order.status === 'paused',
        itemPrice: payload.maxUnitPrice === null ? number(itemSnapshot(itemTemplate(order.itemId))?.itemPrice) : 0,
        payloadRevision: Number.isSafeInteger(payload.revision) ? payload.revision : NaN,
        expectedSettings: exp ? {
            itemId: number(exp.itemId), amount: number(exp.amount), strategy: String(exp.strategy),
            maxUnitPrice: number(exp.maxUnitPrice), budget: number(exp.budget),
            memberIds: Array.isArray(exp.memberIds) ? exp.memberIds.map(Number) : [],
            paused: exp.paused === true || exp.status === 'paused'
        } : undefined,
        payloadItemId: payload.itemId === undefined ? undefined : Number(payload.itemId),
        payloadAmount: Number(payload.amount ?? order.amount), payloadStrategy: nextStrategy,
        hasCraftRecipe: nextStrategy === 'craft' && OrderCrafting.recipesForItem(order.itemId).length > 0,
        payloadMaxUnitPriceIsNull: payload.maxUnitPrice === null,
        payloadMaxUnitPrice: Number(payload.maxUnitPrice ?? order.maxUnitPrice),
        payloadBudget: Number(payload.budget ?? order.budget),
        hasPayloadMemberIds: payload.memberIds !== undefined,
        payloadMemberIdsValidArray: Array.isArray(payload.memberIds) && payload.memberIds.every((id) => Number.isSafeInteger(id) && id > 0),
        payloadMemberIds: Array.isArray(payload.memberIds) ? payload.memberIds.map(Number) : [],
        availableMemberIds: Array.isArray(clan.state.memberIds) ? clan.state.memberIds.map(Number) : []
    });
    if (!v.ok) return { ok: false, code: v.code };
    const changes = { ...order, amount: v.amount, strategy: v.strategy, maxUnitPrice: v.maxUnitPrice, budget: v.budget, memberIds: v.memberIds };
    const goal = await buildGoal(changes, clan, options);
    const result = await Database.transitionPlayerManagedClanOrder({
        clanId: clan.id, orderId: order.id, expectedRevision: order.revision,
        transition: 'edit', changes, goal, actionType: actionTypeForGoal(goal), reasonCode: 'player_order_edit'
    });
    if (result.ok) await LifeState.statesByIds(clan.state.memberIds);
    if (result.ok && result.order.status !== 'paused') await ensureMarketDemand(clan.id, result.order, result.goal);
    return result;
}

async function transition(clan, transitionName, payload = {}, options = {}) {
    const order = await current(clan.id);
    if (!order) return { ok: false, code: 'clan_order_not_active' };
    if (transitionName === 'pause' || transitionName === 'cancel') {
        const result = await Database.transitionPlayerManagedClanOrder({
            clanId: clan.id,
            orderId: order.id,
            expectedRevision: payload.revision ?? null,
            transition: transitionName,
            reasonCode: `player_order_${transitionName}`
        });
        if (result.ok) await LifeState.statesByIds(clan.state.memberIds);
        return result;
    }
    const goal = await buildGoal(order, clan, {
        ...options,
        avoidPlan: transitionName === 'replan' && order.strategy === 'auto'
            ? String(clan.state?.goal?.plan?.kind || '')
            : ''
    });
    const result = await Database.transitionPlayerManagedClanOrder({
        clanId: clan.id,
        orderId: order.id,
        expectedRevision: payload.revision ?? null,
        transition: transitionName,
        goal,
        actionType: actionTypeForGoal(goal),
        reasonCode: `player_order_${transitionName}`
    });
    if (result.ok) await LifeState.statesByIds(clan.state.memberIds);
    if (result.ok) await ensureMarketDemand(clan.id, result.order, result.goal);
    return result;
}

module.exports = {
    ORDER_KIND,
    STRATEGIES,
    actionTypeForGoal,
    buildGoal,
    create,
    current,
    edit,
    itemSnapshot,
    itemTemplate,
    marketMembers,
    memberOffer,
    planFor,
    orderSettings,
    resolveClan,
    syncProgress,
    transition
};
