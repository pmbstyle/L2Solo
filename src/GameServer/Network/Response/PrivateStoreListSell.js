const SendPacket = invoke('Packet/Send');
const WireD = invoke('Packet/WireD');
const WireH = invoke('Packet/WireH');
const ItemSlot = invoke('GameServer/Item/ItemSlot');

function bodyPart(item) {
    return WireD.bounded(ItemSlot.bodyPart(item));
}

// C4 PrivateStoreListSell (0x9b), shown to a customer selecting a player
// seller. The client later submits RequestPrivateStoreBuy (0x79).
module.exports = function privateStoreListSell(seller, customer) {
    const store = seller.fetchPrivateStore?.() || { items: [] };
    const rows = (store.items || []).map((row) => ({ row, item: seller.backpack.fetchItemRaw(row.objectId) }))
        .filter(({ row, item }) => item && !item.fetchEquipped() && item.fetchAmount() >= row.count);
    const packet = new SendPacket(0x9b);
    packet.writeD(seller.fetchId()).writeD(store.packageSale ? 1 : 0).writeD(WireD.bounded(customer.backpack.fetchTotalAdena())).writeD(rows.length);
    rows.forEach(({ row, item }) => {
        packet.writeD(item.fetchClass2()).writeD(item.fetchId()).writeD(item.fetchSelfId()).writeD(WireD.bounded(row.count))
            .writeH(0).writeH(WireH.bounded(item.fetchEnchantLevel?.() || 0)).writeH(0)
            .writeD(bodyPart(item)).writeD(WireD.bounded(row.price)).writeD(WireD.bounded(item.fetchPrice()));
    });
    return packet.fetchBuffer();
};
