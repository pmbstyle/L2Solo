const ServerResponse = invoke('GameServer/Network/Response');
const Warehouse = invoke('GameServer/Warehouse/PersonalWarehouse');
const ClanWarehouse = invoke('GameServer/Warehouse/ClanWarehouse');

function lines(buffer) {
    if (!Buffer.isBuffer(buffer) || buffer.length < 5) return null;
    const count = buffer.readInt32LE(1);
    if (!Number.isSafeInteger(count) || count < 0 || count > 100 || buffer.length !== 5 + (count * 8)) return null;
    return Array.from({ length: count }, (_, index) => ({
        objectId: buffer.readInt32LE(5 + (index * 8)),
        amount: buffer.readInt32LE(9 + (index * 8))
    }));
}

module.exports = async function warehouseDeposit(session, buffer) {
    const actor = session?.actor;
    try {
        if (!actor || session.characterLeaving) throw new Error('warehouse deposit window is not active');
        const requested = lines(buffer);
        if (!requested) throw new Error('malformed warehouse deposit packet');
        const active = session.activeWarehouse;
        if (!active || active.mode !== 'deposit') throw new Error('warehouse deposit window is not active');
        await (active.type === 'clan' ? ClanWarehouse : Warehouse).deposit(session, requested);
        if (!session || session.actor !== actor || session.characterLeaving) return;
        session.dataSendToMe(ServerResponse.itemsList(actor.backpack.fetchItems()));
    } catch (error) {
        utils.infoWarn('Warehouse', 'deposit rejected: %s', error.message);
        if (session && session.actor === actor && !session.characterLeaving) {
            if (/not enough adena/i.test(String(error?.message || ''))) {
                session.dataSendToMe(ServerResponse.systemMessage(279));
            }
            session.dataSendToMe(ServerResponse.actionFailed());
        }
    }
};
module.exports.lines = lines;
