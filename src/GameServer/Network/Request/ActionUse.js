const C4ProtocolNative = require('../../../C4ProtocolNative');

function actionUse(session, buffer) {
    const [actionId, ctrl, shift] = C4ProtocolNative.decodeFields(buffer, 'ddc').ints;

    return consume(session, {
        actionId,
        ctrl,
        shift
    });
}

function consume(session, data) {
    return session.actor.basicAction(data);
}

module.exports = actionUse;
