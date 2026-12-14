'use strict';

const C4ProtocolNative = require('../../../C4ProtocolNative');
const RecipeCrafting = invoke('GameServer/Crafting/RecipeCrafting');

function recipeItemMakeSelf(session, buffer) {
    if (!buffer || buffer.length !== 5) return;
    const [recipeId] = C4ProtocolNative.decodeFields(buffer, 'd').ints;
    return RecipeCrafting.craftSelf(session, recipeId);
}

module.exports = recipeItemMakeSelf;
