const SendPacket = invoke('Packet/Send');
const WireD = invoke('Packet/WireD');
const WireH = invoke('Packet/WireH');
const ItemSlot = invoke('GameServer/Item/ItemSlot');

function bodyPart(item) {
    return WireD.bounded(ItemSlot.bodyPart(item));
}

// C4 PrivateStoreManageListSell (0x9a): inventory candidates followed by
// the current private-sell list.
module.exports = function privateStoreManageListSell(actor, store) {
    const packet = new SendPacket(0x9a);
    const listed = new Map((store?.items || []).map((row) => [Number(row.objectId), row]));
    const available = actor.backpack.fetchItems().filter((item) => !item.fetchEquipped() && item.fetchSelfId() !== 57);

    packet.writeD(actor.fetchId()).writeD(store?.packageSale ? 1 : 0).writeD(WireD.bounded(actor.backpack.fetchTotalAdena()));
    packet.writeD(available.length);
    available.forEach((item) => {
        packet.writeD(item.fetchClass2()).writeD(item.fetchId()).writeD(item.fetchSelfId())
            .writeD(WireD.bounded(item.fetchAmount())).writeH(WireH.bounded(item.fetchEnchantLevel?.() || 0)).writeH(0).writeH(0)
            .writeD(bodyPart(item)).writeD(WireD.bounded(listed.get(Number(item.fetchId()))?.price || item.fetchPrice()));
    });

    const current = (store?.items || []).map((row) => ({ row, item: actor.backpack.fetchItemRaw(row.objectId) })).filter((entry) => entry.item);
    packet.writeD(current.length);
    current.forEach(({ row, item }) => {
        packet.writeD(item.fetchClass2()).writeD(item.fetchId()).writeD(item.fetchSelfId())
            .writeD(WireD.bounded(row.count)).writeH(WireH.bounded(item.fetchEnchantLevel?.() || 0)).writeH(0).writeH(0)
            .writeD(bodyPart(item)).writeD(WireD.bounded(row.price)).writeD(WireD.bounded(item.fetchPrice()));
    });
    return packet.fetchBuffer();
};
