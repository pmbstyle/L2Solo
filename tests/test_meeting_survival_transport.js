'use strict';
const assert = require('node:assert/strict');
require('../src/Global');
const Codec = require('../src/GameServer/AfkTrade/TradeMeetingCodec');
const { canonical } = require('../src/GameServer/AfkTrade/TradeMeeting');
const Coordinator = invoke('GameServer/Bot/Population/ColdSimulationCoordinator');
const request = { token: 'survival-transport', actorA: 701, actorB: 702, seqA: 1, seqB: 1,
    town: 'Giran', point: { locX: 83396, locY: 147904, locZ: -3400 },
    parties: [0, 1].map(() => ({ phase: 'cold', hotAt: 0, revision: 1, sequence: 1, needRevision: 1,
        route: { fee: 0, scroll: false, method: 'walk', durationMs: 0 } })),
    lines: [{ payer: 0, itemId: 1001, selfId: 1463, count: 4, price: 100, enchant: 0,
        adId: 10, adRevision: 1, certificate: [1463, 4, 100, 2, 1, 0, 0, 2, .01] }] };
const prepared = structuredClone(request);
prepared.parties[0].survivalCost = 400;
assert.equal(Codec.encode(prepared)[8][0].length, 7, 'non-bridge party keeps the 7-slot wire tuple');
const frames = Codec.commandPages(prepared, frame => frame, []);
const worker = {}, epoch = 'survival-proof';
const held = { meetingToken: request.token, epoch, worker, frames: [],
    termsDigest: Coordinator.meetingTermsDigest(request) };
let received;
const host = { commandInflight: new Map([[701, held]]), meetingTermsDigest: Coordinator.meetingTermsDigest,
    finishMeetingPreparation: (_id, _held, proof, error) => { if (error) throw error; received = proof; },
    post: () => true };
for (const frame of frames) Coordinator.handleMeetingRequest.call(host, { msgId: 'survival', payload: { requests: [{
    kind: 'meeting', characterId: 701, commandId: request.token, frame }] } }, worker, epoch);
assert.equal(received?.survivalCost, 400, 'the coordinator retains the worker-approved survival tranche');
assert.equal(received?.wholeWallet, undefined, 'non-bridge meeting proof never sets wholeWallet');

// Single-line count-1 buyer weapon-bridge meeting carries wholeWallet: true through codec and coordinator.
const bridgeReq = { ...structuredClone(request), token: 'bridge-transport',
    lines: [{ payer: 0, itemId: 1002, selfId: 1, count: 1, price: 400, enchant: 0,
        adId: 11, adRevision: 1, certificate: [1, 1, 400, 1, 1, 7, 0, 2, .01] }] };
const bridgePrepared = structuredClone(bridgeReq);
bridgePrepared.parties[0].wholeWallet = true;
const encodedBridge = Codec.encode(bridgePrepared);
assert.equal(encodedBridge[8][0].length, 8);
assert.equal(encodedBridge[8][0][7], 1);
assert.equal(encodedBridge[8][1].length, 7, 'seller party never carries wholeWallet');
const bridgeFrames = Codec.commandPages(bridgePrepared, frame => frame, []);
const bridgeHeld = { meetingToken: bridgeReq.token, epoch, worker, frames: [],
    termsDigest: Coordinator.meetingTermsDigest(bridgeReq) };
let bridgeProof;
const bridgeHost = { commandInflight: new Map([[701, bridgeHeld]]), meetingTermsDigest: Coordinator.meetingTermsDigest,
    finishMeetingPreparation: (_id, _held, proof, error) => { if (error) throw error; bridgeProof = proof; },
    post: () => true };
for (const frame of bridgeFrames) Coordinator.handleMeetingRequest.call(bridgeHost, { msgId: 'bridge', payload: { requests: [{
    kind: 'meeting', characterId: 701, commandId: bridgeReq.token, frame }] } }, worker, epoch);
assert.equal(bridgeProof?.wholeWallet, true, 'coordinator retains worker-approved wholeWallet flag');

// Strict canonical and codec guards against seller/multi-unit/multi-line/wire tampering.
const sellerBridge = structuredClone(bridgeReq);
sellerBridge.parties[1].wholeWallet = true;
assert.throws(() => canonical(sellerBridge), /trade_meeting_terms/, 'seller side cannot claim wholeWallet');
const multiCount = structuredClone(request);
multiCount.parties[0].wholeWallet = true;
assert.throws(() => canonical(multiCount), /trade_meeting_terms/, 'count > 1 cannot claim wholeWallet');
const multiLine = structuredClone(bridgePrepared);
multiLine.lines.push({ ...bridgeReq.lines[0], itemId: 1003 });
assert.throws(() => canonical(multiLine), /trade_meeting_terms/, 'multi-line meeting cannot claim wholeWallet');
const badWire = structuredClone(encodedBridge);
badWire[8][0][7] = 2;
assert.throws(() => Codec.decode(badWire), /trade_meeting_wire/, 'tampered wholeWallet wire slot is rejected');
console.log('PASS meeting survival and wholeWallet funding survive worker transport and coordinator proof');
