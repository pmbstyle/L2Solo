'use strict';

const C4ProtocolNative = require('../../../C4ProtocolNative');
const Inventory = invoke('GameServer/Pets/PetInventory');
const Response = invoke('GameServer/Network/Response');

function handler(action, size) {
    return (session, buffer) => {
        if (!session.actor || !buffer || buffer.length < size) return;
        let work;
        if (action === 'rename') {
            const [name] = C4ProtocolNative.decodeFields(buffer, 's').strings;
            work = Inventory.rename(session, name);
        } else if (action === 'use') {
            const [id] = C4ProtocolNative.decodeFields(buffer, 'd').ints;
            work = Inventory.use(session, id);
        } else {
            const [id, amount] = C4ProtocolNative.decodeFields(buffer, 'dd').ints;
            work = Inventory.transfer(session, id, amount, action);
        }
        Promise.resolve(work).catch(() => {
            if (!session.characterLeaving) session.dataSendToMe?.(Response.actionFailed());
        });
    };
}

module.exports = { rename: handler('rename', 3), use: handler('use', 5), deposit: handler('deposit', 9), withdraw: handler('withdraw', 9) };
