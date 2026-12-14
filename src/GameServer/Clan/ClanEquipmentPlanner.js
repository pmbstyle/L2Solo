// Pure equipment calculation shared by the main-thread harnesses and the worker.
const loadNative = require('../../NativeAddon').createRequiredLoader([
    'clanEquipPlannerBudget', 'clanEquipPlannerOverlayMaterials',
    'clanEquipPlannerKeepPlannedTown', 'clanEquipPlannerRetainedRecipe', 'clanEquipPlannerRouteContext',
    'clanEquipPlannerMarketAffordable', 'clanEquipPlannerTargetMatches'
]);
const GearAcquisitionPlanner = invoke('GameServer/Bot/AI/GearAcquisitionPlanner');
const PurchaseFunding = invoke('GameServer/Bot/Economy/PurchaseFunding');
const Policy = require('./ClanEquipmentPolicy');
const Config = require('./ClanSimulationConfig');
const Crafting = require('./ClanCraftingPolicy');
const PersonalWarehouse = invoke('GameServer/Bot/Economy/PersonalWarehouseIndex');
const number = (value, fallback = 0) => Number.isFinite(Number(value)) ? Number(value) : fallback;
const optStr = (value) => (value === undefined || value === null ? undefined : String(value));
const optNum = (value) => (value === undefined || value === null ? undefined : Number(value));
const packWarehouse = (rows = []) => (rows || []).map((r) => ({
    selfId: number(r?.selfId), name: optStr(r?.name), amount: number(r?.amount), reservedAmount: number(r?.reservedAmount)
}));

function plannerState(member) {
    return {
        ...member,
        characterId: number(member.characterId ?? member.id),
        name: member.name || member.memberName || '',
        stats: { ...(member.stats || {}) },
        inventory: { ...(member.inventory || {}) },
        adena: number(member.adena || member.inventory?.['57']?.amount),
        currentRegion: member.currentRegion || null,
        party: { partyId: member.partyId || null }
    };
}

function clanBudget(state, options = {}) {
    return loadNative().clanEquipPlannerBudget(PurchaseFunding.spendable(state, 0, { upperBound: true }), number(options.clanShare));
}

function overlayWarehouseMaterials(state, plan, warehouseRows = []) {
    const added = loadNative().clanEquipPlannerOverlayMaterials(
        Object.entries(state.inventory || {}).map(([k, e]) => ({ selfId: number(e?.selfId ?? k), name: optStr(e?.name), amount: number(e?.amount) })),
        optStr(plan?.strategy), number(plan?.recipeId),
        (plan?.materials || []).map((m) => ({ selfId: number(m?.selfId), missing: number(m?.missing) })),
        packWarehouse(warehouseRows)
    );
    if (!added.length) return { state, materials: [] };
    const inventory = { ...(state.inventory || {}) };
    const materials = [];
    for (const item of added) {
        inventory[String(item.selfId)] = { ...(inventory[String(item.selfId)] || {}), selfId: item.selfId, name: item.resolvedName, amount: item.newInventoryAmount };
        materials.push({ selfId: item.selfId, amount: item.amount });
    }
    return { state: { ...state, inventory }, materials };
}

function keepPlannedTown(planned, current) {
    const town = loadNative().clanEquipPlannerKeepPlannedTown(
        optStr(planned?.town), optStr(planned?.sourceType), Number(planned?.price), optStr(current?.sourceType), Number(current?.price)
    );
    return town ? { ...current, town } : current;
}

function calculateRoute(member, spots = [], warehouseRows = [], options = {}) {
    const planningMember = options.ignoreExistingPlan ? { ...member, stats: { ...(member?.stats || {}), equipmentPlan: undefined } } : member;
    const state = plannerState(planningMember);
    const retained = Policy.isAcquisitionPlan(planningMember?.stats?.equipmentPlan) ? planningMember.stats.equipmentPlan : null;
    const existing = GearAcquisitionPlanner.acquisitionTargetAllowed(state, retained) ? retained : null;
    const ctx = loadNative().clanEquipPlannerRouteContext({
        memberLevel: number(member?.level), levelGap: number(Config.operationMaxTargetLevelGap),
        spendable: PurchaseFunding.spendable(state, 0, { upperBound: true }), clanShare: number(options.clanShare),
        optMaxExpectedKills: optNum(options.maxExpectedKills) ?? NaN, defaultMaxExpectedKills: number(Config.equipmentMaxExpectedKills),
        hasExisting: Boolean(existing), existingStrategy: optStr(existing?.strategy), existingStatus: optStr(existing?.status),
        existingGrade: optStr(existing?.grade), existingTargetSelfId: number(existing?.target?.selfId),
        existingRateModelVersion: Number(existing?.rateModelVersion || 0), existingRateProfileSignature: optStr(existing?.rateProfileSignature || ''),
        currentRateModelVersion: Number(GearAcquisitionPlanner.RATE_MODEL_VERSION),
        currentRateProfileSignature: String(GearAcquisitionPlanner.rateProfileSignature()),
        excludedTargetIds: (options.excludedTargetIds || []).map(number)
    });
    const plannerOptions = {
        spots,
        ...(options.strategicTarget ? { wishTargetId: Number(options.strategicTarget.itemId), wishSlot: Number(options.strategicTarget.slot) } : {}),
        clanCrafting: true, craftRecipes: options.craftRecipes, craftProviders: options.craftProviders,
        ...(options.recipeId ? { recipeId: options.recipeId } : {}),
        allowedRecipeIds: options.allowedRecipeIds ? new Set(options.allowedRecipeIds) : undefined,
        maxExpectedKills: ctx.maxExpectedKills, maxSourceLevel: ctx.maxSourceLevel, maxMarketPrice: ctx.maxMarketPrice,
        spoilCapable: options.spoilCapable === true,
        ...(Array.isArray(options.spoilProviders) ? {
            spoilProviders: options.spoilProviders,
            sourceAllowed: Object.assign((source) =>
                require('../Bot/Population/ClanEquipmentPartyPolicy').spoilSourceAllowed(options.spoilProviders, source),
            { __spoilProviders: options.spoilProviders })
        } : {}),
        allowRaidSources: options.allowRaidSources === true,
        ...(options.excludedTargetIds ? { excludedTargetIds: options.excludedTargetIds } : {})
    };
    const clearPlan = { ...state, stats: { ...state.stats, equipmentPlan: undefined } };
    const overlayCraft = (targetPlan) => {
        const overlay = overlayWarehouseMaterials(state, targetPlan, warehouseRows);
        return overlay.materials.length ? { ...targetPlan, warehouseMaterials: overlay.materials } : targetPlan;
    };
    try {
        if (existing?.strategy === 'market') {
            const current = GearAcquisitionPlanner.marketPlanForTarget(state, number(existing.target?.selfId), plannerOptions);
            return current ? {
                ...existing, market: keepPlannedTown(existing.market, current.market),
                expectedKills: current.expectedKills, expectedEffort: current.expectedEffort ?? current.expectedKills,
                rateModelVersion: GearAcquisitionPlanner.RATE_MODEL_VERSION, rateProfileSignature: GearAcquisitionPlanner.rateProfileSignature()
            } : GearAcquisitionPlanner.planFor(clearPlan, plannerOptions);
        }
        if (ctx.shouldTryCraftUpgrade) {
            const crafted = GearAcquisitionPlanner.planFor(state, { ...plannerOptions, wishTargetId: number(existing.target?.selfId), wishSlot: number(existing.target?.slot) });
            if (crafted?.strategy === 'craft' && Policy.isAcquisitionPlan(crafted)) return crafted;
        }
        if (ctx.shouldReplanStaleDirectDrop) {
            const overBudget = !GearAcquisitionPlanner.withinExpectedKillLimit(existing, plannerOptions.maxExpectedKills);
            return GearAcquisitionPlanner.planFor(clearPlan, {
                ...plannerOptions, ...(overBudget && number(existing.target?.selfId) ? { excludedTargetIds: ctx.excludedWithTarget } : {})
            });
        }
        if (ctx.isBlocked) return GearAcquisitionPlanner.planFor(state, { ...plannerOptions, excludedTargetIds: ctx.excludedWithTargetNonZero });
        if (ctx.isActiveRoutable) {
            const source = ctx.targetExcluded ? null : GearAcquisitionPlanner.bestSourceForPlan(state, existing, spots, plannerOptions);
            if (source) {
                const routed = GearAcquisitionPlanner.retargetPlanSource(state, existing, source);
                if (!GearAcquisitionPlanner.withinExpectedKillLimit(routed, plannerOptions.maxExpectedKills)) {
                    return GearAcquisitionPlanner.planFor(state, { ...plannerOptions, excludedTargetIds: ctx.excludedWithTargetNonZero });
                }
                return existing.strategy === 'craft' ? overlayCraft(routed) : routed;
            }
            if (!ctx.targetExcluded && existing.strategy === 'craft' && number(existing.recipeId)) {
                const overlay = overlayWarehouseMaterials(state, existing, warehouseRows);
                const refreshed = GearAcquisitionPlanner.planFor(overlay.state, { ...plannerOptions, recipeId: number(existing.recipeId) });
                if (['active', 'ready_to_craft', 'component_ready'].includes(refreshed?.status)) {
                    return overlay.materials.length ? { ...refreshed, warehouseMaterials: overlay.materials } : refreshed;
                }
            }
            return GearAcquisitionPlanner.planFor(state, { ...plannerOptions, excludedTargetIds: ctx.excludedWithTarget });
        }
        if (existing && require('../Bot/AI/EquipmentAcquisitionProgress').componentAcquired(state, existing)) {
            return GearAcquisitionPlanner.planFor(state, plannerOptions);
        }
        if (existing && GearAcquisitionPlanner.clanGoalPlanLocked(planningMember, existing)) return existing;
        if (existing && existing.strategy !== 'craft') return existing;
        const initial = existing || GearAcquisitionPlanner.planFor(state, plannerOptions);
        if (initial?.strategy !== 'craft' || !number(initial.recipeId)) return initial;
        const overlay = overlayWarehouseMaterials(state, initial, warehouseRows);
        if (!overlay.materials.length) return initial;
        return { ...GearAcquisitionPlanner.planFor(overlay.state, { ...plannerOptions, recipeId: number(initial.recipeId) }), warehouseMaterials: overlay.materials };
    } catch (error) {
        if (options.throwOnError) throw error;
        return { status: 'blocked', reason: 'gear_planner_unavailable', strategy: 'none', target: null };
    }
}

function calculate(member, spots = [], warehouseRows = [], options = {}) {
    const plan = calculateRoute(member, spots, warehouseRows, options);
    if (plan?.strategy !== 'market') return plan;
    if (loadNative().clanEquipPlannerMarketAffordable(optStr(plan?.strategy), optNum(plan?.bridgeCost), optNum(plan?.market?.price), clanBudget(plannerState(member), options))) {
        return plan;
    }
    return { status: 'blocked', reason: 'clan_market_unfunded', strategy: 'none', target: null };
}

function planForMember(member, spots = [], warehouseRows = [], options = {}) {
    const inventory = member.inventory || {};
    const pooled = Crafting.stockInventory(inventory, warehouseRows);
    const previous = member.stats?.equipmentPlan;
    const state = { ...member, inventory: pooled, stats: { ...(member.stats || {}) } };
    const target = options.strategicTarget;
    const matchesTarget = loadNative().clanEquipPlannerTargetMatches(
        Boolean(target), Number(target?.itemId), Number(target?.slot), Number(previous?.target?.selfId), Number(previous?.target?.slot)
    );
    if (previous?.strategy === 'craft' || !matchesTarget) delete state.stats.equipmentPlan;
    const oldRecipeId = Number(previous?.recipeId || 0);
    const oldProvider = options.craftProviders?.[oldRecipeId];
    const oldRecipe = oldProvider && !oldProvider.known && Crafting.resolveRecipe(oldRecipeId);
    const retainedRecipe = loadNative().clanEquipPlannerRetainedRecipe({
        previousStrategy: optStr(previous?.strategy), previousStatus: optStr(previous?.status),
        previousRecipeId: oldRecipeId, previousTargetSelfId: Number(previous?.target?.selfId), previousTargetSlot: Number(previous?.target?.slot),
        ignoreExistingPlan: Boolean(options.ignoreExistingPlan), hasStrategicTarget: Boolean(target),
        strategicItemId: Number(target?.itemId), strategicSlot: Number(target?.slot),
        allowedRecipeIds: options.allowedRecipeIds ? [...options.allowedRecipeIds].map(Number) : undefined,
        craftRecipes: options.craftRecipes ? options.craftRecipes.map((r) => ({ recipeId: Number(r.recipeId), productId: Number(r.productId) })) : undefined,
        craftProviders: Object.entries(options.craftProviders || {}).filter(([, p]) => Boolean(p)).map(([k, p]) => ({
            recipeId: Number(k), known: Boolean(p.known), publicStation: Boolean(p.publicStation)
        })),
        oldRecipeProductId: oldRecipe ? Number(oldRecipe.productId) : undefined,
        acquisitionTargetAllowed: Boolean(previous?.strategy === 'craft' && GearAcquisitionPlanner.acquisitionTargetAllowed(state, previous)),
        excludedTargetIds: (options.excludedTargetIds || []).map(Number)
    }) ?? null;
    const plan = calculate(state, spots, [], { ...options, recipeId: retainedRecipe });
    if (!loadNative().clanEquipPlannerTargetMatches(Boolean(target), Number(target?.itemId), Number(target?.slot), Number(plan?.target?.selfId), Number(plan?.target?.slot))) {
        return { status: 'blocked', reason: 'clan_target_unavailable', strategy: 'none', target: null };
    }
    if (plan?.strategy !== 'craft') return plan;
    const providers = {}, componentRecipes = {}, recipes = invoke('GameServer/Items/C4RecipeItems');
    const byProduct = new Map((options.craftRecipes || []).map((recipe) => [Number(recipe.productId), recipe]));
    const visit = (recipe, seen = new Set()) => {
        if (!recipe || seen.has(recipe.recipeId)) return;
        seen.add(recipe.recipeId);
        if (options.craftProviders?.[recipe.recipeId]) providers[recipe.recipeId] = options.craftProviders[recipe.recipeId];
        for (const material of recipe.materials || []) {
            const child = byProduct.get(Number(material.selfId)) || recipes.resolveByProductId(material.selfId);
            if (child) { componentRecipes[material.selfId] = child.recipeId; visit(child, seen); }
        }
    };
    visit(Crafting.resolveRecipe(plan.recipeId));
    plan.craftProviders = providers;
    plan.componentRecipes = componentRecipes;
    return {
        ...plan,
        warehouseMaterials: Crafting.warehouseMaterials(plan, inventory, warehouseRows, PersonalWarehouse.inventory(member)),
        ...(Object.keys(providers).length ? { craftProviders: providers } : {})
    };
}

module.exports = { planForMember };
