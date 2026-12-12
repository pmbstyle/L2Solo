'use strict';
const BeginnerShots = require('../Items/C4BeginnerShots');
const Karma = require('../Karma');
// Native board custody. Every method is called within Database's one write
// transaction, using its existing inventory, settlement and fencing owners.
const Intent = require('../Bot/Economy/TradeIntent');
const MeetingAnchor = require('./MeetingAnchor');
const MAX_COMMITMENTS = 8;
const ascii = value => typeof value === 'string' && /^[\x20-\x7e]*$/.test(value);
const safe = (n, positive = false) => Number.isSafeInteger(n) && n >= (positive ? 1 : 0);
function requireSafe(n, positive = false) { if (!safe(n, positive)) throw Error('trade_meeting_integer'); return n; }
function sum(a, b) { return requireSafe(a + b); }
function canonical(request) {
    const { token, actorA, actorB, seqA, seqB, town, point, lines, parties } = request;
    if (!ascii(token) || token.length < 1 || Buffer.byteLength(token) > 80
        || !safe(actorA, true) || !safe(actorB, true) || actorA >= actorB
        || !safe(seqA, true) || !safe(seqB, true) || !ascii(town) || town.length > 48
        || !point || !['locX', 'locY', 'locZ'].every(k => Number.isFinite(point[k]))
        || !Array.isArray(lines) || lines.length < 1 || lines.length > 5 || !Array.isArray(parties) || parties.length !== 2) throw Error('trade_meeting_terms');
    const basket = lines.map(line => {
        if (![0, 1].includes(line.payer)) throw Error('trade_meeting_terms');
        const row = { payer: line.payer, itemId: requireSafe(line.itemId, true),
            selfId: requireSafe(line.selfId, true), enchant: requireSafe(line.enchant || 0),
            count: requireSafe(line.count, true), price: requireSafe(line.price, true),
            adId: requireSafe(line.adId || 0), adRevision: requireSafe(line.adRevision || 0),
            needAdId: requireSafe(line.needAdId || 0), needAdRevision: requireSafe(line.needAdRevision || 0),
            certificate: line.certificate || null };
        if (row.selfId === 57 || BeginnerShots.isRestricted(row.selfId)) throw Error('trade_meeting_terms');
        requireSafe(row.count * row.price);
        if (row.certificate) {
            const intent = Intent.decode(row.certificate);
            if (intent.itemId !== row.selfId || intent.amount < row.count || intent.price !== row.price) throw Error('trade_meeting_need_changed');
        }
        return row;
    });
    const sides = parties.map((party, side) => {
        const route = party.route;
        if (!route || !Number.isFinite(route.durationMs) || route.durationMs < 0
            || !safe(route.fee) || ![true, false].includes(route.scroll) || typeof route.method !== 'string'
            || Buffer.byteLength(JSON.stringify(route)) > 256) throw Error('trade_meeting_route');
        if (!safe(party.revision) || !safe(party.hotAt)
            || !['hot', 'cold', 'player'].includes(party.phase)
            || !safe(party.sequence, true) || party.sequence !== (side ? seqB : seqA)) throw Error('trade_meeting_authority');
        const wholeWallet = party.wholeWallet === true;
        if (wholeWallet && (basket.length !== 1 || basket[0].payer !== side || basket[0].count !== 1)) {
            throw Error('trade_meeting_terms');
        }
        return { revision: party.revision, sequence: party.sequence,
            phase: party.phase, hotAt: party.hotAt, route: { fee: route.fee, scroll: route.scroll, method: route.method, durationMs: route.durationMs }, needRevision: requireSafe(party.needRevision),
            survivalCost: requireSafe(party.survivalCost || 0),
            ...(wholeWallet ? { wholeWallet: true } : {}) };
    });
    return { token, actorA, actorB, seqA, seqB, town, point: { locX: point.locX, locY: point.locY, locZ: point.locZ }, lines: basket, parties: sides };
}
function create(io) {
    const { one, all, write, take, debit, credit, deliver, snapshot, protection, funding, now } = io;
    const meeting = id => one('SELECT * FROM board_trade_meetings WHERE id=?', [requireSafe(id, true)]);
    const ids = row => [row.actorA, row.actorB];
    // Two indexed bounded arms: an actor's commitments never scan the world.
    function active(id, includeTerminal = false) {
        const stateFilter = includeTerminal ? '' : " AND state='accepted'";
        return all(`SELECT * FROM board_trade_meetings WHERE actorA=?${stateFilter}
            UNION ALL SELECT * FROM board_trade_meetings WHERE actorB=?${stateFilter}
            ORDER BY id LIMIT ${MAX_COMMITMENTS}`, [id, id]);
    }
    function anchor(id) { return active(id)[0] || null; }
    function anchorMarker(id) {
        const row = anchor(id);
        write('UPDATE board_trade_participants SET meetingId=? WHERE characterId=?', [row?.id || null, id]);
        return MeetingAnchor.marker(row);
    }
    // Boot: a marker saved before it carried its anchor, or left behind by a
    // meeting that is gone, is rewritten from the actor's accepted meetings.
    function remark(id, saved) {
        if (JSON.stringify(MeetingAnchor.marker(anchor(id))) === JSON.stringify(saved ?? null)) return null;
        return snapshot(id, [], { tradeMeeting: anchorMarker(id) });
    }
    function participant(id) {
        const character = one('SELECT id FROM characters WHERE id=?', [id]);
        if (!character) throw Error('trade_meeting_character_missing');
        write('INSERT OR IGNORE INTO board_trade_participants(characterId) VALUES(?)', [id]);
        return one('SELECT * FROM board_trade_participants WHERE characterId=?', [id]);
    }
    function fence(row, changed, partyDepartures = []) {
        const states = {};
        for (const id of ids(row)) {
            const patch = { tradeMeeting: anchorMarker(id) };
            if (partyDepartures.includes(id)) patch.partyMeeting = row.id;
            const next = snapshot(id, changed, patch);
            if (next) states[id] = next;
        }
        return states;
    }
    function result(row, coldLifeRows = {}) { return { meeting: row, pending: row.state === 'accepted', coldLifeRows }; }
    function accept(input, preparation) {
        const request = canonical(input), terms = JSON.stringify(request);
        const replay = one('SELECT * FROM board_trade_meetings WHERE token=?', [request.token]);
        if (replay) {
            if (replay.terms !== terms) throw Error('trade_meeting_consent_changed');
            return result(replay);
        }
        // Saved consent wins before transient epoch/source/owner validation.
        const fresh = preparation?.freshPreparation === true && typeof preparation.validatePreparation === 'function';
        if (fresh && preparation.validatePreparation(request) !== true) throw Error('trade_meeting_preparation_changed');
        const actors = [request.actorA, request.actorB], sequences = [request.seqA, request.seqB];
        const totals = [0, 0], aggregate = new Map(), protectedTotals = new Map(), quoteTotals = new Map(), delivered = new Set();
        const partyDepartures = [];
        for (const line of request.lines) {
            totals[line.payer] = sum(totals[line.payer], line.count * line.price);
            const quoteKey = `${line.adId}:${line.selfId}:${line.enchant}`;
            quoteTotals.set(quoteKey, sum(quoteTotals.get(quoteKey) || 0, line.count));
            const seller = 1 - line.payer, key = `${seller}:${line.itemId}`;
            aggregate.set(key, sum(aggregate.get(key) || 0, line.count));
            const protectedKey = `${seller}:${line.selfId}`;
            protectedTotals.set(protectedKey, sum(protectedTotals.get(protectedKey) || 0, line.count));
        }
        actors.forEach((id, side) => {
            const slot = participant(id);
            if (slot.nextSequence !== sequences[side]) throw Error('trade_meeting_participant_changed');
            requireSafe(slot.nextSequence + 1, true);
            const party = request.parties[side], commitments = active(id), existing = commitments[0];
            if (active(id, true).length >= MAX_COMMITMENTS) throw Error('trade_meeting_backpressure');
            if (existing) {
                if (!MeetingAnchor.samePoint(existing, { town: request.town, ...request.point })) throw Error('trade_meeting_point_changed');
                if (party.route.method !== `meeting:${existing.id}` || party.route.fee !== 0
                    || party.route.scroll || party.route.durationMs !== 0) throw Error('trade_meeting_route_changed');
            } else if (party.route.method.startsWith('meeting:')) throw Error('trade_meeting_route_changed');
            const life = one("SELECT *, json_extract(statsJson,'$.playerPartyTakeover.playerId') playerPartyId FROM bot_life_state WHERE characterId=?", [id]);
            const playerTrade = request.parties[1 - side].phase === 'player';
            const karma = io.botKarma?.(id, life);
            if (Karma.townFor(karma, request.town) !== request.town) throw Error('trade_meeting_point_changed');
            if (!Karma.meetingRouteAllowed(karma, request.town, party.route)) throw Error('trade_meeting_route_changed');
            if (io.canStartTrade && !io.canStartTrade(id, life, playerTrade)) throw Error('trade_meeting_party_busy');
            if (playerTrade && life?.partyId) partyDepartures.push(id);
            if (life && io.canReceive) for (const line of request.lines.filter(line => line.payer === side)) {
                const incoming = request.lines.filter(row => row.payer === side);
                io.canReceive(id, life, line.selfId,
                    incoming.filter(row => row.selfId === line.selfId).reduce((n, row) => n + row.count, 0),
                    incoming.filter(row => row.selfId !== line.selfId).map(row => ({ selfId: row.selfId, amount: row.count })));
            }
            // A paying side accepts at the decision it consented at; a non-paying side's
            // standing offer holds through its own steps (its goods are checked below).
            const pays = request.lines.some(line => line.payer === side);
            if (life && (Number(life.hp) <= 0 || life.activity === 'dead' || pays && Number(life.simulationRevision) !== party.revision || life.phase !== party.phase
                || Number(life.lastHotAt || 0) !== party.hotAt)) throw Error('trade_meeting_authority_changed');
            if (life && party.phase === 'hot' && !io.position(id)?.alive) throw Error('trade_meeting_authority_changed');
            if (!life) {
                const position = io.position(id);
                if (!position?.alive || !position.available || Math.hypot(position.locX - request.point.locX,
                    position.locY - request.point.locY, position.locZ - request.point.locZ) > 200) throw Error('trade_meeting_player_at_point');
            }
            // What deals left for the actor on the board joins its bag before the
            // accept spends from it; the accept's fence writes those entries too.
            for (const selfId of deliver(id) || []) delivered.add(selfId);
            if (life && !fresh) for (const line of request.lines.filter(line => line.payer === side)) {
                const adId = line.needAdId || line.adId;
                const ad = adId && one('SELECT * FROM afk_trade_shops WHERE id=?', [adId]);
                const need = ad && one('SELECT * FROM afk_trade_lines WHERE shopId=? AND selfId=? LIMIT 1', [adId, line.selfId]);
                if (!line.certificate || !ad || ad.ownerId !== id || ad.storeType !== 3 || ad.custodyPolicy !== 1
                    || !need?.intentJson || need.intentRevision !== party.revision || need.count < line.count
                    || (line.needAdId ? ad.revision !== line.needAdRevision : ad.revision !== line.adRevision)) throw Error('trade_meeting_need_changed');
                const original = JSON.parse(need.intentJson), intent = Intent.decode(line.certificate);
                if (JSON.stringify(original.slice(3)) !== JSON.stringify(line.certificate.slice(3))
                    || intent.amount > need.count || intent.price > need.price) throw Error('trade_meeting_need_changed');
            }
            if (life && fresh && request.lines.some(line => line.payer === side && !line.certificate)) throw Error('trade_meeting_need_changed');
            // A purchase and its trip take the money its rank may spend; a side
            // that buys nothing pays its fare from the wallet (the debit below),
            // as every trip.
            const outgoing = sum(totals[side], party.route.fee);
            if (life && pays) funding(id, { row: life }, outgoing, { ...Intent.meetingTerms(request.lines, side),
                survivalCost: party.survivalCost,
                ...(party.wholeWallet === true ? { wholeWallet: true } : {}) });
            // A public bid is evidence of the owner's need, not collateral.
            for (const line of request.lines.filter(line => line.payer === side && line.adId)) {
                const ad = one('SELECT * FROM afk_trade_shops WHERE id=?', [line.adId]);
                const adLine = ad && one('SELECT * FROM afk_trade_lines WHERE shopId=? AND selfId=? AND enchant=? LIMIT 1', [line.adId, line.selfId, line.enchant]);
                const committed = ad ? active(ad.ownerId) : [];
                const reserved = committed.length ? Number(one(`SELECT COALESCE(SUM(count),0) amount FROM board_trade_meeting_lines
                    WHERE meetingId IN (${committed.map(() => '?').join(',')}) AND sourceAdId=? AND selfId=? AND enchant=? AND custodyType='trade'`,
                [...committed.map(row => row.id), line.adId, line.selfId, line.enchant])?.amount || 0) : 0;
                if (!ad || ad.ownerId !== (ad.storeType === 3 ? id : actors[1 - side]) || ad.custodyPolicy !== 1 || ad.revision !== line.adRevision
                    || !adLine || adLine.selfId !== line.selfId || adLine.price !== line.price || adLine.count < sum(reserved, quoteTotals.get(`${line.adId}:${line.selfId}:${line.enchant}`))) throw Error('trade_meeting_quote_changed');
                if (!fresh && ad.storeType === 3 && (!line.certificate || adLine.intentJson !== JSON.stringify(line.certificate)
                    || adLine.intentRevision !== party.needRevision || party.needRevision !== party.revision)) throw Error('trade_meeting_need_changed');
            }
            debit(id, outgoing);
        });
        // Validate aggregate amounts before taking any stack. Protection also
        // excludes worn and previously committed material reservations.
        for (const [key, count] of aggregate) {
            const [side, itemId] = key.split(':').map(Number), id = actors[side];
            const physical = one('SELECT * FROM items WHERE id=? AND characterId=?', [itemId, id]);
            const terms = request.lines.filter(line => line.itemId === itemId && 1 - line.payer === side);
            if (!physical || physical.equipped || physical.amount < count
                || terms.some(line => line.selfId !== physical.selfId || line.enchant !== Number(physical.enchant || 0))) throw Error('trade_meeting_stock_changed');
        }
        for (const [key, count] of protectedTotals) {
            const [side, selfId] = key.split(':').map(Number), id = actors[side];
            const life = one('SELECT * FROM bot_life_state WHERE characterId=?', [id]);
            if (life) protection(id, { row: life }, selfId, count);
        }
        const id = Number(write(`INSERT INTO board_trade_meetings(token,terms,actorA,actorB,seqA,seqB,
            town,locX,locY,locZ,escrowA,escrowB,routeReserveA,routeReserveB,routeA,routeB)
            VALUES(${Array(16).fill('?').join(',')})`, [request.token, terms, ...actors, ...sequences, request.town,
            request.point.locX, request.point.locY, request.point.locZ, ...totals, request.parties[0].route.fee,
            request.parties[1].route.fee, JSON.stringify(request.parties[0].route), JSON.stringify(request.parties[1].route)]).insertId);
        function hold(ordinal, side, line, count, type) {
            const source = take(actors[side], line.itemId, line.selfId, line.enchant || 0, count);
            const template = require('../Item/ItemTemplateIndex').find(invoke('GameServer/DataCache').items, source.selfId);
            write(`INSERT INTO board_trade_meeting_lines(meetingId,ordinal,payer,selfId,enchant,count,price,heldCount,
                sourceObjectId,name,slot,stackable,petData,sourceAdId,sourceAdRevision,custodyType)
                VALUES(${Array(16).fill('?').join(',')})`, [id, ordinal, 1 - side, source.selfId, source.enchant || 0,
                count, line.price || 0, count, source.id, source.name, source.slot || 0, template?.etc?.stackable ? 1 : 0,
                source.petData || null, line.adId || null, line.adRevision || null, type]);
        }
        request.lines.forEach((line, ordinal) => hold(ordinal, 1 - line.payer, line, line.count, 'trade'));
        request.parties.forEach((party, side) => {
            if (party.route.scroll) {
                const scroll = one('SELECT id FROM items WHERE characterId=? AND selfId=736 AND equipped=0 AND amount>0 ORDER BY id LIMIT 1', [actors[side]]);
                if (!scroll) throw Error('trade_meeting_scroll_missing');
                hold(5 + side, side, { itemId: scroll.id, selfId: 736 }, 1, 'route');
            }
            write('UPDATE board_trade_participants SET nextSequence=nextSequence+1,meetingId=COALESCE(meetingId,?) WHERE characterId=?', [id, actors[side]]);
        });
        const row = meeting(id);
        return result(row, fence(row, [...request.lines.map(line => line.selfId), 736, ...delivered], partyDepartures));
    }
    function leg(id, side, sequence, legId, fee, scroll) {
        const row = meeting(id), suffix = side === 0 ? 'A' : side === 1 ? 'B' : null;
        if (!suffix || !row || row.state !== 'accepted' || typeof legId !== 'string' || legId.length > 48) throw Error('trade_meeting_leg');
        requireSafe(sequence, true); requireSafe(fee);
        const karma = io.botKarma?.(ids(row)[side]);
        if (Karma.townFor(karma, row.town) !== row.town) return terminal(id, false, 'karma_blocks_town');
        if (Karma.closesTowns(karma) && (!Karma.meetingRouteAllowed(karma, row.town, JSON.parse(row[`route${suffix}`]))
            || scroll || fee > 0 || legId !== `walk:${row.locX}:${row.locY}:${row.locZ}`))
            return terminal(id, false, 'karma_blocks_route');
        const original = JSON.parse(row[`leg${suffix}`] || 'null');
        if (original?.sequence === sequence) {
            if (original.legId !== legId || original.fee !== fee || original.scroll !== scroll) throw Error('trade_meeting_consent_changed');
            const resumed = io.startTrip?.(ids(row)[side], row, side, original);
            return result(row, resumed ? fence(row, []) : {});
        }
        if (original || sequence !== row[`nextLeg${suffix}`]) throw Error('trade_meeting_leg_changed');
        requireSafe(sequence + 1, true);
        if (fee > row[`routeReserve${suffix}`]) throw Error('trade_meeting_route_unfunded');
        if (scroll) {
            const held = one("SELECT * FROM board_trade_meeting_lines WHERE meetingId=? AND ordinal=? AND custodyType='route' AND heldCount=1", [id, 5 + side]);
            if (!held) throw Error('trade_meeting_scroll_missing');
            write('UPDATE board_trade_meeting_lines SET heldCount=0 WHERE meetingId=? AND ordinal=?', [id, 5 + side]);
        }
        const receipt = { sequence, legId, fee, scroll };
        io.startTrip?.(ids(row)[side], row, side, receipt);
        write(`UPDATE board_trade_meetings SET routeReserve${suffix}=routeReserve${suffix}-?,nextLeg${suffix}=?,leg${suffix}=? WHERE id=?`,
            [fee, sequence + 1, JSON.stringify(receipt), id]);
        const next = meeting(id);
        return result(next, fence(next, [57, 736]));
    }
    function terminal(id, completed, reason = '') {
        const row = meeting(id);
        if (!row) throw Error('trade_meeting_missing');
        if (row.state !== 'accepted') return result(row);
        const actors = ids(row), changed = [], closed = [];
        const lines = all('SELECT * FROM board_trade_meeting_lines WHERE meetingId=? ORDER BY ordinal', [id]);
        if (completed && io.canCompleteReceive) {
            try {
                actors.forEach((actor, side) => {
                    const life = one('SELECT * FROM bot_life_state WHERE characterId=?', [actor]);
                    const incoming = lines.filter(line => line.custodyType === 'trade' && line.payer === side && line.heldCount > 0);
                    for (const line of incoming) io.canCompleteReceive(actor, life, line.selfId,
                        incoming.filter(other => other.selfId === line.selfId).reduce((n, other) => n + other.heldCount, 0),
                        incoming.filter(other => other.selfId !== line.selfId).map(other => ({ selfId: other.selfId, amount: other.heldCount })), row.id);
                });
            } catch (error) {
                if (error.message === 'arrow_stock_limit') return terminal(id, false, error.message);
                throw error;
            }
        }
        for (const line of lines) {
            if (!line.heldCount) continue;
            const owner = completed && line.custodyType === 'trade' ? line.payer : 1 - line.payer;
            credit(actors[owner], line, line.heldCount, now()); changed.push(line.selfId);
            const record = completed && line.custodyType === 'trade' ? io.completed?.(row, line) : null;
            if (record) closed.push(record);
        }
        actors.forEach((actor, side) => {
            const own = side ? 'B' : 'A', other = side ? 'A' : 'B';
            credit(actor, { selfId: 57 }, sum(row[`routeReserve${own}`], row[`escrow${completed ? other : own}`]), now());
        });
        write('UPDATE board_trade_meeting_lines SET heldCount=0 WHERE meetingId=?', [id]);
        write(`UPDATE board_trade_meetings SET state=?,revision=revision+1,escrowA=0,escrowB=0,
            routeReserveA=0,routeReserveB=0,reason=? WHERE id=?`, [completed ? 'completed' : 'cancelled', String(reason).slice(0, 80), id]);
        io.stopTrip?.(row);
        const next = meeting(id);
        return { ...result(next, fence(next, changed)), closed };
    }
    function present(id, positions) {
        const row = meeting(id);
        if (!row || row.state !== 'accepted') return row ? result(row) : null;
        const actors = ids(row);
        for (const [side, actor] of actors.entries()) {
            const karma = io.botKarma?.(actor);
            if (!Karma.closesTowns(karma)) continue;
            if (row.town !== Karma.TOWN_NAME) return terminal(id, false, 'karma_blocks_town');
            if (!Karma.meetingRouteAllowed(karma, row.town, JSON.parse(row[side === 0 ? 'routeA' : 'routeB'])))
                return terminal(id, false, 'karma_blocks_route');
        }
        let mask = 0;
        positions.forEach((position, side) => {
            if (position?.characterId !== actors[side] || !position.alive || !position.available) return;
            if (Math.hypot(position.locX - row.locX, position.locY - row.locY, position.locZ - row.locZ) <= 200) mask |= 1 << side;
        });
        // Each wake re-checks presence; only a changed arrival is written.
        const changed = mask !== Number(row.arrivalMask);
        if (changed) write('UPDATE board_trade_meetings SET arrivalMask=? WHERE id=?', [mask, id]);
        return mask === 3 ? terminal(id, true, 'arrived') : result(changed ? meeting(id) : row);
    }
    function acknowledge(id, actorId) {
        const row = meeting(id);
        if (!row) return null;
        const side = ids(row).indexOf(actorId);
        if (side < 0 || row.state === 'accepted') throw Error('trade_meeting_ack');
        const mask = row.deliveryMask | 1 << side;
        write('UPDATE board_trade_meetings SET deliveryMask=? WHERE id=?', [mask, id]);
        if (mask === 3) {
            // One last outcome in the existing owner slot survives cleanup.
            // A lost reply never needs an unbounded token history or fresh consent.
            const receipt = JSON.stringify([row.token, row.id, row.revision, Number(row.state === 'completed')]);
            ids(row).forEach(actor => {
                // Older appointments can finish later. Keep the newest outcome
                // without clearing a different still accepted commitment.
                const slot = participant(actor), previous = slot.lastReceipt && JSON.parse(slot.lastReceipt);
                if (!previous || previous[1] < row.id) write('UPDATE board_trade_participants SET lastReceipt=? WHERE characterId=?', [receipt, actor]);
                anchorMarker(actor);
            });
            write('DELETE FROM board_trade_meeting_lines WHERE meetingId=?', [id]);
            write('DELETE FROM board_trade_meetings WHERE id=?', [id]);
        }
        return { acknowledged: true, cleaned: mask === 3 };
    }
    return { accept, leg, terminal, present, acknowledge, participant, meeting, active, anchor, remark };
}
function projectIncoming(incoming) {
    // Leave room for the existing numeric agreement reference inside the
    // task's 128-byte own projection. Full counts remain native/prepared-only.
    return Buffer.byteLength(JSON.stringify(incoming)) <= 56 ? { acceptedIncoming: incoming }
        : { acceptedIncoming: null, incomingPending: true };
}
module.exports = { create, canonical, projectIncoming, MAX_COMMITMENTS };
