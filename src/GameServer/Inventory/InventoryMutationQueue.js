const { AsyncLocalStorage } = require('node:async_hooks');

// NPC sales, purchases and item awards must not publish stale stack amounts
// over each other while their SQLite writes are awaiting completion.
// A relog creates a new backpack object for the same persistent inventory.
const characters = new Map();
const unowned = new WeakMap();
const activeLocks = new AsyncLocalStorage();
const activeCharacterTokens = new Map();
const activeUnownedTokens = new WeakMap();

function characterKey(id) {
    const numeric = Number(id);
    return Number.isFinite(numeric) && numeric !== 0 ? numeric : null;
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

module.exports = {
    run,
    flushCharacter,
    hasPending: (id) => {
        const key = characterKey(id);
        return key !== null && characters.has(key);
    }
};
