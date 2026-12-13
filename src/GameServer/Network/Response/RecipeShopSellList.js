const SendPacket = invoke('Packet/Send');
const WireD = invoke('Packet/WireD');

// C4 RecipeShopSellList: the customer sees the dwarf's MP, own Adena, and advertised recipes.
function recipeShopSellList(crafter, customer) {
    const entries = (crafter.model || crafter).manufactureShop?.entries || [];
    const packet = new SendPacket(0xd9);
    packet
        .writeD(WireD.bounded(crafter.fetchId()))
        .writeD(WireD.bounded(crafter.fetchMp()))
        .writeD(WireD.bounded(crafter.fetchMaxMp()))
        .writeD(WireD.bounded(customer.backpack.fetchTotalAdena()))
        .writeD(entries.length);
    entries.forEach((entry) => packet
        .writeD(WireD.bounded(entry.recipeId))
        .writeD(0)
        .writeD(WireD.bounded(entry.price)));
    return packet.fetchBuffer();
}

module.exports = recipeShopSellList;
