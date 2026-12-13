const ServerResponse = invoke('GameServer/Network/Response');
const Warehouse = invoke('GameServer/Warehouse/PersonalWarehouse');
const ClanWarehouse = invoke('GameServer/Warehouse/ClanWarehouse');
const WithdrawLimits = require('../../Warehouse/WarehouseWithdrawLimits');
// Same packet lines as a deposit: count, then objectId and amount per line.
const { lines } = invoke('GameServer/Network/Request/WarehouseDeposit');

module.exports = async function warehouseWithdraw(session, buffer) {
    const actor = session?.actor;
    try {
        if (!actor || session.characterLeaving) throw new Error('warehouse withdrawal window is not active');
        const requested = lines(buffer);
        if (!requested) throw new Error('malformed warehouse withdrawal packet');
        const active = session.activeWarehouse;
        if (!active || active.mode !== 'withdraw' || !['personal', 'clan'].includes(active.type)) {
            throw new Error('warehouse withdrawal window is not active');
        }
        const clan = active.type === 'clan';
        const items = await (clan ? ClanWarehouse : Warehouse).withdraw(session, requested);
        if (!session || session.actor !== actor || session.characterLeaving) return;
        if (actor.session === session) actor.statusUpdateVitals?.(actor);
        session.dataSendToMe(ServerResponse.itemsList(actor.backpack.fetchItems()));
        if (session.activeWarehouse === active) {
            session.dataSendToMe(ServerResponse.wareHouseWithdrawalList(
                items, actor.backpack.fetchTotalAdena(), clan ? 2 : 1
            ));
        }
    } catch (error) {
        utils.infoWarn('Warehouse', 'withdraw rejected: %s', error.message);
        if (session && session.actor === actor && !session.characterLeaving) {
            const message = WithdrawLimits.systemMessageFor(error);
            if (message) session.dataSendToMe(ServerResponse.systemMessage(message));
            session.dataSendToMe(ServerResponse.actionFailed());
        }
    }
};
