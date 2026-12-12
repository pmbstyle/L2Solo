const SendPacket = invoke('Packet/Send');
const WireD = invoke('Packet/WireD');
const WireH = invoke('Packet/WireH');
const ItemSlot = invoke('GameServer/Item/ItemSlot');

function bodyPart(item) {
    return WireD.bounded(ItemSlot.bodyPart(item));
}

function purchaseList(items, adena, listId = 0) {
    const packet = new SendPacket(0x11);

    packet
        .writeD(WireD.bounded(adena))
        .writeD(WireD.bounded(listId))
        .writeH(utils.size(items));

    items.forEach((item) => {
        packet
            .writeH(item.fetchClass1())
            .writeD(item.fetchId())
            .writeD(item.fetchSelfId())
            .writeD(WireD.bounded(item.fetchAmount()))
            .writeH(item.fetchClass2())
            .writeH(0x00) // ?
            .writeD(bodyPart(item))
            .writeH(WireH.bounded(item.fetchEnchantLevel?.() || 0))  // Enchant
            .writeH(0x00)  // ?
            .writeH(0x00)  // ?
            .writeD(WireD.bounded(item.fetchPrice()));
    });

    return packet.fetchBuffer();
}

module.exports = purchaseList;
