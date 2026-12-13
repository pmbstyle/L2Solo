const SendPacket = invoke('Packet/Send');
const WireD = invoke('Packet/WireD');

function recipeShopManageList(actor) {
    const shop = (actor.model || actor).manufactureShop || { type: 'dwarven', entries: [] };
    const recipes = actor.backpack.fetchRecipeBook(actor, shop.type);
    const entries = shop.entries;
    const packet = new SendPacket(0xd8);
    packet
        .writeD(shop.type === 'dwarven' ? 0 : 1)
        .writeD(WireD.bounded(actor.fetchMp()))
        .writeD(WireD.bounded(actor.fetchMaxMp()))
        .writeD(recipes.length);
    recipes.forEach((recipe, index) => packet.writeD(WireD.bounded(recipe.recipeId)).writeD(index + 1));
    packet.writeD(entries.length);
    entries.forEach((entry) => packet.writeD(WireD.bounded(entry.recipeId)).writeD(0).writeD(WireD.bounded(entry.price)));
    return packet.fetchBuffer();
}
module.exports = recipeShopManageList;
