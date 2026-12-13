'use strict';

const World = invoke('GameServer/World/World');
const AttackRange = invoke('GameServer/Actor/AttackRange');
const ArenaCombatRules = invoke('GameServer/World/ArenaCombatRules');
const SummonPvp = require('../SummonPvp');

function attackExec(session, actor, data) {
    const attackRange = AttackRange.fetchNormalAttackRange(actor, data);
    const moveGeneration = Number(actor.moveRequestGeneration || 0);

    function sendActionFailed() {
        if (!session || session.actor !== actor || session.characterLeaving || session.socket?.destroyed) return;
        if (Number(actor.moveRequestGeneration || 0) !== moveGeneration || actor.isDead?.()) return;
        session.dataSendToMe?.(invoke('GameServer/Network/Response').actionFailed());
    }

    function canStartAttack() {
        if (session.actor !== actor || Number(actor.moveRequestGeneration || 0) !== moveGeneration) return false;
        if (actor.isDead?.()) return false;
        const restrictions = invoke('GameServer/Effects/EffectRestrictions');
        if (!restrictions.canAttack(actor)) {
            restrictions.reject(session);
            return false;
        }
        if (actor.isBlocked?.()) {
            invoke(path.actor).queueRequest(session, actor, 'attack', data);
            return false;
        }
        return true;
    }

    function scheduleAttack(target, callback, range = attackRange) {
        // A cast or swing may start while target lookup or travel is pending.
        // Queue the original request, including its PvP permission flags.
        if (!canStartAttack()) return;
        actor.automation.scheduleAction(session, actor, target, range, () => {
            if (canStartAttack()) callback();
        }, { collisionAware: true, action: 'attack' });
    }

    const handleNpc = (npc) => {
        try {
            if (SummonPvp.isSummon(npc)) {
                if (!canStartAttack() || !SummonPvp.allowRequest(session, actor, npc, data.ctrl)) return;
                scheduleAttack(npc, () => {
                    if (SummonPvp.allowRequest(session, actor, npc, data.ctrl)) actor.attack.meleeHit(session, npc);
                });
                return;
            }

            const attackable = npc.fetchAttackable?.() === true || data.ctrl === true;
            scheduleAttack(npc, () => {
                if (attackable) {
                    actor.attack.meleeHit(session, npc);
                }
                else {
                    World.npcTalk(session, npc);
                }
            }, attackable ? attackRange : AttackRange.TALK_RANGE);
        }
        catch (err) {
            utils.infoWarn('GameServer', 'Attack -> ' + err);
            sendActionFailed();
        }
    };

    const handleUser = (user) => {
        try {
            scheduleAttack(user, () => {
                if (data.ctrl || user.fetchPvpFlag?.() > 0 || user.fetchKarma?.() > 0
                    || require('../../Siege/Runtime').enemies(actor, user)) {
                    if (!ArenaCombatRules.canInteract(actor, user)) return;
                    if (utils.isInPeaceZone(actor.fetchLocX(), actor.fetchLocY(), actor.fetchLocZ?.())
                        || utils.isInPeaceZone(user.fetchLocX(), user.fetchLocY(), user.fetchLocZ?.())) {
                        const ServerResponse = invoke('GameServer/Network/Response');
                        session.dataSendToMe(ServerResponse.speak(actor, { kind: 0, text: "You cannot attack players in a peace zone." }));
                        return;
                    }
                    actor.attack.meleeHit(session, user);
                }
            });
        }
        catch (err) {
            utils.infoWarn('GameServer', 'Attack -> ' + err);
            sendActionFailed();
        }
    };

    World.fetchNpc(data.id).then(handleNpc).catch(() => {
        World.fetchUser(data.id).then(handleUser).catch((err) => {
            sendActionFailed();
            if (err && err.message !== 'user_not_found') {
                utils.infoWarn('GameServer', 'Attack -> ' + err);
            }
        });
    });
}

module.exports = attackExec;
