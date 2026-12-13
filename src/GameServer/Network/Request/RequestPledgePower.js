const ReceivePacket = invoke('Packet/Receive');
const ClanService = invoke('GameServer/Clan/ClanService');
const ServerResponse = invoke('GameServer/Network/Response');

function isSameClanMember(clan, targetActor) {
    if (!clan || !targetActor) return false;
    const targetId = Number(targetActor.fetchId?.() || 0);
    if (!targetId) return false;
    if (typeof targetActor.fetchClanId === 'function' && Number(targetActor.fetchClanId()) !== Number(clan.id)) {
        return false;
    }
    if (Array.isArray(clan.members)) {
        return clan.members.some((entry) => Number(entry.id) === targetId);
    }
    return typeof targetActor.fetchClanId === 'function' && Number(targetActor.fetchClanId()) === Number(clan.id);
}

function isLiveActorSession(session, actor) {
    return Boolean(session && actor && session.actor === actor && !session.characterLeaving && !session.socket?.destroyed);
}

function requestPledgePower(session, buffer) {
    if (!session?.actor || session.characterLeaving) return Promise.resolve({ ok: false, code: 'no_actor' });
    if (!Buffer.isBuffer(buffer) || buffer.length < 9) {
        session.dataSendToMe?.(ServerResponse.actionFailed());
        return Promise.resolve({ ok: false, code: 'malformed_packet' });
    }
    const packet = new ReceivePacket(buffer);

    packet
        .readD()
        .readD();

    if (packet.data[1] === 3) {
        if (buffer.length < 13) {
            session.dataSendToMe?.(ServerResponse.actionFailed());
            return Promise.resolve({ ok: false, code: 'malformed_packet' });
        }
        packet.readD();
    }

    return consume(session, {
        memberId: packet.data[0],
        action: packet.data[1],
        privileges: packet.data[2] ?? 0
    });
}

function consume(session, data) {
    const actor = session?.actor;
    if (!actor || session.characterLeaving) {
        return Promise.resolve({ ok: false, code: 'no_actor' });
    }
    const clan = ClanService.clanForActor(actor);
    if (!clan) {
        session.dataSendToMe(ServerResponse.actionFailed());
        return Promise.resolve({ ok: false, code: 'no_clan' });
    }

    if (data.action === 1) {
        session.dataSendToMe(ServerResponse.managePledgePower(actor.fetchClanPrivileges()));
        return Promise.resolve({ ok: true });
    }

    const targetSession = ClanService.onlineSessionByActorId(data.memberId);
    const targetActor = targetSession?.actor || null;
    if (data.action === 2) {
        if (!ClanService.isLeader(actor, clan) || !isSameClanMember(clan, targetActor)) {
            session.dataSendToMe(ServerResponse.actionFailed());
            return Promise.resolve({ ok: false, code: 'not_authorized' });
        }
        session.dataSendToMe(ServerResponse.managePledgePower(targetActor.fetchClanPrivileges()));
        return Promise.resolve({ ok: true });
    }

    if (data.action === 3) {
        if (!ClanService.isLeader(actor, clan) || !isSameClanMember(clan, targetActor)) {
            session.dataSendToMe(ServerResponse.actionFailed());
            return Promise.resolve({ ok: false, code: 'not_authorized' });
        }
        return ClanService.setPrivileges(actor, targetActor, data.privileges).then((result) => {
            if (!result.ok) {
                if (isLiveActorSession(session, actor)) session.dataSendToMe(ServerResponse.actionFailed());
                return result;
            }
            if (isLiveActorSession(targetSession, targetActor)) {
                targetSession.dataSendToMe(ServerResponse.userInfo(targetActor));
                targetSession.dataSendToMe(ServerResponse.pledgeShowInfoUpdate(clan));
            }
            return result;
        }).catch((err) => {
            utils.infoWarn('Clan', 'set clan member privileges failed: %s', err.message);
            if (isLiveActorSession(session, actor)) session.dataSendToMe(ServerResponse.actionFailed());
            return { ok: false, code: 'privileges_failed' };
        });
    }

    session.dataSendToMe(ServerResponse.actionFailed());
    return Promise.resolve({ ok: false, code: 'invalid_action' });
}

requestPledgePower.consume = consume;
module.exports = requestPledgePower;
