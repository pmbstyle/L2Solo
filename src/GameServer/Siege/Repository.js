function install(connection) {
    connection.exec(`
        CREATE TABLE IF NOT EXISTS castle_sieges (
            castleId INTEGER PRIMARY KEY,
            state TEXT NOT NULL CHECK(json_valid(state))
        )
    `);
}

function create({ one, write, enqueue, performTransaction, withCharacterFlush }) {
    function saveCastleSiege(castleId, state) {
        write(`INSERT INTO castle_sieges (castleId, state) VALUES (?, ?)
            ON CONFLICT(castleId) DO UPDATE SET state = excluded.state`, [castleId, JSON.stringify(state)]);
    }

    return {
        loadCastleSiege(castleId) {
            const row = one('SELECT state FROM castle_sieges WHERE castleId = ?', [castleId]);
            return row ? JSON.parse(row.state) : null;
        },
        saveCastleSiege,
        placeCastleHeadquarters(castleId, characterId, prepare) {
            const operation = 'siege:headquarters';
            return withCharacterFlush(characterId, () => enqueue(() => {
                const plan = prepare();
                if (typeof plan === 'string') return plan;
                const { itemId, selfId, amount, count, state, publish } = plan;
                const paid = performTransaction(() => {
                    const debit = write(`UPDATE items SET amount = amount - ?
                        WHERE id = ? AND characterId = ? AND selfId = ? AND amount = ? AND equipped = 0`,
                    [count, itemId, characterId, selfId, amount]);
                    if (!debit.affectedRows) return false;
                    saveCastleSiege(castleId, state);
                    return true;
                }, operation);
                if (!paid) return 'The required items changed before the cast completed.';
                // Publish before the queue can admit any later inventory writes.
                publish();
                return null;
            }, { operation }));
        }
    };
}

module.exports = { install, create };
