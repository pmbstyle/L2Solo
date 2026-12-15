'use strict';

const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const os = require('node:os');
const { Controller, loginConnection } = require('../main/controller.cjs');

test('login address uses the advertised host and auth port, with concrete listen and LAN fallbacks', () => {
    const interfaces = {lo:[{family:'IPv4',address:'127.0.0.1',internal:true}],en0:[{family:'IPv4',address:'192.168.1.20',internal:false}]};
    assert.equal(loginConnection({GameServer:{advertisedHostname:'100.92.15.42'},AuthServer:{hostname:'0.0.0.0',port:'2107'}},interfaces).address, '100.92.15.42:2107');
    assert.equal(loginConnection({AuthServer:{hostname:'127.0.0.1'}},interfaces).address, '127.0.0.1:2106');
    assert.equal(loginConnection({AuthServer:{hostname:'0.0.0.0'}},interfaces).address, '192.168.1.20:2106');
    assert.equal(loginConnection({},{}).address, '127.0.0.1:2106');
    assert.equal(loginConnection({AuthServer:{hostname:'::1'}},{}).address, '[::1]:2106');
});

test('server wrapper relays live population into the desktop controller and clears it on stop', async () => {
    const directory = fs.mkdtempSync(path.join(os.tmpdir(), 'l2solo-population-relay-'));
    const root = path.join(directory,'server');
    const put = (name,content) => {const file=path.join(root,name);fs.mkdirSync(path.dirname(file),{recursive:true});fs.writeFileSync(file,content);};
    put('package.json','{"version":"0.1.0"}');
    put('config/default.ini','[Database]\npath=tmp/world.sqlite\n[AuthServer]\nhostname=127.0.0.1\nport=2107\n[GameServer]\nadvertisedHostname=100.92.15.42\n');
    put('scripts/geodata-release.json','{}');
    put('scripts/geodata-bootstrap.js','module.exports = { async inspectDirectory() { return {valid:true,fileCount:141}; }, async ensureGeodata() { return {valid:true,fileCount:141}; } };');
    put('scripts/run-server.js',`console.log('GameServer :: successful init');
        process.send({type:'launcher:listening',service:'AuthServer',port:2107});
        process.send({type:'launcher:listening',service:'GameServer',port:7777});
        process.send({type:'launcher:initialized'});
        process.send({type:'launcher:population',bots:-1,players:0,capacity:15});
        setTimeout(()=>process.send({type:'launcher:population',bots:5,players:1,capacity:15}),40);
        process.on('message',m=>{if(m.type==='shutdown')process.exit(0)});
        process.on('disconnect',()=>process.exit(0));`);
    const controller = new Controller({userData:path.join(directory,'profile'),nodePath:process.execPath});
    try {
        await controller.choose(root);
        await controller.start();
        const deadline = Date.now()+5000;
        while (!controller.state.population) {
            if(Date.now()>deadline)throw new Error('Population did not reach the desktop controller.');
            await new Promise(resolve=>setTimeout(resolve,20));
        }
        assert.deepEqual({...controller.state.population,updatedAt:0},{bots:5,players:1,total:6,capacity:15,updatedAt:0});
        assert.equal(controller.state.connection.address,'100.92.15.42:2107');
        controller.child.emit('message', {type:'launcher:population',bots:0,players:1,capacity:0});
        assert.equal(controller.state.population.capacity,0, 'a disabled bot target must stay zero in the launcher');
        await controller.stop();
        assert.equal(controller.state.population,null);
    } finally {await controller.stop();fs.rmSync(directory,{recursive:true,force:true});}
});
