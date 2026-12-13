const { speech: botText } = require('../AI/BotSpeechLanguage');
const FailureLog = require('../../../FailureLog');
const Database = invoke('Database');
const Policy = invoke('GameServer/Bot/Economy/BuffServicePolicy');
const Planner = invoke('GameServer/Bot/AI/BotSupportPlanner');
const PartyBuffLoadout = invoke('GameServer/Bot/AI/PartyBuffLoadout');
const Social = invoke('GameServer/Bot/AI/BotSocialMemory');
const Effects = invoke('GameServer/Skills/C4SkillEffects');
const { hasRequiredSkillItems } = require('../../Skills/SkillItemRequirements');
const Town = invoke('GameServer/Bot/AI/TownPathfinder');
const ServerResponse = invoke('GameServer/Network/Response');

const QUOTE_MS = 2 * 60 * 1000;
const MAX_DISTANCE = 900;
const quotes = new Map();
const busy = new Set();

function id(session) { return Number(session?.actor?.fetchId?.() || 0); }
function tell(provider, player, message) {
    return invoke('GameServer/Bot/BotManager').botTell(provider, player, message);
}
function distance(a, b) {
    return Math.hypot(Number(a.fetchLocX()) - Number(b.fetchLocX()), Number(a.fetchLocY()) - Number(b.fetchLocY()));
}
function skillInRange(provider, recipient, skill) {
    return distance(provider, recipient) <= skillReach(skill);
}
function skillReach(skill) {
    const reach = Number(skill.fetchDistance?.());
    return Math.min(MAX_DISTANCE, Number.isFinite(reach) && reach > 0 ? reach : MAX_DISTANCE);
}
function townFor(actor) {
    return Town.getTown({ locX: actor.fetchLocX(), locY: actor.fetchLocY(), locZ: actor.fetchLocZ() });
}
function clearQuote(playerSession) { quotes.delete(id(playerSession)); }

function buildQuote(playerSession, providerSession, { trade = null, previewVisit = false } = {}) {
    const player = playerSession?.actor, provider = providerSession?.actor;
    if (!player || !provider || !id(playerSession) || !id(providerSession)) return { ok: false, reason: botText("Select a nearby buffer.") };
    if (player.isDead?.() || provider.isDead?.() || player.state?.fetchCombats?.() || provider.state?.fetchCombats?.()) {
        return { ok: false, reason: botText("Buff service is unavailable during combat.") };
    }
    if (!previewVisit && distance(player, provider) > MAX_DISTANCE) return { ok: false, reason: botText("Come closer to the buffer.") };
    if (busy.has(id(playerSession)) || busy.has(id(providerSession))) return { ok: false, reason: botText("The buffer is busy.") };
    const ownTrade = trade && playerSession.activeTrade === trade && providerSession.activeTrade === trade;
    if ((providerSession.activeTrade && !ownTrade) || providerSession.merchantStoreMutation || providerSession.hotBackgroundPartyId
        || ['pk_hunting', 'merchant', 'shopping'].includes(providerSession.plan)
        || provider.state?.fetchCasts?.() || (provider.state?.fetchMoves?.() && !ownTrade)) return { ok: false, reason: botText("The buffer is busy.") };
    const usefulSkills = Policy.hotSkills(provider, player);
    if (!usefulSkills.length) return { ok: false, reason: botText("This buffer has no useful missing buffs for you.") };
    const skills = previewVisit ? usefulSkills : usefulSkills.filter(skill => skillInRange(provider, player, skill));
    if (!skills.length) {
        const reach = Math.max(...usefulSkills.map(skillReach));
        return { ok: false, reason: botText("Come within {0} of the buffer to receive these buffs.", reach) };
    }
    const mp = skills.reduce((sum, skill) => sum + Math.max(0, Number(skill.fetchConsumedMp() || 0)), 0);
    if (Number(provider.fetchMp()) < mp) return { ok: false, reason: botText("The buffer needs to recover MP first.") };
    const relation = Social.peekSnapshot(playerSession, providerSession);
    const price = Policy.priceFor({ provider, recipient: player, skills, town: !!townFor(provider), trust: Number(relation?.trust || 0) });
    return { ok: true, playerId: id(playerSession), providerId: id(providerSession),
        skills: skills.map(skill => Number(skill.fetchSelfId())), price, expiresAt: Date.now() + QUOTE_MS };
}

function quote(playerSession, providerSession) {
    const offer = buildQuote(playerSession, providerSession);
    if (!offer.ok) {
        if (!playerSession?.actor) return offer;
        if (providerSession?.actor) tell(providerSession, playerSession, offer.reason);
        else playerSession?.dataSendToMe?.(ServerResponse.speak(playerSession.actor, { kind: 0, text: offer.reason }));
        return offer;
    }
    const names = offer.skills.map(skillId => providerSession.actor.skillset.fetchSkill(skillId)?.fetchName?.() || `skill ${skillId}`);
    quotes.set(offer.playerId, offer);
    if (offer.price === 0) {
        buy(playerSession).catch(error => utils.infoWarn('BuffService', 'free buff failed: %s', error.message));
        return offer;
    }
    const opened = invoke('GameServer/Bot/BotTradeService').startBuffTrade(playerSession, providerSession, offer);
    if (!opened.ok) {
        tell(providerSession, playerSession, botText("Could not open buff trade: {0}.", opened.reason));
        return { ok: false, reason: opened.reason };
    }
    tell(providerSession, playerSession, botText("{0}: {1} Adena. Put exactly this amount in the trade and confirm within 2 minutes.", names.join(', '), offer.price));
    return offer;
}

function reserveNativeTrade(trade) {
    const offer = trade?.buffService;
    const playerSession = trade?.playerSession, providerSession = trade?.botSession;
    if (!offer || !playerSession?.actor || !providerSession?.actor || trade.buffServiceCommitting
        || busy.has(offer.playerId) || busy.has(offer.providerId)) return { ok: false, reason: botText("The buffer is busy.") };
    if (offer.expiresAt < Date.now()) return { ok: false, reason: botText("The buff offer expired. Type .buff again.") };
    if (trade.botItems.size !== 0 || trade.playerItems.size !== 1) {
        return { ok: false, reason: botText("Put exactly {0} Adena in the trade, with no other items.", offer.price) };
    }
    const [line] = trade.playerItems.values();
    if (Number(line.selfId) !== 57 || Number(line.count) !== offer.price) {
        return { ok: false, reason: botText("Put exactly {0} Adena in the trade.", offer.price) };
    }
    const current = buildQuote(playerSession, providerSession, { trade });
    if (!current.ok || current.price !== offer.price || current.skills.join(',') !== offer.skills.join(',')) {
        return { ok: false, reason: current.reason || botText("The buff offer changed. Type .buff again.") };
    }
    trade.buffServiceCommitting = true;
    busy.add(offer.playerId); busy.add(offer.providerId);
    return { ok: true };
}

function releaseNativeTrade(trade) {
    if (!trade?.buffServiceCommitting) return;
    trade.buffServiceCommitting = false;
    busy.delete(trade.buffService.playerId);
    busy.delete(trade.buffService.providerId);
}

async function waitForCast(milliseconds, signal) {
    try { await require('node:timers/promises').setTimeout(milliseconds, undefined, { signal }); }
    catch (error) { if (!signal?.aborted) throw error; }
}

function consumeSkillItems(session, provider, skill) {
    const itemId = Number(skill.fetchItemConsumeId?.()) || 0;
    const count = Number(skill.fetchItemConsumeCount?.()) || 0;
    if (!itemId || count <= 0) return true;
    const item = provider?.backpack?.fetchItemFromSelfId?.(itemId);
    if (!item || (Number(item.fetchAmount?.()) || 0) < count) return false;
    if (typeof provider.backpack.deleteItem === 'function') {
        return provider.backpack.deleteItem(session, item.fetchId(), count, () => {}) !== false;
    }
    if (typeof item.setAmount === 'function') {
        item.setAmount(Number(item.fetchAmount()) - count);
        return true;
    }
    return false;
}

function castInterrupted(playerSession, providerSession, player, provider, skill) {
    return playerSession.actor !== player || providerSession.actor !== provider
        || player.isDead?.() || provider.isDead?.()
        || player.state?.fetchCombats?.() || provider.state?.fetchCombats?.()
        || !skillInRange(provider, player, skill)
        || !PartyBuffLoadout.canTarget(player, skill.fetchSemantic?.()?.effect)
        || !hasRequiredSkillItems(provider, skill)
        || Number(provider.fetchMp()) < Number(skill.fetchConsumedMp());
}

async function castPaidBuff(playerSession, providerSession, skill, wait = waitForCast, signal) {
    if (signal?.aborted) return { effect: null, interrupted: true };
    const player = playerSession.actor, provider = providerSession.actor;
    const calculated = provider.attack?.calculatedSkillHitTime?.(provider, skill, skill.fetchSpell?.());
    if (Number.isFinite(calculated)) skill.setCalculatedHitTime?.(calculated);
    const reported = Number(skill.fetchCalculatedHitTime?.() ?? skill.fetchHitTime?.());
    const castMs = Number.isFinite(reported) && reported > 0 ? Math.max(250, Math.floor(reported)) : 1000;
    providerSession.dataSendToMeAndOthers?.(ServerResponse.skillStarted(provider, player.fetchId(), skill), provider);
    if (invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true) console.info('BuffService :: cast started player=%s provider=%s skill=%d castMs=%d',
        player.fetchName?.() || player.fetchId(), provider.fetchName?.() || provider.fetchId(), skill.fetchSelfId(), castMs);
    await wait(castMs, signal);
    if (signal?.aborted || castInterrupted(playerSession, providerSession, player, provider, skill)) {
        if (invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true) console.info('BuffService :: cast interrupted player=%s provider=%s skill=%d',
            player.fetchName?.() || player.fetchId(), provider.fetchName?.() || provider.fetchId(), skill.fetchSelfId());
        return { effect: null, interrupted: true };
    }
    providerSession.dataSendToMeAndOthers?.(ServerResponse.magicSkillLaunched(provider, skill, [player]), provider);
    const outcome = Effects.execute(providerSession, provider, player, skill, { magicSkill: skill.fetchSpell?.() });
    if (invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true) console.info('BuffService :: cast landed player=%s provider=%s skill=%d effect=%s',
        player.fetchName?.() || player.fetchId(), provider.fetchName?.() || provider.fetchId(), skill.fetchSelfId(), !!outcome?.effect);
    if (outcome?.effect) {
        consumeSkillItems(providerSession, provider, skill);
        provider.setMp(Number(provider.fetchMp()) - Number(skill.fetchConsumedMp()));
        provider.statusUpdateVitals(provider);
    }
    return outcome;
}

async function completeNativeTrade(trade, { wait = waitForCast } = {}) {
    const offer = trade.buffService;
    const playerSession = trade.playerSession, providerSession = trade.botSession;
    const player = trade.playerActor || playerSession.actor;
    const provider = trade.botActor || providerSession.actor;
    let applied = 0, charged = 0;
    const appliedSkills = [], skippedSkills = [];
    providerSession.buffServiceCasting = true;
    try {
        if (!player || !provider) throw new Error('buff trade participant unavailable');
        for (let index = 0; index < offer.skills.length; index++) {
            const skill = provider.skillset.fetchSkill(offer.skills[index]);
            if (providerSession.actor !== provider || playerSession.actor !== player
                || id(playerSession) !== Number(offer.playerId) || id(providerSession) !== Number(offer.providerId)
                || provider.isDead?.() || player.isDead?.()
                || provider.state?.fetchCombats?.() || player.state?.fetchCombats?.()
                || skill && !skillInRange(provider, player, skill)) {
                skippedSkills.push(`${offer.skills[index]}:interrupted`);
                break;
            }
            if (!skill || !Policy.eligibleSkill(skill) || provider.canUseSkill?.(skill) === false
                || !hasRequiredSkillItems(provider, skill)
                || !Policy.needsPaidBuff(player, skill)
                || !Planner.canPlanSupportAction(player, provider, skill, [{ actor: player, leader: true }])
                || Number(provider.fetchMp()) < Number(skill.fetchConsumedMp())) {
                skippedSkills.push(`${offer.skills[index]}:unavailable`);
                continue;
            }
            try {
                const outcome = await castPaidBuff(playerSession, providerSession, skill, wait);
                if (!outcome?.effect) {
                    skippedSkills.push(`${offer.skills[index]}:${outcome?.interrupted ? 'interrupted' : 'no_effect'}`);
                    if (outcome?.interrupted) break;
                    continue;
                }
                applied += 1;
                appliedSkills.push(offer.skills[index]);
                charged += Math.floor(offer.price / offer.skills.length)
                    + (index < offer.price % offer.skills.length ? 1 : 0);
            } catch (error) {
                utils.infoWarn('BuffService', 'buff trade cast failed: %s', error.message);
                skippedSkills.push(`${offer.skills[index]}:error`);
            }
        }
    } catch (error) {
        utils.infoWarn('BuffService', 'buff trade fulfillment failed: %s', error.message);
    } finally {
        providerSession.buffServiceCasting = false;
        const unused = offer.price - charged;
        let refunded = true;
        if (unused > 0) {
            try {
                refunded = await refund(playerSession, providerSession, unused, {
                    playerId: offer.playerId,
                    providerId: offer.providerId
                });
            } catch (error) {
                refunded = false;
                utils.infoWarn('BuffService', 'buff trade refund failed: %s', error.message);
            }
        }
        if (id(playerSession) === Number(offer.playerId)) {
            tell(providerSession, playerSession, refunded
                ? applied ? botText("Done: {0} buff{1} for {2} Adena.{3}", applied, applied === 1 ? '' : 's', charged, unused ? botText(" Refunded {0} Adena for buffs not cast.", unused) : '')
                    : botText("No buffs landed; {0} Adena refunded.", unused)
                : botText("Only {0} buffs landed, and {1} Adena could not be refunded. Contact an admin.", applied, unused));
        }
        if (invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true) console.info('BuffService :: native trade player=%s provider=%s offered=%d applied=%j skipped=%j charged=%d refunded=%d refundOk=%s',
            player?.fetchName?.() || offer.playerId, provider?.fetchName?.() || offer.providerId,
            offer.skills.length, appliedSkills, skippedSkills, charged, unused, refunded);
    }
    return { ok: applied > 0, applied, charged };
}

function syncAdena(actor, itemId, balance) {
    if (!actor?.backpack) return;
    const item = actor.backpack.fetchItemFromSelfId(57);
    if (item) {
        if (balance > 0) item.setAmount(balance);
        else {
            actor.backpack.items = actor.backpack.fetchItems().filter(entry => entry !== item);
            require('../../Model/Item').bindInventory(actor.backpack, actor.backpack.items);
            actor.backpack.inventoryRevision = Number(actor.backpack.inventoryRevision || 0) + 1;
            actor.backpack.onInventoryChange?.(57);
        }
    } else if (balance > 0 && itemId) {
        actor.backpack.insertItem(itemId, 57, { name: 'Adena', amount: balance });
    }
}
function syncPayment(payerSession, providerSession, result, { payerId = null, providerId = null } = {}) {
    const resolvedPayerId = Number(payerId || id(payerSession));
    const resolvedProviderId = Number(providerId || id(providerSession));
    const payerMatches = payerSession?.actor && id(payerSession) === resolvedPayerId;
    const providerMatches = providerSession?.actor && id(providerSession) === resolvedProviderId;
    if (payerMatches) syncAdena(payerSession.actor, result.payerAdenaId, result.payerBalance);
    if (providerMatches) syncAdena(providerSession.actor, result.providerAdenaId, result.providerBalance);
    for (const [session, matches] of [[payerSession, payerMatches], [providerSession, providerMatches]]) {
        if (matches && session.actor?.backpack?.fetchItems && session.dataSendToMe) {
            session.dataSendToMe(ServerResponse.itemsList(session.actor.backpack.fetchItems()));
        }
    }
}

function pay(payer, recipient, amount, { payerId = null, recipientId = null } = {}) {
    if (!amount) return Promise.resolve({ ok: true });
    const resolvedPayerId = Number(payerId || id(payer));
    const resolvedRecipientId = Number(recipientId || id(recipient));
    const transfer = async () => {
        const result = await Database.transferBuffServiceAdena({
            payerId: resolvedPayerId, providerId: resolvedRecipientId, amount
        });
        if (result.ok) syncPayment(payer, recipient, result, { payerId: resolvedPayerId, providerId: resolvedRecipientId });
        return result;
    };
    const pilot = payer?.playerAutopilot && id(payer) === resolvedPayerId ? payer
        : recipient?.playerAutopilot && id(recipient) === resolvedRecipientId ? recipient : null;
    return pilot ? require('../../Inventory/InventoryMutationQueue').run(pilot.actor.backpack, transfer) : transfer();
}
async function refund(playerSession, providerSession, amount, { playerId = null, providerId = null } = {}) {
    return (await pay(providerSession, playerSession, amount, { payerId: providerId, recipientId: playerId })).ok;
}
async function refundNativeTrade(trade) {
    const offer = trade?.buffService;
    if (!offer || !Number.isSafeInteger(Number(offer.price)) || Number(offer.price) <= 0) return false;
    return refund(trade.playerSession, trade.botSession, offer.price, {
        playerId: offer.playerId,
        providerId: offer.providerId
    });
}

async function buy(playerSession, { wait = waitForCast, signal } = {}) {
    const playerId = id(playerSession);
    const offer = quotes.get(playerId);
    clearQuote(playerSession);
    if (!offer || offer.expiresAt < Date.now()) return { ok: false, reason: botText("Your buff quote expired. Type .buff again.") };
    const providerSession = invoke('GameServer/Bot/BotManager').findSessionById(offer.providerId);
    const provider = providerSession?.actor;
    if (!provider) return { ok: false, reason: botText("The buffer is no longer here.") };
    if (busy.has(playerId) || busy.has(offer.providerId)) return { ok: false, reason: botText("The buffer is busy.") };
    const current = buildQuote(playerSession, providerSession);
    if (!current.ok || current.price !== offer.price || current.skills.join(',') !== offer.skills.join(',')) {
        return { ok: false, reason: botText("The buff offer changed. Type .buff for a new quote.") };
    }
    if (Number(playerSession.actor.backpack?.fetchItemFromSelfId(57)?.fetchAmount?.() || 0) < offer.price) {
        return { ok: false, reason: botText("You need {0} Adena for this buff package.", offer.price) };
    }
    busy.add(playerId); busy.add(offer.providerId);
    providerSession.buffServiceCasting = true;
    let paid = 0, applied = 0;
    let failureText = null;
    try {
        for (let index = 0; index < offer.skills.length; index++) {
            const skill = provider.skillset.fetchSkill(offer.skills[index]);
            if (signal?.aborted || providerSession.actor !== provider || !playerSession.actor
                || provider.state?.fetchCombats?.() || playerSession.actor.state?.fetchCombats?.()) {
                failureText = botText("The cast was interrupted.");
                break;
            }
            if (!skill || !Policy.eligibleSkill(skill) || provider.canUseSkill?.(skill) === false
                || !hasRequiredSkillItems(provider, skill)
                || !Policy.needsPaidBuff(playerSession.actor, skill)
                || !Planner.canPlanSupportAction(playerSession.actor, provider, skill, [{ actor: playerSession.actor, leader: true }])
                || !skillInRange(provider, playerSession.actor, skill) || provider.isDead?.()
                || playerSession.actor.isDead?.() || Number(provider.fetchMp()) < Number(skill.fetchConsumedMp())) break;
            const portion = Math.floor(offer.price / offer.skills.length) + (index < offer.price % offer.skills.length ? 1 : 0);
            const payment = await pay(playerSession, providerSession, portion);
            if (!payment.ok) {
                failureText = payment.reason === 'not_enough_adena'
                    ? botText("You no longer have enough Adena for the quoted buffs.") : botText("Payment could not be completed.");
                break;
            }
            paid += portion;
            try {
                const outcome = await castPaidBuff(playerSession, providerSession, skill, wait, signal);
                if (!outcome?.effect) {
                    if (await refund(playerSession, providerSession, portion)) paid -= portion;
                    if (outcome?.interrupted) failureText = botText("The cast was interrupted.");
                    break;
                }
                applied += 1;
            } catch (error) {
                if (await refund(playerSession, providerSession, portion)) paid -= portion;
                throw error;
            }
        }
        tell(providerSession, playerSession, applied
            ? botText("Done: {0} buff{1} for {2} Adena.{3}", applied, applied === 1 ? '' : 's', paid, failureText ? ` ${failureText}` : '')
            : paid > 0 ? botText("The buff failed, and {0} Adena could not be refunded. Contact an admin.", paid)
                : failureText || botText("No buffs landed; no fee was charged."));
        return { ok: applied > 0, applied, paid };
    } finally {
        providerSession.buffServiceCasting = false;
        busy.delete(playerId); busy.delete(offer.providerId);
    }
}

function command(playerSession, text) {
    if (!/^\.buff$/i.test(text)) return false;
    const provider = invoke('GameServer/Bot/BotManager').findSessionById(playerSession.actor?.fetchDestId?.());
    quote(playerSession, provider);
    return true;
}

// A body's rebuff answered a buffer (Bot/AI/Rebuff): at a free moment it takes the
// answer (once: held done) and buys from the cheapest buffer near it that serves it
// within its price read (BuffServicePolicy.affordable); none near holds it done, counted
// rebuff:buffer:none. Main's sessions are the buffers a body sees (a far bot's are read
// by its decision, ColdBuffOffer.providerFor).
function canShopForBuffs(session) {
    const buyer = session?.actor;
    const buyerId = id(session);
    return buyer && buyerId && !busy.has(buyerId)
        && !session.partyCompanion && !session.hotBackgroundPartyId && !session.activeTrade
        && !['merchant', 'shopping', 'pk_hunting'].includes(session.plan)
        && !buyer.isDead?.() && !buyer.state?.fetchCombats?.() && !buyer.state?.fetchCasts?.()
        && !buyer.state?.fetchMoves?.();
}

function providersAround(session, radius) {
    const manager = invoke('GameServer/Bot/BotManager'), buyer = session.actor;
    const candidates = session.playerAutopilot
        ? require('../../World/ActorSpatialQueries').near(invoke('GameServer/World/World'), buyer, radius,
            candidate => candidate.botSession && !candidate.playerAutopilot)
        : manager.sessions || [];
    return candidates.filter(candidate => candidate !== session && candidate?.actor && !candidate.partyCompanion
        && distance(buyer, candidate.actor) <= radius && Policy.serviceClass(candidate.actor)
        && (!session.playerAutopilot || manager.findSessionById(id(candidate)) === candidate));
}

function buyNearby(session, options) {
    if (!canShopForBuffs(session)) return null;
    const buyer = session.actor;
    const wallet = Number(buyer.backpack?.fetchItemFromSelfId(57)?.fetchAmount?.() || 0);
    const offer = providersAround(session, MAX_DISTANCE)
        .map(candidate => buildQuote(session, candidate))
        .filter(candidate => candidate.ok && Policy.affordable(candidate.price, wallet, buyer))
        .sort((a, b) => a.price - b.price)[0];
    if (!offer) return null;
    quotes.set(id(session), offer);
    return buy(session, options);
}

function nearbyProvider(session) {
    if (!canShopForBuffs(session)) return null;
    const buyer = session.actor;
    const wallet = Number(buyer.backpack.fetchItemFromSelfId(57)?.fetchAmount() || 0);
    const nearby = providersAround(session, 3500).filter(candidate => Math.abs(buyer.fetchLocZ() - candidate.actor.fetchLocZ()) < 300);
    for (const candidate of nearby.sort((a, b) => distance(buyer, a.actor) - distance(buyer, b.actor))) {
        const preview = buildQuote(session, candidate, { previewVisit: true });
        if (preview.ok && Policy.affordable(preview.price, wallet, buyer)) return candidate;
    }
    return null;
}

function buyOnAnswer(session) {
    if (session?.buffServicePending) return true;
    if (!canShopForBuffs(session) || !invoke('GameServer/Bot/AI/HotTownRebuff').takeAnswer(session, 'buffer')) return false;
    const purchase = buyNearby(session);
    if (!purchase) { invoke('GameServer/Bot/Situations').note('rebuff:buffer:none'); return false; }
    session.buffServicePending = true;
    purchase.catch(error => FailureLog.note('buff.bot_purchase', error))
        .finally(() => { session.buffServicePending = false; });
    return true;
}

module.exports = { buildQuote, quote, buy, command, clearQuote, townFor, buyOnAnswer, buyNearby, nearbyProvider,
    reserveNativeTrade, releaseNativeTrade, completeNativeTrade, refundNativeTrade };
