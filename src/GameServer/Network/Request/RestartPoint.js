const ReceivePacket = invoke('Packet/Receive');
const ServerResponse = invoke('GameServer/Network/Response');

function restartPoint(session, buffer) {
    const packet = new ReceivePacket(buffer);

    packet
        .readD(); // Restart point

    consume(session, {
        location: packet.data[0]
    });
}

function consume(session, data) {
    const actor = session.actor;
    if (!actor || !actor.state?.fetchDead?.() || !actor.isDead()) {
        return;
    }

    const hallRuntime = require('../../ClanHall/Runtime');
    const location = Number(data.location);
    const siegeRuntime = require('../../Siege/Runtime');
    const siege = siegeRuntime.restartOptions(actor);
    const hallRestart = location === 1 && !siege ? hallRuntime.destination(actor) : null;
    const castleRestart = location === 2 ? (siege?.castle || siegeRuntime.castleDestination(actor)) : null;
    const flagRestart = location === 3 ? siege?.headquarters : null;
    if (location === 1 && !hallRestart || location === 2 && !castleRestart || location === 3 && !flagRestart) {
        session.dataSendToMe(ServerResponse.actionFailed());
        return;
    }

    const ArenaDuelService = invoke('GameServer/World/ArenaDuelService');
    const arenaDeath = session.arenaDeath === true && ArenaDuelService.duelForActor?.(actor);
    const TownRespawn = invoke('GameServer/World/TownRespawn');
    const destination = arenaDeath
        ? invoke('GameServer/World/GiranArena').RESTART
        : hallRestart || castleRestart || flagRestart || siege?.town || TownRespawn.restartCoords(actor);
    const Generics = invoke(path.actor);

    // Revive (C4 doRevive: 70 % HP) before TeleportTo checks HP/dead state.
    Generics.revive(session, actor, {
        delayMs: 0,
        restoreExpPercent: arenaDeath ? null : hallRestart ? hallRuntime.expRestore(actor) : castleRestart
            ? require('../../Siege/CastleServices').recovery(actor, 'exp') || null : null,
        recoveryReason: hallRestart && !arenaDeath ? 'restart_to_clan_hall' : 'restart_to_town'
    });
    session.dataSendToMe(ServerResponse.userInfo(actor));

    Generics.teleportTo(session, actor, destination, { followCompanions: !(castleRestart || flagRestart),
        siegeReason: 'respawn', immediate: session.playerAutopilot === true });
    if (arenaDeath) ArenaDuelService.release(session, 'player_death');
}

module.exports = restartPoint;
module.exports.consume = consume;
