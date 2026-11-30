const World = invoke('GameServer/World/World');
const Response = invoke('GameServer/Network/Response');
const Control = invoke('GameServer/Npc/SummonControl');
const Restrictions = invoke('GameServer/Effects/EffectRestrictions');
const Rules = require('./PetRules');
const WYVERN = 12621;
const WYVERN_FOOD = 6316;
const FEED_INTERVAL = 10000;

function set(actor,value,id=0) {
    if (!value || id !== WYVERN) clearWyvernFeed(actor);
    actor.setMounted?.(value); actor.mounted=value;
    actor.setMountNpcId?.(id); actor.mountNpcId=id;
}
function publish(session,actor) {
    session.dataSendToMe(Response.userInfo(actor));
    session.dataSendToOthers?.(Response.charInfo(actor),actor);
}
function busy(actor,pet) {
    return actor.state?.fetchHits?.() || actor.state?.fetchCasts?.() || pet.state?.fetchHits?.() || pet.state?.fetchCasts?.();
}
function mount(session,actor) {
    const pet=actor.pet;
    if(!pet?.petData || pet.evolving || pet.ownerTeleport || ![12526,12527,12528].includes(pet.fetchSelfId()) || actor.isDead() || pet.state.fetchDead() ||
        busy(actor,pet) || actor.state?.fetchSeated?.() || actor.fishing || session.activeTrade || actor.fetchPrivateStoreType?.() ||
        !Restrictions.canMove(pet) || pet.fetchCurrentFeed()<pet.fetchMaxFeed()*0.55 ||
        Math.hypot(actor.fetchLocX()-pet.fetchLocX(),actor.fetchLocY()-pet.fetchLocY(),actor.fetchLocZ()-pet.fetchLocZ())>100) return false;
    Control.stop(session,pet);
    World.removeNpcFromGrid(pet);
    World.npc.spawns=World.npc.spawns.filter(n=>n!==pet);
    session.dataSendToMeAndOthers(Response.deleteOb(pet.fetchId()),pet);
    set(actor,true,pet.fetchSelfId());
    session.dataSendToMeAndOthers(Response.ride(actor,true),actor);
    publish(session,actor);
    return true;
}
function dismount(session,actor,force=false) {
    if (actor.isFlying?.()) {
        const geo = invoke('GameServer/Geodata/GeodataEngine');
        const z = geo.getHeight(actor.fetchLocX(), actor.fetchLocY(), actor.fetchLocZ());
        if (!force && Math.abs(actor.fetchLocZ() - z) > 150) return false;
        session.dataSendToMeAndOthers(Response.ride(actor,false),actor);
        set(actor,false);
        session.dataSendToMe(Response.skillDurationBar(0, 3));
        publish(session,actor);
        return true;
    }
    const pet=actor.pet;
    if(!pet || (!force && (busy(actor,pet) || pet.fetchCurrentFeed()<pet.fetchMaxFeed()*0.55))) return false;
    session.dataSendToMeAndOthers(Response.ride(actor,false),actor);
    set(actor,false);
    Control.unsummon(session,actor,pet);
    publish(session,actor);
    return true;
}

function canMountWyvern(session, actor, pet) {
    return actor.pet === pet && pet?.petData && !pet.evolving && !pet.ownerTeleport &&
        [12526, 12527, 12528].includes(pet.fetchSelfId()) && pet.fetchLevel() >= 55 &&
        !actor.fetchMounted() && !actor.isDead() && !pet.isDead() && !busy(actor, pet) &&
        !actor.state.fetchSeated() && !actor.fishing && !session.activeTrade && !actor.fetchPrivateStoreType() &&
        Math.hypot(actor.fetchLocX() - pet.fetchLocX(), actor.fetchLocY() - pet.fetchLocY(), actor.fetchLocZ() - pet.fetchLocZ()) <= 150;
}

function mountWyvern(session, actor, pet) {
    Control.unsummon(session, actor, pet);
    set(actor, true, WYVERN);
    session.dataSendToMeAndOthers(Response.ride(actor, true), actor);
    const level = Rules.clamp(actor.fetchLevel(), 1, Rules.POLICY.maxLevel);
    const stats = Rules.stats(WYVERN, level);
    const feed = { stats, current: stats.maxFeed, timer: null };
    actor.wyvernFeed = feed;
    feed.timer = setInterval(() => tickWyvernFeed(session, actor), FEED_INTERVAL);
    feed.timer.unref?.();
    publishWyvernFeed(session, actor);
    publish(session, actor);
}

function clearWyvernFeed(actor) {
    if (!actor.wyvernFeed) return;
    clearInterval(actor.wyvernFeed.timer);
    delete actor.wyvernFeed;
}

function feedDrain(actor, stats) {
    return actor.state.fetchHits() ? stats.feedBattle : stats.feedNormal;
}

function publishWyvernFeed(session, actor) {
    const { stats, current } = actor.wyvernFeed;
    const drain = feedDrain(actor, stats);
    session.dataSendToMe(Response.skillDurationBar(
        Math.floor(current * FEED_INTERVAL / drain), 3, Math.floor(stats.maxFeed * FEED_INTERVAL / drain)
    ));
}

function feedWyvern(session, item, skill) {
    const actor = session.actor;
    const feed = actor?.wyvernFeed;
    if (!feed || !actor.isFlying() || actor.isDead() || session.characterLeaving || feed.current >= feed.stats.maxFeed ||
        item?.fetchSelfId() !== WYVERN_FOOD || item.fetchAmount() < 1 || item.fetchPetLocked?.() || item.fetchEquipped()) return false;
    const amount = require('./PetInventory').foodValue(WYVERN_FOOD);
    if (amount <= 0) return false;
    actor.backpack.deleteItem(session, item.fetchId(), 1, () => {
        feed.current = Math.min(feed.stats.maxFeed, feed.current + amount);
        if (skill) {
            actor.markSkillReuse?.(skill);
            session.dataSendToMeAndOthers(Response.skillStarted(actor, actor.fetchId(), skill), actor);
        }
        publishWyvernFeed(session, actor);
    }, 'item_skill');
    return true;
}

function tickWyvernFeed(session, actor) {
    const feed = actor.wyvernFeed;
    if (!feed) return;
    if (session.actor !== actor || session.characterLeaving || !actor.isFlying() || actor.isDead()) {
        clearWyvernFeed(actor);
        return;
    }
    feed.current = Math.max(0, feed.current - feedDrain(actor, feed.stats));
    if (feed.current === 0) {
        dismount(session, actor, true);
        session.dataSendToMe(Response.consoleText(1248, []));
        return;
    }
    if (feed.current < feed.stats.maxFeed * Rules.POLICY.autoFeed &&
        feedWyvern(session, actor.backpack.fetchItemFromSelfId(WYVERN_FOOD))) {
        session.dataSendToMe(Response.consoleText(1527, [{ kind: 3, value: WYVERN_FOOD }]));
        return;
    }
    publishWyvernFeed(session, actor);
}

function stats(actor) {
    const pet=actor.pet;
    if(!(actor.fetchMounted?.() || actor.mounted) || !pet?.petData) return null;
    const gap=pet.fetchLevel()-actor.fetchLevel();
    // C2 official notes: penalty starts beyond five levels; speed at ten.
    return { pAtk: pet.fetchPAtk()*(gap>5?Math.max(0.05,0.5-(gap-6)*0.05):1),
        run: pet.fetchCollectiveRunSpd()*(gap>=10?0.5:1),
        walk: pet.fetchCollectiveWalkSpd()*(gap>=10?0.5:1) };
}
module.exports={mount,dismount,stats,set,canMountWyvern,mountWyvern,feedWyvern,clearWyvernFeed};
