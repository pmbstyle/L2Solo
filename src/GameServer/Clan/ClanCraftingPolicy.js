// Shared by the planning worker and the runtime. No live-world dependencies.
const addon = require('../../NativeAddon').createRequiredLoader([
    'clanRulesExtCraftingResourceIds',
    'clanRulesExtCraftingClanIdFor',
    'clanRulesExtCraftingIsPersonalCraft',
    'clanRulesExtCraftingStockDelta',
    'clanRulesExtCraftingProviderMaterials',
    'clanRulesExtCraftingRequirements',
    'clanRulesExtCraftingWarehouseMaterials'
])();
const loadNative = () => addon;
const Recipes = invoke('GameServer/Items/C4RecipeItems');
const DualSwords = invoke('GameServer/Items/C4DualSwordCombinations');
const StationRecipe = invoke('GameServer/Crafting/StationRecipe');

const RESOURCE_IDS = new Set(addon.clanRulesExtCraftingResourceIds());
const isResource = (id) => RESOURCE_IDS.has(Number(id));
const clanIdFor = (state) => loadNative().clanRulesExtCraftingClanIdFor(
    state?.clanId == null ? undefined : Number(state.clanId),
    state?.stats?.clanId == null ? undefined : Number(state.stats.clanId)
);
const resolveRecipe = (id) => Recipes.resolveByRecipeId(id) || DualSwords.resolveByRecipeId(id);
const isPersonalCraft = (state, plan = state?.stats?.equipmentPlan) => loadNative().clanRulesExtCraftingIsPersonalCraft(
    clanIdFor(state),
    plan?.strategy == null ? undefined : String(plan.strategy),
    Number(plan?.clanGoal?.clanId),
    plan?.weaponBridge === true && Boolean(DualSwords.resolveByRecipeId(plan?.recipeId))
);

function mergeStock(inventory = {}, rows = [], includeDualComponents = false) {
    const result = { ...(inventory || {}) };
    const deltas = loadNative().clanRulesExtCraftingStockDelta((rows || []).map((row) => ({
        selfId: Number(row.selfId), kind: String(row.kind || ''),
        name: row.name == null ? undefined : String(row.name),
        amount: Number(row.amount || 0), reservedAmount: Number(row.reservedAmount || 0),
        isRecipe: Boolean(Recipes.resolve(row.selfId))
    })), includeDualComponents);
    for (const d of deltas) {
        result[d.selfId] = { ...(result[d.selfId] || {}), selfId: d.selfId, name: d.name, amount: Number(result[d.selfId]?.amount || 0) + d.amount };
    }
    return result;
}
const stockInventory = (inventory = {}, rows = []) => mergeStock(inventory, rows, false);
const craftStock = (inventory = {}, rows = []) => mergeStock(inventory, rows, true);

function recipeForProvider(recipe, provider, batches = 1) {
    if (!provider || provider.publicStation) return StationRecipe.forStation(recipe);
    if (provider.known || provider.workshop) return recipe;
    const extraById = new Map((recipe.materials || []).map((r) => [Number(r.selfId), r]));
    const materials = addon.clanRulesExtCraftingProviderMaterials(
        (recipe.materials || []).map((r) => ({ selfId: Number(r.selfId), amount: Number(r.amount) })),
        Number(recipe.recipeItemId),
        { recipeId: Number(recipe.recipeId), publicStation: false, known: false, workshop: false },
        Number(batches)
    ).map((m) => ({ ...(extraById.get(m.selfId) || {}), selfId: m.selfId, amount: m.amount }));
    return { ...recipe, materials };
}

const packRecipeNode = (r) => ({
    recipeId: Number(r.recipeId), recipeItemId: Number(r.recipeItemId),
    productId: Number(r.productId), productCount: Number(r.productCount),
    materials: (r.materials || []).map((m) => ({ selfId: Number(m.selfId), amount: Number(m.amount) }))
});
function collectRecipes(root, componentRecipes) {
    if (!root) return { root: undefined, recipes: [] };
    const seen = new Set([Number(root.recipeId)]);
    const queue = [root];
    const recipes = [];
    while (queue.length) {
        const cur = queue.shift();
        for (const m of cur.materials || []) {
            const id = Number(m.selfId);
            const child = Recipes.resolveByRecipeId(componentRecipes?.[id]) || Recipes.resolveByProductId(id);
            if (child && !seen.has(Number(child.recipeId))) {
                seen.add(Number(child.recipeId));
                recipes.push(packRecipeNode(child));
                queue.push(child);
            }
        }
    }
    return { root: packRecipeNode(root), recipes };
}
const packProviders = (providers) => Object.entries(providers || {}).flatMap(([id, p]) => p ? [{
    recipeId: Number(id), publicStation: Boolean(p.publicStation), known: Boolean(p.known), workshop: Boolean(p.workshop)
}] : []);
const packComp = (comp) => Object.entries(comp || {}).map(([id, rId]) => ({ selfId: Number(id), amount: Number(rId) }));
const packInv = (inv) => Object.values(inv || {}).map((i) => ({ selfId: Number(i.selfId), amount: Number(i.amount || 0) }));

function requirements(recipe, inventory = {}, allowedRecipeIds = null, count = 1, providers = {}, componentRecipes = {}, usedRecipes = null) {
    const graph = collectRecipes(recipe, componentRecipes);
    const out = loadNative().clanRulesExtCraftingRequirements(
        graph.root, graph.recipes, packInv(inventory),
        allowedRecipeIds ? [...allowedRecipeIds].map(Number) : undefined,
        Number(count), packProviders(providers), packComp(componentRecipes)
    );
    if (usedRecipes) for (const id of out.usedRecipes) usedRecipes.add(id);
    return new Map(out.demand.map((d) => [d.selfId, d.amount]));
}

function warehouseMaterials(plan, inventory, rows, storedInventory = {}) {
    const recipe = resolveRecipe(plan?.recipeId);
    const graph = collectRecipes(recipe, plan?.componentRecipes);
    return loadNative().clanRulesExtCraftingWarehouseMaterials(
        graph.root, graph.recipes,
        (plan?.materials || []).map((m) => ({ selfId: Number(m.selfId), amount: Number(m.amount) })),
        packProviders(plan?.craftProviders), packComp(plan?.componentRecipes),
        packInv(inventory),
        (rows || []).map((r) => ({ selfId: Number(r.selfId), amount: Number(r.amount || 0), reservedAmount: Number(r.reservedAmount || 0) })),
        Object.values(storedInventory || {}).map((i) => ({ selfId: Number(i.selfId), amount: Number(i.amount || 0) }))
    );
}

module.exports = { RESOURCE_IDS, isResource, clanIdFor, resolveRecipe, isPersonalCraft, stockInventory, craftStock, requirements, warehouseMaterials, recipeForProvider };
