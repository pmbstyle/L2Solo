const SendPacket = invoke('Packet/Send');
const ItemSlot = invoke('GameServer/Item/ItemSlot');
const WireD = invoke('Packet/WireD');
const WireH = invoke('Packet/WireH');

module.exports = (items) => {
    const visible = (items || []).filter((item) => (
        item
        && WireD.isRepresentable(item.fetchId?.())
        && WireD.isRepresentable(item.fetchSelfId?.())
    ));
    const packet = new SendPacket(0xb2).writeH(visible.length);
    for (const item of visible) {
        packet.writeH(item.fetchClass1())
            .writeD(item.fetchId())
            .writeD(item.fetchSelfId())
            .writeD(WireD.bounded(item.fetchAmount()))
            .writeH(item.fetchClass2())
            .writeH(0xff)
            .writeH(item.fetchEquipped() ? 1 : 0)
            .writeD(WireD.bounded(ItemSlot.bodyPart(item)))
            .writeH(WireH.bounded(item.fetchEnchantLevel?.() || 0))
            .writeH(0);
    }
    return packet.fetchBuffer();
};
