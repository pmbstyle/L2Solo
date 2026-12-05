const World = invoke('GameServer/World/World');
const Clan = invoke('GameServer/Clan/ClanService');
const Memory = invoke('GameServer/Social/InteractionMemoryRuntime');
const Social = invoke('GameServer/Bot/AI/BotSocialMemory');
const Identity = require('../Bot/AI/BotServiceIdentity');
const ClanRules = require('../Clan/ClanRules');
const Actors = require('../World/ActorSpatialQueries');

const INVITE_RADIUS = 2500;
const REVIEW_INTERVAL_MS = 30000;

function isFreeBot(session) {
    const actor = session.actor;
    return String(session.accountId || '').startsWith('bot_') && !session.playerAutopilot && !session.characterLeaving
        && !session.populationStaging && !session.arenaEphemeral && !session.pendingClanInvite && !Identity.isStaticService(session)
        && actor?.fetchIsOnline() && !actor.isDead() && !actor.fetchClanId();
}

async function recruit(run, clan) {
    const requestor = run.session, actor = requestor.actor;
    const candidates = Actors.near(World, actor, INVITE_RADIUS, isFreeBot);
    if (!candidates.length) return;
    await Memory.ensureMany(candidates.map(bot => bot.actor.fetchId()));
    if (run.reason || !Clan.isLeader(actor) || Clan.clanForActor(actor) !== clan || actor.isDead()) return;

    let best, highestTrust = -Infinity;
    for (const bot of candidates) {
        if (!isFreeBot(bot) || !Clan.canInvite(actor, bot.actor).ok) continue;
        const id = bot.actor.fetchId();
        if (Actors.byId(World, id) !== bot || Math.hypot(actor.fetchLocX() - bot.actor.fetchLocX(),
            actor.fetchLocY() - bot.actor.fetchLocY(), actor.fetchLocZ() - bot.actor.fetchLocZ()) > INVITE_RADIUS) continue;
        if (!Memory.socialCounts(id, run.id).hunted_together) continue;
        const { trust } = Social.peekSnapshot(requestor, bot);
        if (trust < Social.TRUSTED_TRUST || trust <= highestTrust) continue;
        best = id;
        highestTrust = trust;
    }
    if (best) await invoke('GameServer/Network/Request/RequestJoinPledge').consume(requestor, { targetId: best });
}

function tick(run, now) {
    if (!run.goal.permissions.recruitClan || run.clanRecruitment || run.nextClanRecruitment > now) return;
    const actor = run.session.actor, clan = Clan.clanForActor(actor);
    if (!Clan.isLeader(actor, clan) || clan.members.length >= ClanRules.memberLimit(clan.level)) return;
    run.nextClanRecruitment = now + REVIEW_INTERVAL_MS;
    run.clanRecruitment = recruit(run, clan).catch(error => {
        if (!run.reason) utils.infoWarn('Autopilot', 'clan recruitment for %d: %s', run.id, error.message);
    }).finally(() => { run.clanRecruitment = null; });
}

module.exports = { tick };
