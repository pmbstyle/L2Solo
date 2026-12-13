const Rules = require('./Rules');
const Barriers = require('./Barriers');
const { position, contains, distance, side } = Rules;
const doorPackets = require('../Network/DoorPackets');
const Thrones = require('./Thrones');
const NO_PACKETS = { dataSendToMe() {}, dataSendToOthers() {}, dataSendToMeAndOthers() {} };
const DOOR_TEMPLATE = 12314;
const HEADQUARTERS_TEMPLATE = 12024;

function charLeader(actor) {
    const clan = clanService().findById(clanIdOf(actor));
    return clan && Number(clan.leaderId) === Number(actor.fetchId?.()) ? clan : null;
}

function npcTemplate(id, overrides = {}) {
    const base = Rules.NPC_TEMPLATES.get(id) || invoke('GameServer/DataCache').npcRow(id);
    if (!base) throw new Error(`Siege NPC template ${id} is missing`);
    return {
        ...base,
        template: { ...base.template, ...overrides.template },
        vitals: { ...base.vitals, ...overrides.vitals },
        stats: { ...base.stats, ...overrides.stats },
        collision: overrides.collision ?? base.collision
    };
}

const clanService = () => invoke('GameServer/Clan/ClanService');
const packets = () => invoke('GameServer/Network/Response');
const clanIdOf = actor => Number(actor?.fetchClanId?.() || 0);
const isCharacter = actor => !!actor && !actor.fetchKind;
const isBot = actor => isCharacter(actor) && (actor.session?.botSession === true
    || String(actor.session?.accountId || '').startsWith('bot_'));
const isPlayer = actor => isCharacter(actor) && !isBot(actor);

// A headquarters needs room for its clan to assemble and respawn. The centre
// of a steep bank can be walkable even when the next few steps enter the moat.
function campGround(site) {
    const geo = invoke('GameServer/Geodata/GeodataEngine');
    const { inWaterZone } = require('../Actor/Generics/UnderwaterCheck');
    const { locX, locY, locZ } = site;
    if (inWaterZone(locX, locY, locZ)) return false;
    for (const [dx, dy] of [[128, 0], [-128, 0], [0, 128], [0, -128], [90, 90], [-90, 90], [90, -90], [-90, -90]]) {
        const x = locX + dx, y = locY + dy;
        const z = geo.getHeight(x, y, locZ);
        if (Math.abs(z - locZ) > 64 || inWaterZone(x, y, z) || !geo.canWalkStraight(locX, locY, locZ, x, y, z)) return false;
    }
    return true;
}

class CastleSiege {
    constructor(definition, world, store, config, clock, runtime) {
        this.definition = definition;
        this.world = world;
        this.store = store;
        this.config = config;
        this.clock = clock;
        this.runtime = runtime;
        this.objects = new Set();
        this.guards = new Map();
        this.mercenaryTickets = new Map();
        this.doors = new Map();
        this.summons = new Set();
        this.artifacts = new Set();
        this.flagReinforcements = new Map();
        this.playerSieges = new Map();
        this.massAt = 0;
        this.state = store.loadCastleSiege(definition.id);
        if (!this.state) this.commit(Rules.firstState(clock(), config));
        else if (this.state.botAttack) this.revise(next => {
            const attack = next.botAttack;
            (next.botAttacks ??= {})[attack.clanId] ??= attack;
            delete next.botAttack;
        });
    }

    start() {
        const { herald, doormen = [], residence } = this.definition;
        for (const attack of Object.values(this.state.botAttacks || {})) {
            if (this.state.battle?.flags[attack.clanId]) continue;
            const site = attack.camp || require('./BotSiegeProfiles').profileFor(this.definition.id)?.camp;
            if (site && !campGround(site)) {
                const camp = this.findBotCamp(attack.clanId);
                if (camp) this.revise(next => { next.botAttacks[attack.clanId].camp = camp; });
            }
        }
        this.spawn(herald.npcId, herald.position, 'herald', 0, {
            template: { title: 'Castle Messenger', kind: 'Citizen' }
        });
        for (const doorman of doormen) this.spawn(doorman.npcId, doorman.position, 'doorman', doorman.group, {
            template: { kind: 'Citizen' }
        });
        for (const [role, npcId, locX, locY, locZ, head, routes] of residence.npcs) {
            const [name, title] = residence.npcNames[npcId];
            const overrides = { template: { kind: 'Citizen', hostile: false, name, title } };
            const existing = Rules.NPC_TEMPLATES.has(npcId) || invoke('GameServer/DataCache').npcRow(npcId, false);
            const template = existing ? npcTemplate(npcId, overrides) : { ...npcTemplate(herald.npcId, overrides), selfId: npcId };
            const npc = this.spawnTemplate(template, { locX, locY, locZ, head }, 'service', role);
            npc.castleRoutes = routes;
        }
        this.throne = Thrones.add(this.world, residence.throne);
        if (this.active()) this.rebuildBattle();
        else this.replaceDoors();
        this.tick();
        if (this.state.owner && !this.active()) {
            for (const guard of this.state.residence?.mercenaries || []) require('./CastleServices').spawnMercenaryTicket(this, guard);
        }
    }

    stop() {
        require('./PlayerSiege').stop(this);
        this.clearBattleObjects();
        for (const npc of this.objects) this.discard(npc);
        Thrones.remove(this.throne, this.world);
        Barriers.setClosed(this.definition.id, new Set());
    }

    active(now) {
        return !!this.state.battle && (now ?? this.clock()) < this.state.endsAt;
    }

    schedule(now = this.clock()) {
        const { startsAt, endsAt } = this.state;
        const active = this.active(now);
        const registrationClosesAt = startsAt - this.config.applicationLead;
        return {
            startsAt, endsAt, active,
            nextSiegeAt: active ? Rules.nextStartAt(startsAt, endsAt, this.config.interval, this.config.applicationLead) : startsAt,
            registrationClosesAt,
            registrationOpen: now < registrationClosesAt
        };
    }

    status() {
        return { ...structuredClone(this.state), ...this.schedule() };
    }

    commit(next, attacker = 0) {
        const formerOwner = this.state?.owner;
        let assault;
        if (attacker && formerOwner && this.active() && this.isAttacker(attacker)) {
            const key = `${attacker}:${formerOwner}`;
            if (!this.state.battle.assaults?.includes(key)) {
                assault = { castleId: this.definition.id, startsAt: this.state.startsAt, owner: formerOwner,
                    attacker, at: this.clock() };
                if (next.battle) (next.battle.assaults ??= []).push(key);
            }
        }
        if (formerOwner && formerOwner !== next.owner && this.store.transferCastleOwnership) {
            const circlet = this.definition.residence.goods.find(([id]) => id >= 6834 && id <= 6840)?.[0] || 0;
            this.store.transferCastleOwnership(this.definition.id, next, formerOwner, circlet, assault);
            this.state = next;
            for (const session of this.world.user?.sessions || []) {
                const actor = session.actor;
                if (clanIdOf(actor) !== formerOwner) continue;
                const regalia = actor.backpack.fetchItems().filter(item => [circlet, 6841].includes(item.fetchSelfId()));
                if (!regalia.length) continue;
                for (const item of regalia) if (item.fetchEquipped()) actor.backpack.unequipGear(session, item.fetchSlot(), { allowDead: true });
                actor.backpack.items = actor.backpack.items.filter(item => !regalia.includes(item));
                session.dataSendToMe(packets().itemsList(actor.backpack.fetchItems()));
                session.dataSendToMe(packets().userInfo(actor));
                session.dataSendToOthers?.(packets().charInfo(actor), actor);
            }
            return;
        }
        if (assault) this.store.saveCastleAssault(this.definition.id, next, assault);
        else this.store.saveCastleSiege(this.definition.id, next);
        this.state = next;
    }

    revise(fn, attacker = 0) {
        const next = structuredClone(this.state);
        fn(next);
        this.commit(next, attacker);
    }

    apply(actor, action, targetId = 0) {
        this.tick();
        const clan = isPlayer(actor) && charLeader(actor);
        if (!clan || Number(clan.level) < Rules.MIN_CLAN_LEVEL) return 'A clan leader of level 4 or higher is required.';
        if (this.clock() >= this.state.startsAt - this.config.applicationLead) return 'Registration is closed.';
        const owner = this.state.owner === clan.id;
        const entries = this.state.registrations;

        if (action === 'approve' && owner && entries[targetId] === 'pending') {
            this.revise(next => { next.registrations[targetId] = 'defender'; });
            return 'Defender approved.';
        }
        if (action === 'cancel' && entries[clan.id]) {
            this.revise(next => { delete next.registrations[clan.id]; });
            return 'Registration cancelled.';
        }
        if (owner) return 'The castle owner is automatically registered as a defender.';
        if (action === 'attack' && this.runtime.castleFor(clan.id)) return 'Your clan already owns another castle.';
        if (action === 'defend' && !this.state.owner) return 'There is no player owner to approve defenders.';
        if (action !== 'attack' && action !== 'defend') return 'No registration change.';
        this.revise(next => { next.registrations[clan.id] = action === 'attack' ? 'attacker' : 'pending'; });
        return action === 'attack' ? 'Registered as an attacker.' : 'Defender request sent to the castle owner.';
    }

    enlistBots(clan, memberIds, parties, engineers, reserve = [], { partyRoles, door, useGolem, reinforcements } = {}) {
        if (this.state.owner === clan.id || this.state.registrations[clan.id] || this.state.botAttacks?.[clan.id]
            || this.clock() >= this.state.startsAt - this.config.applicationLead || this.runtime.castleFor(clan.id)
            || this.runtime.botAttackFor?.(clan.id)
            || clan.level < Rules.MIN_CLAN_LEVEL || !memberIds.includes(clan.leaderId)) return false;
        const camp = this.findBotCamp();
        if (!camp) return false;
        this.revise(next => {
            next.registrations[clan.id] = 'attacker';
            const attack = { clanId: clan.id, leaderId: clan.leaderId, memberIds, parties, engineers, reserve, camp };
            if (reinforcements?.length) attack.reinforcements = reinforcements;
            if (partyRoles) attack.partyRoles = partyRoles;
            if (door) Object.assign(attack, { door, useGolem });
            (next.botAttacks ??= {})[clan.id] = attack;
        });
        return true;
    }

    findBotCamp(excludeClanId) {
        const origin = require('./BotSiegeProfiles').profileFor(this.definition.id)?.camp;
        if (!origin) return null;
        const occupied = Object.entries(this.state.botAttacks || {}).filter(([id]) => Number(id) !== excludeClanId)
            .map(([, attack]) => attack.camp || origin);
        // The player clan has no bot attack record; its rally point still belongs to it.
        for (const [id, side] of Object.entries(this.state.registrations || {})) {
            if (side === 'attacker' && !this.state.botAttacks?.[id]) occupied.push(this.state.battle?.flags[id]?.position || origin);
        }
        const geo = invoke('GameServer/Geodata/GeodataEngine');
        const { battlefield, headquartersField, noHeadquarters, castleGrounds } = this.definition;
        const radii = occupied.length ? [2560, 3200, 3840, 2240] : [0, 192, 384, 768, 1280, 1920, 2560];
        for (const radius of radii) {
            const directions = radius ? 64 : 1;
            for (let direction = 0; direction < directions; direction++) {
                const angle = direction * 2 * Math.PI / directions;
                const locX = origin.locX + Math.round(radius * Math.cos(angle));
                const locY = origin.locY + Math.round(radius * Math.sin(angle));
                const locZ = radius ? geo.getHeight(locX, locY, origin.locZ) : origin.locZ;
                const camp = radius ? { locX, locY, locZ } : origin;
                if (!contains(camp, battlefield) || headquartersField && !contains(camp, headquartersField)
                    || contains(camp, noHeadquarters || castleGrounds)
                    || occupied.some(site => distance(site, camp) < (radius >= 2560 ? 2400 : 2000))) continue;
                if (campGround(camp) && (!radius || geo.canWalkStraight(origin.locX, origin.locY, origin.locZ, locX, locY, locZ))) return camp;
            }
        }
        return null;
    }

    admitsCharacter(actor) {
        if (isPlayer(actor)) return true;
        if (!isBot(actor)) return false;
        const clanId = clanIdOf(actor);
        return Boolean(this.state.botAttacks?.[clanId]?.memberIds.includes(actor.fetchId())
            || clanId === this.state.owner && this.state.botGarrison?.clanId === clanId
                && this.clock() < this.state.botGarrison.until && this.state.botGarrison.parties?.some(party => party.includes(actor.fetchId()))
            || actor.session?.playerSiegeCastle === this.definition.id && this.playerSieges.get(clanId)?.sessions.has(actor.session));
    }

    setBotApproach(clanId, door, useGolem) {
        this.revise(({ botAttacks }) => {
            const botAttack = botAttacks[clanId];
            botAttack.door = door;
            if (useGolem === undefined) delete botAttack.useGolem;
            else botAttack.useGolem = useGolem;
        });
    }

    withdrawBots(clanId) {
        const attack = this.state.botAttacks?.[clanId];
        if (!attack) return;
        const flag = [...this.objects].find(npc => npc.siegeType === 'flag' && npc.siegeKey === attack.clanId);
        this.revise(next => {
            delete next.registrations[attack.clanId];
            delete next.botAttacks[clanId];
            if (next.battle) {
                delete next.battle.flags[clanId];
                next.battle.formerOwners = next.battle.formerOwners.filter(id => id !== clanId);
            }
        });
        this.dismissBotSiegeSummons(attack);
        this.flagReinforcements.delete(clanId);
        if (flag) this.discard(flag);
        this.tick();
    }

    spawn(id, coords, type, key, overrides) {
        return this.spawnTemplate(npcTemplate(id, overrides), coords, type, key);
    }

    spawnTemplate(template, coords, type, key) {
        const metadata = { siegeType: type, siegeKey: key, siegeCastleId: this.definition.id };
        const npc = invoke('GameServer/World/Generics/SpawnNpcs').spawnChildNpc(this.world,
            template, coords, metadata);
        this.objects.add(npc);
        return npc;
    }

    spawnGuard(slot) {
        const [key, id, locX, locY, locZ, head] = slot;
        const template = npcTemplate(id, { template: { hostile: true } });
        if (key < 0) require('../Events/SevenSigns').mercenary(template);
        const guard = this.spawnTemplate(template, { locX, locY, locZ, head }, 'guard', key);
        guard.siegeStationary = key < 0 && id >= 12301 && id <= 12305;
        guard.siegeHealSkill = invoke('GameServer/Npc/NpcSkills').forNpc(guard).find(skill => skill.fetchSelfId() === 4027);
        this.guards.set(key, guard);
    }

    previewMercenary({ npcId, ...coords }) {
        const npc = this.spawn(npcId, coords, 'mercenary-preview', 0, { template: { kind: 'Citizen', hostile: false } });
        npc.siegePreviewTimer = setTimeout(() => this.discard(npc), 3000);
        npc.siegePreviewTimer.unref?.();
    }

    spawnFlag(clanId, flag) {
        // Lisvus C4 uses Deco.flag_a with a collision height of 82 and a
        // spawn Z offset of 50. The rally and restart use the ground position.
        const coords = { ...flag.position, locZ: flag.position.locZ + 50 };
        const npc = this.spawn(HEADQUARTERS_TEMPLATE, coords, 'flag', clanId, { collision: { radius: 15, size: 82 } });
        npc.setHp(flag.hp);
    }

    engageBotHeadquarters() {
        if (!this.playerSieges.size && !Object.keys(this.state.botAttacks || {}).length) return;
        const Aggro = invoke('GameServer/Npc/NpcAggro');
        for (const flag of this.objects) {
            if (flag.siegeType !== 'flag' || !(this.state.botAttacks?.[flag.siegeKey] || this.playerSieges.has(flag.siegeKey))) continue;
            const { locX, locY } = position(flag);
            for (const guard of this.world.fetchNpcsInRadius(locX, locY, 1000)) {
                if (guard.siegeType === 'guard' && guard.siegeCastleId === this.definition.id
                    && Aggro.canEngage(guard, flag, this.clock())) guard.enterCombatState(NO_PACKETS, flag);
            }
        }
    }

    updateBarriers() {
        Barriers.setClosed(this.definition.id, new Set([...this.doors.values()].filter(door => !door.siegeOpen).map(door => door.siegeKey)));
    }

    replaceDoors() {
        for (const def of this.definition.doors) {
            let door = this.doors.get(def.id);
            const maxHp = this.state.battle?.captured ? Math.floor(def.hp / 2) : def.hp;
            const hp = this.state.battle?.doors[def.id] ?? maxHp;
            if (!door) {
                door = this.spawn(DOOR_TEMPLATE, def.position, 'door', def.id, {
                    template: { kind: 'Monster', level: 1, hostile: false, name: def.group === 'wall' ? 'Castle Wall' : 'Castle Gate' },
                    vitals: { maxHp: def.hp, revHp: 0 },
                    stats: { pDef: def.pDef, mDef: def.mDef }
                });
                door.siegeDoor = def;
                this.doors.set(def.id, door);
            }
            door.setHp(hp);
            delete door.siegeLastHitAt;
            door.state.setDead(hp <= 0);
            const open = this.active() ? this.state.battle.openGates?.[def.id]
                : !this.state.owner || def.invulnerable || def.defaultOpen;
            door.siegeOpen = hp <= 0 || Boolean(open);
            door.siegeRevision = (door.siegeRevision || 0) + 1;
        }
        this.updateBarriers();
        this.publishDoors();
    }

    rebuildBattle() {
        require('./CastleServices').clearMercenaryTickets(this);
        const battle = this.state.battle;
        this.replaceDoors();
        for (const { npcId, position } of this.definition.artifacts) {
            this.artifacts.add(this.spawn(npcId, position, 'artifact', npcId));
        }
        for (const tower of this.definition.towers) {
            const hp = battle.towers[tower.id] ?? 5000;
            if (!hp) continue;
            const npc = this.spawn(tower.npcId || 12314, tower.position, 'tower', tower.id, {
                template: { kind: 'Monster', hostile: false },
                vitals: { maxHp: 5000, revHp: 0 }
            });
            npc.setHp(hp);
        }
        for (const [id, flag] of Object.entries(battle.flags)) {
            if (flag.hp > 0) this.spawnFlag(Number(id), flag);
        }
        this.refreshGuards();
    }

    refreshGuards() {
        let battle = this.state.battle;
        if (!battle) return;
        if (this.state.owner) {
            if (battle.captured) return;
            if (battle.garrisonFee === undefined || battle.garrisonFee === 0) {
                // One contract hires the castle's native roster for this siege.
                const fee = Math.min(...this.definition.residence.mercenaries.map(([, price]) => price));
                const hired = this.store.hireCastleGarrison(this.definition.id, this.state.startsAt, fee, this.clock());
                if (hired) {
                    this.state = hired;
                    battle = hired.battle;
                }
            }
            for (const [index, mercenary] of (this.state.residence?.mercenaries || []).entries()) {
                const key = -1 - index;
                if (this.guards.has(key) || Object.hasOwn(battle.deadGuards, key)) continue;
                const { npcId, locX, locY, locZ, head } = mercenary;
                this.spawnGuard([key, npcId, locX, locY, locZ, head]);
            }
            if (!battle.garrisonFee) return;
        }
        const respawning = [];
        for (const slot of this.definition.guards) {
            const [key, , x, y, z] = slot;
            if (this.guards.has(key)) continue;
            const returnAt = battle.deadGuards[key];
            if (returnAt !== undefined) {
                if (!returnAt || returnAt > this.clock() || battle.towers[this.guardTower(x, y, z)] === 0) continue;
                respawning.push(slot);
            } else {
                this.spawnGuard(slot);
            }
        }
        if (respawning.length) {
            this.revise(next => {
                for (const [id] of respawning) delete next.battle.deadGuards[id];
            });
            respawning.forEach(slot => this.spawnGuard(slot));
        }
    }

    guardTower(x, y, z) {
        const coords = { locX: x, locY: y, locZ: z };
        return this.definition.lifeTowers.reduce((nearest, tower) => distance(coords, tower.position) < distance(coords, nearest.position)
            ? tower : nearest).id;
    }

    discard(npc) {
        if (!npc) return;
        clearTimeout(npc.siegePreviewTimer);
        npc.siegeRemoved = true;
        this.objects.delete(npc);
        invoke('GameServer/World/Generics/SpawnNpcs').despawnQuestNpc(this.world, npc, NO_PACKETS);
    }

    clearBattleObjects() {
        this.massAt = 0;
        require('./CastleServices').clearMercenaryTickets(this);
        this.flagReinforcements.clear();
        for (const npc of this.objects) {
            if (['herald', 'doorman', 'door', 'service'].includes(npc.siegeType)) continue;
            this.discard(npc);
        }
        this.guards.clear();
        this.artifacts.clear();
        for (const summon of this.summons) {
            const owner = summon.ownerSession?.actor;
            if (owner?.summon === summon) invoke('GameServer/Npc/SummonControl').unsummon(summon.ownerSession, owner, summon);
        }
        this.summons.clear();
    }

    dismissBotSiegeSummons(attack) {
        for (const summon of this.summons) {
            const session = summon.ownerSession;
            const owner = session?.actor;
            if (!isBot(owner) || owner.summon !== summon || clanIdOf(owner) !== attack.clanId
                || !attack.memberIds.includes(owner.fetchId())) continue;
            this.summons.delete(summon);
            invoke('GameServer/Npc/SummonControl').unsummon(session, owner, summon);
        }
    }

    notify(message) {
        for (const session of this.world.user?.sessions || []) {
            this.runtime.syncRelation(session, session.actor);
            if (isPlayer(session.actor)) session.dataSendToMe(packets().speak(session.actor, { kind: 0, text: message }));
        }
    }

    evictInside(allowed, destination = () => Rules.exitRestart(this.definition)) {
        for (const session of this.world.user?.sessions || []) {
            const actor = session.actor;
            if (!isCharacter(actor) || !actor.fetchIsOnline?.()) continue;
            const here = position(actor);
            // The raised defender teleport platform can be outside castleGrounds.
            if ((!contains(here, this.definition.castleGrounds) && !contains(here, this.definition.residence.mass.bounds))
                || allowed(actor)) continue;
            invoke(path.actor).teleportTo(session, actor, destination(actor), {
                immediate: true, allowDead: true, followCompanions: false
            });
        }
    }

    tick() {
        const now = this.clock();
        const state = this.state;
        if (state.owner && !clanService().findById(state.owner)) {
            this.revise(next => { next.owner = 0; delete next.residence; });
            require('./CastleServices').clearMercenaryTickets(this);
            if (!state.battle) this.replaceDoors();
        }
        if (now >= state.endsAt || state.battle && !this.hasAttackers(this.state)) {
            this.commit(this.finish(now));
            if (state.battle) {
                this.clearBattleObjects();
                this.replaceDoors();
                this.notify(`${this.definition.name} Castle siege has ended.`);
                this.evictInside(actor => this.state.owner > 0 && clanIdOf(actor) === this.state.owner);
            }
        } else if (now >= state.startsAt && !state.battle) {
            if (!this.hasAttackers(this.state)) {
                this.commit(Rules.nextState(this.state, now, this.config));
            } else {
                this.revise(next => { next.battle = Rules.freshBattle(next.owner); });
                this.rebuildBattle();
                this.evictInside(actor => side(this.state, clanIdOf(actor)) === 'defender');
                this.notify(`${this.definition.name} Castle siege has begun.`);
            }
        } else if (state.battle) {
            this.refreshGuards();
            this.engageBotHeadquarters();
        }
        require('./CastleServices').tick(this, now);
        require('./CastleManor').tick(this, now);
        require('./CastleFinance').review(this, now);
    }

    syncDoors(session, actor, force = false) {
        if (!isPlayer(actor)) return;
        const canAttack = this.participant(actor) === 'attacker';
        const near = invoke('GameServer/World/WorldConstants').inClientView;
        session.siegeDoorVersions ??= new WeakMap();
        let versions = session.siegeDoorVersions.get(this);
        if (!versions) {
            versions = new Map();
            session.siegeDoorVersions.set(this, versions);
        }
        for (const door of this.doors.values()) {
            const def = door.siegeDoor;
            if (!near(actor.fetchLocX(), actor.fetchLocY(), def.position.locX, def.position.locY)) continue;
            const attackable = canAttack && !door.siegeOpen && !def.invulnerable;
            const revision = door.siegeRevision * 2 + Number(attackable);
            if (!force && versions.get(def.id) === revision) continue;
            for (const packet of doorPackets({ ...def, objectId: door.fetchId(), open: door.siegeOpen,
                attackable, maxHp: def.hp, hp: door.fetchHp() })) session.dataSendToMe(packet);
            versions.set(def.id, revision);
        }
    }

    publishDoors() {
        for (const session of this.world.user?.sessions || []) this.syncDoors(session, session.actor);
    }

    isBreached(group) {
        return this.definition.doors.some(door => door.group === group && !door.interior && this.doors.get(door.id)?.siegeOpen);
    }

    innerBreachedFor(artifactId) {
        const doors = this.definition.artifacts.find(artifact => artifact.npcId === artifactId)?.requiredDoors;
        return doors ? doors.some(id => this.doors.get(id)?.siegeOpen) : this.isBreached('inner');
    }

    participant(actor) {
        if (!this.active() || !this.admitsCharacter(actor) || !contains(position(actor), this.definition.battlefield)) return null;
        const clanId = clanIdOf(actor);
        const role = side(this.state, clanId);
        return role === 'attacker' && this.ownsAnotherCastle(clanId) ? null : role;
    }

    ownsAnotherCastle(clanId) {
        const castleId = this.runtime.castleFor(clanId);
        return castleId !== 0 && castleId !== this.definition.id;
    }

    isAttacker(clanId, state = this.state) {
        return side(state, clanId) === 'attacker' && !this.ownsAnotherCastle(clanId);
    }

    commandSide(clanId) {
        if (side(this.state, clanId) === 'defender') return 'defender';
        return this.isAttacker(clanId) ? 'attacker' : null;
    }

    attackingClans(state = this.state) {
        const clans = new Set([...Object.keys(state.registrations).map(Number), ...(state.battle?.formerOwners || [])]);
        return [...clans].filter(id => this.isAttacker(id, state));
    }

    hasAttackers(state) {
        return this.attackingClans(state).some(id => clanService().findById(id));
    }

    canEnterInterior(actor) {
        const clanId = clanIdOf(actor);
        const role = this.participant(actor);
        return role === 'defender' || role === 'attacker' && this.state.battle.interiorEntrants?.[actor.fetchId()] === clanId;
    }

    admitEntry(actor, from, segment) {
        if (!this.admitsCharacter(actor)) return false;
        const clanId = clanIdOf(actor);
        const role = side(this.state, clanId);
        if (role === 'defender') return true;
        if (actor.session?.characterLeaving || role !== 'attacker' || this.ownsAnotherCastle(clanId) ||
            !contains(from, this.definition.battlefield) || !this.outerBreached() ||
            !invoke('GameServer/Geodata/GeodataEngine').canWalkStraight(...segment)) return false;
        if (this.state.battle.interiorEntrants?.[actor.fetchId()] !== clanId) {
            this.revise(next => {
                next.battle.interiorEntrants ??= {};
                next.battle.interiorEntrants[actor.fetchId()] = clanId;
            });
        }
        return true;
    }

    outerBreached() {
        return this.isBreached('outer') || this.isBreached('wall');
    }

    castFailure(actor, target, skill) {
        const id = Number(skill.fetchSelfId?.());
        if (![Rules.SEAL, Rules.HEADQUARTERS, ...Rules.SIEGE_SUMMONS].includes(id)) return null;
        if (this.participant(actor) !== 'attacker') return 'Only registered attackers on an active siege battlefield may use this skill.';
        const clanId = clanIdOf(actor);
        if (id !== Rules.HEADQUARTERS && isBot(actor) && this.state.botAttacks?.[clanId]
            && Rules.rivalHeadquarters(this.state, clanId).length) return 'Destroy the rival headquarters first.';
        if (Rules.SIEGE_SUMMONS.includes(id)) return null;
        const clan = charLeader(actor);
        if (!clan || Number(clan.level) < Rules.MIN_CLAN_LEVEL) return 'Only the clan leader of a level 4 or higher clan may use this skill.';
        if (id === Rules.HEADQUARTERS) {
            if (this.state.battle.flags[clan.id]) return 'Your clan has already placed its headquarters.';
            const site = position(actor);
            const { headquartersField, noHeadquarters, castleGrounds } = this.definition;
            if (headquartersField && !contains(site, headquartersField)) return 'Place headquarters within the siege grounds.';
            if (contains(site, noHeadquarters || castleGrounds)) return 'Place headquarters outside the castle walls.';
            if (require('../Actor/Generics/UnderwaterCheck').inWaterZone(site.locX, site.locY, site.locZ))
                return 'Place headquarters on dry ground.';
            if (isBot(actor) && !campGround(site)) return 'Find dry, level ground for the headquarters.';
            return null;
        }
        if (!this.artifacts.has(target) || distance(position(actor), position(target)) > 120
            || !invoke('GameServer/Geodata/GeodataEngine').hasLineOfSight(actor.fetchLocX(), actor.fetchLocY(), actor.fetchLocZ(),
                target.fetchLocX(), target.fetchLocY(), target.fetchLocZ())) return 'Select and approach the castle artifact.';
        if (!this.outerBreached()) return 'The outer defenses must be breached first.';
        if (!this.innerBreachedFor(target.siegeKey))
            return 'Break through the inner gate first.';
        if (isBot(actor) && this.state.botAttacks?.[clan.id]) {
            const { openedApproach, towerIntact } = require('./BotAttackPlan');
            const route = openedApproach(this);
            if (!route || route.towers.some(tower => towerIntact(this, tower)))
                return 'Destroy the life towers along the assault route first.';
        }
        if (this.state.battle.seals?.[target.siegeKey] === clan.id) return 'Your clan has already sealed this artifact.';
        return null;
    }

    buildHeadquarters(session, actor, skill, admit, onPlaced) {
        const startsAt = this.state.startsAt;
        const takeover = this.state.battle?.takeover;
        const selfId = Number(skill.fetchItemConsumeId());
        const count = Number(skill.fetchItemConsumeCount());
        return this.store.placeCastleHeadquarters(this.definition.id, actor.fetchId(), () => {
            if (!this.runtime.isCurrent(this) || this.state.startsAt !== startsAt || this.state.battle?.takeover !== takeover || !admit())
                return 'The headquarters cast was interrupted.';
            const failure = this.castFailure(actor, actor, skill);
            if (failure) return failure;
            const item = actor.backpack.fetchItemFromSelfId(selfId);
            const amount = item?.fetchAmount();
            if (!item || item.fetchPetLocked?.() || item.fetchEquipped?.() || !(count > 0 && amount >= count))
                return 'Not enough required items.';

            const clanId = clanIdOf(actor);
            const flag = { position: position(actor), hp: npcTemplate(HEADQUARTERS_TEMPLATE).vitals.maxHp };
            const state = structuredClone(this.state);
            state.battle.flags[clanId] = flag;
            return {
                itemId: item.fetchId(), selfId, amount, count, state,
                publish: () => {
                    this.state = state;
                    actor.backpack.deleteItem(session, item.fetchId(), count, undefined, null, { alreadyPersisted: true });
                    this.spawnFlag(clanId, flag);
                    onPlaced();
                }
            };
        });
    }

    capture(actor, target) {
        if (!this.artifacts.has(target) || this.participant(actor) !== 'attacker') return false;
        const clanId = clanIdOf(actor);
        const previousOwner = this.state.owner;
        const next = structuredClone(this.state);
        const battle = next.battle;
        if (this.definition.artifacts.length > 1) {
            battle.seals ??= {};
            battle.seals[target.siegeKey] = clanId;
            if (!this.definition.artifacts.every(altar => battle.seals[altar.npcId] === clanId)) {
                this.commit(next, clanId);
                this.notify(`${clanService().findById(clanId)?.name || 'A clan'} has sealed ${target.fetchName()}.`);
                return true;
            }
            battle.seals = {};
        }
        next.owner = clanId;
        if (next.residence) {
            delete next.residence.functions;
            delete next.residence.mercenaries;
            delete next.residence.botFinance;
        }
        if (previousOwner && !battle.formerOwners.includes(previousOwner)) battle.formerOwners.push(previousOwner);
        for (const id of Object.keys(next.playerPlans || {}).map(Number)) {
            if (side(next, id) !== side(this.state, id)) delete next.playerPlans[id];
        }
        battle.captured = true;
        battle.takeover = (battle.takeover || 0) + 1;
        delete battle.lastFallenFlag;
        battle.interiorEntrants = {};
        delete battle.flags[clanId];
        battle.doors = {};
        delete battle.openGates;
        battle.towers = {};
        // A first conquest is decided as soon as there is no clan left to contest it.
        const uncontested = !previousOwner && !this.hasAttackers(next);
        const now = this.clock();
        const garrison = next.botGarrison;
        if (previousOwner && garrison?.clanId === previousOwner && garrison.until === next.endsAt
            && !next.botAttacks?.[previousOwner]) {
            const clan = clanService().findById(previousOwner);
            const parties = garrison.parties;
            const memberIds = parties.flat();
            if (clan && memberIds.includes(clan.leaderId)) {
                const life = invoke('GameServer/Bot/Population/BotLifeState');
                const members = memberIds.map(id => life.cachedState(id)).filter(Boolean);
                const { siegeSkill, campGuard } = require('./BotAttackPlan');
                const engineers = members.filter(siegeSkill).slice(0, 2).map(member => member.characterId);
                // In a duel the victor's field camp is free. With a third clan
                // still in play the victor can become an attacker again, too.
                const vacatedCamp = this.state.battle.flags[clanId]?.position || next.botAttacks?.[clanId]?.camp;
                const contested = this.attackingClans(next).some(id => id !== previousOwner);
                const camp = (contested && this.findBotCamp()) || vacatedCamp || this.findBotCamp(clanId);
                (next.botAttacks ??= {})[previousOwner] = { clanId: previousOwner, leaderId: clan.leaderId,
                    parties, memberIds, engineers, reserve: campGuard(members, clan.leaderId, engineers), camp };
            }
        }
        delete next.botGarrison;
        const attack = next.botAttacks?.[clanId];
        if (attack && !uncontested) next.botGarrison = { clanId, parties: attack.parties, until: next.endsAt };
        this.commit(uncontested ? this.finish(now, next) : next, clanId);
        this.clearBattleObjects();
        if (uncontested) this.replaceDoors();
        else this.rebuildBattle();
        this.evictInside(member => side(this.state, clanIdOf(member)) === 'defender', member =>
            this.state.battle?.flags[clanIdOf(member)]?.hp > 0
                ? this.state.battle.flags[clanIdOf(member)].position : Rules.exitRestart(this.definition));
        this.notify(`${clanService().findById(clanId)?.name || 'A clan'} has captured ${this.definition.name} Castle.`);
        this.refreshClanInfo(previousOwner, clanId);
        return true;
    }

    finish(now, state = this.state) {
        const next = Rules.nextState(state, now, this.config);
        if (state.battle && next.residence) delete next.residence.mercenaries;
        const attack = state.botAttacks?.[state.owner];
        if (attack) next.botGarrison = { clanId: state.owner, parties: attack.parties, until: now + 10 * 60000 };
        return next;
    }

    refreshClanInfo(...ids) {
        for (const session of this.world.user?.sessions || []) {
            if (isPlayer(session.actor) && ids.includes(clanIdOf(session.actor))) {
                const clan = clanService().findById(clanIdOf(session.actor));
                if (clan) session.dataSendToMe(packets().pledgeShowInfoUpdate(clan));
            }
        }
    }

    changeGates(actor, group, open) {
        if (!['outer', 'inner'].includes(group) || !charLeader(actor)) return false;
        return this.changeDoors(actor, this.definition.doors.filter(door =>
            door.group === group || group === 'inner' && door.group === 'service').map(door => door.id), open);
    }

    changeDoors(actor, ids, open) {
        if (!isPlayer(actor) || !this.state.owner || this.state.owner !== clanIdOf(actor)
            || this.active() && (actor.isDead() || !this.admitsCharacter(actor))) return false;
        const selected = new Set(ids);
        const gates = [...this.doors.values()].filter(door => selected.has(door.siegeKey)
            && door.siegeDoor.group !== 'wall' && !door.siegeDoor.invulnerable && !door.isDead());
        if (!gates.length) return false;
        if (gates.every(door => door.siegeOpen === open)) return true;
        if (this.active()) this.revise(next => {
            const opened = next.battle.openGates ??= {};
            for (const door of gates) {
                if (open) opened[door.siegeKey] = true;
                else delete opened[door.siegeKey];
            }
        });
        for (const door of gates) {
            door.siegeOpen = open;
            door.siegeRevision++;
        }
        this.updateBarriers();
        this.publishDoors();
        return true;
    }

    hitStructure(target, damage, attacker = 0) {
        if (target.siegeType === 'door' && damage > 0) {
            const strife = require('../Events/SevenSigns').strife();
            if (strife) damage = Math.max(1, Math.round(damage / (strife === 2 ? 1.1 : 0.8)));
        }
        const hp = Math.max(0, target.fetchHp() - damage);
        const opensOuter = target.siegeType === 'door' && ['wall', 'outer'].includes(target.siegeDoor.group)
            && !target.siegeDoor.interior && hp === 0 && !this.outerBreached();
        this.revise(next => {
            if (target.siegeType === 'door') next.battle.doors[target.siegeKey] = hp;
            if (target.siegeType === 'tower') next.battle.towers[target.siegeKey] = hp;
            if (target.siegeType === 'flag') {
                next.battle.flags[target.siegeKey].hp = hp;
                if (!hp) next.battle.lastFallenFlag = target.siegeKey;
            }
        }, target.siegeType !== 'flag' && damage > 0 ? attacker : 0);
        target.setHp(hp);
        if (damage > 0 && (target.siegeType === 'flag' || target.siegeType === 'door')) target.siegeLastHitAt = this.clock();
        if (target.siegeType === 'door') {
            target.state.setDead(hp <= 0);
            if (!hp) {
                target.siegeOpen = true;
                this.updateBarriers();
            }
            target.siegeRevision++;
            this.publishDoors();
            if (opensOuter) for (const attack of Object.values(this.state.botAttacks || {})) this.dismissBotSiegeSummons(attack);
        } else {
            target.broadcastVitals();
            if (!hp) {
                target.state.setDead(true);
                this.discard(target);
            }
        }
        return true;
    }

    guardDied(npc, session, attacker = 0) {
        const slot = this.definition.guards.find(guard => guard[0] === npc.siegeKey);
        if (this.active()) this.revise(next => {
            next.battle.deadGuards[npc.siegeKey] = slot?.[6] > 0 ? this.clock() + slot[6] * 1000 : 0;
        }, attacker);
        this.guards.delete(npc.siegeKey);
        npc.state.setDead(true);
        session?.dataSendToMeAndOthers?.(packets().die(npc.fetchId()), npc);
        this.discard(npc);
        return true;
    }
}

module.exports = { CastleSiege, clanIdOf, isCharacter, isBot, isPlayer };
