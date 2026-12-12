// The one offer query: the best sell offer for a buyer, from the board
// (a BoardIndex) and the caller's other sources (NPC shops, the configured
// city merchants), in the one order of OfferOrder (price plus the trip to the
// offer's town, a player before a bot, an NPC last, a stable id). The main
// thread asks it through MarketOpportunity.bestOffer; the planning workers
// over the index they build from the board table. Its admission (admits) reads
// the buyer's and the seller's states and other bots' claims beside the lines.
const { SELL, offerFields } = require('../../AfkTrade/BoardIndex');
const OfferOrder = require('./OfferOrder');
const Production = require('./ProductionPolicy');
const PartyAdmission = require('../Population/PartyAdmission');
const GearMarks = require('../AI/GearMarks');
// lazy: BoardClaims loads the population config, which a planning worker reads later.
let Claims = null;
const claims = () => (Claims ||= require('./BoardClaims'));
const ADMITS_META = Symbol('offerQueryAdmits');

// Whether a bot may buy from a source at all: an NPC shop only for an item the
// production rule leaves to NPCs, a configured city merchant only for its shots
// and its reserve gear lines (ProductionPolicy.allowsFixed reads the line's
// `reserve`). fixed: the offer is a configured merchant's (a live private store
// says so by its name, MarketOpportunity.botCanBuy).
function sourceAllowed(offer, fixed = offer.sourceType === 'configured_store' || offer.sellerKind === 'fixed', buyer = null) {
    if (offer.sourceType === 'npc' && !Production.allowsNpcShot(offer.selfId)) return false;
    return !fixed || Production.allowsFixed(offer, buyer);
}
// The units of a sell line a buyer may take: a board line's count less what other
// bots' trips claim (BoardClaims.unclaimed), another source's count.
function takeableUnits(line, buyer) {
    return line.recordId ? claims().unclaimed(line, buyer?.characterId) : Number(line.count);
}
function staticAdmits(line, buyer, excludeEnchant = false) {
    if (!line || (excludeEnchant && Number(line.enchant || 0))) return false;
    return sourceAllowed(line, undefined, buyer) && !GearMarks.refused(buyer?.stats, line);
}
function liveAdmits(line, buyer, session = null) {
    if (line.recordId && !(takeableUnits(line, buyer) > 0)) return false;
    return PartyAdmission.personalOfferAllowed(line, buyer, undefined, session);
}
// May `buyer` (a bot's plain state; null for none) buy this sell line or offer:
// the one admission of the build's offer reader (WishPurchaseEvidence) and of
// the buyers that carry its step out (MarketOpportunity.bestOffer,
// ColdMarketService.planPurchase), main and workers, so what a build quotes its
// buyer takes. A source a bot buys from (sourceAllowed); not a quote its buyer
// refused where it acts (GearMarks.refused: the item at that town and price); a
// board line while units are left beyond other bots' claims; a personal offer
// only where both sides can meet (PartyAdmission.personalOfferAllowed: no party,
// a compatible meeting town, a seller that can pay its way there; the other
// side's state from the thread's trade lookups). session: a main buyer's live session.
function admits(line, buyer, session = null) {
    return staticAdmits(line, buyer, false) && liveAdmits(line, buyer, session);
}
// Reusable admission predicate for a fixed buyer, tagged so townTable/cheapestIn
// only re-check live lines (conditional offers and claimed lines) instead of
// re-evaluating static rules on every backed line on every batch query.
function admitsFor(buyer, { excludeEnchant = false } = {}) {
    const fn = line => staticAdmits(line, buyer, excludeEnchant) && liveAdmits(line, buyer, null);
    fn[ADMITS_META] = { buyer, excludeEnchant };
    return fn;
}

// options: towns (a list; null: every town), excludeOwner (the buyer's own
// records), budget, cost (OfferOrder.tripCost), accept(offer) (the caller's
// own test, such as a minimum price), toOffer(line, town) (the thread's offer
// of a board line; offerFields by default), others (offers of the other
// sources, already in the buyer's towns).
function bestSellOffer(index, selfId, options = {}) {
    const budget = Number.isFinite(Number(options.budget)) ? Number(options.budget) : Infinity;
    const towns = options.towns || null;
    const town = towns?.length === 1 ? towns[0] : null;
    const toOffer = options.toOffer || offerFields;
    const accept = options.accept || null;
    const offers = [];
    // The best line of each town within budget: the lists are in price order,
    // so the trip decides only between towns.
    for (const line of index ? index.heads(selfId, SELL, {
        towns,
        maxInspected: options.maxInspected,
        excludeOwner: options.excludeOwner,
        accept: (candidate) => candidate.price <= budget && (!accept || accept(offerFields(candidate, town)))
    }) : []) {
        const offer = toOffer(line, town);
        if (offer) offers.push(offer);
    }
    for (const offer of options.others || []) {
        if (!accept || accept(offer)) offers.push(offer);
    }
    return OfferOrder.best(offers, { budget, cost: options.cost || null });
}

// What `amount` units cost from sell lines (best first, the board's order)
// at or under `maxPrice` and no dearer than the NPC (its stock never runs
// out: a dearer line is never taken), then the NPC at `npcPrice` for the
// rest, within `money`: { lines: [{ line, count, price }], npc (units from the NPC),
// units, cost }. One rule for the purchase of a stack (a shot restock,
// materials): ShotStock.restockPlan and cheapestTown.
// countOf(line): the units of a line the buyer may take (its count less what other
// bots' errands claim, BoardClaims.unclaimed; the line's count by default).
const lineCount = line => Number(line.count);
function takeable(line, { npcPrice = 0, maxPrice = Infinity, excludeOwner = 0, countOf = lineCount }) {
    const price = Number(line.price);
    return !(excludeOwner && Number(line.ownerId ?? line.sourceId) === Number(excludeOwner))
        && price > 0 && price <= maxPrice && !(npcPrice > 0 && price > npcPrice) && countOf(line) > 0;
}
// A group's earlier quotes own only a local allocation. Keep the original
// line/count intact for stock validation and never consume the public book.
function unclaimedCount(line, claimed) {
    return Math.max(0, Number(line.count) - (claimed?.get(`${line.recordId}:${line.lineId}`) || 0));
}
function fill(lines, amount, { npcPrice = 0, money = Infinity, maxPrice = Infinity, excludeOwner = 0,
    accept = null, acceptFill = null, claimed = null, countOf = lineCount, admitted = null } = {}) {
    const ownerExcluded = Number(excludeOwner) || 0;
    const rawMoney = Number(money);
    const rawNpcPrice = Number(npcPrice);
    const npcUnitPrice = Number.isFinite(rawNpcPrice) && rawNpcPrice > 0 ? rawNpcPrice : 0;
    const maxUnitPrice = Number(maxPrice);
    const rawAmount = Number(amount);
    let left = Number.isFinite(rawAmount) ? Math.max(0, Math.floor(rawAmount)) : 0;
    let budget = Number.isNaN(rawMoney) ? 0 : Math.max(0, rawMoney);
    const taken = [];
    let cost = 0;
    if (lines && lines.length && left > 0) {
        for (let i = 0; i < lines.length; i++) {
            if (left <= 0) break;
            const line = lines[i];
            if (admitted) {
                if (!admitted[i]) continue;
            } else if (accept && !accept(line)) continue;
            const price = Number(line.price);
            if (!Number.isFinite(price) || !(price > 0) || !(price <= maxUnitPrice) || (npcUnitPrice > 0 && price > npcUnitPrice)) continue;
            if (ownerExcluded && Number(line.ownerId ?? line.sourceId) === ownerExcluded) continue;
            const rawAvail = Number(countOf(line));
            const avail = Math.floor(claimed ? Math.max(0, rawAvail - (claimed.get(`${line.recordId}:${line.lineId}`) || 0)) : rawAvail);
            if (!(avail > 0)) continue;
            const count = Math.min(left, avail, Math.floor(budget / price));
            if (!(count > 0)) break;
            // Some admission evidence covers this exact fill, not the whole
            // quoted stack or a different remainder after earlier lines.
            if (acceptFill && !acceptFill(line, count)) continue;
            taken.push({ line, count, price });
            left -= count;
            if (Number.isFinite(budget)) budget = Math.max(0, budget - count * price);
            cost += count * price;
        }
    }
    const npc = left > 0 && npcUnitPrice > 0 && npcUnitPrice <= maxUnitPrice
        ? Math.max(0, Math.min(left, Math.floor(budget / npcUnitPrice))) : 0;
    if (npc > 0) cost += npc * npcUnitPrice;
    let units = npc;
    for (const entry of taken) units += entry.count;
    return { lines: taken, npc, units, cost };
}

let pastDepth = 0;

// A raid travels only once: if repeatable supply exists, choose a town
// with that reserve while comparing its cheaper public lines as usual.
function quoteTowns(view, options) {
    const reserve = options.requireRepeatable && view.npcPrice.size > 0;
    const towns = options.towns || (reserve ? view.npcPrice.keys() : [...view.listed, ...view.npcPrice.keys()]);
    return reserve ? new Set([...towns].filter(town => view.npcPrice.has(town))) : new Set(towns);
}

function validTownList(towns) {
    if (!towns) return null;
    const out = [];
    for (const town of towns) if (town && !out.includes(town)) out.push(town);
    return out;
}

// The town where a buyer gets `amount` units of an item for the least, its
// trip there included: in each town the board's
// lines there and the NPC shop there as one more offer (fill), plus the
// buyer's round trip (`cost`, OfferOrder.tripCost; 0 for its own town). A
// town that fills the whole amount comes first, then the least landed price
// a unit. options: towns (null: every town with lines or an NPC), npcOffers
// ([{ town, price }]), money, maxPrice, excludeOwner, cost, quoteDepth (the
// first lines of the item's board list a trader inspects,
// PriceDecision.QUOTE_DEPTH, and on until one town holds the amount: a player
// scrolls the list until the sum is there; each line in its
// own town). Returns { town,
// lines, npc, npcPrice, units, cost, trip, landed } or null. O(T log n + k)
// over the towns with offers.
function cheapestTown(index, selfId, options = {}) {
    const amount = Math.max(1, Math.floor(Number(options.amount) || 1));
    const view = boardView(index, selfId, options, amount);
    // One pass over the towns, no table: most callers price one amount.
    let best = null;
    for (const town of quoteTowns(view, options)) {
        if (!town) continue;
        const trip = options.cost ? Number(options.cost(town)) : 0;
        if (!Number.isFinite(trip)) continue;
        best = betterOffer(best, options, amount, town, trip, view.npcPrice.get(town) || 0,
            view.inspected ? view.inspected.get(town) || [] : index ? index.list(selfId, SELL, town) : []);
    }
    if (best?.whole && view.read > options.quoteDepth) pastDepth++;
    return best;
}

// The board part of a query: the cheapest NPC price per town and, under a
// quote cap, the inspected lines by town.
function boardView(index, selfId, options, amount = 0) {
    const npcPrice = new Map();
    for (const offer of options.npcOffers || []) {
        const price = Number(offer.price);
        if (offer.town && Number.isFinite(price) && price > 0 && (!npcPrice.has(offer.town) || price < npcPrice.get(offer.town))) npcPrice.set(offer.town, price);
    }
    const validTowns = validTownList(options.towns);
    const quoteDepth = Number(options.quoteDepth) || 0;
    const inspected = quoteDepth > 0 ? new Map() : null;
    if (validTowns && validTowns.length === 0) {
        return { npcPrice, inspected, board: inspected ? [] : null, read: 0, listed: [] };
    }
    const board = inspected ? (index ? index.list(selfId, SELL) : []) : null;
    // Only a town the query names counts, and an NPC shop there never runs out:
    // it already answers the amount.
    const maxPrice = options.maxPrice ?? Infinity;
    const onlyTown = validTowns?.length === 1 ? validTowns[0] : null;
    const townSet = validTowns?.length > 1 ? new Set(validTowns) : null;
    const tripCache = options.cost ? new Map() : null;
    const named = (town) => {
        if (!town) return false;
        if (onlyTown !== null) { if (town !== onlyTown) return false; }
        else if (townSet && !townSet.has(town)) return false;
        if (!tripCache) return true;
        let ok = tripCache.get(town);
        if (ok === undefined) tripCache.set(town, ok = Number.isFinite(Number(options.cost(town))));
        return ok;
    };
    let met = !amount;
    if (!met) {
        for (const [town, price] of npcPrice) {
            if (price <= maxPrice && named(town)) { met = true; break; }
        }
    }
    let read = 0;
    const held = new Map();
    const baseCountOf = options.countOf || lineCount;
    const claimed = options.claimed || null;
    const ownerExcluded = Number(options.excludeOwner) || 0;
    const accept = options.accept || null;
    const acceptFill = options.acceptFill || null;
    if (inspected) for (let i = 0; i < board.length; i++) {
        const line = board[i];
        const price = Number(line.price);
        if (read >= quoteDepth && (met || price > maxPrice)) break;
        read++;
        const town = line.town;
        if (!named(town)) continue;
        let townLines = inspected.get(town);
        if (!townLines) inspected.set(town, townLines = []);
        townLines.push(line);
        if (met || !(price > 0) || price > maxPrice) continue;
        if (ownerExcluded && Number(line.ownerId ?? line.sourceId) === ownerExcluded) continue;
        const rawAvail = baseCountOf(line);
        const avail = claimed ? Math.max(0, rawAvail - (claimed.get(`${line.recordId}:${line.lineId}`) || 0)) : rawAvail;
        if (!(avail > 0)) continue;
        if (accept && !accept(line)) continue;
        const before = held.get(town) || 0;
        if (acceptFill && !acceptFill(line, Math.min(avail, amount - before))) continue;
        const units = before + avail;
        held.set(town, units);
        met = units >= amount;
    }
    return { npcPrice, inspected, board, read, listed: inspected ? inspected.keys() : index ? index.towns(selfId, SELL) : [] };
}

// One town's fill for `amount` against the best so far: a whole fill first,
// then the least landed price a unit, then the town name.
function betterOffer(best, options, amount, town, trip, price, lines, admitted = null) {
    const money = options.moneyForTown ? options.moneyForTown(town, price, lines) : options.money ?? Infinity;
    const filled = fill(lines, amount, {
        npcPrice: price, money, maxPrice: options.maxPrice ?? Infinity,
        excludeOwner: options.excludeOwner, accept: admitted ? null : options.accept,
        acceptFill: options.acceptFill, countOf: options.countOf, claimed: options.claimed, admitted
    });
    if (!filled.units) return best;
    const landed = filled.cost + trip;
    const whole = filled.units >= amount;
    const better = !best || (whole !== best.whole ? whole
        : landed / filled.units < best.landed / best.units || (landed / filled.units === best.landed / best.units
            && String(town).localeCompare(best.town) < 0));
    return better ? { town, ...filled, npcPrice: price, trip, landed, whole, spendBudget: money } : best;
}

// The dearest unit of a plan, its cap at the purchase: the mean would refuse
// the plan's own dearer lines.
function topPrice(plan) {
    const npcPrice = Number(plan?.npcPrice);
    let top = Number(plan?.npc) > 0 && Number.isFinite(npcPrice) && npcPrice > 0 ? npcPrice : 0;
    for (const entry of plan?.lines || []) {
        const price = Number(entry?.price);
        if (Number.isFinite(price) && price > top) top = price;
    }
    return top;
}

function addSingleTownLine(st, line, options, admitsMeta) {
    const idx = st.lines.length;
    st.lines.push(line);
    if (!options.accept || st.admitted === null) return;
    if (admitsMeta) {
        const sOk = staticAdmits(line, admitsMeta.buyer, admitsMeta.excludeEnchant);
        st.staticOk.push(sOk);
        if (!sOk) {
            st.admitted.push(false);
            return;
        }
        const conditional = !!(line.conditional || line.custodyPolicy === 1);
        if (conditional) st.conditionalIdx.push(idx);
        const c = claims();
        const claimed = line.recordId ? c.claimedLine(line) : false;
        let avail = Number(line.count);
        if (claimed) {
            avail = c.unclaimed(line, admitsMeta.buyer?.characterId);
            st.claimedIdx.push(idx);
            st.claimedCounts.push(avail);
        }
        const ok = avail > 0 && (!conditional || PartyAdmission.personalOfferAllowed(line, admitsMeta.buyer, undefined, null));
        st.admitted.push(ok);
    } else {
        st.admitted.push(!!options.accept(line));
    }
}

function syncSingleTownAdmission(table, memo) {
    const st = table.singleTown;
    const options = table.options;
    const admitsMeta = table.admitsMeta;
    const accept = options.accept;
    if (!accept) return;
    const lines = st.lines;
    if (st.admitted === null) {
        const len = lines.length;
        st.admitted = new Array(len);
        if (admitsMeta) {
            st.staticOk = new Array(len);
            const c = claims();
            st.claimsVersion = c.version();
            const hasRows = c.hasRows();
            st.conditionalIdx.length = 0;
            st.claimedIdx.length = 0;
            st.claimedCounts.length = 0;
            for (let i = 0; i < len; i++) {
                const line = lines[i];
                const sOk = staticAdmits(line, admitsMeta.buyer, admitsMeta.excludeEnchant);
                st.staticOk[i] = sOk;
                if (!sOk) { st.admitted[i] = false; continue; }
                const conditional = !!(line.conditional || line.custodyPolicy === 1);
                if (conditional) st.conditionalIdx.push(i);
                let avail = Number(line.count);
                if (hasRows && line.recordId && c.claimedLine(line)) {
                    avail = c.unclaimed(line, admitsMeta.buyer?.characterId);
                    st.claimedIdx.push(i);
                    st.claimedCounts.push(avail);
                }
                st.admitted[i] = avail > 0 && (!conditional || PartyAdmission.personalOfferAllowed(line, admitsMeta.buyer, undefined, null));
            }
            st.hadClaims = st.claimedIdx.length > 0;
        } else {
            for (let i = 0; i < len; i++) st.admitted[i] = !!accept(lines[i]);
        }
        return;
    }
    let changed = false;
    if (admitsMeta) {
        const c = claims();
        const ver = c.version();
        const hasRows = c.hasRows();
        if (ver !== st.claimsVersion) {
            st.claimsVersion = ver;
            const prevHadClaims = st.hadClaims;
            st.claimedIdx.length = 0;
            st.claimedCounts.length = 0;
            if (hasRows || prevHadClaims) {
                for (let i = 0; i < lines.length; i++) {
                    if (!st.staticOk[i]) continue;
                    const line = lines[i];
                    let avail = Number(line.count);
                    if (hasRows && line.recordId && c.claimedLine(line)) {
                        avail = c.unclaimed(line, admitsMeta.buyer?.characterId);
                        st.claimedIdx.push(i);
                        st.claimedCounts.push(avail);
                    }
                    const conditional = !!(line.conditional || line.custodyPolicy === 1);
                    st.admitted[i] = avail > 0 && (!conditional || PartyAdmission.personalOfferAllowed(line, admitsMeta.buyer, undefined, null));
                }
                changed = true;
            }
            st.hadClaims = st.claimedIdx.length > 0;
        } else if (st.claimedIdx.length > 0) {
            for (let k = 0; k < st.claimedIdx.length; k++) {
                const idx = st.claimedIdx[k];
                const line = lines[idx];
                const avail = c.unclaimed(line, admitsMeta.buyer?.characterId);
                if (avail !== st.claimedCounts[k]) {
                    st.claimedCounts[k] = avail;
                    const conditional = !!(line.conditional || line.custodyPolicy === 1);
                    st.admitted[idx] = avail > 0 && (!conditional || PartyAdmission.personalOfferAllowed(line, admitsMeta.buyer, undefined, null));
                    changed = true;
                }
            }
        }
        for (let k = 0; k < st.conditionalIdx.length; k++) {
            const idx = st.conditionalIdx[k];
            const line = lines[idx];
            const ok = liveAdmits(line, admitsMeta.buyer, null);
            if (ok !== st.admitted[idx]) {
                st.admitted[idx] = ok;
                changed = true;
            }
        }
    } else {
        for (let i = 0; i < lines.length; i++) {
            const ok = !!accept(lines[i]);
            if (ok !== st.admitted[i]) {
                st.admitted[i] = ok;
                changed = true;
            }
        }
    }
    if (changed) {
        memo.clear();
        st.heldDirty = true;
    }
}

function recomputeSingleTownHeld(table) {
    const st = table.singleTown;
    const countOf = table.options.countOf || lineCount;
    const lines = st.lines;
    const admitted = st.admitted;
    const maxPrice = st.maxPrice;
    const ownerExcluded = st.excludeOwner;
    const depthCount = st.depthLinesCount;
    let heldAtDepth = 0;
    let heldTotal = 0;
    for (let i = 0; i < lines.length; i++) {
        if (admitted && !admitted[i]) continue;
        const line = lines[i];
        const price = Number(line.price);
        if (!(price > 0) || price > maxPrice) continue;
        if (ownerExcluded && Number(line.ownerId ?? line.sourceId) === ownerExcluded) continue;
        const avail = countOf(line);
        if (!(avail > 0)) continue;
        heldTotal += avail;
        if (i < depthCount) heldAtDepth += avail;
    }
    st.heldAtDepth = heldAtDepth;
    st.heldTotal = heldTotal;
    st.heldDirty = false;
}

function advanceSingleTown(table, amount) {
    const st = table.singleTown;
    const board = table.board;
    const options = table.options;
    const countOf = options.countOf || lineCount;
    const admitsMeta = table.admitsMeta;
    const maxPrice = st.maxPrice;
    const ownerExcluded = st.excludeOwner;
    const onlyTown = st.town;
    let cursor = st.scanCursor;
    while (cursor < board.length && st.heldTotal < amount) {
        const line = board[cursor];
        const price = Number(line.price);
        if (price > maxPrice) { st.exhausted = true; break; }
        cursor++;
        if (line.town !== onlyTown) continue;
        const idx = st.lines.length;
        addSingleTownLine(st, line, options, admitsMeta);
        if (st.admitted && !st.admitted[idx]) continue;
        if (!(price > 0)) continue;
        if (ownerExcluded && Number(line.ownerId ?? line.sourceId) === ownerExcluded) continue;
        const avail = countOf(line);
        if (avail > 0) st.heldTotal += avail;
    }
    st.scanCursor = cursor;
    if (cursor >= board.length) st.exhausted = true;
}

// The amount-free part of cheapestTown: each town's trip, NPC price and
// lines, in the query's town order. A buyer that prices one item for several
// amounts within one plan (craft batches 1..64 over one board snapshot) reads
// the board and the trips once and fills each amount from this table.
function townTable(index, selfId, options = {}) {
    const validTowns = validTownList(options.towns);
    if (validTowns && validTowns.length === 0) {
        return { index, selfId, options, rows: [], board: null, depthRead: 0, lines: [], emptyTowns: true };
    }
    const view = boardView(index, selfId, options);
    const rows = townRows(index, selfId, options, view);
    const quoteDepth = Number(options.quoteDepth) || 0;
    const admitsMeta = options.accept?.[ADMITS_META] || null;
    if (quoteDepth > 0 && validTowns?.length === 1 && !options.moneyForTown && !options.acceptFill && !options.claimed) {
        if (!rows.length) {
            return { index, selfId, options, rows, board: null, depthRead: view.read, lines: [], emptyTowns: true };
        }
        const row0 = rows[0];
        const maxPrice = options.maxPrice ?? Infinity;
        const singleLines = row0.lines.slice();
        const exhausted = view.read >= view.board.length
            || (view.read >= quoteDepth && Number(view.board[view.read]?.price) > maxPrice);
        return {
            index, selfId, options, rows,
            board: view.board, depthRead: view.read, lines: singleLines,
            admitsMeta,
            singleTown: {
                town: row0.town, trip: row0.trip, npcPrice: row0.price,
                npcMet: row0.price > 0 && row0.price <= maxPrice,
                maxPrice, excludeOwner: Number(options.excludeOwner) || 0,
                depthLinesCount: singleLines.length, lines: singleLines,
                scanCursor: view.read, exhausted,
                heldAtDepth: 0, heldTotal: 0, heldDirty: true,
                staticOk: null, admitted: null, conditionalIdx: [], claimedIdx: [], claimedCounts: [],
                claimsVersion: -1, hadClaims: false
            }
        };
    }
    return { index, selfId, options, rows,
        board: view.board, depthRead: view.read, lines: view.board?.slice(0, view.read) || [], admitsMeta };
}
function townRows(index, selfId, options, view) {
    const rows = [];
    for (const town of quoteTowns(view, options)) {
        if (!town) continue;
        const trip = options.cost ? Number(options.cost(town)) : 0;
        if (!Number.isFinite(trip)) continue;
        rows.push({ town, trip, price: view.npcPrice.get(town) || 0,
            lines: view.inspected ? view.inspected.get(town) || [] : index ? index.list(selfId, SELL, town) : [] });
    }
    return rows;
}
// The rows of an amount whose asks had to be read past the depth (cheapestTown's
// read), which only a memo miss pays; null: the table's own rows answer it.
function rowsPastDepth(table, amount) {
    if (!table.board) return null;
    const view = boardView(table.index, table.selfId, table.options, amount);
    if (view.read <= table.depthRead) return null;
    if (view.read > table.lines.length) {
        const previousLen = table.lines.length;
        table.lines = view.board.slice(0, view.read);
        if (table.admitted) {
            for (let i = previousLen; i < table.lines.length; i++) table.admitted.push(!!table.options.accept(table.lines[i]));
        }
    }
    return townRows(table.index, table.selfId, table.options, view);
}

// cheapestTown for `amount` from a townTable.
// ARCH-NOTE: PERF the town loop is memoized per table and amount: a craft search prices one input at the same
// amounts again and again (offline, 100 crafters: 71% of cheapestIn calls repeat a (table, amount)), and the
// loop is a pure function of the rows, the options and the amount. The one input that is read live is
// options.accept (a party trade admission): a call compares accept over the lines the memo read so far with the
// outcomes it was filled under and drops the memo when one differs (the one caller, ColdOccupationSources, passes
// quoteDepth > 0: the lines are the first of the board list). moneyForTown (read per town) is never memoized. Consumers copy `best` and only read its
// lines, so the hits share one result object.
function cheapestIn(table, amount) {
    const options = table.options;
    amount = Math.max(1, Math.floor(Number(amount) || 1));
    if (table.emptyTowns) {
        if (!options.moneyForTown && !options.acceptFill && !options.claimed) {
            (table.byAmount ||= new Map()).set(amount, null);
        }
        return null;
    }
    if (table.singleTown) {
        const memo = table.byAmount ||= new Map();
        syncSingleTownAdmission(table, memo);
        let best = memo.get(amount);
        if (best !== undefined) return best;
        const st = table.singleTown;
        if (!st.npcMet && st.heldDirty) recomputeSingleTownHeld(table);
        let usedDeep = false;
        if (!st.npcMet && amount > st.heldAtDepth) {
            if (!st.exhausted && st.heldTotal < amount) advanceSingleTown(table, amount);
            usedDeep = st.scanCursor > table.depthRead;
        }
        const lines = usedDeep ? st.lines : table.rows[0].lines;
        best = betterOffer(null, options, amount, st.town, st.trip, st.npcPrice, lines, st.admitted);
        if (best?.whole && usedDeep) pastDepth++;
        memo.set(amount, best);
        return best;
    }
    let memo = null;
    if (!options.moneyForTown && !options.acceptFill && !options.claimed) {
        memo = table.byAmount ||= new Map();
        if (options.accept) {
            const lines = table.lines;
            let admitted = table.admitted;
            if (!admitted) {
                admitted = table.admitted = new Array(lines.length);
                for (let i = 0; i < lines.length; i++) admitted[i] = !!options.accept(lines[i]);
            } else {
                let changed = false;
                for (let i = 0; i < lines.length; i++) {
                    const ok = !!options.accept(lines[i]);
                    if (ok !== admitted[i]) { admitted[i] = ok; changed = true; }
                }
                if (changed) memo.clear();
            }
        }
    }
    let best = memo?.get(amount);
    if (best === undefined) {
        best = null;
        const deep = rowsPastDepth(table, amount);
        for (const { town, trip, price, lines } of deep || table.rows) best = betterOffer(best, options, amount, town, trip, price, lines);
        if (best?.whole && deep) pastDepth++;
        memo?.set(amount, best);
    }
    return best;
}

// The other sources a buyer sees in `towns` (null: every town): the
// configured merchants there (or without a town), the NPC shops only in a
// named town.
function othersIn(towns, fixed = [], npc = []) {
    return [
        ...fixed.filter((offer) => !towns || !offer.town || towns.includes(offer.town)),
        ...(towns ? npc.filter((offer) => towns.includes(offer.town)) : [])
    ].filter((offer) => offer.available !== false);
}

module.exports = { admits, admitsFor, sourceAllowed, takeableUnits, bestSellOffer, cheapestTown, townTable, cheapestIn, fill, unclaimedCount, topPrice, othersIn, pastDepthCount: () => pastDepth };
