const SendPacket = invoke('Packet/Send');
const Data = invoke('GameServer/DataCache');
const Item = invoke('GameServer/Item/Item');
const ItemSlot = invoke('GameServer/Item/ItemSlot');
const ItemTemplateIndex = require('../../Item/ItemTemplateIndex');
const PAGE_SIZE = 40;

// Lisvus C4 MultiSellList: 0xd0, up to 40 entries per page.
function multiSellList(listId, rows, page = 1, finished = true) {
    const packet = new SendPacket(0xd0)
        .writeD(listId).writeD(page).writeD(finished ? 1 : 0).writeD(PAGE_SIZE).writeD(rows.length);
    const itemFor = entry => {
        const template = ItemTemplateIndex.find(Data.items, entry.selfId);
        if (!template) throw Error(`Missing multisell item ${entry.selfId}`);
        return new Item(0, utils.crushOb(template));
    };
    rows.forEach((row, index) => {
        const entryId = ((page - 1) * PAGE_SIZE + index + 1) * 100000;
        packet.writeD(entryId).writeC(1).writeH(1).writeH(row.required.length);
        const product = itemFor(row.result);
        // A shop template fits either ear/finger; an equipped instance has one slot.
        const slot = product.fetchSlot();
        const bodyPart = [1, 4].includes(slot) ? 2 ** slot + 2 ** (slot + 1) : ItemSlot.bodyPart(product);
        packet.writeH(product.fetchSelfId()).writeD(bodyPart)
            .writeH(product.fetchClass2()).writeD(row.result.amount).writeH(0);
        for (const entry of row.required) {
            const ingredient = itemFor(entry);
            packet.writeH(ingredient.fetchSelfId()).writeH(ingredient.fetchClass2())
                .writeD(entry.amount).writeH(0);
        }
    });
    return packet.fetchBuffer();
}

multiSellList.PAGE_SIZE = PAGE_SIZE;
module.exports = multiSellList;
