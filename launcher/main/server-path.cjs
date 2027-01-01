'use strict';

const fs = require('node:fs');
const path = require('node:path');

// Releases and legacy installations use scripts/. A native checkout keeps
// its helpers together under launcher/ until the release archive is staged.
function serverScripts(root) {
    const packaged = path.join(root, 'scripts');
    if (fs.existsSync(path.join(packaged, 'run-server.js'))) return packaged;
    const source = path.join(root, 'launcher', 'server-scripts');
    return fs.existsSync(path.join(source, 'run-server.js')) ? source : packaged;
}

module.exports = { serverScripts };
