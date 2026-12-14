'use strict';

const loadNative = require('../../NativeAddon').createRequiredLoader([
    'clanRosterDemandHashJson', 'clanRosterDemandMemberFingerprint', 'clanRosterDemandOwnFingerprint', 'clanRosterDemandOwnJoinFingerprint',
    'clanRosterDemandOwnerSection', 'clanRosterDemandSourceFingerprint', 'clanRosterDemandGoalFingerprint', 'clanRosterDemandScanSources',
    'clanRosterDemandScanKeyForSources', 'clanRosterDemandNeededKinds', 'clanRosterDemandProofRow', 'clanRosterDemandEconomicRequirements',
    'clanRosterDemandEconomicRequestBounds', 'clanRosterDemandOwnedSpoilIndices', 'clanRosterDemandSelectCrafter', 'clanRosterDemandEconomicKnowledgeHash',
    'clanRosterDemandEconomicFingerprint', 'clanRosterDemandEconomicSourceCurrent', 'clanRosterDemandOwnAvailableIndices',
    'clanRosterDemandBuildEconomicTeam', 'clanRosterDemandRetainedEconomicProspects', 'clanRosterDemandPreparePreflight',
    'clanRosterDemandPrepareSelectProspects', 'clanRosterDemandPrepareAggregateRequests', 'clanRosterDemandBuildDemandMeta',
    'clanRosterDemandIsActiveDemand', 'clanRosterDemandIntakeContext'
]);

const Raid = require('./ClanRaidPolicy'), Capabilities = require('./ClanCandidateCapabilities');
const Recipes = invoke('GameServer/Items/C4RecipeItems'), Gear = invoke('GameServer/Bot/AI/GearAcquisitionPlanner');
const Data = invoke('GameServer/DataCache'), RecipeItems = require('../Item/ItemTemplateIndex');

const id = member => Number(member?.characterId ?? member?.id);
const optStr = v => (v === undefined || v === null ? undefined : String(v));
const optNum = v => (v === undefined || v === null ? undefined : Number(v));
const optBool = v => (v === undefined || v === null ? undefined : Boolean(v));
const jsonOr = (v, fallback) => (v === undefined ? fallback : JSON.stringify(v));
const hash = value => loadNative().clanRosterDemandHashJson(JSON.stringify(value));

function memberInput(member = {}) {
    const combat = member.stats?.coldCombat || {}, obj = member.stats?.clanPartyObjective;
    const skipSkills = ['tree', 'unresolved'].includes(combat.skillSource);
    return {
        id: id(member), classId: Number(member.classId ?? member.stats?.classId ?? 0), level: Number(member.level),
        clanId: Number(member.clanId ?? member.stats?.clanId ?? 0), phase: optStr(member.phase),
        partyId: optStr(member.partyId || member.party?.partyId || null), activity: optStr(member.activity), spotId: optStr(member.spotId),
        recruitmentReserved: Boolean(member.recruitmentReserved || member.stats?.tradeMeeting),
        playerPartyTakeover: Boolean(member.stats?.playerPartyTakeover), clanHuntBackoffsJson: jsonOr(member.stats?.clanHuntBackoffs || [], '[]'),
        objective: obj ? { reason: optStr(obj.reason), sourceKind: optStr(obj.sourceKind), raidBoss: optBool(obj.raidBoss), controlledBy: optStr(obj.controlledBy), clanId: optNum(obj.clanId) } : undefined,
        equippedItems: Object.values(member.inventory || {}).filter(item => item.equipped).map(item => ({
            selfId: optNum(item.selfId), slot: optNum(item.slot), enchant: Number(item.enchant || 0),
            equippedCount: Number(item.equippedCount || 1), equippedSlots: (item.equippedSlots || []).map(Number),
            instances: (item.instances || []).filter(row => row.equipped).map(row => ({ slot: optNum(row.slot), enchant: Number(row.enchant || 0) })) })),
        combatClassId: optNum(combat.classId), combatBaseJson: jsonOr(combat.base || null, 'null'), combatHennaJson: jsonOr(combat.henna || null, 'null'),
        combatEquipmentJson: jsonOr(combat.equipment || null, 'null'), hennasJson: jsonOr(member.stats?.hennas || [], '[]'),
        effectsJson: jsonOr(combat.effects || [], '[]'), skillSource: optStr(combat.skillSource),
        skills: skipSkills ? [] : (combat.skills || []).map(s => ({ selfId: optNum(s.selfId), level: optNum(s.level), passive: Boolean(s.passive), power: optNum(s.power) })),
        simulationRevision: Number(member.simulationRevision ?? member.simulation?.revision ?? 0)
    };
}
const clanInput = clan => ({ id: Number(clan.id), level: Number(clan.level), mode: optStr(clan.state?.mode),
    physicalMemberCount: Number(clan.physicalMemberCount ?? clan.members.length), members: clan.members.map(memberInput) });
const memberFingerprint = (member = {}) => loadNative().clanRosterDemandMemberFingerprint(memberInput(member));
const ownFingerprint = clan => loadNative().clanRosterDemandOwnFingerprint(clanInput(clan));
const ownJoinFingerprint = clan => loadNative().clanRosterDemandOwnJoinFingerprint(clanInput(clan));
const ownerSection = (clan, requested) => loadNative().clanRosterDemandOwnerSection(optStr(requested), Boolean(clan.state?.goal), optStr(clan.state?.goal?.type), optStr(clan.state?.goal?.status));
const sourceFingerprint = spot => loadNative().clanRosterDemandSourceFingerprint({
    id: optStr(spot.id), avgLevel: optNum(spot.avgLevel), raidBossTemplateId: optNum(spot.raidBossTemplateId),
    raidInstanceId: optStr(spot.raidInstanceId || null), raidAuthorityRevision: Number(spot.raidAuthorityRevision || 0), raidWorldAvailable: spot.raidWorldAvailable !== false });
const goalFingerprint = goal => loadNative().clanRosterDemandGoalFingerprint(goal ? {
    goalKey: optStr(goal.goalKey), goalType: optStr(goal.type), status: optStr(goal.status), controlledBy: optStr(goal.controlledBy || null),
    targetJson: jsonOr(goal.target, 'null'), planKind: optStr(goal.plan?.kind), planSourceId: jsonOr(goal.plan?.sourceId, 'null'),
    economicRequirementsJson: jsonOr(goal.plan?.economicRequirements || null, 'null'), assignedMemberIds: (goal.assignedMemberIds || []).map(Number) } : undefined);
const scanSources = spots => loadNative().clanRosterDemandScanSources(
    [...spots].sort((l, r) => String(l.id).localeCompare(String(r.id)))
        .map(s => ({ id: optStr(s.id), avgLevel: optNum(s.avgLevel), raidBossTemplateId: optNum(s.raidBossTemplateId) }))
);
function scanKeyForSources(clan, sources, previousGoal, section) {
    return loadNative().clanRosterDemandScanKeyForSources({
        clanId: Number(clan.id), clanLevel: Number(clan.level), mode: optStr(clan.state?.mode),
        physicalMemberCount: Number(clan.physicalMemberCount ?? clan.members.length),
        members: clan.members.map(m => ({ id: id(m), classId: Number(m.classId ?? m.stats?.classId ?? 0) })), section: optStr(section),
        prevTargetMemberId: previousGoal?.target?.memberId ? Number(previousGoal.target.memberId) : undefined,
        prevTargetItemId: previousGoal?.target?.itemId ? Number(previousGoal.target.itemId) : undefined, sources: optStr(sources) });
}
const scanKey = (clan, spots, previousGoal, section) => scanKeyForSources(clan, scanSources(spots), previousGoal, section);
function neededKinds(assessment) {
    const d = assessment.deficits || {};
    return loadNative().clanRosterDemandNeededKinds({
        hasHealing: Boolean(d.healing?.healers || d.healing?.healingBuffers), hasMainBuffers: Boolean(d.mainBuffers), hasTanks: Boolean(d.tanks),
        hasDamageFallback: Boolean(d.members || d.damage || d.coreMembers || d.power), reason: optStr(assessment.reason) });
}
function proofRow(member) {
    const r = loadNative().clanRosterDemandProofRow(memberInput(member));
    return [r.memberId, r.revision, r.classId, r.level, r.fingerprint];
}
function recipeIds(plan, member, warehouseRows = []) {
    if (!plan?.recipeId) return [];
    const Crafting = require('./ClanCraftingPolicy'), used = new Set();
    Crafting.requirements(Crafting.resolveRecipe(plan.recipeId), Crafting.craftStock(member?.inventory, warehouseRows),
        null, 1, plan.craftProviders, plan.componentRecipes, used);
    return [...used];
}
function economicRequirements(plan, options = {}, member, warehouseRows = []) {
    const craftCandidates = plan?.strategy === 'craft'
        ? recipeIds(plan, member, warehouseRows).map(recipeId => ({ recipeId: Number(recipeId), isDwarven: Recipes.resolveByRecipeId(recipeId)?.type === 'dwarven' }))
        : [];
    return loadNative().clanRosterDemandEconomicRequirements({
        strategy: optStr(plan?.strategy), craftCandidates, allowedRecipeIds: (options.allowedRecipeIds || []).map(Number),
        nextKind: optStr(plan?.next?.kind), spoilCapable: Boolean(options.spoilCapable), nextItemId: Number(plan?.next?.itemId),
        nextNpcId: Number(plan?.next?.npcId), nextSpotId: String(plan?.next?.spotId), nextSpotLevel: Number(plan?.next?.spotLevel)
    }).map(r => (r.kind === 'craft' ? { kind: 'craft', recipeId: r.recipeId } : { kind: 'spoil', itemId: r.itemId, npcId: r.npcId, spotId: r.spotId, spotLevel: r.spotLevel }));
}
const capabilityContext = requirement => (requirement.kind === 'craft'
    ? { learned: true, recipe: Recipes.resolveByRecipeId(requirement.recipeId) }
    : { itemId: requirement.itemId, reward: RecipeItems.findStrict(Data.npcRewards, requirement.npcId) });
function economicCapable(member, requirement) {
    if (requirement.kind === 'spoil' && !require('../Bot/Population/ClanEquipmentPartyPolicy').allowed(member, { ...requirement, clanOperation: 'equipment', clanId: 1 })) return false;
    return Capabilities.contextualCapability(member, requirement, capabilityContext(requirement));
}
function economicRequest(requirement) {
    let classIds = Capabilities.classIdsForRequirements([requirement]), craftStartLevels = [], npcLevel = 1;
    if (requirement.kind === 'craft') {
        const recipe = Recipes.resolveByRecipeId(requirement.recipeId), Craft = invoke('GameServer/Bot/Economy/CraftEligibility');
        classIds = classIds.filter(classId => Craft.canCraft({ classId, level: 80 }, recipe));
        craftStartLevels = classIds.map(classId => { for (let lvl = 1; lvl <= 80; lvl++) if (Craft.canCraft({ classId, level: lvl }, recipe)) return lvl; return 100; });
    } else {
        npcLevel = Number(RecipeItems.findStrict(Data.npcs, requirement.npcId)?.template?.level || 1);
    }
    const bounds = loadNative().clanRosterDemandEconomicRequestBounds(String(requirement.kind), craftStartLevels, npcLevel,
        Number(require('./ClanSimulationConfig').operationMaxTargetLevelGap), JSON.stringify(requirement));
    return { ...requirement, classIds, minLevel: bounds.minLevel, maxLevel: bounds.maxLevel, key: bounds.key };
}
function discoveryOptions(options) {
    const recipes = options.economicCraftAllowed === false ? options.craftRecipes || [] : require('../Knowledge/RecipeCatalog').currentDwarvenScrollRows(Recipes);
    return { ...options, craftRecipes: recipes, allowedRecipeIds: recipes.map(r => r.recipeId),
        craftProviders: options.craftProviders, spoilCapable: true, spoilProviders: undefined, ignoreExistingPlan: true };
}
function ownedSpoilCapability(clan, member, plan = null) {
    const eligible = Boolean(member && member.phase === 'cold' && !member.recruitmentReserved && !member.stats?.tradeMeeting && !member.stats?.playerPartyTakeover);
    if (!eligible) return false;
    const demand = clan.state?.recruitmentDemand, owner = demand?.ownerSection ? clan.state?.[demand.ownerSection] : null;
    const active = goal => goal?.type === 'equipment' && goal.status !== 'completed' && goal.controlledBy !== 'player';
    const requirements = plan?.economicOwnedRequirements || (demand?.source?.kind === 'economic' && active(owner) && owner?.goalKey === demand.goalKey
        ? demand.requirements : [clan.state?.productionGoal, clan.state?.goal].find(active)?.plan?.economicRequirements) || [];
    const indices = loadNative().clanRosterDemandOwnedSpoilIndices({
        memberEligible: eligible, hasPlan: Boolean(plan), planNextNpcId: Number(plan?.next?.npcId), planNextItemId: Number(plan?.next?.itemId),
        planNextSpotId: plan ? String(plan.next?.spotId) : undefined,
        requirements: requirements.map(r => ({ kind: String(r.kind || ''), npcId: Number(r.npcId), itemId: Number(r.itemId), spotId: optStr(r.spotId) }))
    });
    return indices.some(idx => economicCapable(member, requirements[idx]));
}
function conditionalOptions(options, requirements, prospects, knowledge = []) {
    const providers = { ...options.craftProviders }, recipes = new Map((options.craftRecipes || []).map(r => [r.recipeId, r]));
    const knownPairs = knowledge.map(row => ({ characterId: Number(row[0]), recipeId: Number(row[1]) })), native = loadNative();
    for (const requirement of requirements.filter(row => row.kind === 'craft')) {
        const recipe = Recipes.resolveByRecipeId(requirement.recipeId), eligible = prospects.filter(m => economicCapable(m, requirement));
        const picked = native.clanRosterDemandSelectCrafter(eligible.map(id), knownPairs, Number(recipe.recipeId));
        if (!picked) continue;
        const crafter = eligible[picked.index];
        providers[recipe.recipeId] = { characterId: id(crafter), known: picked.learned, recipeItemId: recipe.recipeItemId, loc: crafter.loc };
        recipes.set(recipe.recipeId, recipe);
    }
    return { ...options, craftRecipes: [...recipes.values()], allowedRecipeIds: [...recipes.keys()], craftProviders: providers,
        spoilCapable: options.spoilCapable || requirements.some(row => row.kind === 'spoil' && prospects.some(m => economicCapable(m, row))) };
}
function spoilFingerprintRow(row) {
    const reward = RecipeItems.findStrict(Data.npcRewards, row.npcId), npc = RecipeItems.findStrict(Data.npcs, row.npcId);
    return { spotId: optStr(row.spotId), spotLevel: optNum(row.spotLevel), npcId: optNum(row.npcId),
        npcLevel: optNum(npc?.template?.level), itemId: optNum(row.itemId), spoilsJson: jsonOr(reward?.spoils || null, 'null') };
}
const economicFingerprint = (requirements, recipes) => loadNative().clanRosterDemandEconomicFingerprint(
    recipes.map(r => jsonOr(Recipes.resolveByRecipeId(r), 'null')), requirements.filter(r => r.kind === 'spoil').map(spoilFingerprintRow));
function economicSource(plan, requirements, knowledge, member, warehouseRows) {
    const recipes = recipeIds(plan, member, warehouseRows);
    const selected = requirements.filter(row => row.kind === 'craft' ? recipes.includes(row.recipeId)
        : plan.next?.kind === 'spoil' && plan.next.itemId === row.itemId && plan.next.npcId === row.npcId && plan.next.spotId === row.spotId);
    const recipeProviders = recipes.flatMap(r => plan.craftProviders?.[r]?.characterId ? [[Number(plan.craftProviders[r].characterId), r]] : []);
    return { kind: 'economic', id: plan.next?.spotId || `recipe:${plan.recipeId}`, npcId: Number(plan.next?.npcId || 0),
        requirements: selected, recipes, recipeProviders,
        knowledge: loadNative().clanRosterDemandEconomicKnowledgeHash(recipeProviders.map(([providerId, recipeId]) => ({
            providerId: Number(providerId), recipeId: Number(recipeId), known: plan.craftProviders[recipeId].known === true }))),
        fingerprint: economicFingerprint(selected, recipes) };
}
function economicSourceCurrent(source) {
    const Profiles = invoke('GameServer/Bot/Population/SpotProfiles'), Catalog = require('../Knowledge/SourceCatalog');
    const recipesJson = source.recipes.map(r => jsonOr(Recipes.resolveByRecipeId(r), 'null'));
    const spoilRows = source.requirements.filter(r => r.kind === 'spoil').map(spoilFingerprintRow);
    return loadNative().clanRosterDemandEconomicSourceCurrent(optStr(source.fingerprint), recipesJson, spoilRows, source.requirements.map(row => {
        if (row.kind === 'craft') return { kind: 'craft', recipeExists: Boolean(Recipes.resolveByRecipeId(row.recipeId)), spotLevel: 0, currentSpotAvgLevel: 0, rewardSelectedAtSpot: false, dropYieldChance: 0 };
        const spot = Profiles.findById(row.spotId), reward = RecipeItems.findStrict(Data.npcRewards, row.npcId);
        return { kind: 'spoil', recipeExists: false, spotLevel: typeof row.spotLevel === 'number' ? row.spotLevel : Number.NaN, currentSpotAvgLevel: Number(spot?.avgLevel),
            rewardSelectedAtSpot: Boolean(Catalog.rewardSelectedAtSpot(spot, reward)), dropYieldChance: Number(Gear.itemDropYield(reward, row.itemId, 'spoil').chance) };
    }));
}
function ownAvailable(clan) {
    return loadNative().clanRosterDemandOwnAvailableIndices(Number(clan.id), clan.members.map(v => ({
        phase: optStr(v.phase), recruitmentReserved: Boolean(v.recruitmentReserved), tradeMeeting: Boolean(v.stats?.tradeMeeting),
        playerPartyTakeover: Boolean(v.stats?.playerPartyTakeover), partyId: optStr(v.partyId), objectiveClanId: optNum(v.stats?.clanPartyObjective?.clanId)
    }))).map(idx => clan.members[idx]);
}
function economicTeam(clan, plan, requirements, prospects, knowledge, raidTeam = null, member, warehouseRows = []) {
    const source = economicSource(plan, requirements, knowledge, member, warehouseRows);
    if (raidTeam) source.raid = raidTeam.source;
    const spoil = source.requirements.find(row => row.kind === 'spoil'), ownHasSpoil = Boolean(spoil && ownAvailable(clan).some(m => economicCapable(m, spoil)));
    const spoilCandidate = spoil && !ownHasSpoil ? prospects.find(m => economicCapable(m, spoil)) : null, raidRows = raidTeam?.rows || [];
    const teamResult = loadNative().clanRosterDemandBuildEconomicTeam({
        clan: clanInput(clan), ownIds: clan.members.map(id), providerIds: source.recipeProviders.map(r => Number(r[0])),
        hasSpoilReq: Boolean(spoil), ownHasSpoilCapable: ownHasSpoil, firstCapableSpoilProspectId: spoilCandidate ? id(spoilCandidate) : undefined,
        raidProspectiveIds: (raidTeam?.prospectiveIds || []).map(Number), raidRowIds: raidRows.map(r => Number(r[0])),
        prospectIds: prospects.map(id), prospectAnyReqCapable: prospects.map(v => source.requirements.some(r => economicCapable(v, r))),
        raidNeededKinds: (raidTeam?.neededKinds || []).map(String), selectedReqKinds: source.requirements.map(r => String(r.kind))
    });
    if (!teamResult) return null;
    return { ...raidTeam, source, economic: true, memberIds: raidTeam?.memberIds || [], prospectiveIds: teamResult.prospectiveIds,
        retainedProspects: teamResult.retainedProspects, rows: teamResult.rowIndices.map(idx => (idx < raidRows.length ? raidRows[idx] : proofRow(prospects[idx - raidRows.length]))),
        ownFingerprint: teamResult.ownFingerprint, actualReady: false, ownJoinFingerprint: teamResult.ownJoinFingerprint,
        requirements: source.requirements, deficits: { economic: teamResult.deficitCount }, neededKinds: teamResult.neededKinds, reason: 'economic_capability_missing' };
}
function retainedEconomicProspects(prospects, requirements = [], raidIds = []) {
    const reqList = Array.isArray(requirements) ? requirements : [], capableFlat = [];
    for (const req of reqList) for (const member of prospects) capableFlat.push(Boolean(economicCapable(member, req)));
    return loadNative().clanRosterDemandRetainedEconomicProspects(prospects.map(id), capableFlat, reqList.length, raidIds.map(Number));
}
function economicPlan(planner, job, member, spots, warehouseRows, options) {
    const base = { ...options }; delete base.economicMode; delete base.economicRequirements; delete base.recipeKnowledge;
    if (options.economicMode === 'discovery') {
        const plan = planner(member, spots, warehouseRows, discoveryOptions(base));
        return { ...plan, economicRequirements: economicRequirements(plan, base, member, warehouseRows) };
    }
    const requirements = options.economicRequirements || [], conditional = conditionalOptions(base, requirements, job.prospects, options.recipeKnowledge);
    const owned = ownAvailable(job.clan);
    conditional.spoilProviders = require('../Bot/Population/ClanEquipmentPartyPolicy').spoilProvidersFor([...owned, ...job.prospects]);
    conditional.spoilCapable ||= requirements.some(row => row.kind === 'spoil' && owned.some(value => economicCapable(value, row)));
    const plan = planner(member, spots, warehouseRows, conditional), relevant = economicRequirements(plan, base, member, warehouseRows);
    if (!relevant.length) return plan;
    if (relevant.every(row => row.kind === 'spoil' && owned.some(value => economicCapable(value, row)))) return { ...plan, economicOwnedRequirements: relevant };
    const team = economicTeam(job.clan, plan, relevant, job.prospects, options.recipeKnowledge, job.prepared?.teams?.[plan.next?.spotId], member, warehouseRows);
    return team ? { ...plan, economicTeam: team } : planner(member, spots, warehouseRows, base);
}
const decoratedRaid = (spot, { raidRosterSize, raidEstimate }) => ({ ...spot, raidRosterSize, raidEstimate });
const raidDecoration = ({ id, raidRosterSize, raidEstimate }) => ({ id, raidRosterSize, raidEstimate });
function prepare(clan, spots, prospects = [], previousGoal = null, readinessCache = new Map(), actualCache = null, raidOptions = {}) {
    const native = loadNative();
    const pre = native.clanRosterDemandPreparePreflight(
        Number(clan.level), Number(clan.physicalMemberCount ?? clan.members.length),
        clan.members.map(m => ({ id: id(m), recruitmentReserved: Boolean(m.recruitmentReserved), tradeMeeting: Boolean(m.stats?.tradeMeeting), playerPartyTakeover: Boolean(m.stats?.playerPartyTakeover) })),
        prospects.slice(0, 64).map(m => ({ id: id(m), clanId: Number(m.clanId ?? m.stats?.clanId) || 0,
            capable: !Number(m.clanId ?? m.stats?.clanId) && ['tank', 'damage', 'healer', 'mainBuffer', 'healingBuffer'].some(kind => Capabilities.contextualCapability(m, kind)) })),
        spots.map(s => ({ raidBoss: Boolean(s.raidBoss), raidWorldAvailable: s.raidWorldAvailable !== false }))
    );
    if (pre.bailEarly) return { raids: [], teams: {}, requests: [], retainedProspects: [] };
    const ownIds = clan.members.map(id), ownSet = new Set(ownIds), pool = pre.poolProspectIndices.map(i => prospects[i]);
    const availableClan = { ...clan, members: pre.availableMemberIndices.map(i => clan.members[i]) };
    const teams = {}, raids = [], requestSpots = [], ownFp = pre.eligibleSpotIndices.length ? ownFingerprint(clan) : '';
    const GrandBoss = pre.freeSlots > 0 ? require('../RaidBoss/GrandBossRules') : null;
    let retained = [], bestSize = -1;
    for (const spotIdx of pre.eligibleSpotIndices) {
        const spot = spots[spotIdx], options = { ...raidOptions, desiredMembers: 9, readinessCache, preferredMemberIds: ownIds };
        let actual = actualCache?.get(spot.id);
        if (!actual) { actual = Raid.assessment(availableClan, spot, previousGoal, options); actualCache?.set(spot.id, actual); }
        if (actual.ready && actual.eligible.length >= 9) {
            raids.push(decoratedRaid(spot, { raidRosterSize: actual.eligible.length, raidEstimate: actual.raidEstimate }));
            teams[spot.id] = { source: { id: spot.id, npcId: Number(spot.raidBossTemplateId), avgLevel: Number(spot.avgLevel),
                raidInstanceId: spot.raidInstanceId || null, fingerprint: sourceFingerprint(spot) }, memberIds: actual.eligible.map(id),
                rows: actual.eligible.map(proofRow), prospectiveIds: [], ownFingerprint: ownFp, actualReady: true, deficits: actual.deficits,
                requirements: actual.requirements, neededKinds: [], reason: 'raid_ready',
                ...(actual.coreMemberIds ? { coreMemberIds: actual.coreMemberIds, unchargedHelperIds: actual.unchargedHelperIds } : {}),
                supplies: actual.raidAssessment?.supplies || [], shotPlans: actual.raidAssessment?.shotPlans || [] };
            continue;
        }
        let future = pre.freeSlots ? Raid.assessment({ ...clan, members: [...availableClan.members, ...pool] }, spot, previousGoal, options) : actual;
        const pick = native.clanRosterDemandPrepareSelectProspects(ownIds, future.eligible.map(id), pre.freeSlots);
        if (pick.selectedIndices.length || pick.anyNonOwn)
            future = Raid.assessment({ ...clan, members: [...availableClan.members, ...pick.selectedIndices.map(i => future.eligible[i])] }, spot, previousGoal, options);
        const prospectiveIds = future.eligible.filter(m => !ownSet.has(id(m))).map(id);
        if (future.eligible.length > bestSize) { retained = prospectiveIds; bestSize = future.eligible.length; }
        if (future.ready && future.eligible.length >= 9) {
            raids.push(decoratedRaid(spot, { raidRosterSize: future.eligible.length, raidEstimate: future.raidEstimate }));
            teams[spot.id] = { source: { id: spot.id, npcId: Number(spot.raidBossTemplateId), avgLevel: Number(spot.avgLevel),
                raidInstanceId: spot.raidInstanceId || null, fingerprint: sourceFingerprint(spot) }, memberIds: future.eligible.map(id),
                rows: future.eligible.map(proofRow), prospectiveIds, ownFingerprint: ownFp, actualReady: actual.ready && actual.eligible.length >= 9,
                deficits: actual.deficits, requirements: actual.requirements, neededKinds: neededKinds(actual), reason: actual.ready ? 'raid_ready' : actual.reason,
                ...(future.coreMemberIds ? { coreMemberIds: future.coreMemberIds, unchargedHelperIds: future.unchargedHelperIds } : {}),
                supplies: future.raidAssessment?.supplies || [], shotPlans: future.raidAssessment?.shotPlans || [] };
        }
        if (pre.freeSlots > 0) requestSpots.push({ avgLevel: Number(spot.avgLevel),
            maxLevel: Number(GrandBoss.maxLevel(spot, spot.avgLevel + Raid.MAX_LEVEL_ABOVE_BOSS)), neededKinds: neededKinds(future.ready ? actual : future) });
    }
    return { raids, teams, retainedProspects: retained.slice(0, 9),
        requests: pre.freeSlots > 0 ? native.clanRosterDemandPrepareAggregateRequests(requestSpots) : [] };
}
function buildDemand(clan, goal, team, section) {
    const native = loadNative(), rows = team.rows.map(r => ({ id: Number(r[0]), classId: Number(r[2]), level: Number(r[3]), fingerprint: optStr(r[4]) }));
    if (team.economic) {
        const reqs = team.requirements.map(economicRequest);
        const meta = native.clanRosterDemandBuildDemandMeta({
            economic: true, clanId: Number(clan.id), section: optStr(section), goalKey: optStr(goal.goalKey), sourceJson: jsonOr(team.source, 'null'),
            sourceAvgLevel: 0, maxLevel: 100, rows, reqMinLevels: reqs.map(r => Number(r.minLevel)), reqClassIds: reqs.flatMap(r => r.classIds.map(Number)),
            neededKinds: (team.neededKinds || []).map(String), prospectiveRoles: [], requirementsJson: 'null', memberIds: [] });
        return { clanId: clan.id, ownerSection: section, goalKey: goal.goalKey, generation: meta.generation, source: team.source,
            minLevel: meta.minLevel, maxLevel: meta.maxLevel, neededKinds: meta.neededKinds, classIds: meta.classIds || [], requirements: team.requirements,
            newMemberIds: team.prospectiveIds, proof: { ownFingerprint: team.ownFingerprint, ownJoinFingerprint: team.ownJoinFingerprint, rows: team.rows },
            reason: team.reason, status: 'waiting' };
    }
    const prospectiveRoles = team.rows.filter(r => team.prospectiveIds.includes(r[0])).map(r => String(Raid.raidRole({ classId: r[2], level: r[3] })));
    const meta = native.clanRosterDemandBuildDemandMeta({
        economic: false, clanId: Number(clan.id), section: optStr(section), goalKey: optStr(goal.goalKey), sourceJson: 'null',
        sourceFingerprint: optStr(team.source.fingerprint), sourceAvgLevel: Number(team.source.avgLevel),
        maxLevel: Number(require('../RaidBoss/GrandBossRules').maxLevel(team.source, team.source.avgLevel + Raid.MAX_LEVEL_ABOVE_BOSS)),
        rows, reqMinLevels: [], reqClassIds: [], neededKinds: (team.neededKinds || []).map(String), prospectiveRoles,
        requirementsJson: jsonOr(team.requirements, 'null'), memberIds: (team.memberIds || []).map(Number),
        coreMemberIds: team.coreMemberIds ? team.coreMemberIds.map(Number) : undefined,
        unchargedHelperIds: team.unchargedHelperIds ? team.unchargedHelperIds.map(Number) : undefined });
    return { clanId: clan.id, ownerSection: section, goalKey: goal.goalKey, generation: meta.generation, desiredMembers: 9, source: team.source,
        minLevel: meta.minLevel, maxLevel: meta.maxLevel, neededKinds: meta.neededKinds, classIds: Capabilities.classIdsForRequirements(meta.neededKinds),
        requirements: team.requirements, deficits: team.deficits, newMemberIds: team.prospectiveIds,
        proof: { ownFingerprint: team.ownFingerprint, rows: team.rows }, reason: team.reason, status: 'waiting' };
}
function fullRoster(clan, goal, team, section) {
    const demand = buildDemand(clan, goal, team, section);
    return { clanId: clan.id, ownerSection: section, goalKey: goal.goalKey, generation: demand.generation,
        memberIds: team.memberIds, sourceId: team.source.id, npcId: team.source.npcId, raidInstanceId: team.source.raidInstanceId,
        sourceFingerprint: team.source.fingerprint, ...(team.coreMemberIds ? { coreMemberIds: team.coreMemberIds, unchargedHelperIds: team.unchargedHelperIds || [] } : {}),
        minPartySize: team.memberIds.length, maxPartySize: team.memberIds.length };
}
function activeDemand(clan) {
    const demand = clan.state?.recruitmentDemand, goal = clan.state?.[demand?.ownerSection];
    return loadNative().clanRosterDemandIsActiveDemand(Boolean(demand), optStr(demand?.goalKey), Boolean(goal), optStr(goal?.goalKey), optStr(goal?.status), optStr(goal?.controlledBy)) ? demand : null;
}
function intakeContext(candidate, clan) {
    if (clan.state?.mode !== 'autonomous') return null;
    const demand = activeDemand(clan);
    let strategyCapability = false, candidateCapable = false;
    if (!demand) {
        const strategy = require('./ClanStrategyPolicy').active(clan);
        const roles = strategy?.objective === 'recruit' && strategy.status === 'active' ? strategy.target.roles || [] : [];
        strategyCapability = roles.some(role => {
            const kind = role === 'buffer' ? 'mainBuffer' : role;
            return !clan.members.some(m => Capabilities.contextualCapability(m, kind, { beneficiaries: clan.members }))
                && Capabilities.contextualCapability(candidate, kind, { beneficiaries: clan.members });
        });
    } else {
        const ownIds = new Set(clan.members.map(id)), remaining = [...new Set(demand.newMemberIds)].filter(value => !ownIds.has(value));
        candidateCapable = remaining.includes(id(candidate)) && candidate.level >= demand.minLevel && candidate.level <= demand.maxLevel
            && (demand.source?.kind === 'economic'
                ? demand.requirements.some(req => economicCapable(candidate, req)) || demand.neededKinds.some(kind => Capabilities.contextualCapability(candidate, kind))
                : demand.neededKinds.some(kind => Capabilities.contextualCapability(candidate, kind)));
    }
    return loadNative().clanRosterDemandIntakeContext({
        mode: optStr(clan.state?.mode), hasActiveDemand: Boolean(demand), clanLevel: Number(clan.level),
        physicalMemberCount: Number(clan.physicalMemberCount ?? clan.members.length), memberCount: clan.members.length,
        ownMemberIds: clan.members.map(id), strategyCapability, candidateId: id(candidate), candidateLevel: Number(candidate.level),
        demandNewMemberIds: demand ? demand.newMemberIds.map(Number) : [], demandMinLevel: demand ? Number(demand.minLevel) : 0,
        demandMaxLevel: demand ? Number(demand.maxLevel) : 0, candidateCapable
    }) ?? null;
}

module.exports = { memberFingerprint, ownFingerprint, ownJoinFingerprint, ownerSection, sourceFingerprint, goalFingerprint, scanKey, scanSources, scanKeyForSources, hash, neededKinds, proofRow, activeDemand,
    prepare, decoratedRaid, raidDecoration, buildDemand, fullRoster, intakeContext, recipeIds, economicRequirements, economicRequest, discoveryOptions,
    conditionalOptions, economicTeam, economicCapable, economicSourceCurrent, economicPlan, ownedSpoilCapability, retainedEconomicProspects };
