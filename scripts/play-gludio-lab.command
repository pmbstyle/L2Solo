#!/bin/zsh
set -eu

root=${0:A:h:h}
current="$root/tmp/siege-lab/current.json"
if [[ ! -f "$current" ]]; then
    print -u2 'Siege lab is not running.'
    exit 1
fi
node_bin=$(/usr/bin/plutil -extract nodePath raw -o - "$current")
"$node_bin" - "$root" <<'NODE'
const fs = require('node:fs');
const path = require('node:path');
const net = require('node:net');
const lab = path.join(process.argv[2], 'tmp', 'siege-lab');

async function check() {
    const { run, pid, ports } = JSON.parse(fs.readFileSync(path.join(lab, 'current.json'), 'utf8'));
    if (Number(fs.readFileSync(path.join(run, 'ready.pid'), 'utf8')) !== pid) throw new Error('Lab is still starting');
    process.kill(pid, 0);
    const observer = await fetch(`http://127.0.0.1:${ports.observer}/observer/api/world/status`, { signal: AbortSignal.timeout(3000) });
    if (!observer.ok) throw new Error(`Observer returned HTTP ${observer.status}`);
    await new Promise((resolve, reject) => {
        const socket = net.connect(ports.auth, '127.0.0.1');
        socket.once('error', reject);
        socket.setTimeout(3000, () => socket.destroy(new Error('Login server did not answer')));
        socket.once('data', bytes => {
            socket.destroy();
            if (bytes.length < 3 || bytes[2] !== 0x00) reject(new Error('Login server did not return the C4 handshake'));
            else resolve();
        });
        socket.once('end', () => reject(new Error('Login server closed before sending the handshake')));
    });
}

check().catch(error => { console.error(`Siege lab: ${error.message}`); process.exitCode = 1; });
NODE

if [[ ${1:-} == --check ]]; then
    print 'Siege lab login and Observer are reachable.'
    exit 0
fi
exec "$HOME/L2Solo-C4-client/Play-Lineage2-Windowed.command"
