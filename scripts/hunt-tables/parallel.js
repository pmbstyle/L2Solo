'use strict';

const { fork } = require('node:child_process');
const C = require('./common');

// Each child needs its own game globals and seeded random stream. The preceding
// stages have already written the same input tables the serial builder reads.
function measure(name, options) {
    C.boot();
    const classes = C.readTable('classes'), gear = C.readTable('gear');
    if (name === 'rotation') return require('./rotation').build(classes, gear, options);
    if (name === 'ceilings') {
        // A ceiling search carries its previous weapon tier's result. Keep
        // all tiers together, splitting only between independent classes.
        const rotation = C.readTable('rotation');
        rotation.rows = Object.fromEntries(Object.entries(rotation.rows)
            .filter((_, index) => index % options.jobs === options.index));
        return require('./ceilings').build(classes, gear, C.readTable('mobs'), rotation, C.readTable('corrections'));
    }
    return require('./corrections').build({ classes, gear, mobs: C.readTable('mobs'),
        rotation: C.readTable('rotation') }, options);
}

// Restore the serial order before fitting ratios or writing JSON. Fitting each
// partition separately would change the medians and death rates.
function merge(name, parts) {
    const { body, counts, inputs } = parts[0];
    if (name !== 'corrections') {
        // JS enumerates numeric keys before split-kit strings. Use the class
        // catalogue to retain their order, even when a partition contains both.
        const rows = parts.flatMap(part => Object.entries(part.body.rows));
        const byKey = new Map(rows);
        if (byKey.size !== rows.length) throw Error('Duplicate rotation class');
        body.rows = {};
        const keys = name === 'ceilings' ? Object.keys(C.readTable('rotation').rows)
            : C.readTable('classes').classes.map(cls => cls.key ?? String(cls.classId));
        for (const key of keys) {
            if (byKey.has(key)) body.rows[key] = byKey.get(key);
        }
        if (Object.keys(body.rows).length !== rows.length || name === 'ceilings' && rows.length !== keys.length)
            throw Error('Inconsistent hunt class partitions');
        for (const key of Object.keys(counts)) counts[key] = parts.reduce((sum, part) => sum + part.counts[key], 0);
    } else {
        const ordered = parts.map(part => part.body.sample);
        const rows = ordered.flat().map((_, i) => ordered[i % parts.length][Math.floor(i / parts.length)]);
        if (rows.includes(undefined)) throw Error('Incomplete hunt table partition');
        body.sample = rows;
        body.corrections = require('./corrections').fit(rows);
        counts.sampled = rows.length;
        counts.simulatedHours = rows.length * body.hours;
    }
    return { body, counts, inputs };
}

async function build(name, { jobs, sample }) {
    const children = [];
    try {
        const parts = await Promise.all(Array.from({ length: jobs }, (_, index) => new Promise((resolve, reject) => {
            const child = fork(__filename, [name, JSON.stringify({ index, jobs, sample })]);
            children.push(child);
            let result;
            child.once('message', message => { result = message; });
            child.once('error', reject);
            child.once('exit', code => {
                if (code === 0 && result) resolve(result);
                else reject(Error(`${name} worker ${index} failed (${code})`));
            });
        })));
        return merge(name, parts);
    } finally {
        for (const child of children) if (child.exitCode === null) child.kill();
    }
}

if (require.main === module) {
    const result = measure(process.argv[2], JSON.parse(process.argv[3]));
    process.send(result, error => process.exit(error ? 1 : 0));
}

module.exports = { build, merge };
