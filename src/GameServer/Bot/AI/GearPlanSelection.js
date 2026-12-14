const addon = require('../../../NativeAddon').createRequiredLoader([
    'botGearSelectHasInputProject',
    'botGearSelectUniqueCraftProjects',
    'botGearSelectWithoutRetainedTarget',
    'botGearSelectShouldResumeStoredStage',
    'botGearSelectDeferredWishDecision',
    'botGearSelectBridgePrepEligible',
    'botGearSelectMarketPrepEligible',
    'botGearSelectRetainedPrepMode',
    'botGearSelectPlanKey',
    'botGearSelectEvalPhase',
    'botGearSelectFinalizeRouteDecision'
])();
const GearAcquisitionPlanner = invoke('GameServer/Bot/AI/GearAcquisitionPlanner');
const OfferOrder = invoke('GameServer/Bot/Economy/OfferOrder');
const SpotIndex = invoke('GameServer/Bot/AI/SpotIndex');
const SpotRiskPolicy = invoke('GameServer/Bot/Population/SpotRiskPolicy');

const strOpt = (v) => (typeof v === 'string' ? v : undefined);
const keyStr = (v) => (v === undefined || v === null ? '' : String(v));

function hasInputProject(plan) {
    return addon.botGearSelectHasInputProject(
        Boolean(plan?.recipeId),
        strOpt(plan?.exchange?.kind),
        Boolean(plan?.combine)
    );
}

function collectChain(head) {
    const nodes = [], seen = new Set();
    let row = head;
    for (; row && !seen.has(row); row = row.inputPreparation) {
        seen.add(row);
        nodes.push(row);
    }
    return { nodes, hadCycle: Boolean(row) };
}

function rebuildChain(nodes, tail = null) {
    let result = tail;
    for (let i = nodes.length - 1; i >= 0; i--) {
        const rest = { ...nodes[i] };
        delete rest.inputPreparation;
        result = result ? { ...rest, inputPreparation: result } : rest;
    }
    return result;
}

function uniqueCraftProjects(plan) {
    if (!plan?.inputPreparation) return plan;
    const { nodes, hadCycle } = collectChain(plan);
    const meta = nodes.map((row) => ({
        selfId: Number(row.target?.selfId),
        slot: Number(row.target?.slot),
        hasRecipeId: Boolean(row.recipeId),
        exchangeKind: strOpt(row.exchange?.kind),
        hasCombine: Boolean(row.combine),
        strategy: strOpt(row.strategy),
        status: strOpt(row.status),
        reason: strOpt(row.reason),
        heldInputs: row.heldInputs
            ? Object.entries(row.heldInputs).map(([key, amount]) => ({ key, amount: Number(amount || 0) }))
            : undefined
    }));
    const res = addon.botGearSelectUniqueCraftProjects(meta, hadCycle);
    if (!res.changed) return plan;
    const kept = res.kept.map((k) => {
        const node = nodes[k.origIndex];
        if (!k.mergedHeld) return node;
        return { ...node, heldInputs: Object.fromEntries(k.mergedHeld.map((e) => [e.key, e.amount])) };
    });
    return rebuildChain(kept);
}

function withoutRetainedTarget(head, target) {
    if (!head) return null;
    const { nodes } = collectChain(head);
    const keptIndices = addon.botGearSelectWithoutRetainedTarget(
        nodes.map((row) => ({ selfId: Number(row.target?.selfId), slot: Number(row.target?.slot) })),
        Number(target?.selfId),
        Number(target?.slot)
    );
    return rebuildChain(keptIndices.map((i) => nodes[i]));
}

function deferredWishPlan(previousPlan, replanContext, state, timestamp = Date.now()) {
    const plan = { ...previousPlan, status: 'deferred', strategy: 'none', next: null, reason: 'wish_focus' };
    const preparing = state?.stats?.shotCraft?.preparing;
    const decision = addon.botGearSelectDeferredWishDecision({
        prevStatus: strOpt(previousPlan?.status),
        prevReason: strOpt(previousPlan?.reason),
        hasHeldInputs: Boolean(plan.heldInputs),
        hasState: Boolean(state),
        hasClanGoalId: Boolean(previousPlan?.clanGoal?.clanId),
        planTargetSelfId: Number(plan.target?.selfId),
        planTargetTruthy: Boolean(plan.target?.selfId),
        preparingGearTarget: Number(preparing?.gearTarget),
        hasPreparingGearInputs: Boolean(preparing?.gearInputs),
        preparingAt: Number(preparing?.at),
        timestamp: Number(timestamp),
        hasRecipeId: Boolean(plan.recipeId),
        exchangeKind: strOpt(plan.exchange?.kind),
        hasCombine: Boolean(plan.combine),
        prevHasRecoveryTargets: Boolean(previousPlan?.recoveryTargets),
        replanHasRecoveryTargets: Boolean(replanContext.recoveryTargets?.length),
        prevHasLevelingRecovery: Boolean(previousPlan?.levelingRecovery),
        replanHasLevelingRecovery: Boolean(replanContext.levelingRecovery)
    });
    if (decision.shouldRefreshHeld) {
        const Disposition = invoke('GameServer/Bot/Economy/ItemDisposition');
        const Warehouse = invoke('GameServer/Bot/Economy/PersonalWarehouseIndex');
        delete plan.heldInputs;
        const warehouse = Warehouse.ready() && Warehouse.hasItems(state) ? Object.values(Warehouse.inventory(state)) : [];
        const pooled = decision.shouldPoolWarehouse
            ? { ...state, inventory: require('../Economy/CraftWarehousePolicy').available(state, warehouse).combined }
            : state;
        const collected = Disposition.collectedEquipmentInputs(pooled, plan);
        plan.heldInputs = decision.hasProductionInputs
            ? Disposition.capDeferredInputs({ ...plan, heldInputs: preparing.gearInputs }, collected)
            : collected;
    }
    delete plan.economyInputKey;
    if (decision.keepRecoveryTargets) plan.recoveryTargets = replanContext.recoveryTargets;
    if (decision.deleteLevelingRecovery) delete plan.levelingRecovery;
    return uniqueCraftProjects(plan);
}

function withBridgeInputPreparation(state, previous, next, timestamp = Date.now()) {
    if (!next?.weaponBridge || !['active', 'deferred'].includes(next.status)) return next;
    const retained = previous?.recipeId || previous?.exchange || previous?.combine ? previous : previous?.inputPreparation;
    if (!retained?.target?.selfId || retained.reason === 'cancelled' || previous?.reason === 'cancelled'
        || GearAcquisitionPlanner.isClanOwnedPlan(retained)) return next;
    const Data = invoke('GameServer/DataCache'), Index = invoke('GameServer/Item/ItemTemplateIndex');
    const target = Index.find(Data.items, Number(retained.combine?.resultId || retained.target.selfId));
    const bridge = Index.find(Data.items, Number(next.combine?.resultId || next.target?.selfId));
    if (!target || !bridge || !addon.botGearSelectBridgePrepEligible(
        true, strOpt(next.status), true, strOpt(retained.reason), strOpt(previous?.reason),
        false, strOpt(target.etc?.rank), strOpt(bridge.etc?.rank)
    ) || !GearAcquisitionPlanner.considerable(target, state)
        || GearAcquisitionPlanner.equipmentTargetFulfilled(state, retained)) return next;
    const inputPreparation = deferredWishPlan({
        target: retained.target, exchange: retained.exchange, recipeId: retained.recipeId,
        materials: retained.materials, combine: retained.combine, heldInputs: retained.heldInputs,
        inputPreparation: withoutRetainedTarget(retained.inputPreparation, next.target),
        status: retained.status, reason: retained.reason
    }, {}, state, timestamp);
    const Disposition = invoke('GameServer/Bot/Economy/ItemDisposition');
    const proposed = { ...state, stats: { ...state.stats, equipmentPlan: { ...next, inputPreparation } } };
    return Object.keys(Disposition.retainedEquipmentAmounts(proposed)).length ? { ...next, inputPreparation } : next;
}

function withMarketCraftPreparation(state, previous, next, timestamp = Date.now()) {
    if (next?.strategy !== 'market' || next.status !== 'active') return next;
    const retained = hasInputProject(previous) && (['craft', 'luxury_exchange'].includes(previous.strategy)
        || previous.status === 'deferred' || previous.strategy === 'market' && previous.materials?.length)
        ? previous : previous?.inputPreparation;
    if (!addon.botGearSelectMarketPrepEligible(
        strOpt(next.strategy),
        strOpt(next.status),
        hasInputProject(retained),
        strOpt(retained?.reason),
        strOpt(previous?.reason),
        GearAcquisitionPlanner.isClanOwnedPlan(retained),
        Number(retained?.target?.selfId),
        Number(retained?.target?.slot),
        Number(next.target?.selfId),
        Number(next.target?.slot)
    )) return next;
    return { ...next, inputPreparation: deferredWishPlan(retained, {}, state, timestamp) };
}

function withRetainedCraftPreparation(state, previous, next, timestamp = Date.now()) {
    if (!next) return next;
    if (['complete', 'blocked'].includes(next.status)) {
        if (!previous?.inputPreparation && !next.inputPreparation) return next;
        const merged = rebuildChain(collectChain(next.inputPreparation).nodes, previous?.inputPreparation);
        return merged ? uniqueCraftProjects({ ...next, inputPreparation: merged }) : next;
    }
    if (!['active', 'deferred', 'component_ready', 'ready_to_craft'].includes(next.status)) return next;
    if (next.inputPreparation) return uniqueCraftProjects(next);
    const retained = hasInputProject(previous) ? previous : previous?.inputPreparation;
    const canWrap = hasInputProject(retained) && Number(retained.target?.selfId) > 0
        && retained.reason !== 'cancelled' && previous?.reason !== 'cancelled';
    if (!canWrap && !(Number(previous?.target?.selfId) > 0 && Number(previous?.target?.selfId) === Number(next.target?.selfId))) {
        return next;
    }
    const mode = addon.botGearSelectRetainedPrepMode({
        hasNext: true, nextStatus: strOpt(next.status), nextHasInputPreparation: false,
        prevSelfId: Number(previous?.target?.selfId), prevSlot: Number(previous?.target?.slot),
        nextSelfId: Number(next.target?.selfId), nextSlot: Number(next.target?.slot),
        retainedHasInputProject: canWrap,
        retainedIsClanOwned: canWrap ? GearAcquisitionPlanner.isClanOwnedPlan(retained) : false,
        retainedSelfId: Number(retained?.target?.selfId), retainedSlot: Number(retained?.target?.slot),
        retainedTargetTruthy: Boolean(retained?.target?.selfId),
        retainedReason: strOpt(retained?.reason), prevReason: strOpt(previous?.reason),
        retainedFulfilled: false, retainedStrategy: strOpt(retained?.strategy), retainedStatus: strOpt(retained?.status)
    });
    if (mode === 'reuse_older') {
        const older = withoutRetainedTarget(previous?.inputPreparation, next.target);
        return uniqueCraftProjects(older ? { ...next, inputPreparation: older } : next);
    }
    if (mode !== 'wrap_retained' || GearAcquisitionPlanner.equipmentTargetFulfilled(state, retained)) return next;
    const inputPreparation = deferredWishPlan({
        target: retained.target, recipeId: retained.recipeId, exchange: retained.exchange, combine: retained.combine,
        crystalPreparation: retained.crystalPreparation, materials: retained.materials,
        craftProviders: retained.craftProviders, componentRecipes: retained.componentRecipes,
        heldInputs: retained.heldInputs, inputPreparation: withoutRetainedTarget(retained.inputPreparation, next.target),
        status: retained.status, reason: retained.reason
    }, {}, state, timestamp);
    const usable = invoke('GameServer/Bot/Economy/ItemDisposition').equipmentInputPlan(state, inputPreparation);
    return uniqueCraftProjects(usable?.status === 'active' && hasInputProject(usable) ? { ...next, inputPreparation } : next);
}

function shouldResumeStoredStage(usable, economy) {
    const network = economy?.network;
    if (!network) return false;
    const activity = network.activity;
    if (activity === null) return true;
    if (!activity || String(activity.rootKey || '').startsWith('stock:') || activity.weaponBridge) return false;
    const focusKey = network.focus?.[0];
    if (!focusKey) return false;
    const Network = invoke('GameServer/Bot/Economy/WishNetwork');
    const focusWish = (network.queue || []).find((wish) => wish.key === focusKey);
    const focusTarget = Number(focusWish?.object?.itemId || Network.rootItem(focusKey));
    const focusSlot = Number(focusWish?.object?.slot || Network.rootSlot(focusKey));
    const focusPlan = focusWish?.plan || network.plans?.get?.(focusKey);
    if (!focusPlan?.awaitingIncoming || focusPlan.executable) return false;
    const itemKey = focusTarget > 0 ? `item:${focusTarget}` : null;
    const stageKind = focusPlan.kind
        || focusPlan.requirements?.find((row) => row?.key === itemKey)?.plan?.kind
        || focusPlan.requirements?.[0]?.plan?.kind
        || (itemKey ? network.plans?.get?.(itemKey)?.kind : undefined);
    return addon.botGearSelectShouldResumeStoredStage({
        hasNetwork: true, activityIsNull: false, hasActivity: true,
        rootKeyStartsWithStock: false, activityWeaponBridge: false, hasFocusKey: true,
        focusTarget, usableSelfId: Number(usable.target?.selfId),
        focusSlot, usableSlot: Number(usable.target?.slot),
        hasFocusWish: Boolean(focusWish), focusWishFunded: Boolean(focusWish?.funded),
        focusCost: Number(network.focus?.[2] || 0),
        awaitingIncoming: true, executable: false, stageKind: strOpt(stageKind)
    });
}

function deferredAcquisitionPlan(state, previous, economy, replanContext = {}, timestamp = Date.now()) {
    if (previous?.reason === 'cancelled') return { ...previous, status: 'deferred', strategy: 'none', next: null };
    const paused = deferredWishPlan(previous, replanContext, state, timestamp);
    const usable = invoke('GameServer/Bot/Economy/ItemDisposition').equipmentInputPlan(state, paused);
    if (hasInputProject(usable) && usable.status === 'active' && shouldResumeStoredStage(usable, economy)) {
        const Warehouse = invoke('GameServer/Bot/Economy/PersonalWarehouseIndex');
        if (Warehouse.ready() && Warehouse.hasItems(state)) {
            const resumed = { ...usable };
            delete resumed.reason;
            const ready = require('../Economy/CraftWarehousePolicy').stage(
                { ...state, stats: { ...state.stats, equipmentPlan: resumed } }, Object.values(Warehouse.inventory(state)));
            if (ready?.requests.length) return resumed;
        }
    }
    if (hasInputProject(usable) && usable.status === 'active' || paused.inputPreparation) return paused;
    const keys = new Set([...(economy.network?.queue || []).map((row) => row.key), ...(economy.projection?.roots || [])]);
    const Providers = invoke('GameServer/Bot/Economy/WishProviders');
    const owned = economy.board?.ownerLines?.(Number(state.characterId)) || [];
    const stockState = owned.length ? invoke('GameServer/Bot/Economy/MarketListingPolicy').ownSaleInputs(state, owned).state : state;
    for (const key of keys) {
        if (!/^power:\d+:\d+$/.test(key)) continue;
        const candidate = Providers.personalCraftPlan(state, economy, { wishKey: key });
        if (!candidate || candidate.clanGoal || GearAcquisitionPlanner.equipmentTargetFulfilled(state, candidate)) continue;
        const project = deferredWishPlan(candidate, replanContext, stockState, timestamp);
        if (Object.values(project.heldInputs || {}).some((amount) => amount > 0)) return project;
    }
    return paused;
}

function selectAcquisitionPlan(state, previousPlan, options = {}) {
    const selection = select(state, previousPlan, options);
    return { ...selection, acquisitionPlan: withRoutedSource(state, selection.acquisitionPlan,
        options.spots || [], options.timestamp ?? Date.now()) };
}

function withRoutedSource(state, plan, spots, timestamp) {
    const spotId = plan?.status === 'active' && plan.next?.spotId != null
        && GearAcquisitionPlanner.isPlanSourceViableForState(state, plan, { spots, timestamp }) ? String(plan.next.spotId) : undefined;
    if (!plan || plan.routedSpotId === spotId) return plan;
    const next = { ...plan, routedSpotId: spotId };
    if (spotId === undefined) delete next.routedSpotId;
    return next;
}

function select(state, previousPlan, { spots = [], timestamp = Date.now(), planningOptions = {}, preparedEconomy = null, preparedReplanContext = null } = {}) {
    if (previousPlan?.economyInputKey !== undefined) { previousPlan = { ...previousPlan }; delete previousPlan.economyInputKey; }
    const economy = preparedEconomy || invoke('GameServer/Bot/Economy/EconomyContext').forState(state, {
        spots, timestamp, board: planningOptions.board, buyOrderEscrow: planningOptions.buyOrderEscrow, caller: 'gear_plan'
    });
    const preparedAcquisition = invoke('GameServer/Bot/Economy/WishProviders').personalCraftPlan(state, economy);
    const lockedClan = GearAcquisitionPlanner.isClanOwnedPlan(previousPlan)
        && GearAcquisitionPlanner.clanGoalPlanLocked(state, previousPlan);
    if (!lockedClan && (['luxury_exchange', 'craft'].includes(preparedAcquisition?.strategy) || preparedAcquisition?.combine?.type === 'dual_sword')) return {
        acquisitionPlan: withRetainedCraftPreparation(state, previousPlan, { ...preparedAcquisition,
            ...(previousPlan?.clanGoal && Number(previousPlan.target?.selfId) === Number(preparedAcquisition.target?.selfId)
                ? { clanGoal: previousPlan.clanGoal } : {}) }, timestamp), replanContext: {}, reusablePartyRequest: false, economy };
    const chosen = economy.network.queue.find((wish) => wish.key === economy.network.activity?.rootKey)
        || economy.network.queue.find((wish) => wish.key === economy.network.focus?.[0]);
    const wishTargetId = chosen?.object?.slot ? chosen.object.itemId : null;
    const activity = economy.network.activity;
    const activeGear = wishTargetId && activity?.rootKey === chosen.key
        && ['hunting', 'shopping', 'crafting'].includes(activity.activity) && !activity.funding;
    if (!activeGear && !GearAcquisitionPlanner.isClanOwnedPlan(previousPlan)) {
        const replanContext = preparedReplanContext || GearAcquisitionPlanner.replanContextFor(state, previousPlan, timestamp);
        return { acquisitionPlan: deferredAcquisitionPlan(state, previousPlan, economy, replanContext, timestamp),
            replanContext, reusablePartyRequest: false, economy };
    }
    state = { ...state, stats: { ...state.stats, ...economy.statsPacket } };
    const replanContext = preparedReplanContext || GearAcquisitionPlanner.replanContextFor(state, previousPlan, timestamp);
    const { key, planKey } = addon.botGearSelectPlanKey({
        level: keyStr(state.level),
        classId: keyStr(state.stats?.classId),
        bagRows: Object.values(state.inventory || {}).filter((row) => row.equipped || row.equippedCount)
            .map((row) => [row.selfId, row.enchant, row.slot].join(':')),
        materials: (previousPlan?.materials || []).map((row) => ({
            selfId: keyStr(row.selfId), reqAmount: Number(row.amount), invAmount: Number(state.inventory?.[row.selfId]?.amount || 0)
        })),
        wishTargetId: keyStr(wishTargetId),
        chosenFunded: keyStr(chosen?.funded),
        activityKey: keyStr(activity?.key),
        prevStatus: keyStr(previousPlan?.status),
        prevFailures: keyStr(previousPlan?.acquisitionProgress?.failures),
        prevTargetSelfId: keyStr(previousPlan?.target?.selfId),
        partyRequestStatus: keyStr(state.stats?.partyRequest?.status),
        clanOrderRevision: keyStr(state.stats?.clanEquipmentOrder?.revision),
        replanContextJson: JSON.stringify(replanContext)
    });
    const held = economy.gearPlanMemo;
    if (held?.key === key && held.spots === spots && replanContext.routeCurrent
        && !replanContext.failure && !replanContext.invalidSource
        && GearAcquisitionPlanner.isPlanSourceViableForState(state, previousPlan, { spots, timestamp })) {
        return { ...held.result, replanContext,
            acquisitionPlan: GearAcquisitionPlanner.finalizePlan(state, previousPlan,
                previousPlan || held.result.acquisitionPlan, replanContext, timestamp), economy };
    }
    const excludedSpotIds = SpotRiskPolicy.excludedSpotIdsForStates([state], timestamp);
    const origin = OfferOrder.farmingOrigin(state, (spotId) => SpotIndex.spotById(spots, spotId));
    const clanRaidPlan = GearAcquisitionPlanner.isClanOwnedPlan(previousPlan) && previousPlan?.next?.sourceKind === 'raid';
    const planOptions = { ...planningOptions, excludedSpotIds, origin, wishTargetId, wishSlot: Number(chosen?.object?.slot),
        ...(clanRaidPlan ? { allowRaidSources: true } : {}) };
    const bridge = !GearAcquisitionPlanner.combatReadiness(state).hasWeapon
        ? GearAcquisitionPlanner.npcEquipmentBridgePlan(state, planOptions) : null;
    const weaponBridgePlan = bridge && !GearAcquisitionPlanner.clanPlanKeptAgainst(
        state.stats?.equipmentPlan === previousPlan ? state : { ...state, stats: { ...state.stats, equipmentPlan: previousPlan } },
        bridge) ? bridge : null;
    const clanGoalLocked = !weaponBridgePlan && GearAcquisitionPlanner.clanGoalPlanLocked(state, previousPlan);
    const finishedOffer = !weaponBridgePlan && !clanGoalLocked && previousPlan?.strategy === 'craft'
        && ['active', 'component_ready'].includes(previousPlan.status)
        ? GearAcquisitionPlanner.fundedMarketPlanForTarget(state, previousPlan.target?.selfId, planOptions) : null;
    const availabilitySource = !replanContext.failure && previousPlan?.status === 'active'
        && ['direct_drop', 'craft'].includes(previousPlan.strategy)
        ? GearAcquisitionPlanner.bestSourceForPlan(state, previousPlan, spots, { excludedSpotIds, allowRaidSources: clanRaidPlan }) : null;
    const phase = addon.botGearSelectEvalPhase({
        hasWeaponBridge: Boolean(weaponBridgePlan),
        clanGoalLocked,
        hasFinishedOffer: Boolean(finishedOffer),
        hasAvailabilitySource: Boolean(availabilitySource),
        availSpotId: String(availabilitySource?.spotId || ''),
        prevNextSpotId: String(previousPlan?.next?.spotId || ''),
        availNpcId: Number(availabilitySource?.npcId || 0),
        prevNextNpcId: Number(previousPlan?.next?.npcId || 0),
        prevStatus: strOpt(previousPlan?.status),
        prevStrategy: strOpt(previousPlan?.strategy),
        hasParty: Boolean(state.party?.partyId),
        prevHasNext: Boolean(previousPlan?.next),
        routeCurrent: Boolean(replanContext.routeCurrent),
        hasFailure: Boolean(replanContext.failure),
        partyRequestStatus: strOpt(state.stats?.partyRequest?.status),
        partyRequestPlanKey: Number(state.stats?.partyRequest?.planKey),
        planKey
    });
    const availabilityPlan = phase.availabilityMode === 'bridge' ? weaponBridgePlan
        : phase.availabilityMode === 'finished_offer' ? finishedOffer
        : phase.availabilityMode === 'blocked_replacement' ? GearAcquisitionPlanner.replacementPlanFor(state, previousPlan, spots, { ...replanContext, ...planOptions })
        : phase.availabilityMode === 'retarget' ? GearAcquisitionPlanner.retargetPlanSource(state, previousPlan, availabilitySource)
        : phase.availabilityMode === 'active_replacement' ? GearAcquisitionPlanner.replacementPlanFor(state, previousPlan, spots, { ...replanContext, ...planOptions, finishedOfferChecked: previousPlan.strategy === 'craft' })
        : null;
    const reusablePartyRequest = phase.reusableBase && !(phase.needMarketCheckForReusable
        && GearAcquisitionPlanner.fundedMarketPlanForTarget(state, previousPlan.target?.selfId, planOptions));
    const upgradedPlan = availabilityPlan || (reusablePartyRequest || clanGoalLocked
        ? previousPlan : GearAcquisitionPlanner.planFor(state, { spots, ...replanContext, ...planOptions }));
    const previousRefresh = previousPlan?.recipeId && !reusablePartyRequest && !clanGoalLocked
        ? GearAcquisitionPlanner.planFor(state, { spots, recipeId: previousPlan.recipeId, ...replanContext, ...planOptions }) : null;
    const rawPlan = GearAcquisitionPlanner.shouldFinishPreviousPlan(previousPlan, previousRefresh)
        ? { ...previousRefresh, finishBeforeUpgrade: true } : upgradedPlan;
    const fin = addon.botGearSelectFinalizeRouteDecision(Boolean(weaponBridgePlan), clanGoalLocked, phase.availabilityRouteChanged, reusablePartyRequest);
    const finalizedPlan = fin.preservePreviousPlan ? previousPlan : GearAcquisitionPlanner.finalizePlan(
        state, previousPlan, rawPlan, fin.allowClanGoalReplan ? { ...replanContext, allowClanGoalReplan: true } : replanContext, timestamp);
    const retainedInputs = previousPlan?.crystalPreparation && ['complete', 'blocked'].includes(finalizedPlan.status)
        && !GearAcquisitionPlanner.equipmentTargetFulfilled(state, previousPlan)
        && GearAcquisitionPlanner.acquisitionTargetAllowed(state, previousPlan)
        && (previousPlan.materials || []).some((row) => Number(state.inventory?.[row.selfId]?.amount || 0) > 0);
    const acquisitionPlan = retainedInputs ? deferredWishPlan(previousPlan, replanContext, state, timestamp)
        : withRetainedCraftPreparation(state, previousPlan, withMarketCraftPreparation(state, previousPlan, withBridgeInputPreparation(state, previousPlan, {
            ...finalizedPlan,
            ...(finalizedPlan.target?.selfId === wishTargetId ? { target: { ...finalizedPlan.target, slot: Number(chosen.object.slot) } } : {})
        }, timestamp), timestamp), timestamp);
    const result = { acquisitionPlan: { ...acquisitionPlan }, replanContext, reusablePartyRequest, planKey };
    economy.gearPlanMemo = { key, spots, result };
    return { ...result, economy };
}

module.exports = { selectAcquisitionPlan, withRoutedSource, deferredWishPlan, deferredAcquisitionPlan, withBridgeInputPreparation, withMarketCraftPreparation, withRetainedCraftPreparation, uniqueCraftProjects };
