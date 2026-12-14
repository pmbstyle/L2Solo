const addon = require('../../../NativeAddon').createRequiredLoader([
    'botBrainCtxTextRequestsInventory', 'botBrainCtxTextRequestsSkills', 'botBrainCtxSlotName',
    'botBrainCtxPct', 'botBrainCtxRoundDistance', 'botBrainCtxFilterNotableItems', 'botBrainCtxFilterSkills'
])();
const BotBuffs = invoke('GameServer/Bot/AI/BotBuffs');
const BotRoles = invoke('GameServer/Bot/AI/BotRoles');
const ShotStock = invoke('GameServer/Inventory/ShotStock');
const BotSkillCapabilities = invoke('GameServer/Bot/AI/BotSkillCapabilities');
const MarketOpportunity = invoke('GameServer/Bot/Economy/MarketOpportunity');
const BotNegotiationService = invoke('GameServer/Bot/Economy/BotNegotiationService');

const pct = (value) => addon.botBrainCtxPct(Number(value));
const roundDist = (d) => (d ? addon.botBrainCtxRoundDistance(Number(d)) ?? null : null);

function safeNumber(read, fallback = 0) {
    try {
        const value = read();
        return Number.isFinite(Number(value)) ? Number(value) : fallback;
    } catch {
        return fallback;
    }
}

const textRequestsInventory = (text = '') => addon.botBrainCtxTextRequestsInventory(text == null ? '' : String(text));

function compactTarget(target) {
    if (!target) return null;
    return { type: target.type, name: target.name || null, level: target.level || null, dead: target.dead, distance: roundDist(target.distance) };
}

function compactParty(party) {
    if (!party) return null;
    return {
        leader: party.leader?.name || null, stance: party.stance, role: party.role,
        members: (party.members || []).map((m) => ({
            name: m.name, role: m.role, leader: !!m.leader, self: !!m.self,
            hpPct: pct(m.hpPct), mpPct: pct(m.mpPct), distance: roundDist(m.distance), dead: !!m.dead, stance: m.stance || null
        })),
        threat: party.threat ? {
            type: party.threat.type, source: party.threat.source || null, targetId: party.threat.targetId || null,
            actor: compactTarget({ type: party.threat.type, name: party.threat.actor?.name || null, level: party.threat.actor?.level || null, dead: party.threat.actor?.dead, distance: party.threat.actor?.distance })
        } : null
    };
}

const compactSpot = (spot) => (!spot ? null : { id: spot.id, name: spot.name, minLevel: spot.minLevel, maxLevel: spot.maxLevel, density: spot.density });

function buffSnapshot(actor, status) {
    const snapshot = status?.buffs || BotBuffs.snapshot(actor);
    const active = Object.entries(BotBuffs.ALL_BUFFS)
        .map(([type, buff]) => ({ type, key: buff.key, name: buff.name, remainingSec: Number(snapshot[buff.key] || 0) }))
        .filter((buff) => buff.remainingSec > 0);
    return {
        eligible: !!snapshot.eligible, needsRefresh: !!snapshot.needsRefresh, needsSupportRefresh: !!snapshot.needsSupportRefresh, active,
        missingNewbie: actor ? BotBuffs.missingNewbieBuffs(actor, BotBuffs.REFRESH_THRESHOLD_MS) : []
    };
}

function itemSummary(item, detailed = false) {
    if (!item) return null;
    const rawSlot = item.fetchSlot ? item.fetchSlot() : 0;
    const summary = {
        objectId: item.fetchId(), selfId: item.fetchSelfId(), name: item.fetchName(), kind: item.fetchKind(), amount: item.fetchAmount(),
        equipped: !!(item.fetchEquipped && item.fetchEquipped()),
        slotId: item.fetchSlot ? Number(rawSlot) || null : null,
        slot: item.fetchSlot ? (addon.botBrainCtxSlotName(Number(rawSlot)) ?? rawSlot) : 0,
        stackable: !!(item.fetchStackable && item.fetchStackable()),
        consumable: !!(item.fetchConsumable && item.fetchConsumable())
    };
    if (item.fetchRank) summary.rank = item.fetchRank();
    if (item.fetchEnchantLevel) summary.enchant = item.fetchEnchantLevel();
    if (item.fetchPrice) summary.price = item.fetchPrice();
    if (detailed || summary.equipped) {
        if (item.isWeapon && item.isWeapon()) {
            summary.stats = {
                pAtk: item.fetchPAtk(), pAtkRnd: item.fetchPAtkRnd(), mAtk: item.fetchMAtk(), atkSpd: item.fetchAtkSpd(),
                critical: item.fetchCritical(), accuracy: item.fetchAccur(), soulshotCost: item.fetchSoulshot(), spiritshotCost: item.fetchSpiritshot()
            };
        } else if (item.isArmor && item.isArmor()) {
            summary.stats = {
                pDef: item.fetchPDef(), mDef: item.fetchMDef(), evasion: item.fetchEvasion(),
                shieldRate: item.fetchShieldRate?.(), bonusMp: item.fetchBonusMp()
            };
        }
    }
    return summary;
}

function equipmentSnapshot(actor) {
    const backpack = actor?.backpack;
    if (!backpack) return null;
    return {
        weapon: itemSummary(backpack.fetchEquippedWeapon?.(), true),
        equipped: backpack.fetchItems().filter((i) => i.fetchEquipped && i.fetchEquipped()).map((i) => itemSummary(i, true)),
        totals: {
            pAtk: safeNumber(() => backpack.fetchTotalWeaponPAtk?.(), safeNumber(() => actor.fetchPAtk?.())),
            mAtk: safeNumber(() => backpack.fetchTotalWeaponMAtk?.(), safeNumber(() => actor.fetchMAtk?.())),
            pDef: safeNumber(() => backpack.fetchTotalArmorPDef?.(actor.isSpellcaster?.()), safeNumber(() => actor.fetchPDef?.())),
            mDef: safeNumber(() => backpack.fetchTotalArmorMDef?.(), safeNumber(() => actor.fetchMDef?.())),
            load: safeNumber(() => backpack.fetchTotalLoad?.())
        }
    };
}

function inventorySnapshot(actor, text = '') {
    const backpack = actor?.backpack;
    if (!backpack) return null;
    const items = backpack.fetchItems();
    const wantsItems = textRequestsInventory(text);
    const shotPlan = ShotStock.planForActor(actor);
    const shotItem = backpack.fetchItemFromSelfId(shotPlan.selfId);
    const filtered = addon.botBrainCtxFilterNotableItems(
        items.map((item) => ({ selfId: Number(item.fetchSelfId()), equipped: Boolean(item.fetchEquipped && item.fetchEquipped()), consumable: Boolean(item.fetchConsumable && item.fetchConsumable()) })),
        Number(shotPlan.selfId), wantsItems
    );
    return {
        adena: safeNumber(() => backpack.fetchTotalAdena()), totalItems: items.length, totalLoad: safeNumber(() => backpack.fetchTotalLoad()),
        shots: {
            kind: shotPlan.kind, rank: shotPlan.rank, selfId: shotPlan.selfId, name: shotPlan.name,
            amount: Number(shotItem?.fetchAmount?.() || 0), loaded: shotPlan.kind === 'spiritshot' ? !!actor.spiritshotLoaded : !!actor.soulshotLoaded
        },
        supplyCatalog: wantsItems
            ? MarketOpportunity.supplyCatalog(48, { locX: actor.fetchLocX?.(), locY: actor.fetchLocY?.() }).map((e) => [e.selfId, e.name, e.price, e.town])
            : null,
        notable: filtered.indices.map((idx) => itemSummary(items[idx], wantsItems)),
        truncated: filtered.truncated
    };
}

function skillSummary(skill) {
    if (!skill) return null;
    return {
        selfId: skill.fetchSelfId(), name: skill.model?.name || '', level: skill.fetchLevel(), passive: !!skill.fetchPassive(),
        mpCost: skill.fetchConsumedMp() || 0, hpCost: skill.fetchConsumedHp() || 0, range: skill.fetchDistance() || 0,
        hitTime: skill.fetchHitTime() || 0, reuseMs: skill.fetchReuseTime() || 0, power: skill.fetchPower() || 0
    };
}

function skillsSnapshot(actor, text = '') {
    const skills = actor?.skillset?.fetchSkills ? actor.skillset.fetchSkills() : [];
    const wantsSkills = addon.botBrainCtxTextRequestsSkills(text == null ? '' : String(text));
    const filtered = addon.botBrainCtxFilterSkills(skills.map((s) => Boolean(s.fetchPassive())), wantsSkills);
    const supportBuffs = BotSkillCapabilities.supportBuffs(actor);
    return {
        active: filtered.activeIndices.map((idx) => skillSummary(skills[idx])),
        passiveCount: filtered.passiveCount,
        support: {
            canHeal: BotRoles.isHealer(actor), canBuff: supportBuffs.length > 0,
            availableBuffs: supportBuffs.map((buff) => ({ type: buff.type, name: buff.name, skillId: buff.skill.fetchSelfId() }))
        },
        truncated: filtered.truncated
    };
}

function compactStatus(session, status, text = '', options = {}) {
    if (!status || !status.available) return status;
    const actor = session?.actor;
    return {
        name: status.name, level: status.level, classId: status.classId, mode: status.mode, intent: status.intent, role: status.role,
        vitals: { hpPct: pct(status.vitals.hpPct), mpPct: pct(status.vitals.mpPct) },
        target: compactTarget(status.target), party: compactParty(status.party), nearby: status.nearby, blockers: status.blockers,
        spot: compactSpot(status.spot), buffs: buffSnapshot(actor, status),
        equipment: options.includeEquipment === false ? null : equipmentSnapshot(actor),
        inventory: options.includeInventory !== false ? inventorySnapshot(actor, text) : null,
        skills: options.includeSkills !== false ? skillsSnapshot(actor, text) : null,
        roleDecision: status.roleDecision || null, trade: status.trade || null, ambient: status.ambient || null,
        inference: status.inference || null, policy: status.policy || null, persona: status.persona || null, social: status.social || null
    };
}

function compactMerchantStatus(session, status, playerSession = null) {
    if (!status || !status.available) return status;
    const market = BotNegotiationService.storeContext(session, playerSession);
    if (market) delete market.title;
    return {
        name: status.name, level: status.level, classId: status.classId, mode: status.mode, intent: status.intent, role: status.role,
        nearby: status.nearby || null, blockers: status.blockers || null, market, persona: status.persona || null, social: status.social || null
    };
}

module.exports = { compactStatus, compactMerchantStatus, textRequestsInventory };
