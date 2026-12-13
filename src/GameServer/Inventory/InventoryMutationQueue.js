const { AsyncLocalStorage } = require('node:async_hooks');

// NPC sales, purchases and item awards must not publish stale stack amounts
// over each other while their SQLite writes are awaiting completion.
// A relog creates a new backpack object for the same persistent inventory.
const characters = new Map();
const unowned = new WeakMap();
const activeLocks = new AsyncLocalStorage();
const activeCharacterTokens = new Map();
const activeUnownedTokens = new WeakMap();
const unownedIds = new WeakMap();
let nextUnownedId = 1;

function characterKey(id) {
    const numeric = Number(id);
    return Number.isFinite(numeric) && numeric !== 0 ? numeric : null;
}

function unownedOrder(obj) {
    let id = unownedIds.get(obj);
    if (id === undefined) {
        id = nextUnownedId++;
        unownedIds.set(obj, id);
    }
    return id;
}

function target(actorOrBackpack) {
    if (!actorOrBackpack || typeof actorOrBackpack !== 'object') return actorOrBackpack;
    const bag = actorOrBackpack.backpack && typeof actorOrBackpack.backpack === 'object'
        ? actorOrBackpack.backpack
        : actorOrBackpack;
    if (characterKey(bag.ownerId) !== null) return bag;
    const actorId = characterKey(actorOrBackpack.fetchId?.());
    if (actorId !== null) return { ownerId: actorId };
    return bag;
}

function run(backpack, work) {
    const ownedKey = characterKey(backpack?.ownerId);
    const owned = ownedKey !== null;
    if (!owned && (!backpack || typeof backpack !== 'object')) {
        try { return Promise.resolve(work()); }
        catch (error) { return Promise.reject(error); }
    }
    const pending = owned ? characters : unowned;
    const tokens = owned ? activeCharacterTokens : activeUnownedTokens;
    const key = owned ? ownedKey : backpack;
    const held = activeLocks.getStore();
    if (held && held.get(key) !== undefined && tokens.get(key) === held.get(key)) {
        try { return Promise.resolve(work()); }
        catch (error) { return Promise.reject(error); }
    }
    const previous = pending.get(key);
    const token = Symbol('inventory-mutation');
    const nextLocks = new Map(held || []);
    nextLocks.set(key, token);
    let releasePlaceholder;
    const placeholder = new Promise((resolve) => { releasePlaceholder = resolve; });
    // Register before starting work synchronously so hooks invoked during
    // work()'s synchronous prefix observe hasPending(id) === true and queue
    // any non-re-entrant mutation behind this turn instead of interleaving.
    pending.set(key, placeholder);

    const execute = () => {
        tokens.set(key, token);
        let inner;
        try { inner = Promise.resolve(activeLocks.run(nextLocks, work)); }
        catch (error) { inner = Promise.reject(error); }
        return inner.finally(() => {
            if (tokens.get(key) === token) tokens.delete(key);
        });
    };
    const result = previous ? previous.then(execute) : execute();
    const cleanup = () => {
        if (pending.get(key) === placeholder) pending.delete(key);
        releasePlaceholder();
    };
    result.then(cleanup, cleanup);
    return result;
}

function runMany(targets, work) {
    const entries = [];
    const seenOwned = new Set();
    const seenUnowned = new Set();
    for (const raw of targets || []) {
        const resolved = target(raw);
        const ownedKey = characterKey(resolved?.ownerId);
        if (ownedKey !== null) {
            if (!seenOwned.has(ownedKey)) {
                seenOwned.add(ownedKey);
                entries.push({ kind: 0, order: ownedKey, target: resolved });
            }
        } else if (resolved && typeof resolved === 'object' && !seenUnowned.has(resolved)) {
            seenUnowned.add(resolved);
            entries.push({ kind: 1, order: unownedOrder(resolved), target: resolved });
        }
    }
    entries.sort((a, b) => (a.kind - b.kind) || (a.order - b.order));
    const step = (index) => {
        if (index >= entries.length) {
            try { return Promise.resolve(work()); }
            catch (error) { return Promise.reject(error); }
        }
        return run(entries[index].target, () => step(index + 1));
    };
    return step(0);
}

async function flushCharacter(id) {
    const key = characterKey(id);
    if (key === null) return;
    const held = activeLocks.getStore();
    if (held && held.get(key) !== undefined && activeCharacterTokens.get(key) === held.get(key)) {
        // Already running inside this character's active mutation turn.
        return;
    }
    while (characters.has(key)) await characters.get(key);
}

function hasPending(targetOrId) {
    if (targetOrId && typeof targetOrId === 'object') {
        const resolved = target(targetOrId);
        const ownedKey = characterKey(resolved?.ownerId);
        if (ownedKey !== null) return characters.has(ownedKey);
        return Boolean(resolved && typeof resolved === 'object' && unowned.has(resolved));
    }
    const key = characterKey(targetOrId);
    return key !== null && characters.has(key);
}

module.exports = {
    run,
    runMany,
    target,
    flushCharacter,
    hasPending
};
