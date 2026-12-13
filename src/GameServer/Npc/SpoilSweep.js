const DataCache      = invoke('GameServer/DataCache');
const ServerResponse = invoke('GameServer/Network/Response');
const ConsoleText    = invoke('GameServer/ConsoleText');
const PartyCompanionService = invoke('GameServer/Bot/AI/PartyCompanionService');
const ProgressionRates = invoke('GameServer/ProgressionRates');
const EffectStore = invoke('GameServer/Effects/EffectStore');
const EffectTicker = invoke('GameServer/Effects/EffectTicker');
const Formulas = invoke('GameServer/Formulas');
const HotPartyCastTracker = invoke('GameServer/Bot/AI/HotPartyCastTracker');
const NpcObjectIndex = require('../World/NpcObjectIndex');
const PickupCapacity = require('../Inventory/PickupCapacity');

const SPOIL_SKILL_ID = 254;
const SPOIL_FESTIVAL_SKILL_ID = 302;
const SWEEP_SKILL_ID = 42;
const SPOILED_CORPSE_TIME = 30000;
let sparedSpoils = 0;

function fetchSpoilGroups(npc) {
    let spoils = [];
    DataCache.fetchNpcRewardsFromSelfId(npc.fetchSelfId(), (result) => {
        spoils = result.spoils ?? [];
    });
    return spoils;
}

function hasSpoils(npc) {
    return fetchSpoilGroups(npc).some((group) => (group.items ?? []).length > 0);
}

function rollSpoils(npc) {
    const awarded = [];
    const dropState = npc.model ?? npc;
    const rewardContext = {
        npcLevel: npc.fetchLevel?.() ?? npc.model?.level,
        killerLevel: dropState.dropLastAttackerLevel,
        attackerLevels: dropState.dropAttackerLevels ?? []
    };

    fetchSpoilGroups(npc).forEach((group) => {
        for (const { item, amount } of ProgressionRates.rollSpoilGroup(group, rewardContext)) {
            awarded.push({ selfId: item.selfId, name: item.name, amount });
        }
    });

    return awarded;
}

function spendSkillMp(session, actor, skill) {
    if (actor.fetchMp() < skill.fetchConsumedMp()) {
        ConsoleText.transmit(session, ConsoleText.caption.depletedMp);
        return false;
    }

    actor.setMp(actor.fetchMp() - skill.fetchConsumedMp());
    actor.statusUpdateVitals(actor);
    actor.automation.replenishVitals(actor);
    return true;
}

function castUtilitySkill(session, actor, target, skill, effect) {
    if (actor.state.fetchCasts()) {
        session.dataSendToMe(ServerResponse.actionFailed());
        return;
    }

    if (actor.canUseSkill?.(skill) === false) {
        session.dataSendToMe(ServerResponse.actionFailed());
        return;
    }

    if (actor.fetchMp() < skill.fetchConsumedMp()) {
        ConsoleText.transmit(session, ConsoleText.caption.depletedMp);
        return;
    }

    skill.setCalculatedHitTime(skill.fetchHitTime());
    actor.markSkillReuse?.(skill);
    session.dataSendToMeAndOthers(ServerResponse.skillStarted(actor, target.fetchId(), skill), actor);
    session.dataSendToMe(ServerResponse.skillDurationBar(skill.fetchCalculatedHitTime()));
    actor.state.setCasts(true);
    HotPartyCastTracker.begin(session, actor, target, skill);

    actor.attack.queueTimer(() => {
        HotPartyCastTracker.clear(actor);
        actor.state.setCasts(false);
        if (actor.isDead()) {
            return;
        }
        if (!spendSkillMp(session, actor, skill)) {
            return;
        }
        effect();
        // Spoil uses this utility cast path rather than Attack.remoteHit.
        // Apply the same queued-command and sourced post-cast attack rules.
        actor.attack.finishSkillAction?.(session, actor, skill, target);
    }, skill.fetchCalculatedHitTime());
}

function spoilRecipientSession(session, npc, selfId) {
    const leaderSession = session?.partyCompanion === true && session.followPlayerSession
        ? session.followPlayerSession
        : session;
    if (leaderSession?.hotBackgroundPartyId) {
        return PartyCompanionService.resolveLootSession(session, selfId, npc, { spoil: true });
    }
    const distribution = PartyCompanionService.distributionForLeader(leaderSession);
    if (distribution === 2 || distribution === 4) {
        return PartyCompanionService.resolveLootSession(session, selfId, npc, { spoil: true });
    }
    return session;
}

// Spoil lands on any live monster, an empty spoil list included: Path of the
// Scavenger reads it on the Honey Bear, which has none. Only Sweep needs a list.
function canSpoil(npc) {
    return !!npc?.fetchAttackable?.() && !npc.isDead?.() && !npc.model?.spoil?.spoiled;
}

function markSpoiled(session, actor, npc, skill, { announce = false, festival = false } = {}) {
    if (!canSpoil(npc)) return false;

    npc.model = npc.model || {};
    npc.model.spoil = {
        spoiled: true,
        swept: false,
        spoilerId: actor.fetchId(),
        spoilerName: actor.fetchName(),
        spoiledAt: Date.now()
    };
    if (festival) {
        const effect = EffectStore.apply(npc, {
            key: 'spoil_festival',
            id: SPOIL_FESTIVAL_SKILL_ID,
            level: skill.fetchLevel?.() || 1,
            name: skill.fetchName?.() || 'Spoil Festival',
            type: 'debuff',
            category: 'spoil',
            stats: { pAtkSpdMul: 0.77 },
            durationMs: 15000
        });
        EffectTicker.scheduleExpiry(session, npc, effect);
    }
    npc.enterCombatState?.(session, actor);
    if (announce) ConsoleText.transmit(session, ConsoleText.caption.spoilActivated);
    return true;
}

function spoilLands(actor, npc, skill, rng = Math.random) {
    return Formulas.calcSpoilSuccess({
        skillId: skill?.fetchSelfId?.(),
        skillLevel: skill?.fetchLevel?.(),
        attackerLevel: actor?.fetchLevel?.(),
        targetLevel: npc?.fetchLevel?.()
    }, rng);
}

const SpoilSweep = {
    isSpoilSkill(selfId) {
        return Number(selfId) === SPOIL_SKILL_ID;
    },

    isSpoilFestivalSkill(selfId) {
        return Number(selfId) === SPOIL_FESTIVAL_SKILL_ID;
    },

    isSweepSkill(selfId) {
        return Number(selfId) === SWEEP_SKILL_ID;
    },

    // A list of its own to sweep: a bot spares its MP on a monster without one.
    hasSpoilList(npc) {
        const listed = hasSpoils(npc);
        if (!listed) sparedSpoils += 1;
        return listed;
    },

    // Spoil casts bots left out on monsters with no list (status line).
    sparedSpoils() {
        return sparedSpoils;
    },

    // Spoiled and not swept yet. The list check costs a copy of the rewards, so
    // a per-tick read stops here; isSweepable adds it for the sweep itself.
    isUnswept(npc) {
        return !!npc?.model?.spoil?.spoiled && !npc.model.spoil.swept;
    },

    spoilerId(npc) {
        return Number(npc?.model?.spoil?.spoilerId || 0);
    },

    isSweepable(npc) {
        return this.isUnswept(npc) && hasSpoils(npc);
    },

    corpseExpired(npc) {
        return npc.corpseDecayState === 'removed' || Number(npc.corpseDecayAt || Infinity) <= Date.now();
    },

    markSpoiled(session, actor, npc, skill, options) {
        return markSpoiled(session, actor, npc, skill, options);
    },

    trySpoilCrush(session, actor, npc, skill, rng = Math.random) {
        if (!canSpoil(npc)) return false;
        if (!spoilLands(actor, npc, skill, rng)) return false;
        return markSpoiled(session, actor, npc, skill, { announce: true });
    },

    corpseTime(npc) {
        const corpseTime = Number(npc.fetchCorpseTime()) || 0;
        return this.isSweepable(npc) ? Math.max(corpseTime, SPOILED_CORPSE_TIME) : corpseTime;
    },

    castSpoil(session, actor, npc, skill) {
        this.castSpoilTargets(session, actor, [npc], skill);
    },

    castSpoilTargets(session, actor, targets, skill) {
        const eligible = [...new Map((targets || []).filter(Boolean)
            .map((npc) => [npc.fetchId?.(), npc]))].map(([, npc]) => npc)
            .filter(canSpoil);
        if (eligible.length === 0) {
            session.dataSendToMe(ServerResponse.actionFailed());
            return;
        }

        castUtilitySkill(session, actor, eligible[0], skill, () => {
            const spoiled = eligible.filter(canSpoil);
            if (spoiled.length === 0) {
                session.dataSendToMe(ServerResponse.actionFailed());
                return;
            }

            const festival = Number(skill.fetchSelfId?.()) === SPOIL_FESTIVAL_SKILL_ID;
            let landed = 0;
            spoiled.forEach((npc) => {
                // Like Lisvus Spoil.java, a failed spoil still draws the target into combat.
                if (!spoilLands(actor, npc, skill)) {
                    npc.enterCombatState?.(session, actor);
                    return;
                }
                if (markSpoiled(session, actor, npc, skill, { festival })) landed += 1;
            });
            for (const npc of spoiled) invoke('GameServer/Quest/QuestService').onSkillSee(session, npc, skill, actor)
                .catch(error => utils.infoWarn('Quest', 'skill callback failed: %s', error.message));
            if (invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true) console.info('SpoilSweep :: %s spoiled %d of %d targets with %s', actor.fetchName(), landed, spoiled.length, skill.fetchName());
            if (landed > 0) ConsoleText.transmit(session, ConsoleText.caption.spoilActivated);
        });
    },

    castSweep(session, actor, npc, skill) {
        // A hot bot may finish its queued approach after the corpse decayed.
        const automated = session.playerAutopilot || String(session?.accountId || '').startsWith('bot_');
        if (automated && this.corpseExpired(npc)) return;
        if (!npc.isDead()) {
            session.dataSendToMe(ServerResponse.actionFailed());
            return;
        }

        if (!this.isSweepable(npc)) {
            session.dataSendToMe(ServerResponse.actionFailed());
            return;
        }

        if (this.spoilerId(npc) && this.spoilerId(npc) !== actor.fetchId()) {
            session.dataSendToMe(ServerResponse.actionFailed());
            return;
        }

        castUtilitySkill(session, actor, npc, skill, () => {
            if ((automated && (session.characterLeaving || this.corpseExpired(npc))) || !this.isSweepable(npc)) {
                session.dataSendToMe(ServerResponse.actionFailed());
                return;
            }

            const spoil = npc.model.spoil;
            const rolled = spoil.remainingAwards || rollSpoils(npc);
            const awards = [];
            const remaining = [];
            for (const item of rolled) {
                const recipient = spoilRecipientSession(session, npc, item.selfId);
                const reservation = recipient.playerAutopilot
                    ? PickupCapacity.reserve(recipient.actor, item.selfId, item.amount, item) : null;
                if (reservation && !reservation.release) {
                    remaining.push(item);
                    recipient.onFarmSweepRefused?.(npc, item);
                } else awards.push({ item, recipient, release: reservation?.release });
            }

            // Retain only the unclaimed part of the original roll for a retry.
            spoil.swept = remaining.length === 0;
            if (spoil.swept) delete spoil.remainingAwards;
            else spoil.remainingAwards = remaining;
            if (!rolled.length) session.dataSendToMe(ServerResponse.actionFailed());
            const World = invoke('GameServer/World/World');
            for (const { item, recipient, release } of awards) {
                const award = World.purchaseItem(recipient, item.selfId, item.amount, {}, recipient.onFarmLoot);
                if (release) Promise.resolve(award).then(release, release);
            }
            for (const { item, recipient } of awards) {
                ConsoleText.transmitPickup(recipient, item.selfId, item.amount);
                if (invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true) console.info('SpoilSweep :: %s swept %d %s from %s', actor.fetchName(), item.amount, item.name, npc.fetchName());
            }
            if (!spoil.swept) return;

            session.dataSendToMeAndOthers(ServerResponse.deleteOb(npc.fetchId()), npc);
            NpcObjectIndex.remove(World, npc);
            World.npc.spawns = World.npc.spawns.filter((ob) => ob.fetchId() !== npc.fetchId());
            const NpcDied = invoke('GameServer/Actor/Generics/NpcDied');
            NpcDied.clearSweepRetriesForNpc(World, npc.fetchId(), [session]);
            NpcDied.clearRemovedNpcTarget(World, npc.fetchId(), [actor]);
        });
    }
};

module.exports = SpoilSweep;
module.exports.rollSpoils = rollSpoils;
