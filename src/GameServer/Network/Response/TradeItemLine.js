const ItemSlot = invoke('GameServer/Item/ItemSlot');
const WireD = invoke('Packet/WireD');
const WireH = invoke('Packet/WireH');

function writeTradeItem(packet, item, amount = item.fetchAmount()) {
    packet
        .writeH(item.fetchClass1())
        .writeD(item.fetchId())
        .writeD(item.fetchSelfId())
        .writeD(WireD.bounded(amount))
        .writeH(item.fetchClass2())
        .writeH(0x00)
        .writeD(WireD.bounded(ItemSlot.bodyPart(item)))
        .writeH(WireH.bounded(item.fetchEnchantLevel?.() || 0))
        .writeH(0x00)
        .writeH(0x00);

    return packet;
}

module.exports = writeTradeItem;
