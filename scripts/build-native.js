#!/usr/bin/env node
'use strict';

// Optional cross-platform builder for the Rust napi-rs worker acceleration addon.
// The server runs identically in pure JS when the native addon is absent or when
// `L2NODE_DISABLE_NATIVE=1` is set; this script compiles `crates/l2-napi` in
// release mode and installs `crates/l2-napi/l2_napi.<platform>-<arch>.node`.

const fs = require('node:fs');
const path = require('node:path');
const { spawnSync } = require('node:child_process');

const root = path.resolve(__dirname, '..');
const cargo = process.platform === 'win32' ? 'cargo.exe' : 'cargo';

const build = spawnSync(cargo, ['build', '--release', '-p', 'l2-napi'], {
    cwd: root,
    stdio: 'inherit'
});
if (build.error) {
    console.error(`Failed to invoke ${cargo}: ${build.error.message}`);
    process.exit(1);
}
if (build.status !== 0) {
    process.exit(build.status || 1);
}

const artifactName = process.platform === 'win32'
    ? 'l2_napi.dll'
    : process.platform === 'darwin'
        ? 'libl2_napi.dylib'
        : 'libl2_napi.so';
const targetDir = process.env.CARGO_TARGET_DIR
    ? path.resolve(root, process.env.CARGO_TARGET_DIR)
    : path.join(root, 'target');
const srcPath = path.join(targetDir, 'release', artifactName);
const destPath = path.join(root, 'crates', 'l2-napi', `l2_napi.${process.platform}-${process.arch}.node`);

if (!fs.existsSync(srcPath)) {
    console.error(`Expected compiled native library not found: ${srcPath}`);
    process.exit(1);
}

fs.copyFileSync(srcPath, destPath);
const addon = require(destPath);
const abi = typeof addon?.nativeAbiVersion === 'function' ? addon.nativeAbiVersion() : null;
if (abi === null) {
    console.error(`Loaded native addon is missing nativeAbiVersion(): ${destPath}`);
    process.exit(1);
}
const sizeKb = (fs.statSync(destPath).size / 1024).toFixed(1);
console.log(`Built ${path.relative(root, destPath)} (${sizeKb} KB, ABI=${abi})`);
