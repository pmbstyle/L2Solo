const { speech: botText } = require('../../Bot/AI/BotSpeechLanguage');
const ServerResponse = invoke('GameServer/Network/Response');
const DataCache      = invoke('GameServer/DataCache');
const ConsoleText    = invoke('GameServer/ConsoleText');
const CharacterWriteQueue = invoke('GameServer/Persistence/CharacterWriteQueue');
const BotLifeState = invoke('GameServer/Bot/Population/BotLifeState');

function levelUp(session, actor, nextLevel) {
    // Update stats
    actor.setLevel(nextLevel);
    invoke(path.actor).calculateStats(session, actor);
    actor.fillupVitals();

    const id      = actor.fetchId();
    const classId = actor.fetchClassId();
    const level   = actor.fetchLevel();
    const hp      = actor.fetchHp();
    const maxHp   = actor.fetchMaxHp();
    const mp      = actor.fetchMp();
    const maxMp   = actor.fetchMaxMp();

    // Stop automation to prevent false data
    actor.automation.stopReplenish();
    actor.automation.setRevHp(DataCache.revitalize.hp[level]);
    actor.automation.setRevMp(DataCache.revitalize.mp[level]);

    // Bots must advance through professions instead of continuing to receive
    // starter-class skills after their level has crossed a transfer threshold.
    const isBot = session.accountId?.startsWith('bot_') === true;
    const awardSkills = isBot
        ? invoke('GameServer/Bot/BotSkillTraining').review(session).then(() => {
            return new Promise((resolve) => actor.skillset.populate(id, resolve));
        })
        : actor.skillset.awardSkills(id, classId, level);

    // Check for new skills
    const refreshed = awardSkills.then(() => {
        if (session.playerAutopilot && session.characterLeaving) return;
        invoke(path.actor).calculateStats(session, actor);
        actor.fillupVitals();
        session.dataSendToMe(ServerResponse.skillsList(actor.skillset.fetchSkills(), actor));
        invoke('GameServer/Shortcuts').refreshSkills(session, actor);
        session.dataSendToMe(ServerResponse.exStorageMaxCount(actor));
        if (isBot) {
            // A bot has no client of its own, so nearby players and party
            // members need the normal character refresh after a profession.
            session.dataSendToOthers?.(ServerResponse.charInfo(actor), actor);
            CharacterWriteQueue.vitals(id, actor.fetchHp(), actor.fetchMaxHp(), actor.fetchMp(), actor.fetchMaxMp());
            // After the new skills: one post carries the level and the kit.
            BotLifeState.notifyNearFacts(session, 'level');
        }
    });
    if (session.playerAutopilot) {
        session.levelSkillsReady = Promise.all([session.levelSkillsReady, refreshed]).catch(error =>
            utils.infoWarn('Autopilot', 'level skills for %d: %s', id, error.message));
    }

    // Level up effect
    session.dataSendToMeAndOthers(ServerResponse.socialAction(id, 15), actor);
    ConsoleText.transmit(session, ConsoleText.caption.levelUp);
    if (isBot) {
        invoke('GameServer/Bot/AI/BotEventJournal').record({
            botId: id,
            eventType: 'level_up',
            summary: `${actor.fetchName?.() || 'Bot'} reached level ${nextLevel}.`,
            weight: 4,
            dedupeKey: `level:${nextLevel}`,
            coalesceWindowMs: 60 * 60 * 1000,
            meta: { level: Number(nextLevel) }
        });
    }

    // Update database with new hp, mp
    CharacterWriteQueue.vitals(id, hp, maxHp, mp, maxMp);

    const ClanService = invoke('GameServer/Clan/ClanService');
    const clanUpdate = ClanService.updateActorMember(actor);
    require('../../Clan/ClanReviewEvents').changed(actor.fetchClanId(), 'member_level');
    if (clanUpdate?.clan) {
        ClanService.onlineSessions(clanUpdate.clan).forEach((memberSession) => {
            memberSession.dataSendToMe(ServerResponse.pledgeShowMemberListUpdate(clanUpdate.member));
            memberSession.dataSendToMe(ServerResponse.pledgeShowInfoUpdate(clanUpdate.clan));
        });
    }

    // Bot celebration reaction
    if (session.accountId && session.accountId.startsWith('bot_')) {
        try {
            const BotManager = invoke('GameServer/Bot/BotManager');
            const levelUpPhrases = [
                botText("Awesome! I just leveled up to level {0}!", nextLevel),
                botText("Lvl {0}! I'm getting so strong!", nextLevel),
                botText("Yes! Level {0}! Kelters stand no chance!", nextLevel),
                botText("Level up! {0}! Time to farm harder!", nextLevel)
            ];
            const phrase = levelUpPhrases[Math.floor(Math.random() * levelUpPhrases.length)];
            setTimeout(() => {
                BotManager.botSay(session, phrase);
            }, 1000);
        } catch (err) {
            console.error("Bot level-up shout error:", err);
        }
    }
}

module.exports = levelUp;
