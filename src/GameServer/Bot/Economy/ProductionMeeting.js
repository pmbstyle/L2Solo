'use strict';

// A production certificate is derived from a freshly priced complete basket,
// never from the saved spending cap or the fact that a journey was started.
function purchaseIntent(opportunity, line, count, town) {
    if (!opportunity || !Number.isSafeInteger(count) || count <= 0 || Number(line.enchant || 0) !== 0
        || !(Number(opportunity.valueHours) > 0) || !Number.isFinite(opportunity.valueHours)
        || !(Number(opportunity.r) > 0) || !Number.isFinite(opportunity.r)) return null;
    const purchase = opportunity.basket?.purchases?.find(row => Number(row.selfId) === Number(line.selfId)
        && row.town === town);
    if (!purchase || Number(purchase.count) < count) return null;
    const selected = (purchase.lines || []).filter(row => Number(row.line?.recordId) === Number(line.adId)
        && Number(row.line?.revision ?? row.line?.expectedRevision) === Number(line.adRevision)
        && Number(row.price) === Number(line.price));
    if (selected.reduce((sum, row) => sum + Number(row.count || 0), 0) < count) return null;
    const recipeId = Number(opportunity.recipe?.recipeId);
    if (!Number.isSafeInteger(recipeId) || recipeId <= 0) return null;
    return { itemId: Number(line.selfId), amount: count, price: Number(line.price),
        key: `production:${recipeId}`, recipeId, valueHours: Number(opportunity.valueHours),
        valueRate: require('./PurchaseFunding').significant(Number(opportunity.r)) };
}

function shotPurchaseIntent(plan, line, count, town) {
    if (!plan) return null;
    const series = plan.series;
    const candidates = [plan.first, series].filter(Boolean).map(candidate =>
        !(Number(candidate.r) > 0) && Number(series?.r) > 0 && Number(series?.valueHours) > 0
            ? { ...candidate, r: series.r, valueHours: series.valueHours }
            : candidate
    );
    for (const candidate of candidates) {
        const direct = purchaseIntent(candidate, line, count, town);
        if (direct) return direct;
        if (!Number.isSafeInteger(count) || count <= 0 || Number(line.enchant || 0) !== 0
            || !(Number(candidate.valueHours) > 0) || !Number.isFinite(candidate.valueHours)
            || !(Number(candidate.r) > 0) || !Number.isFinite(candidate.r)) continue;
        const recipeId = Number(candidate.recipe?.recipeId);
        if (!Number.isSafeInteger(recipeId) || recipeId <= 0) continue;
        const gear = candidate.gear;
        if (gear?.source === 'afk' && Number(gear.selfId) === Number(line.selfId) && gear.town === town && count === 1) {
            const offer = gear.offer;
            if (offer && Number(offer.recordId ?? offer.shopId) === Number(line.adId)
                && Number(offer.revision) === Number(line.adRevision)
                && Number(offer.price) === Number(line.price)) {
                return { itemId: Number(line.selfId), amount: count, price: Number(line.price),
                    key: `production:${recipeId}`, recipeId, valueHours: Number(candidate.valueHours),
                    valueRate: require('./PurchaseFunding').significant(Number(candidate.r)) };
            }
        }
        if (gear?.source === 'craft' && Array.isArray(gear.purchases)) {
            const matched = purchaseIntent({ ...candidate, basket: { purchases: gear.purchases } }, line, count, town);
            if (matched) return matched;
        }
    }
    return null;
}

module.exports = { purchaseIntent, shotPurchaseIntent };
