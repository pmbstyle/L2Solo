const BeginnerShots = require('./C4BeginnerShots');
const C4RulesNative = require('../C4RulesNative');
// Use the same eligibility rule for offers and the final inventory mutation.
// A stale SellList must not make a protected item sellable.
function canSell(item) {
    return !!item
        && !BeginnerShots.isRestricted(item.fetchSelfId?.())
        && !require('../Siege/CastleServices').isRegalia(item.fetchSelfId?.())
        && item.fetchKind?.() !== 'Other.Quest'
        && Number(item.fetchClass2?.()) !== 3
        && !item.fetchPetLocked?.()
        && !item.fetchEquipped()
        && item.fetchSelfId() !== 57;
}

// What an NPC pays for one item: half its datapack price, or 0 for zero-price items.
// The one price for every NPC sale and every valuation at NPC liquidation.
function npcBuyPrice(basePrice) {
    return C4RulesNative.npcBuyPrice(basePrice);
}

function rows(actor) {
    return actor.backpack.fetchItems().filter(canSell).map(item => ({
        item,
        amount: item.fetchAmount(),
        price: npcBuyPrice(item.fetchPrice())
    }));
}

module.exports = { canSell, npcBuyPrice, rows };
