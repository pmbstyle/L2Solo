const DataCache   = invoke('GameServer/DataCache');
const ConsoleText = invoke('GameServer/ConsoleText');
const CharacterStatus = invoke('GameServer/Actor/CharacterStatus');
const ColdCombatProfile = invoke('GameServer/Bot/Population/ColdCombatProfile');
const ServerResponse = invoke('GameServer/Network/Response');

function refreshLoadedSkillState(session, actor, Generics, response = ServerResponse) {
    Generics.calculateStats(session, actor);
    session.dataSendToMe?.(response.skillsList(actor.skillset.fetchSkills(), actor));
    session.dataSendToMe?.(ServerResponse.exStorageMaxCount(actor));
    session.dataSendToMe?.(response.userInfo(actor));
    session.dataSendToMe?.(response.abnormalStatusUpdate.fromActor(actor));
    session.dataSendToMe?.(response.shortBuffStatusUpdate.fromActor(actor));

    // The first calculation runs before Expertise is loaded and can apply a
    // temporary grade penalty. Remote clients may already have received that
    // provisional CharInfo through UpdateEnvironment, so publish the corrected
    // movement stats before a bot AI is allowed to start moving.
    session.dataSendToOthers?.(response.charInfo(actor), actor);
}

async function enterWorld(session, actor) {
    const Generics = invoke(path.actor);
    const current = () => session.actor === actor && !session.characterLeaving && !session.socket?.destroyed;
    await invoke('GameServer/Progression/DeathExperience').load(actor);
    if (!current()) return;
    await invoke('GameServer/Recommendations/Runtime').refresh(actor);
    if (!current()) return;

    const exit = require('../../Siege/Runtime').entryDestination(actor);
    if (exit) {
        actor.setLocXYZH(exit);
        session.dataSendToMe?.(ServerResponse.teleportToLocation(actor.fetchId(), exit));
    }

    // Set character as online
    actor.setIsOnline(true);
    // Prepared bot actors also load their skills here before joining the world.
    if (invoke('GameServer/World/World').user?.sessions?.includes(session))
        invoke('GameServer/Clan/ClanService').broadcastMemberPresence(actor);

    // Effects must be available before the stat calculation; e.g. a max-HP
    // buff affects the cap used when the persisted HP is restored.
    const vitals = CharacterStatus.savedVitals(actor);
    if (Number.isFinite(session.coldLifeState?.stats?.coldCombat?.cp)) {
        vitals.cp = ColdCombatProfile.currentCp(session.coldLifeState, ColdCombatProfile.profileFor(session.coldLifeState), Date.now());
    }
    const coldEffects = session.coldLifeState?.stats?.coldCombat?.effects;
    // A cold snapshot is authoritative even when empty: falling back then
    // would resurrect stale effects from the character's last logout.
    // restoreEffects keeps absolute expiry times and drops expired entries.
    CharacterStatus.restoreEffects(session, actor,
        Array.isArray(coldEffects) ? coldEffects : actor.model.effects);

    // Calculate accumulated statistics
    Generics.calculateStats(session, actor);
    CharacterStatus.restoreVitals(actor, vitals);
    // The database stores HP, while a newly constructed actor starts alive.
    if (Number.isFinite(vitals.hp) && actor.fetchHp() <= 0) actor.state.setDead(true);
    const coldCooldowns = session.coldLifeState?.stats?.coldCombat?.cooldowns;
    invoke('GameServer/Skills/SkillReuse').restore(actor, coldCooldowns
        ? Object.entries(coldCooldowns).map(([id, until]) => ({ id: Number(id), until }))
        : actor.model.skillCooldowns);
    const coldCombat = session.coldLifeState?.stats?.coldCombat;
    invoke('GameServer/Skills/ChargeLifecycle').restore(session, actor, coldCombat?.charges, coldCombat?.chargeExpiresAt);
    session.pvpActionReadyAt = Number(session.coldLifeState?.stats?.coldPvp?.readyAt || 0);
    const flagRemaining = Number(session.coldLifeState?.stats?.coldPvp?.flagUntil || 0) - Date.now();
    if (flagRemaining > 0) invoke('GameServer/Actor/PvpFlag').restore(session, actor, session.coldLifeState.stats.coldPvp.flagUntil);
    const skillReady = actor.skillset.populateForActor(actor, () => {
        if (!current()) return;
        // Skill loading is asynchronous.  The first calculation above runs
        // before Expertise is available and can temporarily apply the C4
        // grade penalty to correctly equipped characters.  Recalculate and
        // refresh the client once the real skillset is present.
        refreshLoadedSkillState(session, actor, Generics);
    });

    // Start vitals replenish
    actor.automation.setRevHp(DataCache.revitalize.hp[actor.fetchLevel()]);
    actor.automation.setRevMp(DataCache.revitalize.mp[actor.fetchLevel()]);
    if (!session.populationStaging) actor.automation.replenishVitals(actor);

    // Show NPCs based on radius
    if (!session.populationStaging) Generics.updatePosition(session, actor, {
        locX: actor.fetchLocX(),
        locY: actor.fetchLocY(),
        locZ: actor.fetchLocZ(),
        head: actor.fetchHead(),
    });

    // Default welcome
    ConsoleText.transmit(session, ConsoleText.caption.welcome);
    require('../../Events/SevenSigns').welcome(session);
    require('../../Events/Christmas').welcome(session, actor);

    return skillReady;
}

module.exports = enterWorld;
module.exports.refreshLoadedSkillState = refreshLoadedSkillState;
