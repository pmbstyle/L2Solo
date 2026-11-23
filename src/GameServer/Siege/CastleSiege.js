const Rules = require('./Rules');
const Barriers = require('./Barriers');
const { position, contains, distance, side } = Rules;
const doorPackets = require('../Network/DoorPackets');
const NO_PACKETS = { dataSendToMe() {}, dataSendToMeAndOthers() {} };
const DOOR_TEMPLATE = 12314;

function charLeader(actor) {
    if (!isPlayer(actor)) return null;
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
        stats: { ...base.stats, ...overrides.stats }
    };
}

const clanService = () => invoke('GameServer/Clan/ClanService');
const packets = () => invoke('GameServer/Network/Response');
const clanIdOf = actor => Number(actor?.fetchClanId?.() || 0);
const isPlayer = actor => !!actor && !actor.fetchKind && !actor.session?.botSession
    && !String(actor.session?.accountId || '').startsWith('bot_');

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
        this.doors = new Map();
        this.summons = new Set();
        this.artifacts = new Set();
        this.state = store.loadCastleSiege(definition.id);
        if (!this.state) this.commit(Rules.firstState(clock(), config));
    }

    start() {
        const { herald, doormen = [] } = this.definition;
        this.spawn(herald.npcId, herald.position, 'herald', 0, {
            template: { title: 'Castle Messenger', kind: 'Citizen' }
        });
        for (const doorman of doormen) this.spawn(doorman.npcId, doorman.position, 'doorman', doorman.group, {
            template: { kind: 'Citizen' }
        });
        if (this.active()) this.rebuildBattle();
        else this.replaceDoors();
        this.tick();
    }

    stop() {
        this.clearBattleObjects();
        for (const npc of this.objects) this.discard(npc);
        Barriers.setClosed(this.definition.id, new Set());
    }

    active() {
        return !!this.state.battle && this.clock() < this.state.endsAt;
    }

    status() {
        return {
            ...structuredClone(this.state),
            active: this.active(),
            registrationClosesAt: this.state.startsAt - this.config.applicationLead,
            registrationOpen: this.clock() < this.state.startsAt - this.config.applicationLead
        };
    }

    commit(next) {
        this.store.saveCastleSiege(this.definition.id, next);
        this.state = next;
    }

    revise(fn) {
        const next = structuredClone(this.state);
        fn(next);
        this.commit(next);
    }

    apply(actor, action, targetId = 0) {
        this.tick();
        const clan = charLeader(actor);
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

    spawn(id, coords, type, key, overrides) {
        const metadata = { siegeType: type, siegeKey: key, siegeCastleId: this.definition.id };
        const npc = invoke('GameServer/World/Generics/SpawnNpcs').spawnChildNpc(this.world,
            npcTemplate(id, overrides), coords, metadata);
        this.objects.add(npc);
        return npc;
    }

    spawnGuard(slot) {
        const [key, id, locX, locY, locZ, head] = slot;
        const guard = this.spawn(id, { locX, locY, locZ, head }, 'guard', key, { template: { hostile: true } });
        guard.siegeHealSkill = invoke('GameServer/Npc/NpcSkills').forNpc(guard).find(skill => skill.fetchSelfId() === 4027);
        this.guards.set(key, guard);
    }

    spawnFlag(clanId, flag) {
        const npc = this.spawn(12024, flag.position, 'flag', clanId);
        npc.setHp(flag.hp);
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
            door.state.setDead(hp <= 0);
            door.siegeOpen = hp <= 0 || !this.active() &&
                (!this.state.owner || def.invulnerable === true || def.defaultOpen === true);
            door.siegeRevision = (door.siegeRevision || 0) + 1;
        }
        this.updateBarriers();
        this.publishDoors();
    }

    rebuildBattle() {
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
        const battle = this.state.battle;
        if (this.state.owner || !battle) return;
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
        npc.siegeRemoved = true;
        this.objects.delete(npc);
        invoke('GameServer/World/Generics/SpawnNpcs').despawnQuestNpc(this.world, npc, NO_PACKETS);
    }

    clearBattleObjects() {
        for (const npc of this.objects) {
            if (['herald', 'doorman', 'door'].includes(npc.siegeType)) continue;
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

    notify(message) {
        for (const session of this.world.user?.sessions || []) {
            if (!isPlayer(session.actor)) continue;
            this.runtime.syncRelation(session, session.actor);
            session.dataSendToMe(packets().speak(session.actor, { kind: 0, text: message }));
        }
    }

    evictInside(allowed) {
        for (const session of this.world.user?.sessions || []) {
            const actor = session.actor;
            if (!isPlayer(actor) || !actor.fetchIsOnline?.() || !contains(position(actor), this.definition.castleGrounds) || allowed(actor)) continue;
            invoke(path.actor).teleportTo(session, actor, Rules.exitRestart(this.definition), { immediate: true, allowDead: true });
        }
    }

    tick() {
        const now = this.clock();
        const state = this.state;
        if (state.owner && !clanService().findById(state.owner)) {
            this.revise(next => { next.owner = 0; });
            if (!state.battle) this.replaceDoors();
        }
        if (now >= state.endsAt || state.battle && !this.hasAttackers(this.state)) {
            this.commit(Rules.nextState(this.state, now, this.config));
            if (state.battle) {
                this.clearBattleObjects();
                this.replaceDoors();
                this.notify(`${this.definition.name} Castle siege has ended.`);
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
        }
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
        return this.definition.doors.some(door => door.group === group && !door.interior && this.doors.get(door.id)?.fetchHp() <= 0);
    }

    participant(actor) {
        if (!this.active() || !isPlayer(actor) || !contains(position(actor), this.definition.battlefield)) return null;
        const clanId = clanIdOf(actor);
        const role = side(this.state, clanId);
        return role === 'attacker' && this.ownsAnotherCastle(clanId) ? null : role;
    }

    ownsAnotherCastle(clanId) {
        const castleId = this.runtime.castleFor(clanId);
        return castleId !== 0 && castleId !== this.definition.id;
    }

    hasAttackers(state) {
        const clans = [...Object.keys(state.registrations).map(Number), ...(state.battle?.formerOwners || [])];
        return clans.some(id => side(state, id) === 'attacker' && !this.ownsAnotherCastle(id) && clanService().findById(id));
    }

    canEnterInterior(actor) {
        const clanId = clanIdOf(actor);
        const role = this.participant(actor);
        return role === 'defender' || role === 'attacker' && this.state.battle.interiorEntrants?.[actor.fetchId()] === clanId;
    }

    admitEntry(actor, from, segment) {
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
        if (Rules.SIEGE_SUMMONS.includes(id)) return null;
        const clan = charLeader(actor);
        if (!clan || Number(clan.level) < Rules.MIN_CLAN_LEVEL) return 'Only the clan leader of a level 4 or higher clan may use this skill.';
        if (id === Rules.HEADQUARTERS) {
            if (this.state.battle.flags[clan.id]) return 'Your clan has already placed its headquarters.';
            if (contains(position(actor), this.definition.castleGrounds)) return 'Place headquarters outside the castle walls.';
            return null;
        }
        if (!this.artifacts.has(target) || distance(position(actor), position(target)) > 120
            || !invoke('GameServer/Geodata/GeodataEngine').hasLineOfSight(actor.fetchLocX(), actor.fetchLocY(), actor.fetchLocZ(),
                target.fetchLocX(), target.fetchLocY(), target.fetchLocZ())) return 'Select and approach the castle artifact.';
        if (!this.outerBreached()) return 'The outer defenses must be breached first.';
        const requiredDoors = this.definition.artifacts.find(artifact => artifact.npcId === target.siegeKey)?.requiredDoors;
        if (requiredDoors ? !requiredDoors.some(id => this.doors.get(id)?.fetchHp() <= 0) : !this.isBreached('inner'))
            return 'Break through the inner gate first.';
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
            const flag = { position: position(actor), hp: 100000 };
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
                this.commit(next);
                this.notify(`${clanService().findById(clanId)?.name || 'A clan'} has sealed ${target.fetchName()}.`);
                return true;
            }
            battle.seals = {};
        }
        next.owner = clanId;
        if (previousOwner && !battle.formerOwners.includes(previousOwner)) battle.formerOwners.push(previousOwner);
        battle.captured = true;
        battle.takeover = (battle.takeover || 0) + 1;
        battle.interiorEntrants = {};
        if (battle.flags[clanId]) battle.flags[clanId].hp = 0;
        battle.doors = {};
        battle.towers = {};
        // A first conquest is decided as soon as there is no clan left to contest it.
        const uncontested = !previousOwner && !this.hasAttackers(next);
        this.commit(uncontested ? Rules.nextState(next, this.clock(), this.config) : next);
        this.clearBattleObjects();
        if (uncontested) this.replaceDoors();
        else this.rebuildBattle();
        this.evictInside(member => side(this.state, clanIdOf(member)) === 'defender');
        this.notify(`${clanService().findById(clanId)?.name || 'A clan'} has captured ${this.definition.name} Castle.`);
        this.refreshClanInfo(previousOwner, clanId);
        return true;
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
        if (this.active() || !['outer', 'inner'].includes(group)
            || !charLeader(actor) || this.state.owner !== clanIdOf(actor)) return false;
        for (const door of this.doors.values()) {
            const doorGroup = door.siegeDoor.group;
            const controlled = doorGroup === group || group === 'inner' && doorGroup === 'service';
            if (!controlled || door.siegeOpen === open) continue;
            door.siegeOpen = open;
            door.siegeRevision++;
        }
        this.updateBarriers();
        this.publishDoors();
        return true;
    }

    hitStructure(target, damage) {
        const hp = Math.max(0, target.fetchHp() - damage);
        this.revise(next => {
            if (target.siegeType === 'door') next.battle.doors[target.siegeKey] = hp;
            if (target.siegeType === 'tower') next.battle.towers[target.siegeKey] = hp;
            if (target.siegeType === 'flag') next.battle.flags[target.siegeKey].hp = hp;
        });
        target.setHp(hp);
        if (target.siegeType === 'door') {
            target.state.setDead(hp <= 0);
            if (!hp) {
                target.siegeOpen = true;
                this.updateBarriers();
            }
            target.siegeRevision++;
            this.publishDoors();
        } else {
            target.broadcastVitals();
            if (!hp) {
                target.state.setDead(true);
                this.discard(target);
            }
        }
        return true;
    }

    guardDied(npc, session) {
        const slot = this.definition.guards.find(guard => guard[0] === npc.siegeKey);
        if (this.active()) this.revise(next => {
            next.battle.deadGuards[npc.siegeKey] = slot[6] > 0 ? this.clock() + slot[6] * 1000 : 0;
        });
        this.guards.delete(npc.siegeKey);
        npc.state.setDead(true);
        session?.dataSendToMeAndOthers?.(packets().die(npc.fetchId()), npc);
        this.discard(npc);
        return true;
    }
}

module.exports = { CastleSiege, clanIdOf, isPlayer };
