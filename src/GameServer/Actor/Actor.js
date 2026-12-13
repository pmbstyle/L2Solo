const ServerResponse = invoke('GameServer/Network/Response');
const ActorModel     = invoke('GameServer/Model/Actor');
const Attack         = invoke('GameServer/Actor/Attack');
const Skillset       = invoke('GameServer/Actor/Skillset');
const Backpack       = invoke('GameServer/Actor/Backpack');
const Automation     = invoke('GameServer/Automation');
const EffectStats    = invoke('GameServer/Effects/EffectStats');
const ClanReviewEvents = require('../Clan/ClanReviewEvents');

// The ms until the skill's reuse ends, 0 when it is ready.
function skillReadyInMs(actor, skill, now) {
    return Math.max(0, (actor.skillReuseUntil.get(skill.fetchSelfId()) || 0) - now);
}

class Actor extends ActorModel {
    constructor(session, data) {
        // Parent inheritance
        super(data);

        // Local
        this.skillset   = new Skillset(this);
        this.backpack   = new Backpack(data);
        this.backpack.onInventoryChange = selfId => {
            const clanId = this.fetchClanId();
            if (ClanReviewEvents.tracks(clanId, selfId)) ClanReviewEvents.changed(clanId, 'member_item');
            // An item kind entered or left the bag; stack counts never post.
            // lazy: cycle BotLifeState loads Actor at its top.
            invoke('GameServer/Bot/Population/BotLifeState').notifyNearFacts(this.session, 'bag');
        };
        this.attack     = new Attack();
        this.automation = new Automation();
        this.skillReuseUntil = new Map();
        this.skillReuseDetails = new Map();

        this.session    = session;
        this.previousXY = undefined;

        delete this.model.items;
        delete this.model.paperdoll;
    }

    destructor() {
        // Every teardown (logout, restart, disconnect, a bot cooling or leaving)
        // ends its effect timers here: a buff expiring after it would refresh a
        // body that is no longer in the world.
        invoke('GameServer/Effects/EffectTicker').clearAll(this);
        require('./CombatStance').clear(this);
        invoke('GameServer/Actor/Generics/UnderwaterCheck').stop(this, this.session);
        invoke('GameServer/Skills/ChargeLifecycle').dispose(this);
        require('../Pets/PetMount').clearWyvernFeed(this);
        if (this.cubics instanceof Map) {
            for (const cubic of this.cubics.values()) {
                clearTimeout(cubic?.expireTimer);
                clearInterval(cubic?.actionTimer);
            }
            this.cubics.clear();
        }
        // A player-owned summon retains follow/feed/lifetime timers. Dispose it
        // while the owner and session are still valid; otherwise a timer can
        // fire after Session.error() clears session.actor.
        const SummonControl = invoke('GameServer/Npc/SummonControl');
        [...new Set([this.summon, this.pet].filter(Boolean))].forEach((summon) => {
            SummonControl.unsummon(this.session, this, summon);
        });

        invoke(path.actor).unselect(
            this.session, this
        );

        invoke(path.actor).clearStoredActions(
            this.session, this
        );

        this.attack.destructor();
        this.automation.destructor(this);
    }

    // Request packets

    setLocXYZ(coords) {
        super.setLocXYZ(coords);
        // Player position reports and server-driven bot movement share the
        // same water entry and exit checks.
        if (this.session?.actor === this && this.fetchIsOnline()) {
            invoke(path.actor).underwaterCheck(this.session, this);
        }
    }

    enterWorld() {
        return invoke(path.actor).enterWorld(
            this.session, this
        );
    }

    select(data) {
        invoke(path.actor).select(
            this.session, this, data
        );
    }

    unselect() {
        invoke(path.actor).unselect(
            this.session, this
        );
    }

    moveTo(data) {
        return invoke(path.actor).moveTo(
            this.session, this, data
        );
    }

    updatePosition(data) {
        invoke(path.actor).updatePosition(
            this.session, this, data
        );
    }

    basicAction(data) {
        return invoke(path.actor).basicAction(
            this.session, this, data
        );
    }

    socialAction(data) {
        invoke(path.actor).socialAction(
            this.session, this, data
        );
    }

    skillRequest(data) {
        invoke(path.actor).skillRequest(
            this.session, this, data
        );
    }

    skillReadyInMs(skill, now = Date.now()) {
        return skillReadyInMs(this, skill, now);
    }

    canUseSkill(skill, now = Date.now()) {
        return skillReadyInMs(this, skill, now) <= 0;
    }

    markSkillReuse(skill, now = Date.now()) {
        const semantic = skill.fetchSemantic?.() || {};
        let reuse = Math.max(0, Number(skill.fetchReuseTime()) || 0);
        if (!semantic.staticReuse) {
            const magic = skill.fetchSpell?.() === true;
            reuse *= EffectStats.multiplier(this, magic ? 'mReuseMul' : 'pReuseMul');
            reuse /= EffectStats.multiplier(this, magic ? 'mReuseDiv' : 'pReuseDiv');
            const speed = Number(magic ? this.fetchCollectiveCastSpd?.() : this.fetchCollectiveAtkSpd?.()) || 333;
            reuse *= 333 / speed;
        }
        if (reuse > 100 && invoke('GameServer/Skills/SkillMastery').succeeds(this, skill)) {
            reuse = 100;
        }
        reuse = Math.max(0, Math.round(reuse));
        this.skillReuseUntil.set(skill.fetchSelfId(), now + reuse);
        (this.skillReuseDetails ||= new Map()).set(skill.fetchSelfId(), {
            duration: reuse, level: skill.fetchLevel?.() || 1
        });
    }

    revive(options) {
        invoke(path.actor).revive(
            this.session, this, options
        );
    }

    // Abstract

    isBlocked() {
        if (this.state.isBlocked()) {
            this.session.dataSendToMe(ServerResponse.actionFailed());
            return true;
        }
        return false;
    }

    isDead() {
        if (this.state.fetchDead()) {
            this.session.dataSendToMe(ServerResponse.actionFailed());
            return true;
        }
        return false;
    }

    statusUpdateVitals(creature) {
        let rebuilt = false;
        if (creature === this) {
            const hadBaseline = this.statsInputKey !== undefined;
            rebuilt = invoke(path.actor).calculateStats.refresh(this.session, this) === true && hadBaseline;
        }

        if (typeof this.session?.dataSendToMe === 'function') {
            this.session.dataSendToMe(Actor.vitalsPacket(creature, creature === this ? this : null));
            if (rebuilt && this.session.actor === this && !this.session.botSession && this.backpack?.fetchPaperdollSelfId) {
                this.session.dataSendToMe(ServerResponse.userInfo(this));
            }
        }
    }

    // A creature's vitals as StatusUpdate, the same bytes for every viewer
    // (BroadcastVitals builds it once); the actor's own also carries its load.
    static vitalsPacket(creature, self = null) {
        return ServerResponse.statusUpdate(creature.fetchId(), [
            { id: 0x9, value: creature.fetchHp   () },
            { id: 0xa, value: creature.fetchMaxHp() },
            { id: 0xb, value: creature.fetchMp   () },
            { id: 0xc, value: creature.fetchMaxMp() },
            { id: 0x21, value: creature.fetchCp?.() || 0 },
            { id: 0x22, value: creature.fetchMaxCp?.() || 0 },
            ...(self ? [
                { id: 0x0e, value: self.backpack.fetchTotalLoad() },
                { id: 0x0f, value: self.fetchMaxLoad() }
            ] : []),
        ]);
    }
}

module.exports = Actor;
