#!/usr/bin/env node
'use strict';

const fs = require('node:fs');
const path = require('node:path');
const net = require('node:net');
const { spawn } = require('node:child_process');
const { randomBytes } = require('node:crypto');
const { setTimeout: delay } = require('node:timers/promises');
const root = path.resolve(__dirname, '..');
const directory = path.join(root, 'tmp', 'siege-lab');
const portOffset = Number(process.env?.L2NODE_SIEGE_LAB_PORT_OFFSET || 0);
if (!Number.isInteger(portOffset) || portOffset < 0 || portOffset > 65535 - 18088) throw Error('Invalid siege lab port offset');
const live = path.join(directory, portOffset ? `current-${portOffset}.json` : 'current.json');
const defaultPorts = { auth: 2106, game: 17777, observer: 18088 };
const observerAccount = 'siegewatch';
const operation = process.argv[2];
const squads = [
    { role: 'siege', lineup: [['Bastion', 5], ['Anvil', 57], ['Rivet', 57], ['Lantern', 30], ['Cantor', 17],
        ['Chorus', 21], ['Sabre', 34], ['Breaker', 46], ['Bulwark', 33]] },
    { role: 'ranged', lineup: [['Aster', 43], ['Talon', 9], ['Fletch', 9], ['Ember', 12], ['Cinder', 12],
        ['Vesper', 40], ['Sable', 40], ['Beacon', 17], ['Volley', 9]] },
    { role: 'assault', lineup: [['Rampart', 33], ['Mercy', 16], ['Vanguard', 2], ['Harrier', 46], ['Sentinel', 5],
        ['Steel', 2], ['Refrain', 34], ['Ward', 17], ['Pike', 46]] },
    { role: 'reserve', lineup: [['Gatewatch', 5], ['Mender', 30], ['Steward', 17], ['Arrow', 9], ['Flint', 12],
        ['March', 21], ['Shield', 33], ['Oak', 2], ['Hammer', 46]] }
];

function available(port) {
    return new Promise((resolve, reject) => {
        const socket = net.createServer();
        socket.once('error', reject);
        socket.listen(port, '127.0.0.1', () => socket.close(resolve));
    });
}

function running(pid) {
    try { process.kill(pid, 0); return true; }
    catch (error) {
        if (error.code === 'EPERM') return true;
        if (error.code === 'ESRCH') return false;
        throw error;
    }
}

function readCurrent() {
    return fs.existsSync(live) ? JSON.parse(fs.readFileSync(live, 'utf8')) : null;
}

function belongsToRun({ run, instance }) {
    return typeof run === 'string' && path.dirname(run) === directory && /^[a-f0-9]{32}$/.test(instance);
}

function readSnapshot(run) {
    const snapshot = path.join(run, 'state.json');
    return fs.existsSync(snapshot) ? JSON.parse(fs.readFileSync(snapshot, 'utf8')) : null;
}

function labRunning(state) {
    if (!state || !Number.isSafeInteger(state.pid) || state.pid <= 0 || !running(state.pid)) return false;
    if (typeof state.run !== 'string' || path.dirname(state.run) !== directory) return false;
    const snapshot = readSnapshot(state.run);
    const age = Date.now() - Date.parse(snapshot?.time);
    return snapshot?.instance === state.instance && age >= 0 && age <= 15000;
}

async function seed(run, castle, rival, observerPassword, { weakerRival = false, weakRival = false, playerLed = false, playerDefense = false, procurement = false, secondAttacker = false, defenderParties, door } = {}) {
    process.env.L2NODE_CONFIG_FILE = path.join(run, 'world.ini');
    delete process.env.L2NODE_SHARED_CONFIG_FILE;
    require('../src/Global');
    const data = invoke('GameServer/DataCache');
    const db = invoke('Database');
    const life = invoke('GameServer/Bot/Population/BotLifeState');
    const combat = invoke('GameServer/Bot/Population/ColdCombatProfile');
    const placement = invoke('GameServer/Bot/Population/ActivationPlacement');
    const arrows = invoke('GameServer/Inventory/ArrowStock');
    const { siegeSkill, supplyList } = require('../src/GameServer/Siege/BotAttackPlan');
    const { profileFor } = require('../src/GameServer/Siege/BotSiegeProfiles');
    const { ARMOR_SETS } = require('../src/GameServer/Items/C4ArmorSets');
    const roles = invoke('GameServer/Bot/AI/BotRoles');
    const { CP_ALL } = require('../src/GameServer/Clan/ClanRules');
    const geo = invoke('GameServer/Geodata/GeodataEngine');
    const templates = new Map();
    data.init();
    for (const item of data.items) templates.set(item.selfId, item);
    geo.init();
    const profile = profileFor(castle.id);
    if (!profile) throw Error(`No autonomous siege route for ${castle.name}`);
    const approach = door === undefined ? (castle.name === 'Gludio' ? profile.approaches[0] : null)
        : profile.approaches.find(route => route.door === door);
    if (door !== undefined && !approach) throw Error(`Unknown outer approach ${door} for ${castle.name}`);
    db.init();
    async function seedClan(suffix, prefix, { weaponEnchant, commander = false, weak = false, partyCount = squads.length }) {
        const level = weak ? 62 : 74;
        const armorEnchant = weak ? 0 : 3;
        const selectedSquads = squads.slice(0, partyCount);
        const lineup = selectedSquads.flatMap(squad => squad.lineup);
        const bow = weak ? 285 : 289;
        const staff = weak ? 192 : 212;
        const sword = weak ? 72 : 2500;
        const caster = new Set([12, 16, 17, 30, 40, 43]);
        const weapons = weak ? new Map([[34, 2582], [2, 2582], [46, 265], [57, 160]])
            : new Map([[34, 5706], [2, 5706], [46, 270], [57, 164]]);
        const jewelry = weak ? [[853, 1], [853, 2], [916, 3], [884, 4], [884, 5]]
            : [[862, 1], [862, 2], [924, 3], [893, 4], [893, 5]];
        const members = [];
        const gludioDefense = commander && playerDefense && castle.name === 'Gludio';
        let spawn = { ...profile.camp, locX: profile.camp.locX - 2.5 * 45 };
        if (gludioDefense) {
            // Start the commander on the open courtyard floor. The center of the
            // courtyard bounds puts the first rank inside the client's masonry.
            spawn = { locX: -18887, locY: 112079, locZ: -2752 };
        } else if (commander && playerDefense) {
            const { bounds, point } = profile.steps.find(step => step.phase === 'courtyard').zone;
            spawn = { locX: (bounds[0] + bounds[3]) / 2 - 2.5 * 45, locY: (bounds[1] + bounds[4]) / 2, locZ: point.locZ };
        }
        for (const [index, [baseName, classId]] of lineup.entries()) {
            const human = commander && index === 0;
            const name = human ? 'SiegeCommander' : `${prefix}${baseName}`;
            const accountName = human ? observerAccount : `bot_siege${suffix}${index + 1}`;
            const startX = spawn.locX + (index % 6) * 45;
            const startY = spawn.locY + Math.floor(index / 6) * (gludioDefense ? -50 : 50);
            let loc;
            for (const dx of [0, 16, -16, 32, -32, 48, -48]) {
                const locX = Math.round(startX + dx);
                const point = { locX, locY: startY, locZ: geo.getHeight(locX, startY, spawn.locZ) };
                loc = placement.resolve({ loc: point }, { preferAnchor: true, placementRadius: 0 })?.loc;
                if (loc) break;
            }
            if (!loc) throw Error(`No safe spawn at ${castle.name} for ${name}`);
            if (!human) await db.createAccount(accountName, randomBytes(12).toString('hex'));
            const { insertId: characterId } = await db.createCharacter(accountName, { name, classId,
                race: data.classTemplates.find(row => row.classId === classId).template.race,
                maxHp: 5000, maxMp: 3000, sex: 0, face: 0, hair: 0, hairColor: 0, ...loc });
            const skills = combat.skillsFor({ classId, level });
            const rows = skills.map(skill => [skill.selfId, skill.level, skill.passive ? 1 : 0]);
            await db.execute([`INSERT INTO skills(selfId,name,level,passive,characterId)
                SELECT json_extract(value,'$[0]'),'',json_extract(value,'$[1]'),json_extract(value,'$[2]'),?
                FROM json_each(?)`, [characterId, JSON.stringify(rows)]]);
            const exp = data.experience[level - 1];
            await db.updateCharacterProgress(characterId, { level, exp, sp: 1000000, hp: 5000, maxHp: 5000, mp: 3000, maxMp: 3000 });
            const robe = caster.has(classId);
            const weapon = classId === 9 ? bow : robe ? staff : weapons.get(classId) || sword;
            const chest = robe ? 2407 : classId === 9 ? 2395 : 2382;
            const gloves = robe ? 2472 : ARMOR_SETS.find(set => set.chest === chest).gloves;
            const armor = weak ? (robe ? [439, 471, 517, 2454, 2430]
                : classId === 9 ? [398, 418, 517, 2455, 2431] : [60, 517, 2453, 64])
                : [chest, 512, gloves, 563];
            if (roles.isTank(classId)) armor.push(weak ? 107 : 641); // Composite Shield / Dark Crystal Shield
            for (const [id, slot] of [[weapon, null], ...armor.map(id => [id, null]), ...jewelry]) {
                const item = templates.get(id);
                if (!item) throw Error(`Missing fixture item ${id}`);
                await db.setItem(characterId, { selfId: id, name: item.template.name, slot: slot ?? item.etc.slot, equipped: true,
                    enchant: id === weapon ? weaponEnchant : armorEnchant });
            }
            const adena = 8000000;
            await db.setItem(characterId, { selfId: 57, name: 'Adena', amount: adena });
            members.push({ characterId, name, accountName, level, classId, exp, loc, adena,
                phase: 'cold', activity: 'resting', currentRegion: castle.name,
                vitals: { hp: 5000, maxHp: 5000, mp: 3000, maxMp: 3000 },
                stats: { classId, coldCombat: { classId, skills } }, inventory: life.inventorySummaryFromItems(await db.fetchItems(characterId)) });
        }
        const leaderId = members[0].characterId;
        const { insertId: clanId } = await db.createClan({ name: `${castle.name}${suffix || 'Vanguard'}`, leaderId });
        await db.updateClanLevel(clanId, 4);
        if (!commander) await db.execute(["INSERT INTO clan_simulation_clans(clanId,mode,createdAt,updatedAt) VALUES (?,'autonomous',?,?)",
            [clanId, Date.now(), Date.now()]]);
        const engineers = members.filter(member => siegeSkill(member)).map(member => member.characterId);
        const groups = selectedSquads.map((_, i) => members.slice(i * 9, (i + 1) * 9));
        const parties = groups.map(group => group.map(member => member.characterId));
        if (groups.some(group => group.length !== 9 || !group.some(roles.isHealer) || !group.some(roles.canBuff)
            || (group.some(roles.isRanged) && !group.some(member => combat.skillsFor(member).some(skill => skill.selfId === 1013))))
            || new Set(parties.flat()).size !== partyCount * 9 || engineers.length !== 2 || !engineers.every(id => parties[0].includes(id))) {
            throw Error('Fixture needs supported parties of nine and two engineers in the siege party');
        }
        for (const member of members) {
            await db.updateCharacterClan(member.characterId, clanId, member.characterId === leaderId ? CP_ALL : 0, 0, 0);
            for (const { id, count, purpose } of supplyList(member, leaderId, engineers)) {
                if (procurement && purpose === 'siege_supply' && id !== 736 && !arrows.isArrow({ selfId: id })) continue;
                const amount = count - Number(member.inventory[id]?.amount || 0);
                await db.setItem(member.characterId, { selfId: id, name: templates.get(id).template.name, amount });
            }
            member.inventory = life.inventorySummaryFromItems(await db.fetchItems(member.characterId));
            member.stats.clanId = clanId;
            if ((!procurement && supplyList(member, leaderId, engineers).length)
                || (member.accountName !== observerAccount && !await life.upsertState(member, 'siege_lab_seed'))) {
                throw Error(`Could not prepare ${member.name}`);
            }
        }
        if (commander) {
            const reference = member => ({ id: member.characterId, name: member.name });
            await db.savePartyPreset(leaderId, { version: 1, main: groups[0].slice(1).map(reference),
                additional: groups.slice(1).map(members => ({ leaderId: members[0].characterId, members: members.map(reference) })) });
        }
        const plan = { partyRoles: selectedSquads.map(squad => squad.role) };
        if (approach) Object.assign(plan, { door: approach.door, useGolem: Boolean(approach.golem || castle.name === 'Gludio') });
        return { clanId, playerLed: commander, level, weaponEnchant, armorEnchant,
            members: members.map(({ characterId, name, classId }) => ({ characterId, name, classId })),
            parties, engineers, reserve: parties.length > 1 ? parties.at(-1) : [], plan };
    }
    try {
        await db.createAccount(observerAccount, observerPassword);
        const vanguard = await seedClan('', '', { weaponEnchant: 5, commander: playerLed });
        const rivals = rival ? [await seedClan('Rivals', 'R', { weaponEnchant: weakRival ? 0 : weakerRival ? 3 : 5, weak: weakRival, partyCount: defenderParties })] : [];
        if (secondAttacker) rivals.push(await seedClan('Raiders', 'S', { weaponEnchant: 5 }));
        if (procurement) {
            const loc = { locX: 81000, locY: 148000, locZ: -3466 };
            const { insertId: merchant } = await db.createCharacter(observerAccount, { name: 'SiegeSupplier', classId: 0, race: 0,
                maxHp: 100, maxMp: 50, sex: 0, face: 0, hair: 0, hairColor: 0, ...loc });
            const selfId = 1459;
            const name = templates.get(selfId).template.name;
            const count = 600 * (1 + rivals.length);
            const item = await db.setItem(merchant, { selfId, name, amount: count });
            await db.createAfkTradeShop(merchant, { kind: 'shop', storeType: 1, title: name, town: 'Giran', ...loc,
                lines: [{ objectId: item.insertId, selfId, name, count, price: 2400, stackable: true }] });
        }
        const locX = profile.camp.locX + 480, locY = profile.camp.locY + 300;
        await db.createCharacter(observerAccount, { name: 'SiegeWitness', classId: 0, race: 0,
            maxHp: 100, maxMp: 50, sex: 0, face: 0, hair: 0, hairColor: 0, locX, locY, locZ: geo.getHeight(locX, locY, profile.camp.locZ) });
        return { castleId: castle.id, ...vanguard, rivals, procurement };
    } finally {
        await db.close();
    }
}

async function start() {
    const previous = readCurrent();
    if (labRunning(previous)) throw Error('The siege lab is already running');
    const { CASTLES } = require('../src/GameServer/Siege/Rules');
    const args = process.argv.slice(3);
    const weakerRival = args.includes('--weaker-rival');
    const weakRival = args.includes('--weak-rival');
    const delayedRetake = args.includes('--delayed-retake');
    const playerDefense = args.includes('--player-defense');
    if (playerDefense && delayedRetake) throw Error('Choose player defense or delayed retake');
    const playerLed = playerDefense || delayedRetake || args.includes('--player-led');
    const procurement = args.includes('--procurement');
    const sortie = args.includes('--sortie');
    const defense = playerDefense || delayedRetake || sortie || args.includes('--defense');
    const breached = sortie || args.includes('--breached');
    if (breached && !defense) throw Error('--breached requires --defense');
    const durationArg = args.find(arg => arg.startsWith('--duration='));
    const partiesArg = args.find(arg => arg.startsWith('--defender-parties='));
    const defenderParties = partiesArg && Number(partiesArg.slice('--defender-parties='.length));
    if (partiesArg && (!defense || !Number.isInteger(defenderParties) || defenderParties < 1 || defenderParties > squads.length))
        throw Error('--defender-parties requires --defense and 1 to 4 parties');
    const doorArg = args.find(arg => arg.startsWith('--door='));
    const duration = durationArg && Number(durationArg.slice('--duration='.length));
    if (durationArg && (!Number.isSafeInteger(duration) || duration < 1)) throw Error('Use a positive siege duration in minutes');
    if (procurement && playerLed) throw Error('Procurement requires an autonomous commander');
    const ports = { ...defaultPorts, auth: procurement || defense ? 12106 : defaultPorts.auth };
    for (const service of Object.keys(ports)) ports[service] += portOffset;
    const selection = (args.find(arg => arg !== durationArg && arg !== doorArg && arg !== partiesArg && !['--rival', '--weaker-rival', '--weak-rival', '--player-led', '--player-defense', '--procurement', '--defense', '--breached', '--sortie', '--delayed-retake'].includes(arg)) || 'gludio').toLowerCase();
    const castle = CASTLES.find(entry => entry.name.toLowerCase() === selection);
    if (!castle) throw Error(`Unknown castle ${selection}`);
    if (sortie && (castle.id !== 1 || playerLed)) throw Error('The sortie fixture uses autonomous clans at Gludio');
    await Promise.all(Object.values(ports).map(available));
    const run = fs.mkdtempSync(path.join(directory, 'run-'));
    const ini = path.join(run, 'world.ini');
    fs.writeFileSync(ini, `[Database]
path = ${path.join(run, 'world.sqlite')}
historyPath = ${path.join(run, 'history.sqlite')}
[AuthServer]
hostname = 127.0.0.1
port = ${ports.auth}
autoCreate = false
[GameServer]
hostname = 127.0.0.1
advertisedHostname = 127.0.0.1
port = ${ports.game}
id = 1
[WorldObserver]
hostname = 127.0.0.1
port = ${ports.observer}
[BotPopulation]
enabled = true
maxPlayingPopulation = 0
phasePolicyEnabled = false
backgroundResolverEnabled = ${procurement}
backgroundPartyEnabled = false
opportunisticRaidsEnabled = false
ambientScenesEnabled = false
pvpAggression = 0
[ClanSimulation]
enabled = false
[ClanWars]
enabled = false
[Sieges]
enabled = true
botSieges = true
firstStartAt = ${new Date(Date.now() + 7 * 86400000).toISOString()}
registrationLeadMinutes = 0
${duration ? `durationMinutes = ${duration}` : ''}
${procurement ? `botAssemblyLeadMinutes = 4
[Perf]
live = true
dir = ${path.join(run, 'perf')}
cpuThreads = main
heapThreads = none
cpuChunkSeconds = 30
keepProfileMs = 0` : ''}
`);
    const observerPassword = '1234';
    const roster = await seed(run, castle, defense || weakRival || weakerRival || args.includes('--rival'), observerPassword,
        { weakerRival, weakRival, playerLed, playerDefense, procurement, defenderParties: defenderParties ?? (playerDefense ? 1 : undefined), secondAttacker: defense && args.includes('--rival'),
            door: doorArg && Number(doorArg.slice('--door='.length)) });
    if (defense) roster.defendingClanId = playerDefense ? roster.clanId : roster.rivals[0].clanId;
    if (delayedRetake) roster.retakeDelayMs = 120000;
    if (breached) roster.startBreached = true;
    if (sortie) roster.sortie = true;
    fs.writeFileSync(path.join(run, 'login.txt'), `${observerAccount}\n${observerPassword}\n`, { mode: 0o600, flag: 'wx' });
    fs.writeFileSync(path.join(run, 'roster.json'), JSON.stringify(roster, null, 2));
    return launch(run, castle, ports);
}

async function launch(run, castle, ports) {
    const ini = path.join(run, 'world.ini');
    const log = fs.openSync(path.join(run, 'server.log'), 'a');
    const instance = randomBytes(16).toString('hex');
    const env = { ...process.env, L2NODE_CONFIG_FILE: ini, L2NODE_SIEGE_LAB: run, L2NODE_SIEGE_LAB_INSTANCE: instance };
    delete env.L2NODE_SHARED_CONFIG_FILE;
    const child = spawn(process.execPath, ['--openssl-legacy-provider', '-r', './scripts/siege-lab-runtime.js', './src/NodeL2.js'], {
        cwd: root, env, detached: true, stdio: ['ignore', log, log]
    });
    try {
        await new Promise((resolve, reject) => { child.once('spawn', resolve); child.once('error', reject); });
        const ready = path.join(run, 'ready.pid');
        const deadline = Date.now() + 90000;
        const readyForChild = () => readSnapshot(run)?.instance === instance
            && fs.existsSync(ready) && Number(fs.readFileSync(ready, 'utf8')) === child.pid;
        while (!readyForChild() && child.exitCode === null && child.signalCode === null && Date.now() < deadline) {
            await delay(250);
        }
        if (!readyForChild()) throw Error(`Lab did not become ready. See ${path.join(run, 'server.log')}`);
        const state = { run, pid: child.pid, instance, ports, castle: castle.name, observerAccount, nodePath: process.execPath };
        fs.writeFileSync(`${live}.tmp`, JSON.stringify(state, null, 2));
        fs.renameSync(`${live}.tmp`, live);
        console.log(JSON.stringify(state, null, 2));
    } catch (error) {
        if (child.exitCode === null && child.signalCode === null) child.kill('SIGTERM');
        throw error;
    } finally {
        fs.closeSync(log);
        child.unref();
    }
}

async function main() {
    const usage = 'Usage: node scripts/siege-lab.js start [castle] [--player-led|--player-defense|--procurement|--delayed-retake] [--defense [--defender-parties=1..4] [--breached]|--sortie] [--door=id] [--duration=minutes] [--rival|--weaker-rival|--weak-rival]|resume|status|arm [minutes]|stop';
    if (!['start', 'resume', 'status', 'arm', 'stop'].includes(operation)) throw Error(usage);
    process.chdir(root);
    fs.mkdirSync(directory, { recursive: true });
    if (operation === 'start') return start();
    const state = readCurrent();
    if (operation === 'resume') {
        if (!state || labRunning(state)) throw Error('Stop the existing siege lab before resuming');
        const run = state.run;
        if (path.dirname(run) !== directory || Number(fs.readFileSync(path.join(run, 'ready.pid'), 'utf8')) !== state.pid) {
            throw Error('The previous siege lab did not become ready');
        }
        const { castleId } = JSON.parse(fs.readFileSync(path.join(run, 'roster.json'), 'utf8'));
        const castle = require('../src/GameServer/Siege/Rules').CASTLES.find(entry => entry.id === castleId);
        if (!castle) throw Error('No castle in the saved lab roster');
        const ports = state.ports || defaultPorts;
        await Promise.all(Object.values(ports).map(available));
        return launch(run, castle, ports);
    }
    if (!labRunning(state)) throw Error('No running siege lab');
    if (operation === 'status') {
        const snapshot = path.join(state.run, 'state.json');
        console.log(fs.existsSync(snapshot) ? fs.readFileSync(snapshot, 'utf8') : JSON.stringify(state, null, 2));
    } else if (operation === 'arm') {
        const minutes = Number(process.argv[3] ?? 3);
        if (!Number.isFinite(minutes) || minutes < 2 || minutes > 15) throw Error('Use an arm delay of 2–15 minutes');
        const request = path.join(state.run, 'arm.json');
        const at = Date.now() + minutes * 60000;
        fs.writeFileSync(request, JSON.stringify({ at }), { flag: 'wx' });
        console.log(new Date(at).toISOString());
    } else if (operation === 'stop') {
        if (!belongsToRun(state)) throw Error('This lab was launched without a shutdown handshake');
        // The launch that owns this token will perform its own shutdown.
        fs.writeFileSync(path.join(state.run, `stop-${state.instance}`), '');
        const receipt = path.join(state.run, `stopped-${state.instance}`);
        const deadline = Date.now() + 20000; // Allow the next poll and NodeL2's 16-second shutdown budget.
        while (running(state.pid) && !fs.existsSync(receipt) && Date.now() < deadline) await delay(250);
        if (running(state.pid) && !fs.existsSync(receipt)) throw Error('The siege lab has not confirmed shutdown');
    }
}

main().catch(error => { console.error(error.message); process.exitCode = 1; });
