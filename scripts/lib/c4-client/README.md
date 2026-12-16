# Headless C4 client helpers

These files are a small, dependency-free slice of the project's pre-cutover JS
client, vendored so the tracked live TCP tests (for example
`scripts/live-exp-smoke.js`) can drive a real GameServer without a full JS
server checkout or any npm packages.

| File | Purpose |
| --- | --- |
| `tcp-player-client.js` | C4 login / character / enter-world / packet / attack client |
| `headless-parsers.js` | Headless packet field parsers used by the client |
| `send.js` | Client packet writer (`SendPacket`) |
| `frame.js` | 2-byte length framing helpers |
| `inspect.js` | Pure packet inspection helpers used by the parsers |
| `account-name.js` | C4 account-name character rules |
| `server-packet-names.js` | Opcode to server packet name map |

Only the internal `require` paths were changed to point at the sibling files in
this directory. Everything is pure Node.js built-ins. If a future persistence or
protocol change needs a client capability that is missing here, prefer extending
this directory over reaching into a local checkout.
