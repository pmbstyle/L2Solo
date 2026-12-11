'use strict';

const SendPacket = require('../src/Packet/Send');
const Frame = require('../src/Packet/Frame');
const AccountName = require('../src/AccountName');
const { npcHtml, bypasses, carries, objectIdAt, within } = require('../src/Packet/Inspect');
const {
    parseItemsList,
    parseEnchantResult,
    parseChooseInventoryItem,
    parseSystemMessage,
    parseUserInfoHeader,
    parseCharInfoHeader,
    parseNpcInfoHeader,
    parseCharSelectInfo,
    summarizePacket
} = require('./lib/headless-parsers');
const { TcpPlayerClient, MIN_INT32, MAX_INT32, MAX_UINT32 } = require('./lib/tcp-player-client');

const MAX_RAW_PAYLOAD = Frame.MAX_FRAME - Frame.HEADER_SIZE - 1;
const VALUE_FLAGS = new Set(['--host', '--port', '--account', '--slot', '--protocol', '--timeout', '--wait', '--only']);

function usage(exitCode = 1) {
    const out = exitCode === 0 ? console.log : console.error;
    out(`Usage: node scripts/headless-tcp-client.js [options] <command> [args...]

Options:
  --host <ip>        GameServer host (default: 127.0.0.1)
  --port <port>      GameServer port (default: 7777)
  --account <name>   Account username (required; 1..14 chars [A-Za-z0-9_])
  --slot <n>         Character slot index (default: 0)
  --protocol <n>     C4 protocol version (default: 656)
  --timeout <ms>     Packet wait timeout in ms (default: 5000)
  --wait <ms>        Response collection window in ms (default: 500; enchant: 250)
  --only <names>     Comma-separated packet name filter for response output
  --json             Emit JSON for login-check (other commands always emit JSON)
  -h, --help         Show this help message

Commands:
  login-check                       Login and verify UserInfo + ItemsList arrive
  items                             Login and print inventory items
  nearby                            Login and list nearby players and NPCs sorted by distance
  say <text>                        Login, send chat line/command (0x38), collect responses
  bypass <command>                  Login, send HtmlLink bypass (0x21), collect responses
  use <objectId>                    Login, send UseItem (0x14), collect responses
  enchant <scrollObjId> <targetId>  Login, run UseItem -> EnchantItem flow
  move <x> <y> <z>                  Login and send MoveToLocation (0x01)
  action <objectId> [x y z]         Login and send Action (0x04)
  attack <objectId> [x y z]         Login and send Attack (0x0a)
  skill <skillId> [ctrl] [shift]    Login and send SkillUse (0x2f)
  raw <opcodeHex> [payloadHex]      Login and send raw opcode with optional hex payload`);
    process.exit(exitCode);
}

function parseIntArg(raw, label, { min = MIN_INT32, max = MAX_INT32 } = {}) {
    if (raw === undefined || !/^-?\d+$/.test(String(raw).trim())) {
        throw new Error(`invalid integer for ${label}: ${raw}`);
    }
    const value = Number(String(raw).trim());
    if (!Number.isSafeInteger(value) || value < min || value > max) {
        throw new Error(`${label} must be between ${min} and ${max} (got ${raw})`);
    }
    return value;
}

function parseBoolArg(raw, label) {
    const normalized = String(raw).trim().toLowerCase();
    if (normalized === '1' || normalized === 'true') return true;
    if (normalized === '0' || normalized === 'false') return false;
    throw new Error(`invalid boolean for ${label} (expected 0|1|true|false): ${raw}`);
}

function parseRawArgs(args) {
    const rawOpcode = args[0];
    if (typeof rawOpcode !== 'string' || !/^(?:0[xX])?[0-9a-fA-F]{1,2}$/.test(rawOpcode.trim())) {
        throw new Error(`invalid raw opcode (expected 0x00..0xff): ${rawOpcode}`);
    }
    const opcode = Number.parseInt(rawOpcode.trim(), 16);
    const tokens = args.slice(1).join(' ').trim().split(/\s+/).filter(Boolean);
    for (const token of tokens) {
        if (token.length % 2 !== 0 || !/^[0-9a-fA-F]+$/.test(token)) {
            throw new Error(`invalid raw payload hex token (expected even-length hex): ${token}`);
        }
    }
    const rawHex = tokens.join('');
    const payload = rawHex.length > 0 ? Buffer.from(rawHex, 'hex') : Buffer.alloc(0);
    if (payload.length > MAX_RAW_PAYLOAD) {
        throw new Error(`raw payload of ${payload.length} B exceeds max frame payload (${MAX_RAW_PAYLOAD} B)`);
    }
    return { opcode, payload };
}

function parseAccountArg(raw) {
    const text = String(raw);
    const wire = text.split('\0')[0];
    const resolved = AccountName.resolve(wire);
    if (!resolved) {
        throw new Error(
            `invalid --account ${JSON.stringify(text)}: AuthLogin requires 1..${AccountName.MAX_LENGTH} characters from [A-Za-z0-9_]`
        );
    }
    if (resolved !== text) {
        throw new Error(
            `invalid --account ${JSON.stringify(text)}: AuthLogin accepts only 1..${AccountName.MAX_LENGTH} characters from [A-Za-z0-9_] (would resolve to ${JSON.stringify(resolved)})`
        );
    }
    return resolved;
}

function parseCliArgs(argv) {
    const opts = {
        host: '127.0.0.1',
        port: 7777,
        account: '',
        slot: 0,
        protocol: 656,
        timeout: 5000,
        wait: 500,
        waitExplicit: false,
        only: null,
        json: false
    };
    const applyOption = (flag, value, { inline = false } = {}) => {
        const trimmed = value === undefined ? '' : String(value).trim();
        if (value === undefined || trimmed === '' || (!inline && (value === '-h' || value.startsWith('--')))) {
            throw new Error(`missing value for ${flag}`);
        }
        if (flag === '--host') opts.host = trimmed;
        else if (flag === '--port') opts.port = parseIntArg(value, '--port', { min: 1, max: 65535 });
        else if (flag === '--account') opts.account = parseAccountArg(value);
        else if (flag === '--slot') opts.slot = parseIntArg(value, '--slot', { min: 0, max: MAX_INT32 });
        else if (flag === '--protocol') opts.protocol = parseIntArg(value, '--protocol', { min: 1, max: MAX_INT32 });
        else if (flag === '--timeout') opts.timeout = parseIntArg(value, '--timeout', { min: 1, max: MAX_INT32 });
        else if (flag === '--wait') {
            opts.wait = parseIntArg(value, '--wait', { min: 0, max: MAX_INT32 });
            opts.waitExplicit = true;
        } else if (flag === '--only') {
            const names = value.split(',').map((s) => s.trim()).filter(Boolean);
            if (!names.length) throw new Error('missing packet names for --only');
            opts.only = new Set(names);
        }
    };

    for (let i = 0; i < argv.length; i++) {
        const arg = argv[i];
        if (arg === '--') {
            const rest = argv.slice(i + 1);
            return { help: false, opts, cmd: rest[0] || null, args: rest.slice(1) };
        }
        if (arg === '-h' || arg === '--help') {
            return { help: true, opts, cmd: null, args: [] };
        }
        if (arg === '--json') {
            opts.json = true;
            continue;
        }
        const eqIdx = arg.startsWith('--') ? arg.indexOf('=') : -1;
        if (eqIdx > 0) {
            const flag = arg.slice(0, eqIdx);
            const inlineValue = arg.slice(eqIdx + 1);
            if (!VALUE_FLAGS.has(flag)) throw new Error(`unknown option: ${arg}`);
            applyOption(flag, inlineValue, { inline: true });
            continue;
        }
        if (VALUE_FLAGS.has(arg)) {
            applyOption(arg, argv[i + 1]);
            i += 1;
            continue;
        }
        if (arg.startsWith('-')) {
            throw new Error(`unknown option: ${arg}`);
        }
        return { help: false, opts, cmd: arg, args: argv.slice(i + 1) };
    }
    return { help: false, opts, cmd: null, args: [] };
}

function validateCommand(cmd, args) {
    const assertArity = (expected) => {
        if (args.length > expected) {
            throw new Error(`unexpected extra arguments for ${cmd}: ${args.slice(expected).join(' ')} (put options before <command>)`);
        }
    };
    if (cmd === 'login-check' || cmd === 'items' || cmd === 'nearby') {
        assertArity(0);
        return {};
    }
    if (cmd === 'say') {
        const text = args.join(' ');
        if (!text) throw new Error('say requires <text>');
        return { text };
    }
    if (cmd === 'bypass') {
        const command = args.join(' ');
        if (!command) throw new Error('bypass requires <command>');
        return { command };
    }
    if (cmd === 'use') {
        assertArity(1);
        return { objId: parseIntArg(args[0], 'objectId', { min: 1, max: MAX_UINT32 }) };
    }
    if (cmd === 'enchant') {
        assertArity(2);
        return {
            scrollId: parseIntArg(args[0], 'scrollObjId', { min: 1, max: MAX_UINT32 }),
            targetId: parseIntArg(args[1], 'targetId', { min: 1, max: MAX_UINT32 })
        };
    }
    if (cmd === 'move') {
        if (args.length !== 3) throw new Error('move requires <x> <y> <z>');
        return {
            locX: parseIntArg(args[0], 'x'),
            locY: parseIntArg(args[1], 'y'),
            locZ: parseIntArg(args[2], 'z')
        };
    }
    if (cmd === 'action' || cmd === 'attack') {
        if (args.length !== 1 && args.length !== 4) {
            throw new Error(`${cmd} requires <objectId> [x y z]`);
        }
        const objectId = parseIntArg(args[0], 'objectId', { min: 1, max: MAX_UINT32 });
        const loc = args.length === 4
            ? {
                locX: parseIntArg(args[1], 'x'),
                locY: parseIntArg(args[2], 'y'),
                locZ: parseIntArg(args[3], 'z')
            }
            : null;
        return { objectId, loc };
    }
    if (cmd === 'skill') {
        if (args.length < 1 || args.length > 3) {
            throw new Error('skill requires <skillId> [ctrl] [shift]');
        }
        return {
            skillId: parseIntArg(args[0], 'skillId', { min: 1, max: MAX_UINT32 }),
            ctrl: args[1] !== undefined ? parseBoolArg(args[1], 'ctrl') : false,
            shift: args[2] !== undefined ? parseBoolArg(args[2], 'shift') : false
        };
    }
    if (cmd === 'raw') {
        return parseRawArgs(args);
    }
    throw new Error(`unknown command: ${cmd}`);
}

async function runCli() {
    let parsed;
    try {
        parsed = parseCliArgs(process.argv.slice(2));
    } catch (error) {
        console.error(`HEADLESS CLIENT ARGUMENT ERROR: ${error.message}`);
        usage(1);
    }
    if (parsed.help) usage(0);
    const { opts, cmd, args } = parsed;
    if (!cmd) {
        console.error('HEADLESS CLIENT ARGUMENT ERROR: missing required <command>');
        usage(1);
    }
    if (!opts.account) {
        console.error('HEADLESS CLIENT ARGUMENT ERROR: missing required option --account <name>');
        usage(1);
    }

    let cmdArgs;
    try {
        cmdArgs = validateCommand(cmd, args);
    } catch (error) {
        console.error(`HEADLESS CLIENT ARGUMENT ERROR: ${error.message}`);
        usage(1);
    }

    const client = new TcpPlayerClient({ host: opts.host, port: opts.port, timeoutMs: opts.timeout });
    let loggedIn = false;
    const collect = async (action) => {
        const startSeq = client.seq;
        action();
        if (opts.wait > 0) await new Promise((resolve) => setTimeout(resolve, opts.wait));
        const packets = client.receivedAfter(startSeq)
            .filter((entry) => !opts.only || opts.only.has(entry.name))
            .map(summarizePacket);
        console.log(JSON.stringify(packets, null, 2));
    };

    try {
        const session = await client.login({ ...opts, timeoutMs: opts.timeout });
        loggedIn = true;

        if (cmd === 'login-check') {
            const payload = {
                ok: true,
                account: opts.account,
                slot: opts.slot,
                actorId: session.actorId,
                actorName: session.actorName,
                loc: session.loc,
                items: session.inventory?.items.length || 0
            };
            console.log(opts.json
                ? JSON.stringify(payload)
                : `LOGIN OK: account=${opts.account} slot=${opts.slot} actor=${session.actorName || session.actorId} items=${payload.items}`);
            return;
        }
        if (cmd === 'items') {
            console.log(JSON.stringify(session.inventory, null, 2));
            return;
        }
        if (cmd === 'nearby') {
            if (opts.wait > 0) await new Promise((resolve) => setTimeout(resolve, opts.wait));
            const distOf = (x, y) => Math.round(Math.hypot(x - client.actorLoc.locX, y - client.actorLoc.locY));
            const npcs = new Map();
            const players = new Map();
            for (const entry of client.received) {
                if (entry.name === 'NpcInfo') {
                    const info = parseNpcInfoHeader(entry);
                    if (info) npcs.set(info.objectId, { ...info, dist: distOf(info.locX, info.locY) });
                } else if (entry.name === 'CharInfo') {
                    const info = parseCharInfoHeader(entry);
                    if (info && info.objectId !== null && info.objectId !== client.actorId) {
                        players.set(info.objectId, { ...info, dist: distOf(info.locX, info.locY) });
                    }
                } else if (entry.name === 'DeleteOb' && entry.body.length >= 5) {
                    const id = entry.body.readUInt32LE(1);
                    npcs.delete(id);
                    players.delete(id);
                }
            }
            console.log(JSON.stringify({
                actorId: client.actorId,
                actorName: client.actorName,
                loc: client.actorLoc,
                players: [...players.values()].sort((a, b) => a.dist - b.dist),
                npcs: [...npcs.values()].sort((a, b) => a.dist - b.dist)
            }, null, 2));
            return;
        }
        if (cmd === 'enchant') {
            const settleMs = opts.waitExplicit ? opts.wait : 250;
            const result = await client.enchant(cmdArgs.scrollId, cmdArgs.targetId, { timeoutMs: opts.timeout, settleMs });
            console.log(JSON.stringify(result, null, 2));
            return;
        }
        if (cmd === 'say') return await collect(() => client.say(cmdArgs.text, 0));
        if (cmd === 'bypass') return await collect(() => client.bypass(cmdArgs.command));
        if (cmd === 'use') return await collect(() => client.useItem(cmdArgs.objId));
        if (cmd === 'move') return await collect(() => client.walk({ locX: cmdArgs.locX, locY: cmdArgs.locY, locZ: cmdArgs.locZ }));
        if (cmd === 'action') return await collect(() => client.action(cmdArgs.objectId, cmdArgs.loc || client.actorLoc));
        if (cmd === 'attack') return await collect(() => client.attack(cmdArgs.objectId, cmdArgs.loc || client.actorLoc));
        if (cmd === 'skill') return await collect(() => client.skillUse(cmdArgs.skillId, { ctrl: cmdArgs.ctrl, shift: cmdArgs.shift }));
        if (cmd === 'raw') return await collect(() => client.sendRaw(cmdArgs.opcode, cmdArgs.payload));
    } finally {
        if (loggedIn) await client.logoutAndClose({ timeoutMs: Math.min(opts.timeout, 1500) });
        else client.close();
    }
}

if (require.main === module) {
    runCli().catch((error) => {
        console.error('HEADLESS CLIENT ERROR:', error.message);
        process.exit(2);
    });
}

module.exports = {
    TcpPlayerClient,
    SendPacket,
    parseItemsList,
    parseEnchantResult,
    parseChooseInventoryItem,
    parseSystemMessage,
    parseUserInfoHeader,
    parseCharInfoHeader,
    parseNpcInfoHeader,
    parseCharSelectInfo,
    parseCliArgs,
    parseRawArgs,
    validateCommand,
    summarizePacket,
    npcHtml,
    bypasses,
    carries,
    objectIdAt,
    within
};
