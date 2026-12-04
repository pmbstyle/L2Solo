// NPC sales and item awards must not publish stale stack amounts over each
// other while their SQLite writes are awaiting completion.
// A relog creates a new backpack object for the same persistent inventory.
const characters = new Map();
const unowned = new WeakMap();

function run(backpack, work) {
    const pending = backpack.ownerId ? characters : unowned;
    const key = backpack.ownerId || backpack;
    const previous = pending.get(key);
    let result;
    try { result = previous ? previous.then(work) : Promise.resolve(work()); }
    catch (error) { result = Promise.reject(error); }
    const settled = result.catch(() => {});
    pending.set(key, settled);
    settled.then(() => {
        if (pending.get(key) === settled) pending.delete(key);
    });
    return result;
}

async function flushCharacter(id) {
    while (characters.has(id)) await characters.get(id);
}

module.exports = { run, flushCharacter, hasPending: id => characters.has(id) };
