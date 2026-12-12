const ItemTemplateIndex = require('../../Item/ItemTemplateIndex');
const SendPacket = invoke('Packet/Send');
const DataCache = invoke('GameServer/DataCache');
const WireD = invoke('Packet/WireD');
const WireH = invoke('Packet/WireH');
const ItemSlot = invoke('GameServer/Item/ItemSlot');

function bodyPart(item) {
    return WireD.bounded(ItemSlot.bodyPart(item));
}

function templateItem(row, template) {
    const kind = String(template.template?.kind || '');
    const slot = template.etc?.slot;
    return {
        fetchSelfId: () => template.selfId ?? row.selfId,
        isWearable: () => (kind
            ? ['Armor', 'Weapon'].includes(kind.split('.')[0])
            : Number.isInteger(slot)),
        fetchSlot: () => slot ?? 0
    };
}

// C4 PrivateStoreManageListBuy (0xb7): selectable inventory templates and
// the demand already configured by the player.
module.exports = function privateStoreManageListBuy(actor, store) {
    const packet = new SendPacket(0xb7);
    const candidates = actor.backpack.fetchItems().filter((item) => item.fetchSelfId() !== 57);
    packet.writeD(actor.fetchId()).writeD(WireD.bounded(actor.backpack.fetchTotalAdena())).writeD(candidates.length);
    candidates.forEach((item) => {
        packet.writeD(item.fetchSelfId()).writeH(0).writeD(WireD.bounded(item.fetchAmount())).writeD(WireD.bounded(item.fetchPrice()))
            .writeH(0).writeD(bodyPart(item)).writeH(item.fetchClass2());
    });
    const rows = (store?.items || []).map((row) => ({ row, template: ItemTemplateIndex.find(DataCache.items, row.selfId) })).filter((entry) => entry.template);
    packet.writeD(rows.length);
    rows.forEach(({ row, template }) => {
        const item = templateItem(row, template);
        const templatePrice = WireD.bounded(template.template?.price || 0);
        packet.writeD(row.selfId).writeH(WireH.bounded(row.enchant || 0)).writeD(WireD.bounded(row.count)).writeD(templatePrice)
            .writeH(0).writeD(bodyPart(item)).writeH(template.template?.class2 || 0)
            .writeD(WireD.bounded(row.price)).writeD(templatePrice);
    });
    return packet.fetchBuffer();
};
