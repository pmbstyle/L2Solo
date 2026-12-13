const ServerResponse = invoke('GameServer/Network/Response');

// Lisvus C4 fdc7e33: AttackStanceTaskManager expires the last combat event
// after 15 seconds; expiry only stops the stance, never actor automation.
const IDLE_TIMEOUT_MS = 15000;
const pending = new WeakMap();

function clear(actor) {
    const entry = pending.get(actor);
    if (entry) clearTimeout(entry.timer);
    pending.delete(actor);
}

function isSummonOrPet(actor) {
    return actor?.fetchIsSummon?.() === true || actor?.fetchIsPet?.() === true;
}

function resolveBroadcastSession(session, actor) {
    if (isSummonOrPet(actor)) {
        const ownerId = Number(actor.fetchOwnerId?.()) || 0;
        const World = ownerId > 0 ? invoke('GameServer/World/World') : null;
        return actor.ownerSession
            || (ownerId > 0 ? World.registeredActorById?.(ownerId)?.session : null)
            || (ownerId > 0 ? (World.user?.sessions || []).find((s) => Number(s?.actor?.fetchId?.()) === ownerId) : null)
            || actor.session
            || session;
    }
    return actor.session || session;
}

function schedule(session, actor, delay, { requireCombats = true } = {}) {
    clear(actor);
    const entry = {};
    pending.set(actor, entry);
    entry.timer = setTimeout(() => {
        if (pending.get(actor) !== entry) return;
        pending.delete(actor);
        if (actor.state?.fetchDead?.()) return;
        if (requireCombats) {
            if (!actor.state?.fetchCombats?.()) return;
            actor.state.setCombats(false);
        } else if (actor.state?.fetchCombats?.()) {
            return;
        }
        // Ending a stance must not abort movement, pickup or other automation.
        const ownerSession = resolveBroadcastSession(session, actor);
        if (!ownerSession || ownerSession.characterLeaving || ownerSession.socket?.destroyed || ownerSession.actor === null) return;
        ownerSession.dataSendToMeAndOthers?.(ServerResponse.autoAttackStop(actor.fetchId()), actor);
    }, delay);
    entry.timer.unref?.();
}

function refresh(session, actor) {
    // NPCs own a separate combat loop and its lifetime must stay with that loop.
    if (!actor.fetchKind && actor.state?.fetchCombats?.()) schedule(session, actor, IDLE_TIMEOUT_MS);
}

function scheduleIdleStop(session, actor) {
    // An idle swing that broadcasts Attack (0x05) puts the C4 client into visual
    // combat stance even if it misses or aborts before impact. Schedule expiry
    // without entering server combat state or renewing an active stance timer.
    if ((!actor.fetchKind || isSummonOrPet(actor)) && !actor.state?.fetchCombats?.() && !actor.state?.fetchDead?.()) {
        schedule(session, actor, IDLE_TIMEOUT_MS, { requireCombats: false });
    }
}

module.exports = { refresh, scheduleIdleStop, clear };
