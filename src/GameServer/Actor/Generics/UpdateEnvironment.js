const ServerResponse = invoke('GameServer/Network/Response');
const World          = invoke('GameServer/World/World');
const { CLIENT_VISIBILITY_RADIUS } = invoke('GameServer/World/WorldConstants');
const SpeckMath      = invoke('GameServer/SpeckMath');
const TownGuard      = invoke('GameServer/Npc/TownGuard');
const NpcAggro       = invoke('GameServer/Npc/NpcAggro');

function isBotSession(session) {
    return !!session && (
        session.botSession === true ||
        session.constructor?.name === 'BotSession' ||
        String(session.accountId || '').startsWith('bot_')
    );
}

function updateEnvironment(session, actor, { immediateNpcInfo = false, forceRefresh = false } = {}) {
    const siege = require('../../Siege/Runtime');
    siege.syncRelation(session, actor);
    const actorArea = new SpeckMath.Circle(actor.fetchLocX(), actor.fetchLocY(), CLIENT_VISIBILITY_RADIUS);
    const npcs = World.fetchNpcsInRadius(actor.fetchLocX(), actor.fetchLocY(), CLIENT_VISIBILITY_RADIUS).filter((ob) => ob.state.fetchDead() === false) ?? [];

    if (forceRefresh || new SpeckMath.Point(actor.previousXY?.locX ?? 0, actor.previousXY?.locY ?? 0).distance(new SpeckMath.Point(actor.fetchLocX(), actor.fetchLocY())) >= 1000) {
        require('../../ClanHall/Doors').sync(session, actor, true);
        require('../../World/GardenOfEvaDoors').sync(session, actor, true);
        siege.syncDoors(session, actor, true);
        const thrones = require('../../Siege/Thrones');
        thrones.sync(session, actor, true);
        invoke('GameServer/AfkTrade/AfkTradeService').refreshVisibility(session, actor);
        const sourceIsBot = isBotSession(session);
        const teleportSequence = actor.teleportSequence;
        // A bot's session discards packets (BotSession.dataSendToMe): no NpcInfo or timer for it.
        if (!sourceIsBot) npcs.forEach((npc) => {
            if (npc.siegeType === 'door') return;
            const sendNpcInfo = () => {
                if (session.actor !== actor || session.characterLeaving || session.socket?.destroyed
                    || actor.fetchIsOnline?.() === false || actor.teleportSequence !== teleportSequence
                    || npc.siegeType && npc.siegeRemoved) return;
                session.dataSendToMe(ServerResponse.npcInfo(npc));
            };
            if (immediateNpcInfo) {
                sendNpcInfo();
            } else {
                // Gives a sense of random NPC Animation to the actor.
                setTimeout(sendNpcInfo, utils.randomNumber(2000));
            }
        });

        // Bot movement only refreshes real clients. A real player entering
        // visibility also wakes dormant preload AI, whose next ordinary tick
        // may still be 30 seconds away. Already active bots keep their cadence.
        const visibleUsers = sourceIsBot && typeof World.fetchVisibleRealPlayers === 'function'
            ? World.fetchVisibleRealPlayers(session, actor)
            : World.fetchVisibleUsers(session, actor);
        visibleUsers.forEach((user) => {
            const userIsBot = isBotSession(user);

            // BotSession.dataSendToMe() intentionally discards packets. Do not
            // build the expensive CharInfo/relation/store payloads for a bot
            // observer, and do not build the source snapshot for a bot source.
            // Real clients still receive the complete visibility refresh.
            if (!sourceIsBot) {
                if (userIsBot && user.aiActive && user.hotActorLod?.tier === 'preload') {
                    invoke('GameServer/Bot/BotAI').wakeup(user);
                }
                session.dataSendToMe(ServerResponse.charInfo(user.actor));
                const chair = thrones.chairPacket(user.actor);
                if (chair) session.dataSendToMe(chair);
                session.dataSendToMe(ServerResponse.relationChanged(user.actor));

                const visibleStoreType = user.actor.fetchPrivateStoreType && user.actor.fetchPrivateStoreType();
                const storeTitle = user.actor.fetchPrivateStore?.()?.title || user.actor.fetchTitle();
                if (visibleStoreType === 1) {
                    session.dataSendToMe(ServerResponse.privateStoreMsg(user.actor, storeTitle));
                } else if (visibleStoreType === 3) {
                    session.dataSendToMe(ServerResponse.privateStoreBuyMsg(user.actor, storeTitle));
                } else if (visibleStoreType === 5) {
                    session.dataSendToMe(ServerResponse.recipeShopMsg(user.actor));
                }
            }

            if (!userIsBot) {
                user.dataSendToMe(ServerResponse.charInfo(actor));
                user.dataSendToMe(ServerResponse.relationChanged(actor));
            }

        });

        actor.previousXY = actorArea.toCoords();
    }

    if (!isBotSession(session)) {
        require('../../World/GroundItemVisibility').sync(session, actor, World, { forceRefresh });
    }

    // Detect hostile NPCs.  This same gate is used by hot-bot movement and
    // respawn processing, so the actor type cannot change auto-aggro rules.
    NpcAggro.engageNearby(session, actor, { npcs });

    // C4 guards are not ordinary hostile mobs: they seek only red names and
    // use line-of-sight before entering combat.
    TownGuard.engageNearby(session, actor, npcs);
}

module.exports = updateEnvironment;
module.exports.isBotSession = isBotSession;
