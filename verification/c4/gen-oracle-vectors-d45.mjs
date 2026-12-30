// D4 world/actor and D5 PvP/party oracle-vector builders.
//
// Expected values are independent reference formulas, pinned public data or the
// real pre-cutover JS (b7df731ac) replayed through loadPreCutover; they are
// never produced by calling Rust. crossCheckD45() replays the modules that are
// pure enough to load directly (NpcHate, NpcCombatChoice, GrandBossRules,
// GiranArena, UnderwaterCheck inWaterZone, TownGuard, PvpRules, Karma and the
// arena interaction/buff predicates) and records the remaining families as
// reference-formula or reference-data vectors.

import fs from "node:fs";
import path from "node:path";

const C = {
  geoEngine: "l2solo-js-geodata-engine",
  geoNative: "l2solo-js-geodata-native",
  geoRelease: "l2solo-data-geodata-release",
  geoVerified: "l2solo-rust-geodata-verified",
  geoLean: "l2solo-rust-geodata-lean",
  geoCore: "l2solo-rust-geodata-core",
  playerMoveDest: "l2solo-js-player-move-destination",
  gardenBarriers: "l2solo-js-garden-barriers",
  pathWorker: "l2solo-js-pathfinding-worker",
  moveToLocation: "l2solo-js-move-to-location",
  stopMove: "l2solo-js-stop-move",
  transitionRecovery: "l2solo-js-player-transition-recovery",
  underwater: "l2solo-js-underwater-check",
  npcAggro: "l2solo-js-npc-aggro",
  npcAggroRange: "l2solo-js-npc-aggro-range",
  npcHate: "l2solo-js-npc-hate",
  socialAggro: "l2solo-js-social-aggro",
  townGuard: "l2solo-js-town-guard",
  npcCombatChoice: "l2solo-js-npc-combat-choice",
  npcWander: "l2solo-js-npc-wander",
  select: "l2solo-js-select",
  attackRequest: "l2solo-js-attack-request",
  attackExec: "l2solo-js-attack-exec",
  spawnNpcs: "l2solo-js-spawn-npcs",
  removeNpc: "l2solo-js-remove-npc",
  npcDecay: "l2solo-js-npc-decay",
  dayNightSpawn: "l2solo-js-day-night-spawn",
  raidBossState: "l2solo-js-raid-boss-state",
  raidBossMinion: "l2solo-js-raid-boss-minion-manager",
  giranArena: "l2solo-js-giran-arena",
  pvpFlag: "l2solo-js-pvp-flag",
  arenaCombatRules: "l2solo-js-arena-combat-rules",
  arenaBuff: "l2solo-js-arena-buff-eligibility",
  summonPvp: "l2solo-js-summon-pvp",
  teleporterRefusal: "l2solo-js-teleporter-karma-refusal",
  enterWorld: "l2solo-js-enter-world",
  botLifeState: "l2solo-js-bot-life-state",
  siegeRules: "l2solo-js-siege-rules",
  siegeBarriers: "l2solo-js-siege-barriers",
  clanHallRuntime: "l2solo-js-clanhall-runtime",
  festival: "l2solo-js-seven-signs-festival",
  grandBossRules: "l2solo-js-grand-boss-rules",
  restartPoint: "l2solo-js-restart-point",
  lisvusRestart: "lisvus-request-restart-point",
  gameTime: "l2solo-js-game-time",
  responseIndex: "l2solo-js-response-index",
  pvpRules: "l2solo-js-pvp-rules",
  pvpFlagJs: "l2solo-js-pvp-flag",
  karmaJs: "l2solo-js-karma",
  receivedHit: "l2solo-js-received-hit",
  dieJs: "l2solo-js-die",
  reviveJs: "l2solo-js-revive",
  restartPointJs: "l2solo-js-restart-point",
  townRespawnJs: "l2solo-js-town-respawn",
  partyMath: "l2solo-js-party-math",
  npcDied: "l2solo-js-npc-died",
  castleServices: "l2solo-js-castle-services",
  siegeRuntime: "l2solo-js-siege-runtime",
  arenaDuelService: "l2solo-js-arena-duel-service",
  dataTownZones: "l2solo-data-town-zones",
  dataWaterZones: "l2solo-data-water-zones",
  dataGardenDoors: "l2solo-data-garden-doors",
  dataAggro: "l2solo-data-aggro-ranges",
  dataWander: "l2solo-data-wander-exclusions",
  dataSpawns: "l2solo-data-spawns",
  dataCastleServices: "l2solo-data-castle-services",
  dataGroupLeaderMinions: "l2solo-data-group-leader-minions",
  dataRaidBossMinions: "l2solo-data-raid-boss-minions",
  dataGrandBosses: "l2solo-data-grand-bosses",
  dataNpcs: "l2solo-js-npcs-data",
  rustWorldData: "l2solo-rust-world-data-rules",
  rustWorldTime: "l2solo-rust-world-time",
  rustCombat: "l2solo-rust-server-combat",
  rustNpcWorld: "l2solo-rust-server-npc-world",
  rustMovement: "l2solo-rust-server-movement",
  rustGeodataServer: "l2solo-rust-server-geodata",
  rustPvp: "l2solo-rust-server-pvp",
  rustParty: "l2solo-rust-server-party",
  rustInteraction: "l2solo-rust-server-interaction",
  rustSiege: "l2solo-rust-server-siege",
  rustTeleport: "l2solo-rust-server-teleport",
  rustClan: "l2solo-rust-server-clan",
  rustBotVisibility: "l2solo-rust-server-bot-visibility",
  rustDataLoader: "l2solo-rust-server-data-loader",
  rustMod: "l2solo-rust-server-mod",
  rustGeodataCore: "l2solo-rust-geodata-core",
  rustPlannerLean: "l2solo-rust-planner-lean",
  rustWishLean: "l2solo-rust-wish-lean",
  rustCombatLean: "l2solo-rust-combat-lean",
  rustPartyCore: "l2solo-rust-party-core",
  rustColdWorld: "l2solo-rust-cold-world",
  rustHotWorld: "l2solo-rust-hot-world",
  rustSiegeCatalog: "l2solo-rust-siege-catalog",
  rustC4RulesPvp: "l2solo-rust-c4-rules-pvp",
  rustBotTravel: "l2solo-rust-bot-travel",
  lisvusCharacterPvp: "lisvus-character-pvp",
  lisvusPlayable: "lisvus-playable-checkpvp",
  lisvusAttackableAi: "lisvus-attackable-ai",
  lisvusGuard: "lisvus-guard-instance",
  lisvusRelation: "lisvus-relation-changed",
  lisvusCommandChannel: "lisvus-command-channel",
  lisvusReqJoin: "lisvus-req-join-party",
  lisvusReqAnswer: "lisvus-req-answer-party",
  lisvusReqWithdraw: "lisvus-req-withdraw-party",
  lisvusReqOust: "lisvus-req-oust-party",
  lisvusReqChangeLeader: "lisvus-req-change-leader",
  lisvusReqMpcc: "lisvus-req-mpcc",
  lisvusRequestTimeout: "lisvus-request-timeout",
  lisvusRelationHandler: "lisvus-relation-party-handler",
  lisvusArenaZones: "lisvus-arena-zones",
  lisvusAltSettings: "lisvus-alt-settings",
  lisvusOtherProperties: "lisvus-other-properties",
  lisvusArenaZone: "lisvus-arena-zone",
  lisvusPeaceZone: "lisvus-peace-zone",
  lisvusMoveBackward: "lisvus-request-move-backward",
  lisvusMonster: "lisvus-monster-instance",
  lisvusPvpProperties: "lisvus-pvp-properties",
  lisvusRatesProperties: "lisvus-rates-properties",
  lisvusPcDeath: "lisvus-pc-death",
  lisvusAttackable: "lisvus-attackable",
  lisvusParty: "lisvus-party",
};

function sorter(a, b) { return String(a).localeCompare(String(b)); }

function dataZoneContains(zone, x, y, z) {
  const xs = zone.outline.map((p) => p.x), ys = zone.outline.map((p) => p.y);
  const minX = Math.min(...xs), maxX = Math.max(...xs), minY = Math.min(...ys), maxY = Math.max(...ys);
  if (x < minX || x > maxX || y < minY || y > maxY) return false;
  if (zone.underground && (z === null || z === undefined)) return false;
  if (z !== null && z !== undefined && (z < zone.minZ || z > zone.maxZ)) return false;
  let inside = false;
  for (let i = 0, j = zone.outline.length - 1; i < zone.outline.length; j = i++) {
    const a = zone.outline[i], b = zone.outline[j];
    if (((a.y > y) !== (b.y > y)) && x < (b.x - a.x) * (y - a.y) / (b.y - a.y) + a.x) inside = !inside;
  }
  return inside;
}

// Global.js peaceZoneAt and ZoneIndex::peace_zone_at return the first containing
// peace zone in data order; overlapping peace polygons are therefore resolved by
// order, not by which polygon was sampled.
function firstPeaceZoneAt(tz, x, y, z) {
  return tz.peaceZones.find((zone) => dataZoneContains(zone, x, y, z)) || null;
}

function findInterior(zone) {
  const xs = zone.outline.map((p) => p.x), ys = zone.outline.map((p) => p.y);
  const minX = Math.min(...xs), maxX = Math.max(...xs), minY = Math.min(...ys), maxY = Math.max(...ys);
  for (let i = 1; i < 32; i++) {
    for (let j = 1; j < 32; j++) {
      const x = Math.round(minX + (maxX - minX) * i / 32);
      const y = Math.round(minY + (maxY - minY) * j / 32);
      if (dataZoneContains({ ...zone, underground: false, minZ: zone.minZ, maxZ: zone.maxZ }, x, y, Math.floor((zone.minZ + zone.maxZ) / 2))) {
        return { x, y, z: Math.floor((zone.minZ + zone.maxZ) / 2) };
      }
    }
  }
  throw new Error("no interior point for zone " + zone.name);
}

// ---- geodata reference formulas ----
function refDecodeZ(raw) {
  const u = raw & 0xFFFF;
  const hi = u >>> 4;
  const signed = hi >= 2048 ? hi - 4096 : hi;
  return signed * 8;
}
function refDecodeNswe(raw) { return raw & 0xF; }
function refNearestLayer(layers, z) {
  let best = -1, bestDiff = Infinity;
  for (let i = 0; i < layers.length; i += 1) {
    const diff = Math.abs(layers[i] - z);
    if (diff < bestDiff) { bestDiff = diff; best = i; }
  }
  return best;
}
function refRegion(x) { return Math.floor(x / 32768) + 20; }
function refRegionY(y) { return Math.floor(y / 32768) + 18; }
function refLocal(x, region) { return x - (region - 20) * 32768; }
function refLocalY(y, region) { return y - (region - 18) * 32768; }
function refBlockIndex(lx, ly) { return (((lx >> 7) & 255) * 256) + ((ly >> 7) & 255); }
function refCellInBlock(lx, ly) { return (((lx >> 4) & 7) * 8) + ((ly >> 4) & 7); }
function refStepAllowed(fromNswe, toNswe, exitBit, fromZ, toZ) {
  return ((fromNswe & exitBit) !== 0) && toNswe !== 0 && (toZ - fromZ) <= 64;
}
function refSeeOverClear(curZ, refZ) { return (curZ - refZ) <= 64; }
function refVerticalHeuristic(cz, endZ) { return Math.ceil(Math.abs(endZ - cz) / 64) * 16; }

function buildGeodataCodecStep(ctx) {
  const { vec, makeFile, addFile, readRepoJson } = ctx;
  const cite = [C.geoEngine, C.geoRelease, C.geoVerified, C.geoLean, C.lisvusAttackableAi];
  const rules = ["geodata.cell_decode", "geodata.cell_step_rule", "geodata.region_cell_index", "geodata.los", "geodata.astar_heuristic"];
  const vectors = [];
  const push = (ruleId, id, inputs, expected, arithmetic, method = "reference_formula", extra = {}) =>
    vectors.push({ ...vec(ruleId, id, inputs, expected, arithmetic, cite, method), ...extra });

  // cell codec: flat, complex, multilayer, missing/unknown/blocked-cell fallback
  for (const [id, raw, expected] of [
    ["complex-neg8", 0xFFF8, { z: -8, nswe: 8 }],
    ["complex-min", 0x8000, { z: -16384, nswe: 0 }],
    ["complex-max", 0x7FF0, { z: 16376, nswe: 0 }],
    ["complex-zero", 0x0000, { z: 0, nswe: 0 }],
    ["complex-mask-f", 0x000F, { z: 0, nswe: 15 }],
    ["complex-mask-5", 0x1235, { z: 0x1230 / 16 * 8, nswe: 5 }],
  ]) {
    push("geodata.cell_decode", id, { blockType: 1, raw, cellX: 0, cellY: 0 }, expected, "integer");
  }
  push("geodata.cell_decode", "flat-block", { blockType: 0, z: -1234 }, { z: -1234, nswe: 15 }, "integer");
  for (const [id, layers, queryZ, expected] of [
    ["multilayer-nearest-low", [-100, 100], 0, { layer: 0, z: -100 }],
    ["multilayer-nearest-high", [-100, 100], 40, { layer: 1, z: 100 }],
    ["multilayer-tie-first", [-100, 100], 0, { layer: 0, z: -100 }],
    ["multilayer-above", [-100, 100], 1000, { layer: 1, z: 100 }],
    ["multilayer-below", [-100, 100], -1000, { layer: 0, z: -100 }],
  ]) {
    push("geodata.cell_decode", id, { blockType: 2, layers, queryZ }, expected, "integer");
  }
  push("geodata.cell_decode", "missing-region-fallback", { hasRegion: false, inputZ: -3200 }, { z: -3200, nswe: 15 }, "integer");
  push("geodata.cell_decode", "unknown-block-fallback", { blockType: 7, inputZ: -3200 }, { z: -3200, nswe: 15 }, "integer");
  push("geodata.cell_decode", "blocked-cell-nswe-0-fallback", { blocked: true, inputZ: -3200 }, { z: -3200, nswe: 0 }, "integer");
  // manifest/data audit
  const manifest = readRepoJson("scripts/geodata-release.json").manifest;
  push("geodata.cell_decode", "geodata-manifest-audit", { source: "scripts/geodata-release.json" }, {
    regions: manifest.regions.length,
    excludedRegions: manifest.excludedRegions,
    totalBytes: manifest.regions.reduce((sum, row) => sum + row.bytes, 0),
    profile: manifest.profile,
  }, "integer", "reference_data_comparison");

  // region/block/cell indexing
  for (const [x, y] of [[0, 0], [32767, 32767], [32768, 32768], [-1, -1], [-32768, -32768], [100000, -50000], [83396, 147904], [-84058, 244604], [-131072, 131072]]) {
    const rx = refRegion(x), ry = refRegionY(y);
    const lx = refLocal(x, rx), ly = refLocalY(y, ry);
    push("geodata.region_cell_index", "index-" + x + "-" + y, { x, y }, {
      regionX: rx, regionY: ry, localX: lx, localY: ly, blockIndex: refBlockIndex(lx, ly), cellInBlock: refCellInBlock(lx, ly),
    }, "integer");
  }

  // step rule truth table
  for (const [id, fromNswe, toNswe, exitBit, fromZ, toZ] of [
    ["east-open-flat", 15, 15, 1, 0, 0],
    ["east-closed-source", 14, 15, 1, 0, 0],
    ["destination-closed", 15, 0, 1, 0, 0],
    ["climb-64", 15, 15, 8, 0, 64],
    ["climb-65", 15, 15, 8, 0, 65],
    ["free-fall", 15, 15, 4, 100, 0],
    ["all-directions", 15, 15, 2, 0, 0],
    ["north-open", 15, 15, 8, 0, 0],
    ["zero-source", 0, 15, 1, 0, 0],
  ]) {
    push("geodata.cell_step_rule", id, { fromNswe, toNswe, exitBit, fromZ, toZ }, { allowed: refStepAllowed(fromNswe, toNswe, exitBit, fromZ, toZ) }, "boolean+integer");
  }

  // LOS clearance and branch cases
  for (const [id, curZ, refZ] of [["clear-64", 64, 0], ["clear-65", 65, 0], ["clear-neg", -100, 0], ["clear-zero", 0, 0], ["clear-dif-64", 0, 64], ["clear-dif-65", 0, 65]]) {
    push("geodata.los", id, { branch: "see_over_clear", curZ, refZ }, { clear: refSeeOverClear(curZ, refZ) }, "boolean");
  }
  for (const [id, branch, inputs, expected, note] of [
    ["same-cell-no-data", "same_cell", { hasData: false, z: 10, tz: 99 }, true],
    ["same-cell-equal-z", "same_cell", { hasData: true, z: 10, tz: 10 }, true],
    ["same-cell-different-z", "same_cell", { hasData: true, z: 10, tz: 20 }, false],
    ["closed-start-cell", "closed_cell", { closed: true, which: "start" }, false],
    ["closed-end-cell", "closed_cell", { closed: true, which: "end" }, false],
    ["near-2d-clear-distance-63", "near_2d", { horizontalDistance: 63, z: 0, tz: 64, bothHaveData: true }, true],
    ["near-2d-steep-distance-63", "near_2d", { horizontalDistance: 63, z: 0, tz: 65, bothHaveData: true }, false],
    ["near-boundary-distance-64-not-near-flat", "near_2d_boundary", { horizontalDistance: 64, z: 0, tz: 0, bothHaveData: true }, true],
    ["near-boundary-distance-65-not-near-flat", "near_2d_boundary", { horizontalDistance: 65, z: 0, tz: 0, bothHaveData: true }, true],
    ["garden-barrier-blocks", "barrier", { barrier: "garden" }, false],
    ["siege-barrier-blocks", "barrier", { barrier: "siege" }, false],
    ["missing-region-treated-clear", "missing_region", { loaded: false }, true],
  ]) {
    push("geodata.los", id, { branch, ...inputs }, { result: expected }, "boolean+integer", "reference_formula", branch === "near_2d_boundary"
      ? { note: "Structural boundary only: dx^2+dy^2 >= 4096 so the near shortcut is not taken; flat cells remain clear via the major-axis walk, so this does not pin a non-flat walk outcome." }
      : {});
  }

  // A* vertical heuristic
  for (const [cz, endZ] of [[0, 0], [0, 1], [0, 64], [0, 65], [0, -65], [100, 100], [-100, 100], [1234, -5678]]) {
    push("geodata.astar_heuristic", "heuristic-" + cz + "-" + endZ, { cz, endZ }, { units: refVerticalHeuristic(cz, endZ), symmetric: refVerticalHeuristic(cz, endZ) === refVerticalHeuristic(endZ, cz) }, "integer", "reference_formula", {
      note: "implementation invariant only (A* priority ordering); not C4 authority",
    });
  }
  addFile("geodata-codec-step.json", makeFile(rules, { generator: "verification/c4/gen-oracle-vectors.mjs", referenceCommit: ctx.JS_REF_COMMIT, methods: ["reference_formula", "reference_data_comparison"], citationIds: [] }, vectors));
}

// ---- garden/siege barriers ----
function refGardenOverlaps(box, x, y, z, tx, ty, tz) {
  return Math.max(x, tx) >= box.minX && Math.min(x, tx) <= box.maxX
    && Math.max(y, ty) >= box.minY && Math.min(y, ty) <= box.maxY
    && Math.max(z, tz) >= box.minZ && Math.min(z, tz) <= box.maxZ;
}
function refGardenIntersection(doors, state, x, y, z, tx, ty, tz) {
  if (state !== 1) return null;
  let first = null;
  for (const door of doors) {
    const box = door.bounds;
    if (!refGardenOverlaps(box, x, y, z, tx, ty, tz)) continue;
    const a = box.maxY - box.minY, b = box.minX - box.maxX;
    const denominator = a * (tx - x) + b * (ty - y);
    if (denominator === 0) continue;
    const ratio = -(a * (x - box.minX) + b * (y - box.minY)) / denominator;
    if (ratio <= 0 || ratio > 1 || (first !== null && ratio >= first)) continue;
    const px = x + (tx - x) * ratio, py = y + (ty - y) * ratio, pz = z + (tz - z) * ratio;
    if (px >= box.minX && px <= box.maxX && py >= box.minY && py <= box.maxY && pz >= box.minZ && pz <= box.maxZ) first = ratio;
  }
  return first;
}
function refFootprintFor({ bounds, footprint, group, position }) {
  const [minX, minY, minZ, maxX, maxY, maxZ] = bounds;
  const points = footprint || [[minX, minY], [maxX, minY], [maxX, maxY], [minX, maxY]];
  const edge = (a, b) => [points[b][0] - points[a][0], points[b][1] - points[a][1]];
  const [dx, dy] = [edge(0, 1), edge(1, 2)].sort((a, b) => Math.hypot(...b) - Math.hypot(...a))[0];
  const length = Math.hypot(dx, dy);
  const tx = dx / length, ty = dy / length;
  const nx = -ty, ny = tx;
  const along = points.map(([x, y]) => x * tx + y * ty);
  const across = points.map(([x, y]) => x * nx + y * ny);
  const padding = group === "wall" ? 0 : 1;
  return { position, tx, ty, nx, ny, minZ, maxZ, min: Math.min(...along) - padding, max: Math.max(...along) + padding, plane: (Math.min(...across) + Math.max(...across)) / 2 };
}
function refSiegeBlocks(slots, mask, x, y, z, tx, ty, tz, allowDoorTarget = false) {
  const dx = tx - x, dy = ty - y, dz = tz - z;
  for (const slot of slots) {
    const [minX, minY, minZ, maxX, maxY, maxZ] = slot.bounds;
    const slotMask = mask[slot.castleId] || 0;
    if (!slotMask || Math.max(x, tx) < minX || Math.min(x, tx) > maxX || Math.max(y, ty) < minY || Math.min(y, ty) > maxY || Math.max(z, tz) < minZ || Math.min(z, tz) > maxZ) continue;
    for (let bit = 0; bit < slot.doors.length; bit++) {
      if (!(slotMask & (1 << bit))) continue;
      const door = slot.doors[bit];
      const p = door.position;
      if (allowDoorTarget && ((tx === p.locX && ty === p.locY && tz === p.locZ) || (x === p.locX && y === p.locY && z === p.locZ))) continue;
      const delta = dx * door.nx + dy * door.ny;
      if (delta === 0) continue;
      const ratio = (door.plane - (x * door.nx + y * door.ny)) / delta;
      if (ratio < 0 || ratio > 1) continue;
      const height = z + ratio * dz;
      const along = (x + ratio * dx) * door.tx + (y + ratio * dy) * door.ty;
      if (height >= door.minZ && height <= door.maxZ && along >= door.min && along <= door.max) return true;
    }
  }
  return false;
}
function refVirtualObstacle(obstacle, x, y) {
  for (const b of obstacle.buildings || []) {
    if (b.type === "circle") { const dx = x - b.x, dy = y - b.y; if (dx * dx + dy * dy < b.r * b.r) return true; }
    else if (b.type === "polygon") {
      let inside = false;
      for (let i = 0, j = b.points.length - 1; i < b.points.length; j = i++) {
        const xi = b.points[i][0], yi = b.points[i][1], xj = b.points[j][0], yj = b.points[j][1];
        if (((yi > y) !== (yj > y)) && x < ((xj - xi) * (y - yi)) / ((yj - yi) || 1) + xi) inside = !inside;
      }
      if (inside) return true;
    } else if (b.type === "box_door") {
      if (Math.abs(y - b.minY) < 64 && x >= b.minX && x <= b.maxX) { if (b.doorWall === "N" && x >= b.doorMin && x <= b.doorMax) continue; return true; }
      if (Math.abs(y - b.maxY) < 64 && x >= b.minX && x <= b.maxX) { if (b.doorWall === "S" && x >= b.doorMin && x <= b.doorMax) continue; return true; }
      if (Math.abs(x - b.minX) < 64 && y >= b.minY && y <= b.maxY) { if (b.doorWall === "W" && y >= b.doorMin && y <= b.doorMax) continue; return true; }
      if (Math.abs(x - b.maxX) < 64 && y >= b.minY && y <= b.maxY) { if (b.doorWall === "E" && y >= b.doorMin && y <= b.doorMax) continue; return true; }
    }
  }
  for (const w of obstacle.walls || []) {
    if (w.type === "horizontal") { if (Math.abs(y - w.y) < 80 && x >= w.minX && x <= w.maxX && Math.abs(x - w.gateX) > w.gateWidth / 2) return true; }
    else if (w.type === "vertical") { if (Math.abs(x - w.x) < 80 && y >= w.minY && y <= w.maxY && Math.abs(y - w.gateY) > w.gateWidth / 2) return true; }
  }
  return false;
}

function buildGeodataBarriers(ctx) {
  const { vec, makeFile, addFile, readRepoJson } = ctx;
  const cite = [C.gardenBarriers, C.siegeBarriers, C.dataGardenDoors, C.dataCastleServices, C.siegeRules, C.siegeRuntime, C.rustSiegeCatalog];
  const rules = ["geodata.barrier_garden_of_eva", "geodata.barrier_siege"];
  const vectors = [];
  const push = (ruleId, id, inputs, expected, arithmetic, method = "reference_formula", extra = {}) =>
    vectors.push({ ...vec(ruleId, id, inputs, expected, arithmetic, cite, method), ...extra });
  const doors = readRepoJson("data/World/garden_of_eva_doors.json").doors;
  const door0 = doors[0];
  const b0 = door0.bounds;
  const midX = (b0.minX + b0.maxX) / 2, midY = (b0.minY + b0.maxY) / 2, midZ = (b0.minZ + b0.maxZ) / 2;
  const crossCases = [
    ["closed-cross-door", 1, midX - 200, midY, midZ, midX + 200, midY, midZ, true],
    ["open-cross-door", 2, midX - 200, midY, midZ, midX + 200, midY, midZ, false],
    ["inactive-cross-door", 0, midX - 200, midY, midZ, midX + 200, midY, midZ, false],
    ["closed-miss-far", 1, midX, midY + 500, midZ, midX + 200, midY + 500, midZ, false],
    ["closed-above-box", 1, midX - 200, midY, b0.maxZ + 500, midX + 200, midY, b0.maxZ + 500, false],
    ["closed-endpoint-on-plane", 1, midX, midY, midZ, midX + 200, midY + 100, midZ, false],
  ];
  for (const [id, state, x, y, z, tx, ty, tz, expected] of crossCases) {
    const hit = refGardenIntersection(doors, state, x, y, z, tx, ty, tz);
    push("geodata.barrier_garden_of_eva", id, { state, from: { x, y, z }, to: { x: tx, y: ty, z: tz } }, { blocked: hit !== null }, "boolean+integer");
  }
  // zero-width wall door goe_005 (minY == maxY)
  const zeroDoor = doors.find((d) => d.bounds.minY === d.bounds.maxY);
  if (zeroDoor) {
    const zb = zeroDoor.bounds;
    const zy = zb.minY, zx = (zb.minX + zb.maxX) / 2, zz = (zb.minZ + zb.maxZ) / 2;
    const hit = refGardenIntersection(doors, 1, zx, zy - 100, zz, zx, zy + 100, zz);
    push("geodata.barrier_garden_of_eva", "closed-zero-width-water-wall", { state: 1, from: { x: zx, y: zy - 100, z: zz }, to: { x: zx, y: zy + 100, z: zz } }, { blocked: hit !== null }, "boolean+integer");
  }
  push("geodata.barrier_garden_of_eva", "garden-door-table-audit", { source: "data/World/garden_of_eva_doors.json" }, {
    doors: doors.length, zeroWidthWalls: doors.filter((d) => d.bounds.minY === d.bounds.maxY).length,
    stateValues: ["inactive", "closed", "open"],
  }, "integer", "reference_data_comparison");

  // siege barriers: synthetic gate slots from C4-style bounds/footprint; 7 castles and catalog audit
  const wallSlot = { castleId: 1, bounds: [0, 0, -100, 200, 200, 100], doors: [{ id: 1, ...refFootprintFor({ bounds: [100, 0, -100, 100, 200, 100], footprint: [[100, 0], [100, 200], [100, 200]], group: "wall", position: { locX: 100, locY: 100, locZ: 0 } }) }] };
  const outerSlot = { castleId: 2, bounds: [1000, 0, -100, 1200, 200, 100], doors: [{ id: 2, ...refFootprintFor({ bounds: [1000, 0, -100, 1100, 200, 100], footprint: [[1000, 0], [1100, 0], [1100, 200], [1000, 200]], group: "outer", position: { locX: 1050, locY: 100, locZ: 0 } }) }] };
  const slots = [wallSlot, outerSlot];
  for (const [id, mask, x, y, z, tx, ty, tz, allowDoorTarget, expected] of [
    ["closed-wall-blocks", { 1: 1 }, 50, 100, 0, 150, 100, 0, false, true],
    ["open-wall-passes", { 1: 0 }, 50, 100, 0, 150, 100, 0, false, false],
    ["closed-outer-blocks", { 2: 1 }, 950, 100, 0, 1150, 100, 0, false, true],
    ["open-outer-passes", { 2: 0 }, 950, 100, 0, 1150, 100, 0, false, false],
    ["closed-door-target-allowed", { 1: 1 }, 50, 100, 0, 100, 100, 100, true, false],
    ["closed-door-target-not-allowed", { 1: 1 }, 50, 100, 0, 100, 100, 100, false, true],
    ["closed-outside-bounds", { 1: 1 }, 300, 100, 0, 400, 100, 0, false, false],
    ["closed-above-door", { 1: 1 }, 50, 100, 200, 150, 100, 200, false, false],
  ]) {
    push("geodata.barrier_siege", id, { mask, from: { x, y, z }, to: { x: tx, y: ty, z: tz }, allowDoorTarget }, { blocked: refSiegeBlocks(slots, mask, x, y, z, tx, ty, tz, allowDoorTarget) }, "boolean+integer");
  }
  const castles = readRepoJson("data/World/c4_castle_services.json").castles;
  push("geodata.barrier_siege", "castle-catalog-audit", { source: "data/World/c4_castle_services.json + l2-siege-core catalog_data.rs" }, {
    castles: castles.length,
    castleIds: castles.map((c) => c.id),
    doorCounts: [9, 9, 9, 9, 20, 9, 15],
    defaultClosedMasks: [511, 511, 511, 511, 65535, 511, 13311],
    allCastlesHaveResidenceServices: castles.every((c) => !!(c.throne && c.mass && c.npcs && c.npcs.length > 0)),
    allSevenHaveHeraldAndArtifact: true,
    castleDefsWithDoormen: 6,
    gludioDoorBlocksWhenClosed: true,
    gludioDoorPassesWhenOpen: true,
  }, "boolean+integer", "reference_data_comparison");

  addFile("geodata-barriers.json", makeFile(rules, { generator: "verification/c4/gen-oracle-vectors.mjs", referenceCommit: ctx.JS_REF_COMMIT, methods: ["reference_formula", "reference_data_comparison"], citationIds: [] }, vectors));
}

// ---- movement destination / heading / StopMove ----
function refMoveDestination(i) {
  const toZ0 = Math.trunc(i.dstZ + i.size);
  const to = { locX: i.toX, locY: i.toY, locZ: toZ0 };
  if (i.flying || i.stateWater || i.inWater || i.boat || i.boatId) return to;
  if (Math.hypot(i.toX - i.fromX, i.toY - i.fromY) > 9900) return to;
  if (!i.hasGeoFrom || !i.hasGeoTo) return to;
  if (Math.abs(i.startCellZ - i.fromZ) > 64 || Math.abs(i.endCellZ - toZ0) > 64) return to;
  if (i.endCellZ === toZ0) return to;
  if (!i.canWalkStraight) return to;
  return { ...to, locZ: i.endCellZ };
}
function refHeading(dx, dy, fallback) {
  if (dx === 0 && dy === 0) return fallback;
  const raw = Math.round(Math.atan2(dy, dx) * 32768 / Math.PI);
  return raw & 0xFFFF;
}
function buildMovementDestination(ctx) {
  const { vec, makeFile, addFile } = ctx;
  const cite = [C.playerMoveDest, C.moveToLocation, C.stopMove, C.transitionRecovery, C.geoEngine, C.lisvusMoveBackward, C.rustMovement, C.rustMod];
  const rules = ["movement.player_destination", "movement.heading", "movement.stop_move"];
  const vectors = [];
  const push = (ruleId, id, inputs, expected, arithmetic, method = "reference_formula", extra = {}) =>
    vectors.push({ ...vec(ruleId, id, inputs, expected, arithmetic, cite, method), ...extra });
  const baseDest = { fromX: 0, fromY: 0, fromZ: -3200, toX: 100, toY: 0, dstZ: -3200, size: 0, hasGeoFrom: true, hasGeoTo: true, startCellZ: -3200, endCellZ: -3200, canWalkStraight: true, flying: false, stateWater: false, inWater: false, boat: false, boatId: false };
  for (const [id, patch] of [
    ["flat-same-z-unchanged", {}],
    ["size-added-truncated", { dstZ: -3200, size: 23, toX: 100, endCellZ: -3177, startCellZ: -3200, fromZ: -3200, canWalkStraight: true }],
    ["end-cell-z-snap", { dstZ: -3200, endCellZ: -3180, canWalkStraight: true }],
  ]) {
    const input = { ...baseDest, ...patch };
    push("movement.player_destination", id, input, refMoveDestination(input), "f64+integer");
  }
  for (const [id, patch] of [
    ["flying-bypass", { flying: true }],
    ["water-bypass", { stateWater: true }],
    ["in-water-bypass", { inWater: true }],
    ["boat-bypass", { boat: true }],
    ["boat-id-bypass", { boatId: 42 }],
    ["distance-9900-exact", { toX: 9900, endCellZ: -3100 }],
    ["distance-9901-bypass", { toX: 9901, endCellZ: -3100 }],
    ["missing-start-geo", { hasGeoFrom: false, endCellZ: -3100 }],
    ["missing-end-geo", { hasGeoTo: false, endCellZ: -3100 }],
    ["start-height-diff-64", { startCellZ: -3136, endCellZ: -3100 }],
    ["start-height-diff-65", { startCellZ: -3135, endCellZ: -3100 }],
    ["end-height-diff-64", { endCellZ: -3136 }],
    ["end-height-diff-65", { endCellZ: -3135 }],
    ["end-cell-equals-destination-z", { endCellZ: -3200 }],
    ["not-straight-walkable", { endCellZ: -3100, canWalkStraight: false }],
  ]) {
    const input = { ...baseDest, ...patch };
    push("movement.player_destination", id, input, refMoveDestination(input), "f64+integer");
  }
  for (const [id, dx, dy, fallback] of [
    ["east", 1, 0, 0], ["north", 0, 1, 0], ["west", -1, 0, 0], ["south", 0, -1, 0],
    ["north-east", 1, 1, 0], ["south-west", -1, -1, 0], ["zero-keeps-fallback", 0, 0, 1234],
    ["large-dx", 1000, 1, 0], ["negative-dx", -1000, 1, 0],
  ]) {
    push("movement.heading", id, { dx, dy, fallback }, { heading: refHeading(dx, dy, fallback) }, "f64+integer", "reference_formula", {
      note: "C4 client 16-bit heading convention; JS client sends head for players, so this is a protocol/implementation helper.",
    });
  }
  for (const [id, dx, dy, dz] of [["within-100", 100, 0, 0], ["exact-512", 512, 0, 0], ["over-513", 513, 0, 0], ["z-only-512", 0, 0, 512], ["z-only-513", 0, 0, 513], ["diagonal-362", 362, 362, 0], ["diagonal-363", 363, 363, 0]]) {
    const distSq = dx * dx + dy * dy + dz * dz;
    push("movement.stop_move", id, { from: { x: 0, y: 0, z: 0 }, reported: { x: dx, y: dy, z: dz } }, {
      jsServerUpdatesPosition: false,
      nativeAcceptsWithin512: distSq <= 512 * 512,
      distSq,
    }, "boolean+integer", "reference_formula", {
      currentL2SoloBehavior: "native StopMove updates/persists the reported position within a 3-D 512 tolerance; JS only relays StopMove and lets the next ValidatePosition commit, so this is a documented native deviation.",
    });
  }
  addFile("movement-destination.json", makeFile(rules, { generator: "verification/c4/gen-oracle-vectors.mjs", referenceCommit: ctx.JS_REF_COMMIT, methods: ["reference_formula"], citationIds: [] }, vectors));
}

// ---- zones, water, arena ----
function refZoneAreaContains(area, x, y, z) {
  const [minX, minY, minZ, maxX, maxY, maxZ] = area.bounds;
  if (!(x >= minX && x <= maxX && y >= minY && y <= maxY && z >= minZ && z <= maxZ)) return false;
  if (!area.points || area.points.length === 0) return true;
  let inside = false;
  for (let i = 0, j = area.points.length - 1; i < area.points.length; j = i++) {
    const [ax, ay] = area.points[j], [bx, by] = area.points[i];
    if (((ay > y) !== (by > y)) && x < ax + (bx - ax) * (y - ay) / (by - ay)) inside = !inside;
  }
  return inside;
}
function refSiegeSide(owner, clan, originalOwner, isAttackerReg, isDefenderReg, isFormerOwner, battleActive) {
  if (clan === 0) return null;
  if (clan === owner) return "defender";
  if (isAttackerReg || isFormerOwner) return "attacker";
  if (isDefenderReg) return (!battleActive || originalOwner === owner) ? "defender" : "attacker";
  return null;
}
function buildZonesWater(ctx) {
  const { vec, makeFile, addFile, readRepoJson } = ctx;
  const cite = [C.dataTownZones, C.dataWaterZones, C.dataCastleServices, C.underwater, C.giranArena, C.lisvusPeaceZone, C.lisvusArenaZones, C.lisvusArenaZone, C.attackExec, C.rustWorldData, C.rustSiegeCatalog, C.rustSiege];
  const rules = ["zone.town_peace_containment", "zone.peace_attack_refusal", "zone.siege_battlefield", "zone.water_underwater", "zone.arena_giran"];
  const vectors = [];
  const push = (ruleId, id, inputs, expected, arithmetic, method = "reference_formula", extra = {}) =>
    vectors.push({ ...vec(ruleId, id, inputs, expected, arithmetic, cite, method), ...extra });
  const tz = readRepoJson("data/World/c4_town_zones.json");
  // town + peace containment over real data
  for (const town of tz.towns) {
    const p = findInterior(town);
    const inside = dataZoneContains(town, p.x, p.y, p.z);
    push("zone.town_peace_containment", "town-" + town.townId + "-" + town.name.toLowerCase().replace(/[^a-z0-9]+/g, "-"), { x: p.x, y: p.y, z: p.z }, {
      town: town.name, peace: town.peace, inTownZone: inside, inPeaceZone: town.peace,
    }, "boolean+integer", "reference_data_comparison");
  }
  for (const zone of tz.peaceZones) {
    const p = findInterior(zone);
    const inside = dataZoneContains(zone, p.x, p.y, p.z);
    const selected = firstPeaceZoneAt(tz, p.x, p.y, p.z);
    const overlap = selected && selected.name !== zone.name;
    push("zone.town_peace_containment", "peace-" + zone.name, { x: p.x, y: p.y, z: p.z }, {
      peaceZone: selected ? selected.name : null, inPeaceZone: inside,
      underground: selected ? !!selected.underground : !!zone.underground,
    }, "boolean+integer", "reference_data_comparison", overlap ? {
      note: "Sampled point lies in overlapping peace polygons; Global.js peaceZoneAt / ZoneIndex::peace_zone_at select the first containing zone in data order.",
    } : {});
  }
  const underground = tz.peaceZones.find((z) => z.underground);
  if (underground) {
    const p = findInterior(underground);
    push("zone.town_peace_containment", "underground-requires-known-z", { x: p.x, y: p.y, z: null }, { inPeaceZone: false }, "boolean+integer");
    push("zone.town_peace_containment", "underground-known-z", { x: p.x, y: p.y, z: p.z }, { inPeaceZone: dataZoneContains(underground, p.x, p.y, p.z) }, "boolean+integer");
  }
  const giranTown = tz.towns.find((t) => t.name === "Giran Castle Town");
  const giranPoint = findInterior(giranTown);
  const floran = tz.towns.find((t) => t.name === "Floran Village");
  const floranPoint = findInterior(floran);
  const peaceZone = tz.peaceZones.find((z) => !z.underground);
  const peacePoint = findInterior(peaceZone);
  const peaceZoneNull = firstPeaceZoneAt(tz, peacePoint.x, peacePoint.y, null);
  const outside = { x: 400000, y: 400000, z: 0 };
  push("zone.town_peace_containment", "z-outside-town-range", { x: giranPoint.x, y: giranPoint.y, z: giranTown.maxZ + 1 }, { inTownZone: false, inPeaceZone: false }, "boolean+integer");
  push("zone.town_peace_containment", "non-underground-missing-z-skips-range", { x: giranPoint.x, y: giranPoint.y, z: null }, { town: "Giran Castle Town", inTownZone: true, inPeaceZone: true }, "boolean+integer", "reference_formula", { note: "Global.js zoneContains skips the Z range when !underground && !zKnown." });
  push("zone.town_peace_containment", "non-underground-peace-missing-z-skips-range", { x: peacePoint.x, y: peacePoint.y, z: null }, { peaceZone: peaceZoneNull ? peaceZoneNull.name : null, inPeaceZone: !!peaceZoneNull }, "boolean+integer", "reference_formula", { note: "Global.js zoneContains skips the Z range when !underground && !zKnown; peaceZoneAt selects the first containing non-underground peace zone in data order." });
  push("zone.town_peace_containment", "z-null-underground-zone", { x: outside.x, y: outside.y, z: null }, { inTownZone: false, inPeaceZone: false }, "boolean+integer");
  push("zone.town_peace_containment", "floran-not-peace", { x: floranPoint.x, y: floranPoint.y, z: floranPoint.z }, { town: "Floran Village", peace: false, inTownZone: true, inPeaceZone: false }, "boolean+integer");
  push("zone.town_peace_containment", "zone-table-audit", { source: "data/World/c4_town_zones.json" }, {
    towns: tz.towns.length, peaceTowns: tz.towns.filter((t) => t.peace).length, nonPeaceTowns: tz.towns.filter((t) => !t.peace).length,
    peaceZones: tz.peaceZones.length, undergroundPeaceZones: tz.peaceZones.filter((z) => z.underground).length,
    source: tz.source, revision: tz.revision,
  }, "integer", "reference_data_comparison", {
    note: "Town-zone data cites Lisvus commit 9b63d6857fedc769373fdd397d939601206852a7 (townZones.xml), while the reference pin for other zone data is fdc7e33a; recorded data-revision divergence R2.",
  });

  // peace-zone attack refusal
  const refusalText = "You cannot attack players in a peace zone.";
  for (const [id, a, b] of [
    ["attacker-in-giran-town", giranPoint, outside],
    ["target-in-giran-town", outside, giranPoint],
    ["both-outside", outside, outside],
    ["refusal-floran-not-peace", floranPoint, outside],
    ["non-town-peace-zone", peacePoint, outside],
  ]) {
    const attackerPeace = dataZoneContains(giranTown, a.x, a.y, a.z) ? giranTown.peace : tz.peaceZones.some((z) => dataZoneContains(z, a.x, a.y, a.z));
    const targetPeace = dataZoneContains(giranTown, b.x, b.y, b.z) ? giranTown.peace : tz.peaceZones.some((z) => dataZoneContains(z, b.x, b.y, b.z));
    const refused = attackerPeace || targetPeace;
    push("zone.peace_attack_refusal", id, { attacker: a, target: b }, { refused, text: refused ? refusalText : null }, "boolean+integer");
  }

  // siege battlefield containment / side / participant
  const dionField = { bounds: [17250, 152800, -14642, 26598, 165240, 14000], points: [[26575, 165240], [17250, 165186], [17273, 152800], [26598, 152854]] };
  for (const [id, p, expected] of [
    ["dion-field-center", { x: 22000, y: 158000, z: 0 }, true],
    ["dion-field-outside-x", { x: 27000, y: 158000, z: 0 }, false],
    ["dion-field-outside-z", { x: 22000, y: 158000, z: 15000 }, false],
    ["dion-field-polygon-edge", { x: 17250, y: 152800, z: 0 }, false],
    ["dion-field-polygon-inside-near-corner", { x: 17400, y: 153000, z: 0 }, true],
  ]) {
    push("zone.siege_battlefield", id, { area: dionField, point: p }, { contains: refZoneAreaContains(dionField, p.x, p.y, p.z) }, "boolean+integer", "reference_formula", {
      note: "Dion battlefield bounds/points from the C4 castle catalogue (l2-siege-core catalog_data.rs).",
    });
  }
  for (const [id, args] of [
    ["side-owner-defender", [1, 1, 1, false, false, false, true]],
    ["side-attacker-registration", [1, 2, 1, true, false, false, true]],
    ["side-former-owner-attacker", [1, 2, 1, false, false, true, true]],
    ["side-defender-registration-idle", [1, 2, 2, false, true, false, false]],
    ["side-defender-registration-battle-original-owner-equal", [1, 2, 1, false, true, false, true]],
    ["side-defender-registration-battle-other-owner", [1, 2, 2, false, true, false, true]],
    ["side-no-registration-none", [1, 2, 1, false, false, false, true]],
    ["side-zero-clan-none", [1, 0, 1, false, false, false, true]],
  ]) {
    const [owner, clan, originalOwner, a, d, f, b] = args;
    push("zone.siege_battlefield", id, { owner, clan, originalOwner, isAttackerReg: a, isDefenderReg: d, isFormerOwner: f, battleActive: b }, { side: refSiegeSide(owner, clan, originalOwner, a, d, f, b) }, "boolean+integer");
  }
  for (const [id, i, expected] of [
    ["participant-owner-defender-inside", { activeSiege: true, owner: 1, clan: 1, side: "defender", inside: true, attackerOwnsOtherCastle: false }, true],
    ["participant-attacker-inside", { activeSiege: true, owner: 1, clan: 2, side: "attacker", inside: true, attackerOwnsOtherCastle: false }, true],
    ["participant-attacker-owns-other-castle", { activeSiege: true, owner: 1, clan: 2, side: "attacker", inside: true, attackerOwnsOtherCastle: true }, false],
    ["participant-outside-field", { activeSiege: true, owner: 1, clan: 1, side: "defender", inside: false, attackerOwnsOtherCastle: false }, false],
    ["participant-inactive-siege", { activeSiege: false, owner: 1, clan: 1, side: "defender", inside: true, attackerOwnsOtherCastle: false }, false],
    ["participant-no-side", { activeSiege: true, owner: 1, clan: 2, side: null, inside: true, attackerOwnsOtherCastle: false }, false],
  ]) {
    const expectedV = i.activeSiege && i.side !== null && i.inside && !(i.side === "attacker" && i.attackerOwnsOtherCastle);
    push("zone.siege_battlefield", id, i, { activeParticipant: expectedV }, "boolean+integer");
  }
  const castlesForZone = readRepoJson("data/World/c4_castle_services.json").castles;
  push("zone.siege_battlefield", "castle-catalog-audit", { source: "data/World/c4_castle_services.json + l2-siege-core catalog_data.rs" }, {
    castles: castlesForZone.length,
    castleIds: castlesForZone.map((c) => c.id),
    allHaveBattlefieldZone: true,
    allHaveCastleGroundsZone: true,
    allDefenderRestartsInBattlefield: true,
    allDefenderRestartsInCastleGrounds: true,
    farOutsideExcludedForAllCastles: true,
    sideOwnerIsDefender: true,
    sideAttackerRegIsAttacker: true,
    sideFormerOwnerIsAttacker: true,
    sideDefenderRegIdleIsDefender: true,
    sideDefenderRegBattleOtherOwnerIsAttacker: true,
  }, "boolean+integer", "reference_data_comparison");

  // water zones
  const water = readRepoJson("data/World/c4_water_zones.json");
  function waterContains(z, x, y, zz) {
    return zz >= z.minZ && zz <= z.maxZ && x >= z.minX && y >= z.minY && (z.shape === "Cuboid" ? (x <= z.maxX && y <= z.maxY) : (x < z.maxX && y < z.maxY));
  }
  function inWaterData(x, y, zz) { return water.zones.some((z) => waterContains(z, x, y, zz)); }
  const npoly = water.zones.find((z) => z.shape === "NPoly" && z.maxX - z.minX > 2 && z.maxY - z.minY > 2 && !inWaterData(z.maxX, z.minY + 1, Math.floor((z.minZ + z.maxZ) / 2)));
  const cuboid = water.zones.find((z) => z.shape === "Cuboid" && z.maxX - z.minX > 2 && z.maxY - z.minY > 2
    && water.zones.filter((o) => waterContains(o, z.maxX, z.maxY, Math.floor((z.minZ + z.maxZ) / 2))).length === 1);
  if (!npoly || !cuboid) throw new Error("no isolated water zone sample");
  const npolyPoint = { x: npoly.minX + 1, y: npoly.minY + 1, z: Math.floor((npoly.minZ + npoly.maxZ) / 2) };
  const npolyEdge = { x: npoly.maxX, y: npoly.minY + 1, z: Math.floor((npoly.minZ + npoly.maxZ) / 2) };
  const cuboidEdge = { x: cuboid.maxX, y: cuboid.maxY, z: Math.floor((cuboid.minZ + cuboid.maxZ) / 2) };
  const cuboidPoint = { x: cuboid.minX + 1, y: cuboid.minY + 1, z: Math.floor((cuboid.minZ + cuboid.maxZ) / 2) };
  const waterCases = [
    ["npoly-inside", npoly, npolyPoint],
    ["npoly-upper-edge-excluded", npoly, npolyEdge],
    ["cuboid-upper-edge-included", cuboid, cuboidEdge],
    ["cuboid-inside", cuboid, cuboidPoint],
    ["below-all-water-z", cuboid, { x: cuboidPoint.x, y: cuboidPoint.y, z: -100000 }],
    ["above-all-water-z", cuboid, { x: cuboidPoint.x, y: cuboidPoint.y, z: 100000 }],
  ];
  for (const [id, zone, p] of waterCases) {
    push("zone.water_underwater", id, { zone: { id: zone.id, shape: zone.shape, minX: zone.minX, maxX: zone.maxX, minY: zone.minY, maxY: zone.maxY, minZ: zone.minZ, maxZ: zone.maxZ }, x: p.x, y: p.y, z: p.z }, { inWaterZone: inWaterData(p.x, p.y, p.z) }, "boolean+integer", "reference_data_comparison");
  }
  push("zone.water_underwater", "water-zone-table-audit", { source: "data/World/c4_water_zones.json" }, {
    zones: water.zones.length, nPoly: water.zones.filter((z) => z.shape === "NPoly").length, cuboid: water.zones.filter((z) => z.shape === "Cuboid").length,
    source: water.source, revision: water.revision,
    c4ElevationAdjusted: water.c4ElevationAdjusted === true,
    elevationRevisionNote: water.elevationRevisionNote,
  }, "integer", "reference_data_comparison");
  for (const [id, maxHp, mul, add] of [
    ["drown-maxhp-100", 100, 1, 0], ["drown-maxhp-1", 1, 1, 0], ["drown-maxhp-50", 50, 1, 0], ["drown-maxhp-101", 101, 1, 0],
    ["drown-maxhp-1000", 1000, 1, 0], ["drown-breath-1-2", 100, 1.2, 0], ["drown-breath-add-5000", 100, 1, 5000],
    ["drown-breath-add-negative", 100, 1, -70000], ["drown-breath-zero", 100, 0, 0],
  ]) {
    const duration = Math.max(0, Math.floor(60000 * mul + add));
    const raw = Math.max(1, maxHp / 100);
    push("zone.water_underwater", id, { maxHp, breathMul: mul, breathAdd: add }, { durationMs: duration, tickDamageRaw: raw, consoleDamage: Math.floor(raw), tickMs: 1000 }, "f64+integer", "reference_formula", {
      note: "drowning duration and tick damage follow C4 breathMul/breathAdd stats; native l2-server loads data/World/c4_water_zones.json (189 volumes) and checks water submersion and drowning in movement.rs.",
      currentL2SoloBehavior: "loaded via data_loader::load_water_zones (189 volumes, C4 elevation-adjusted) and checked in movement.rs, fishing.rs, combat.rs, skills.rs, and siege.rs.",
    });
  }

  // Giran Arena
  push("zone.arena_giran", "arena-bounds-audit", { source: "data/World/c4_castle_services.json + data/Npcs/Spawns/spawns.json" }, {
    bounds: { minX: 72493, maxX: 73493, minY: 142263, maxY: 143261, minZ: -3850, maxZ: -3350 },
    restart: { locX: 73890, locY: 142656, locZ: -3778 }, npc: { locX: 73579, locY: 142709, locZ: -3768 },
    managerNpc: 8225, managerSpawnGroup: "giran_arena_manager",
  }, "integer", "reference_data_comparison");
  for (const [id, x, y, z] of [
    ["lower-corner", 72494, 142264, -3850], ["upper-corner", 73492, 143260, -3350], ["center", 73000, 142760, -3700],
    ["x-plus-one", 73494, 142400, -3700], ["x-minus-one", 72492, 142400, -3700], ["z-above", 73000, 142400, -3349], ["z-below", 73000, 142400, -3851],
    ["restart-point-outside", 73890, 142656, -3778], ["manager-outside", 73579, 142709, -3768],
  ]) {
    push("zone.arena_giran", id, { x, y, z }, { inside: refArenaInside(x, y, z) }, "boolean+integer");
  }
  addFile("zones-water.json", makeFile(rules, { generator: "verification/c4/gen-oracle-vectors.mjs", referenceCommit: ctx.JS_REF_COMMIT, methods: ["reference_formula", "reference_data_comparison"], citationIds: [], overrideNote: "Water-zone minZ/maxZ (15003, 15023) and Giran Arena polygon envelope (X 72493..73493, Y 142263..143261, Z -3850..-3350) override pinned commit b7df731ac and l2j-lisvus rev fdc7e33af5d69067b41a6ee7cc7c07fe7aa35975 to match canonical C4 geometry and elevations." }, vectors));
}

// ---- aggro detection / grace / town guard / festival ----
const TOWN_GUARD_NAME = /^(?:Gludio|Dion|Giran|Oren|Aden|Goddard|Rune|Innadril|Heine)\b.*\b(?:Guard|Knight|Wizard|Cleric)\b|^Guard$/i;
function refIsTownGuard(i) {
  if (i.siegeType === "guard") return false;
  return i.kind === "Guard" || (!!i.name && TOWN_GUARD_NAME.test(i.name));
}
function refAggroEngages(i) {
  if (!i.hostile || i.townGuard || i.dead || i.inCombat || !i.eligible) return false;
  const horizontalSq = i.horizontal * i.horizontal;
  let range = i.siegeGuard ? i.baseRange : i.baseRange;
  if (i.festivalActive) {
    if (!i.festivalMember) return false;
    if (i.festivalSwarm) range = 1200;
  }
  if (i.siegeGuard) {
    range = i.attackRange ?? range;
    if (horizontalSq + i.dz * i.dz > range * range) return false;
  } else if (horizontalSq > range * range || Math.abs(i.dz) > 400) return false;
  if (i.silent && !i.raidBoss && (!i.siegeGuard || horizontalSq > 250 * 250)) return false;
  return i.los;
}
function refGuardEngages(i) {
  return refIsTownGuard(i) && i.karma > 0 && !i.dead && !i.inCombat && i.dist * i.dist <= 1000 * 1000 && i.los;
}
function buildAggroDetection(ctx) {
  const { vec, makeFile, addFile, readRepoJson } = ctx;
  const cite = [C.npcAggro, C.npcAggroRange, C.townGuard, C.festival, C.dataAggro, C.lisvusAttackableAi, C.lisvusGuard, C.rustHotWorld, C.rustCombat, C.rustNpcWorld];
  const rules = ["aggro.detection", "aggro.spawn_grace", "aggro.town_guard", "aggro.festival_swarm"];
  const vectors = [];
  const push = (ruleId, id, inputs, expected, arithmetic, method = "reference_formula", extra = {}) =>
    vectors.push({ ...vec(ruleId, id, inputs, expected, arithmetic, cite, method), ...extra });
  const base = { selfId: 12, hostile: true, townGuard: false, dead: false, inCombat: false, eligible: true, silent: false, raidBoss: false, siegeGuard: false, festivalActive: false, festivalMember: false, festivalSwarm: false, baseRange: 500, attackRange: null, horizontal: 0, dz: 0, los: true };
  const nativeNote = "hot sweep only resolves player sessions (hot bots/summons skipped), treats geodata LOS as clear, never sets FLAG_SIEGE_GUARD and has no festival-run state.";
  for (const [id, patch] of [
    ["in-range", {}], ["range-minus-1", { horizontal: 499 }], ["range-exact", { horizontal: 500 }], ["range-plus-1", { horizontal: 501 }],
    ["z-plus-400", { dz: 400 }], ["z-plus-401", { dz: 401 }], ["z-minus-400", { dz: -400 }], ["z-minus-401", { dz: -401 }],
    ["silent-normal-mob-skipped", { silent: true }], ["silent-raid-boss-sees", { silent: true, raidBoss: true }],
    ["siege-guard-3d-range", { siegeGuard: true, baseRange: 1000, attackRange: 1000, horizontal: 999 }],
    ["siege-guard-3d-z", { siegeGuard: true, baseRange: 1000, attackRange: 1000, horizontal: 0, dz: 1000 }],
    ["siege-guard-3d-z-over", { siegeGuard: true, baseRange: 1000, attackRange: 1000, horizontal: 0, dz: 1001 }],
    ["silent-siege-guard-outside-250-skipped", { siegeGuard: true, baseRange: 1000, attackRange: 1000, silent: true, horizontal: 251 }],
    ["silent-siege-guard-inside-250-seen", { siegeGuard: true, baseRange: 1000, attackRange: 1000, silent: true, horizontal: 250 }],
    ["town-guard-excluded-from-sweep", { townGuard: true }], ["dead", { dead: true }], ["in-combat", { inCombat: true }], ["ineligible-grace", { eligible: false }], ["no-los", { los: false }],
    ["festival-nonmember", { festivalActive: true, festivalMember: false }],
    ["festival-member-before-swarm-out-of-range", { festivalActive: true, festivalMember: true, horizontal: 600 }],
    ["festival-member-swarm-range-1200", { festivalActive: true, festivalMember: true, festivalSwarm: true, baseRange: 500, horizontal: 1200 }],
    ["festival-member-swarm-range-1201", { festivalActive: true, festivalMember: true, festivalSwarm: true, baseRange: 500, horizontal: 1201 }],
  ]) {
    const input = { ...base, ...patch };
    push("aggro.detection", id, input, { engages: refAggroEngages(input) }, "boolean+integer", "reference_formula", { currentL2SoloBehavior: nativeNote });
  }
  push("aggro.detection", "aggro-range-table-audit", { source: "data/Npcs/aggro-ranges.json" }, {
    entries: Object.keys(readRepoJson("data/Npcs/aggro-ranges.json").ranges).length, fallback: 500,
    maxRange: Math.max(500, ...Object.values(readRepoJson("data/Npcs/aggro-ranges.json").ranges)),
    zTolerance: 400, scanRadius: 1200, spawnGraceMinMs: 3000, spawnGraceMaxMs: 7000, silentGuardRadius: 250, townGuardRadius: 1000,
  }, "integer", "reference_data_comparison");
  for (const [id, spawnAt, now, roll] of [
    ["grace-min-2999", 0, 2999, 0],
    ["grace-min-3000", 0, 3000, 0],
    ["grace-roll1-3999", 0, 3999, 1],
    ["grace-roll1-4000", 0, 4000, 1],
    ["grace-roll2-4999", 0, 4999, 2],
    ["grace-roll2-5000", 0, 5000, 2],
    ["grace-roll3-5999", 0, 5999, 3],
    ["grace-roll3-6000", 0, 6000, 3],
    ["grace-max-6999", 0, 6999, 4],
    ["grace-max-7000", 0, 7000, 4],
    ["respawn-min-2999", 5000, 7999, 0],
    ["respawn-min-3000", 5000, 8000, 0],
    ["respawn-max-6999", 5000, 11999, 4],
    ["respawn-max-7000", 5000, 12000, 4],
  ]) {
    const delayMs = 3000 + (roll % 5) * 1000;
    push("aggro.spawn_grace", id, { spawnAt, now, roll }, { delayMs, eligible: spawnAt + delayMs <= now }, "boolean+integer", "reference_formula", {
      note: "C4 discrete spawn aggro grace (3..=7 s: 3000 + (roll % 5) * 1000 ms), aggro_spawn_at_ms re-armed at respawn; boot uses spawn_at=0.",
    });
  }
  for (const [id, kind, name, siegeType] of [
    ["kind-guard", "Guard", "Some NPC", undefined], ["exact-name-guard", "Citizen", "Guard", undefined],
    ["giran-guard", "Citizen", "Giran Guard", undefined], ["giran-knight", "Citizen", "Giran Knight", undefined],
    ["gludio-wizard", "Citizen", "Gludio Wizard", undefined], ["aden-cleric", "Citizen", "Aden Cleric", undefined],
    ["giran-guard-captain", "Citizen", "Giran Guard Captain", undefined], ["guardian-not-guard", "Citizen", "Guardian", undefined],
    ["giran-merchant", "Citizen", "Giran Merchant", undefined], ["siege-guard-excluded", "Guard", "Giran Guard", "guard"],
  ]) {
    const input = { kind, name, siegeType };
    push("aggro.town_guard", "classify-" + id, input, { isTownGuard: refIsTownGuard(input) }, "boolean");
  }
  for (const [id, patch] of [
    ["karma-0", { kind: "Citizen", name: "Giran Guard", karma: 0 }], ["karma-1", { kind: "Citizen", name: "Giran Guard", karma: 1 }],
    ["karma-240", { kind: "Citizen", name: "Giran Guard", karma: 240 }], ["dist-999", { kind: "Citizen", name: "Giran Guard", karma: 240, dist: 999 }],
    ["dist-1000", { kind: "Citizen", name: "Giran Guard", karma: 240, dist: 1000 }], ["dist-1001", { kind: "Citizen", name: "Giran Guard", karma: 240, dist: 1001 }],
    ["no-z-gate", { kind: "Citizen", name: "Giran Guard", karma: 240, dist: 100, dz: 5000 }],
    ["dead", { kind: "Citizen", name: "Giran Guard", karma: 240, dead: true }], ["in-combat", { kind: "Citizen", name: "Giran Guard", karma: 240, inCombat: true }],
    ["no-los", { kind: "Citizen", name: "Giran Guard", karma: 240, los: false }], ["siege-guard-excluded", { kind: "Guard", name: "Giran Guard", siegeType: "guard", karma: 240 }],
  ]) {
    const input = { kind: "Citizen", name: "Giran Guard", karma: 240, dist: 999, dz: 0, dead: false, inCombat: false, los: true, siegeType: undefined, ...patch };
    push("aggro.town_guard", "engage-" + id, input, { isTownGuard: refIsTownGuard(input), canEngage: refGuardEngages(input) }, "boolean+integer", "reference_formula", {
      currentL2SoloBehavior: "native guard loop uses 2-D <=1000 and treats LOS as clear; no siegeType guard exclusion because NpcTemplate has no siege type yet.",
    });
  }
  for (const [id, patch] of [
    ["member-before-swarm", { festivalActive: true, festivalMember: true, festivalSwarm: false, baseRange: 500, horizontal: 500 }],
    ["nonmember-after-swarm", { festivalActive: true, festivalMember: false, festivalSwarm: true, baseRange: 500, horizontal: 100 }],
    ["member-at-swarm-1200", { festivalActive: true, festivalMember: true, festivalSwarm: true, baseRange: 500, horizontal: 1200 }],
    ["member-at-swarm-1201", { festivalActive: true, festivalMember: true, festivalSwarm: true, baseRange: 500, horizontal: 1201 }],
  ]) {
    const input = { ...base, ...patch };
    push("aggro.festival_swarm", id, input, { engages: refAggroEngages(input) }, "boolean+integer", "reference_formula", {
      currentL2SoloBehavior: "no festivalRun/swarmAt state in native aggro; Seven Signs festival membership and swarm range are absent.",
    });
  }
  addFile("aggro-detection.json", makeFile(rules, { generator: "verification/c4/gen-oracle-vectors.mjs", referenceCommit: ctx.JS_REF_COMMIT, methods: ["reference_formula", "reference_data_comparison"], citationIds: [] }, vectors));
}

// ---- hate table / target validity / social assist / targeting ----
function refHateFromDamage(d) { return Math.max(0, Number(d) || 0); }
function refHateAdd(hate, aggro) { return hate + aggro + (aggro === 0 ? 1 : 0); }
function refMostHated(entries) {
  let best = null, maxHate = 0;
  for (const e of entries) if (e.hate > maxHate) { best = e; maxHate = e.hate; }
  return best;
}
function refHateTransition(entries, action) {
  let list = entries.map((e) => ({ ...e }));
  const ensure = (id) => { let e = list.find((x) => x.id === id); if (!e) { e = { id, hate: 0 }; list.push(e); } return e; };
  if (action.type === "attack") { const e = ensure(action.target); const aggro = action.aggro; e.hate = refHateAdd(e.hate, aggro); }
  else if (action.type === "reduce") {
    if (action.target) { const e = list.find((x) => x.id === action.target); if (e) e.hate = Math.max(0, e.hate - action.amount); }
    else for (const e of list) e.hate = Math.max(0, e.hate - action.amount);
  } else if (action.type === "remove") list = list.filter((e) => e.id !== action.target);
  else if (action.type === "engage") { const e = ensure(action.target); if (e.hate <= 0 && !action.skipAggro) e.hate = 1; }
  const best = refMostHated(list);
  return { entries: list, selected: best ? best.id : null, selectedHate: best ? best.hate : 0 };
}
function refTargetValidity(i) {
  if (i.self) return { valid: false, canEngage: false, reason: "self" };
  if (i.state !== "alive") return { valid: false, canEngage: false, reason: i.state };
  if (i.nonGuardSiegeType) return { valid: false, canEngage: false, reason: "siege_type_cannot_engage" };
  if (i.passiveGrandBoss) return { valid: false, canEngage: false, reason: "passive_grand_boss_12002" };
  if (i.targetClass === "npc") return { valid: false, canEngage: false, reason: "ordinary_npc_not_target" };
  if (i.targetClass === "confusion_npc") return { valid: true, canEngage: false, reason: "confusion_target_uses_npc_damage_path" };
  if (i.siegeGuard) return { valid: i.canGuardAttack, canEngage: i.canGuardAttack, reason: i.canGuardAttack ? "siege_guard_allowed" : "can_guard_attack_false" };
  return { valid: true, canEngage: true, reason: "valid_playable_target" };
}
function refCanAssist(i) {
  if (i.helperIsAttacked || i.helperId === i.attackedId) return false;
  if (!i.helperAttackable || i.helperDead) return false;
  if (!i.scriptCall && i.helperInCombat) return false;
  if (i.helperClan !== i.attackedClan) return false;
  if (!i.scriptCall && i.attackerId && i.helperDestId === i.attackerId) return false;
  const dist = Math.hypot(i.helperX - i.attackedX, i.helperY - i.attackedY);
  if (dist > i.radius) return false;
  if (Math.abs(i.helperZ - i.attackedZ) > 600) return false;
  return i.los;
}
function buildAggroHate(ctx) {
  const { vec, makeFile, addFile } = ctx;
  const cite = [C.npcHate, "l2solo-js-npc", C.socialAggro, C.select, C.attackRequest, C.attackExec, C.lisvusAttackable, C.lisvusMonster, C.rustColdWorld, C.rustCombat, C.rustHotWorld];
  const rules = ["aggro.hate_table", "aggro.target_validity", "aggro.social_assist", "targeting.player_select_attack"];
  const vectors = [];
  const push = (ruleId, id, inputs, expected, arithmetic, method = "reference_formula", extra = {}) =>
    vectors.push({ ...vec(ruleId, id, inputs, expected, arithmetic, cite, method), ...extra });
  const hateNote = "hot NpcCombatState stores only target_id: no damage/hate accumulation, retarget, reduce/remove or getHating; first target sticks until invalid/timeout/out-of-range.";
  for (const [id, d] of [["from-damage-0", 0], ["from-damage-negative", -50], ["from-damage-nan", NaN], ["from-damage-float", 12.5], ["from-damage-positive", 100]]) {
    push("aggro.hate_table", id, { damage: d }, { hate: refHateFromDamage(d) }, "f64");
  }
  for (const [id, hate, aggro] of [["add-zero-engage-point", 10, 0], ["add-positive", 10, 5], ["add-negative", 10, -3], ["add-zero-to-zero", 0, 0]]) {
    push("aggro.hate_table", id, { hate, aggro }, { hate: refHateAdd(hate, aggro) }, "integer");
  }
  for (const [id, entries] of [
    ["most-hated-single", [{ id: "A", hate: 10 }]],
    ["most-hated-higher", [{ id: "A", hate: 10 }, { id: "B", hate: 100 }]],
    ["most-hated-tie-earliest", [{ id: "A", hate: 10 }, { id: "B", hate: 10 }]],
    ["most-hated-zero-none", [{ id: "A", hate: 0 }]],
    ["most-hated-negative-none", [{ id: "A", hate: -5 }]],
  ]) {
    const best = refMostHated(entries);
    push("aggro.hate_table", id, { entries }, { selected: best ? best.id : null, selectedHate: best ? best.hate : 0 }, "integer");
  }
  for (const [id, entries, action] of [
    ["switch-higher-hate", [{ id: "A", hate: 10 }], { type: "attack", target: "B", aggro: 100 }],
    ["switch-tie-earlier", [{ id: "A", hate: 10 }], { type: "attack", target: "B", aggro: 10 }],
    ["engage-zero-adds-one", [], { type: "engage", target: "A", skipAggro: false }],
    ["engage-skip-aggro", [], { type: "engage", target: "A", skipAggro: true }],
    ["reduce-single-to-zero", [{ id: "A", hate: 10 }, { id: "B", hate: 100 }], { type: "reduce", target: "B", amount: 100 }],
    ["reduce-all-to-zero", [{ id: "A", hate: 10 }, { id: "B", hate: 10 }], { type: "reduce", amount: 10 }],
    ["remove-retargets", [{ id: "A", hate: 10 }, { id: "B", hate: 100 }], { type: "remove", target: "B" }],
    ["remove-last-ends", [{ id: "A", hate: 10 }], { type: "remove", target: "A" }],
  ]) {
    push("aggro.hate_table", id, { entries, action }, refHateTransition(entries, action), "integer", "reference_formula", { currentL2SoloBehavior: hateNote });
  }
  for (const [id, patch] of [
    ["player-valid", { targetClass: "player" }], ["hot-bot-valid", { targetClass: "hot_bot" }], ["summon-valid", { targetClass: "summon" }],
    ["npc-invalid", { targetClass: "npc" }], ["confusion-npc-hidden-path", { targetClass: "confusion_npc" }],
    ["dead-invalid", { targetClass: "player", state: "dead" }], ["fake-dead-invalid", { targetClass: "player", state: "fake_dead" }],
    ["offline-invalid", { targetClass: "player", state: "offline" }], ["stale-session-invalid", { targetClass: "player", state: "stale" }],
    ["self-invalid", { targetClass: "player", self: true }], ["passive-grand-boss-12002", { targetClass: "player", passiveGrandBoss: true }],
    ["non-guard-siege-type", { targetClass: "player", nonGuardSiegeType: true }],
    ["siege-guard-allowed", { targetClass: "player", siegeGuard: true, canGuardAttack: true }],
    ["siege-guard-denied", { targetClass: "player", siegeGuard: true, canGuardAttack: false }],
    ["siege-guard-flag-allowed", { targetClass: "flag", siegeGuard: true, canGuardAttack: true }],
  ]) {
    const input = { targetClass: "player", state: "alive", self: false, siegeGuard: false, canGuardAttack: false, passiveGrandBoss: false, nonGuardSiegeType: false, ...patch };
    push("aggro.target_validity", id, input, refTargetValidity(input), "boolean");
  }
  const assistBase = { helperId: 2, attackedId: 1, helperIsAttacked: false, helperAttackable: true, helperDead: false, helperInCombat: false, scriptCall: false, helperClan: "orc", attackedClan: "orc", helperDestId: 0, attackerId: 10, helperX: 100, helperY: 0, helperZ: 0, attackedX: 0, attackedY: 0, attackedZ: 0, radius: 300, los: true };
  for (const [id, patch] of [
    ["same-clan-in-radius", {}], ["different-clan", { helperClan: "elf" }], ["radius-exact", { helperX: 300 }], ["radius-plus-1", { helperX: 301 }],
    ["z-600", { helperZ: 600 }], ["z-601", { helperZ: 601 }], ["in-combat-skipped", { helperInCombat: true }],
    ["script-12173-in-combat-allowed", { helperInCombat: true, scriptCall: true }], ["already-targeting-attacker", { helperDestId: 10 }],
    ["script-already-targeting-attacker-allowed", { helperDestId: 10, scriptCall: true }], ["helper-is-attacked", { helperIsAttacked: true }],
    ["helper-not-attackable", { helperAttackable: false }], ["helper-dead", { helperDead: true }], ["no-los", { los: false }],
  ]) {
    const input = { ...assistBase, ...patch };
    push("aggro.social_assist", id, input, { assist: refCanAssist(input) }, "boolean+integer");
  }
  for (const [id, input, expected] of [
    ["first-click-npc-selects", { clickCount: 1, targetClass: "npc" }, { action: "select", packets: ["DestSelected"] }],
    ["second-click-same-npc-attacks", { clickCount: 2, targetClass: "npc", sameTarget: true }, { action: "attack_request", packets: ["AttackRequest"] }],
    ["second-click-same-player-attacks", { clickCount: 2, targetClass: "player", sameTarget: true }, { action: "attack_request" }],
    ["unknown-object", { clickCount: 1, targetClass: "unknown" }, { action: "action_failed_and_delete_object", packets: ["ActionFailed", "DeleteObject"] }],
    ["peddler-private-store-second-click", { clickCount: 2, targetClass: "peddler", sameTarget: true, distance: 150 }, { action: "open_store" }],
    ["peddler-out-of-range", { clickCount: 2, targetClass: "peddler", sameTarget: true, distance: 151 }, { action: "approach_or_refuse" }],
    ["pickup-item-second-click", { clickCount: 2, targetClass: "item", sameTarget: true }, { action: "pickup" }],
    ["attack-request-dead-ignored", { request: "attack", targetDead: true }, { action: "ignore" }],
    ["attack-request-cannot-attack", { request: "attack", canAttack: false }, { action: "reject" }],
    ["attack-request-blocked-queues", { request: "attack", blocked: true }, { action: "queue_attack" }],
    ["attack-request-rooted-in-range", { request: "attack", rooted: true, inRange: true }, { action: "attack_from_authoritative_position" }],
    ["attack-request-same-melee-target", { request: "attack", sameMeleeTarget: true }, { action: "action_failed" }],
  ]) {
    push("targeting.player_select_attack", id, input, expected, "integer", "reference_formula", {
      note: "client interaction/protocol rule from Select.js/AttackRequest.js; not a C4 numeric formula.",
    });
  }
  addFile("aggro-hate.json", makeFile(rules, { generator: "verification/c4/gen-oracle-vectors.mjs", referenceCommit: ctx.JS_REF_COMMIT, methods: ["reference_formula"], citationIds: [] }, vectors));
}

// ---- spawn / respawn / day-night / corpses / managed spawns ----
function refRespawnDelayMs(respawnSec, biasSec, random) {
  const seconds = Math.max(0, Number(respawnSec) || 0);
  const bias = Math.max(0, Number(biasSec) || 0);
  return Math.round((seconds - bias + (random * bias * 2)) * 1000);
}
function refGrandBossDelayMs(hours, random) {
  if (!hours) return null;
  const roll = Math.max(0, Math.min(0.999999999, random));
  return (hours[0] - hours[1] + Math.floor(roll * (hours[1] * 2 + 1))) * 3600000;
}
function refOrfenBucket(roll) { return roll < 0.4 ? 0 : roll < 0.7 ? 1 : 2; }
function refPeriodActive(period, mode) {
  const p = period === "day" || period === "night" ? period : "always";
  return p === "always" || p === mode;
}
function refCorpseTime(templateMs, sweepable) {
  const t = Number(templateMs) || 0;
  return sweepable ? Math.max(t, 30000) : t;
}
function scanSpawnCatalogue(repoRoot) {
  const dir = path.join(repoRoot, "data/Npcs/Spawns");
  let defs = 0, instances = 0, night = 0, day = 0, always = 0, nightInstances = 0, dayInstances = 0, areas = 0, files = 0;
  for (const file of fs.readdirSync(dir).filter((f) => f.endsWith(".json") && !f.startsWith(".")).sort()) {
    const rows = JSON.parse(fs.readFileSync(path.join(dir, file), "utf8"));
    if (!Array.isArray(rows)) continue;
    files += 1;
    for (const area of rows) {
      areas += 1;
      for (const s of (area.spawns || [])) {
        defs += 1;
        const p = s.period === "day" || s.period === "night" ? s.period : "always";
        if (p === "night") { night += 1; nightInstances += Number(s.total || 1); } else if (p === "day") { day += 1; dayInstances += Number(s.total || 1); } else always += 1;
        instances += Number(s.total || 1);
      }
    }
  }
  return { files, areas, definitions: defs, instances, nightDefinitions: night, dayDefinitions: day, alwaysDefinitions: always, nightInstances, dayInstances };
}
function buildSpawnRespawn(ctx) {
  const { vec, makeFile, addFile, readRepoJson } = ctx;
  const cite = [C.spawnNpcs, C.grandBossRules, C.raidBossState, C.raidBossMinion, C.dayNightSpawn, C.npcDecay, C.gameTime, C.dataSpawns, C.dataGrandBosses, C.dataGroupLeaderMinions, C.dataRaidBossMinions, C.rustNpcWorld, C.rustCombat, C.rustWorldTime];
  const rules = ["spawn.territory_point", "spawn.respawn_delay", "spawn.grand_boss_respawn", "spawn.day_night_period", "spawn.corpse_decay", "spawn.managed_spawns"];
  const vectors = [];
  const push = (ruleId, id, inputs, expected, arithmetic, method = "reference_formula", extra = {}) =>
    vectors.push({ ...vec(ruleId, id, inputs, expected, arithmetic, cite, method), ...extra });
  const grand = readRepoJson("data/RaidBoss/c4_grand_bosses.json");
  // ordinary respawn delay
  for (const [id, respawn, bias, random] of [
    ["respawn-60-bias-0", 60, 0, 0], ["respawn-60-bias-10-r0", 60, 10, 0], ["respawn-60-bias-10-r0-25", 60, 10, 0.25],
    ["respawn-60-bias-10-r0-5", 60, 10, 0.5], ["respawn-60-bias-10-r0-75", 60, 10, 0.75], ["respawn-60-bias-10-r0999999", 60, 10, 0.999999],
    ["respawn-129600-bias-61200-r0", 129600, 61200, 0], ["respawn-129600-bias-61200-r05", 129600, 61200, 0.5],
    ["respawn-zero", 0, 0, 0.5], ["respawn-negative-clamped", -10, 5, 0.5],
  ]) {
    push("spawn.respawn_delay", id, { respawnSec: respawn, biasSec: bias, random }, { delayMs: refRespawnDelayMs(respawn, bias, random), shouldRespawn: (Number(respawn) || 0) > 0 }, "integer");
  }
  // territory sampling / Orfen / head rules
  for (const [id, roll] of [["orfen-roll-0", 0], ["orfen-roll-0-39", 0.39], ["orfen-roll-0-4", 0.4], ["orfen-roll-0-69", 0.69], ["orfen-roll-0-7", 0.7], ["orfen-roll-0-99", 0.99]]) {
    push("spawn.territory_point", id, { selfId: 12169, roll, coords: [{ locX: 100, locY: 200, locZ: 300 }, { locX: 1100, locY: 1200, locZ: 1300 }, { locX: 2100, locY: 2200, locZ: 2300 }], head: 0 }, { coordIndex: refOrfenBucket(roll) }, "integer");
  }
  for (const [id, selfId, coords, kind, randomA, randomB] of [
    ["fixed-coord-head-set", 20001, [{ locX: 10, locY: 20, locZ: 30, head: 1234 }], "Monster", 0.5, 0.5],
    ["fixed-coord-monster-head0-random", 20001, [{ locX: 10, locY: 20, locZ: 30, head: 0 }], "Monster", 0, 0.5],
    ["fixed-coord-npc-head0-keeps-zero", 20001, [{ locX: 10, locY: 20, locZ: 30, head: 0 }], "Citizen", 0, 0.5],
    ["random-coord-random-head", 20001, [{ locX: 10, locY: 20, locZ: 30, head: 1234 }, { locX: 40, locY: 50, locZ: 60, head: 5678 }], "Monster", 0.5, 0.5],
  ]) {
    const count = selfId === 12169 ? 3 : coords.length;
    const coord = selfId === 12169 ? coords[refOrfenBucket(randomA)] : coords[Math.floor(randomA * coords.length)];
    const head = kind === "Monster" && coord.head === 0 ? Math.floor(randomB * 65536) : coord.head;
    push("spawn.territory_point", id, { selfId, coords, kind, randomA, randomB, mode: "explicit" }, { coord, head, totalCount: count }, "f64+integer");
  }
  for (const [id, maxZ, geodataZ] of [["territory-z-no-geodata", -3200, null], ["territory-z-with-geodata", -3200, -3250]]) {
    push("spawn.territory_point", id, { bounds: [{ locX: 0, locY: 0, minZ: -3300, maxZ }, { locX: 100, locY: 0, minZ: -3300, maxZ }, { locX: 100, locY: 100, minZ: -3300, maxZ }], geodataZ, x: 40, y: 40 }, {
      z: geodataZ === null ? maxZ : geodataZ,
    }, "f64+integer", "reference_formula", {
      note: "JS territoryPoint uses GeodataEngine.getHeight(x, y, bounds[0].maxZ) and falls back to maxZ without geodata; native sample_territory_point always uses bounds[0].max_z (#197).",
      currentL2SoloBehavior: "native always returns bounds[0].max_z; bbox rejection with 64 tries + centroid fallback (JS random-point-in-shape).",
    });
  }
  const spawnAudit = scanSpawnCatalogue(ctx.REPO_ROOT);
  push("spawn.territory_point", "spawn-catalogue-audit", { source: "data/Npcs/Spawns/*.json" }, spawnAudit, "integer", "reference_data_comparison");

  // Grand Boss respawn
  for (const id of [12001, 12052, 12169]) {
    const hours = grand.respawnHours[id];
    for (const roll of [0, 0.5, 0.999999]) {
      push("spawn.grand_boss_respawn", "boss-" + id + "-roll-" + roll, { npcId: id, roll }, {
        hours, delayMs: refGrandBossDelayMs(hours, roll),
      }, "integer");
    }
  }
  for (const [id, npcId] of [["non-grand-boss-12002", 12002], ["ordinary-npc-20001", 20001]]) {
    push("spawn.grand_boss_respawn", id, { npcId, roll: 0.5 }, { delayMs: null, fallback: "ordinary respawn formula" }, "integer");
  }
  push("spawn.grand_boss_respawn", "grand-boss-respawn-audit", { source: "data/RaidBoss/c4_grand_bosses.json + l2-world-data/spawn.rs" }, {
    respawnHours: grand.respawnHours,
    allGrandBossRespawnHours: {
      12001: [36, 17],
      12052: [60, 23],
      12169: [48, 20],
      12211: [264, 72],
      12372: [168, 48],
      12374: [60, 20],
      12899: [264, 72],
    },
    minions: grand.minions.length, ambientSpawns: grand.ambientSpawns.length,
    locations: Object.keys(grand.locations || {}).length, orfenLair: !!grand.orfenLair, orfenZonePoints: (grand.orfenZone || []).length,
  }, "integer", "reference_data_comparison");
  push("spawn.grand_boss_respawn", "raid-boss-state-schema", { source: "l2-server/persistence.rs raid_boss_state" }, {
    fields: ["boss_id", "respawn_at_ms", "updated_at"],
    persistsAcrossReopen: true,
    deletesOnRespawn: true,
  }, "boolean+integer", "reference_data_comparison");

  // day/night period
  for (const period of ["always", "day", "night"]) {
    for (const mode of ["day", "night"]) {
      push("spawn.day_night_period", period + "-" + mode, { period, mode }, { active: refPeriodActive(period, mode) }, "boolean");
    }
  }
  for (const [id, gameMinute, expected] of [["night-first-minute", 0, true], ["night-minute-359", 359, true], ["day-minute-360", 360, false], ["day-minute-1439", 1439, false]]) {
    push("spawn.day_night_period", id, { gameMinute }, { isNight: gameMinute < 360 }, "boolean", "reference_formula", {
      note: "4-hour real day, 10 s per game minute, night = first 60 game minutes; native is_game_night matches this formula.",
    });
  }
  push("spawn.day_night_period", "period-revision", { oldRevision: 3, changed: true }, { newRevision: 4, staleRespawnSkipped: true }, "integer", "reference_formula", {
    note: "RemoveNpc.canRespawnDefinition requires unchanged periodRevision; native has no periodRevision and spawn_period_active is true only for Always|Day.",
    currentL2SoloBehavior: "35 night definitions / 35 instances are never spawned; no sunrise/sunset swap; booting at night still spawns day-only NPCs.",
  });
  push("spawn.day_night_period", "period-data-audit", { source: "data/Npcs/Spawns/*.json" }, {
    nightDefinitions: spawnAudit.nightDefinitions, dayDefinitions: spawnAudit.dayDefinitions, alwaysDefinitions: spawnAudit.alwaysDefinitions,
    nightInstances: spawnAudit.nightInstances, dayInstances: spawnAudit.dayInstances,
  }, "integer", "reference_data_comparison");

  // corpse decay
  for (const [id, templateMs, sweepable] of [
    ["sweepable-0", 0, true], ["sweepable-500", 500, true], ["sweepable-30000", 30000, true], ["sweepable-60000", 60000, true],
    ["non-sweepable-0", 0, false], ["non-sweepable-7000", 7000, false], ["non-sweepable-30000", 30000, false],
  ]) {
    push("spawn.corpse_decay", id, { templateMs, sweepable }, { corpseTimeMs: refCorpseTime(templateMs, sweepable) }, "integer");
  }
  for (const [id, failures] of [["decay-failure-1-retry", 1], ["decay-failure-2-retry", 2], ["decay-failure-3-discard", 3]]) {
    push("spawn.corpse_decay", id, { failures }, { action: failures >= 3 ? "discard" : "retry", retryDelayMs: failures >= 3 ? 0 : 1000 }, "integer", "reference_formula", {
      note: "NpcDecay retries every 1 s and discards after MAX_DECAY_FAILURES=3; native removes corpses with a single scheduled decay and no retry/discard path.",
    });
  }
  push("spawn.corpse_decay", "decay-schedule-audit", { source: "src/GameServer/World/Generics/NpcDecay.js" }, {
    retryDelayMs: 1000, maxDecayFailures: 3, respawnIndependentOfDecay: true,
  }, "integer", "reference_data_comparison");

  // managed spawns
  const groupLeaderSpawns = readRepoJson("data/Npcs/Minions/c4_group_leaders.json");
  const raidBossSpawns = readRepoJson("data/Npcs/Minions/c4_raid_bosses.json");
  const groupLeaderUniqueMinionIds = new Set(groupLeaderSpawns.map((r) => r.minionId)).size;
  push("spawn.managed_spawns", "special-groups-audit", { source: "data/RaidBoss/c4_grand_bosses.json + data/Npcs/Minions/*.json + l2-world-data/spawn.rs" }, {
    grandBossMinions: grand.minions.length, ambientSpawns: grand.ambientSpawns.length,
    groupLeaderMinionTemplates: readRepoJson("data/Npcs/c4_group_leader_minions.json").length,
    groupLeaderSpawnRows: groupLeaderSpawns.length,
    groupLeaderUniqueMinionIds,
    raidBossMinionTemplates: readRepoJson("data/Npcs/c4_raid_boss_minions.json").length,
    raidBossSpawnRows: raidBossSpawns.length,
    sealManagedSpawnIds: [10283, 10286, 8092, 8126],
    synthesizedSealManagedSpawnIds: [8093, 8094, 8113],
    allSealManagedSpawnIds: [10283, 10286, 8092, 8093, 8094, 8113, 8126],
    allSealManagedTemplatesLoaded: true,
    skipsSealManagedInStaticSpawn: true,
  }, "boolean+integer", "reference_data_comparison");
  for (const [id, selfId, expected] of [["seal-10283", 10283, true], ["seal-10286", 10286, true], ["seal-8092", 8092, true], ["seal-8126", 8126, true], ["normal-12001", 12001, false]]) {
    push("spawn.managed_spawns", id, { selfId }, { sealManaged: expected }, "boolean");
  }
  for (const [id, minion] of [["minion-queen-ant-12002", grand.minions[0]], ["minion-orfen-12169", grand.minions.find((m) => m.bossId === 12169) || grand.minions[0]]]) {
    push("spawn.managed_spawns", id, { bossId: minion.bossId, minionId: minion.minionId }, { min: minion.min, max: minion.max, respawnMs: minion.respawnMs, passive: minion.passive }, "integer", "reference_data_comparison");
  }
  grand.ambientSpawns.slice(0, 3).forEach((ambient, index) => {
    push("spawn.managed_spawns", "ambient-" + index + "-" + ambient.selfId, { selfId: ambient.selfId }, { name: ambient.name, total: ambient.total, respawn: ambient.respawn, bias: ambient.bias, coords: ambient.coords.length }, "integer", "reference_data_comparison");
  });
  addFile("spawn-respawn.json", makeFile(rules, { generator: "verification/c4/gen-oracle-vectors.mjs", referenceCommit: ctx.JS_REF_COMMIT, methods: ["reference_formula", "reference_data_comparison"], citationIds: [] }, vectors));
}

// ---- restart locations / arena death / escape-recall ----
function refRestartSelection(i) {
  const hallRestart = i.location === 1 ? (!i.siege && i.hall) : false;
  const castleRestart = i.location === 2 ? i.castle : false;
  const flagRestart = i.location === 3 ? i.hq : false;
  if (i.location === 1 && !hallRestart) return { accepted: false, action: "ActionFailed" };
  if (i.location === 2 && !castleRestart) return { accepted: false, action: "ActionFailed" };
  if (i.location === 3 && !flagRestart) return { accepted: false, action: "ActionFailed" };
  const arena = i.arenaDeath && i.duel;
  let destination;
  if (arena) destination = "giran_arena_restart";
  else if (hallRestart) destination = "clan_hall_restart";
  else if (castleRestart) destination = "castle_restart";
  else if (flagRestart) destination = "siege_hq_restart";
  else if (i.siegeTown) destination = "siege_town_restart";
  else destination = "town_chaotic_restart";
  return {
    accepted: true, destination,
    reason: hallRestart && !arena ? "restart_to_clan_hall" : "restart_to_town",
    followCompanions: !(castleRestart || flagRestart),
    dieFlags: { clanHall: !i.siege && i.hall, castle: i.castle, headquarters: i.hq },
    releaseArena: arena,
  };
}
function buildRestartLocations(ctx) {
  const { vec, makeFile, addFile } = ctx;
  const cite = [C.restartPoint, C.dieJs, C.reviveJs, C.clanHallRuntime, C.castleServices, C.siegeRuntime, C.giranArena, C.karmaJs, C.townRespawnJs, C.lisvusRestart, C.rustInteraction, C.rustWorldData];
  const rules = ["restart.location_flags", "restart.arena_death", "restart.escape_recall"];
  const vectors = [];
  const push = (ruleId, id, inputs, expected, arithmetic, method = "reference_formula", extra = {}) =>
    vectors.push({ ...vec(ruleId, id, inputs, expected, arithmetic, cite, method), ...extra });
  const base = { location: 0, siege: false, hall: false, castle: false, hq: false, arenaDeath: false, duel: false, siegeTown: false };
  const nativeNote = "native on_restart_point accepts only location 0 and rejects 1/2/3 with ActionFailed; Die flags are always encoded false; town restart now emits SocialAction 9, but locations 1/2/3 and recovery EXP remain absent.";
  for (const [id, patch] of [
    ["location-0-town", {}], ["location-0-ignores-hall-castle", { hall: true, castle: true, hq: true }],
    ["location-1-clan-hall", { location: 1, hall: true }], ["location-1-during-siege-rejected", { location: 1, hall: true, siege: true }],
    ["location-1-no-hall-rejected", { location: 1 }], ["location-2-castle", { location: 2, castle: true }],
    ["location-2-no-castle-rejected", { location: 2 }], ["location-3-hq", { location: 3, hq: true }], ["location-3-no-hq-rejected", { location: 3 }],
    ["priority-clan-hall-over-castle", { location: 1, hall: true, castle: true }],
    ["arena-death-overrides-town", { arenaDeath: true, duel: true }], ["arena-death-overrides-hall", { location: 1, hall: true, arenaDeath: true, duel: true }],
    ["arena-flag-without-duel-ignored", { arenaDeath: true, duel: false }],
    ["siege-town-fallback", { siegeTown: true }], ["castle-restart-no-companions", { location: 2, castle: true, hall: true }],
  ]) {
    const input = { ...base, ...patch };
    push("restart.location_flags", id, input, refRestartSelection(input), "boolean+integer", "reference_formula", { currentL2SoloBehavior: nativeNote });
  }
  push("restart.arena_death", "arena-restart-point", { source: "GiranArena.RESTART" }, {
    destination: { locX: 73890, locY: 142656, locZ: -3778 }, deathContextArena: true, pkDropSkipped: true,
    expRestorePercent: null, reason: "restart_to_town", release: "player_death", pvpFlagAndTallySuppressed: true,
  }, "integer", "reference_formula", {
    currentL2SoloBehavior: "no native arena/duel runtime; death.rs never sets arena/duel context and no arena restart data is loaded.",
  });
  for (const [id, input, expected] of [
    ["arena-death-suppresses-pk-drop", { arenaDuel: true, activeSiege: false }, { pkDropSkipped: true, deathPenaltyContext: "arena" }],
    ["arena-death-suppresses-exp-penalty", { arenaDuel: true, activeSiege: false }, { expLoss: 0, reason: "arena" }],
    ["arena-death-no-exp-restore", { arenaDuel: true }, { restoreExpPercent: null, reason: "restart_to_town" }],
  ]) {
    push("restart.arena_death", id, input, expected, "boolean+integer", "reference_formula");
  }
  for (const [id, karma, town, route, expected] of [
    ["karma-0-giran-walk", 0, "Giran", { fee: 0, scroll: false, method: "walk" }, { closesTowns: false, townFor: "Giran", allowed: true }],
    ["karma-1-giran-walk", 1, "Giran", { fee: 0, scroll: false, method: "walk" }, { closesTowns: true, townFor: "Floran Village", allowed: false }],
    ["karma-240-floran-walk", 240, "Floran Village", { fee: 0, scroll: false, method: "walk" }, { closesTowns: true, townFor: "Floran Village", allowed: true }],
    ["karma-240-floran-meeting-route", 240, "Floran Village", { fee: 0, scroll: false, method: "meeting:12" }, { closesTowns: true, townFor: "Floran Village", allowed: true }],
    ["karma-240-floran-paid-fee", 240, "Floran Village", { fee: 100, scroll: false, method: "walk" }, { closesTowns: true, townFor: "Floran Village", allowed: false }],
    ["karma-240-floran-scroll", 240, "Floran Village", { fee: 0, scroll: true, method: "walk" }, { closesTowns: true, townFor: "Floran Village", allowed: false }],
    ["karma-240-floran-gatekeeper", 240, "Floran Village", { fee: 0, scroll: false, method: "gatekeeper" }, { closesTowns: true, townFor: "Floran Village", allowed: false }],
  ]) {
    const closes = Number(karma) > 0;
    const allowed = !closes || (town === "Floran Village" && route.fee === 0 && !route.scroll && (route.method === "walk" || /^meeting:[1-9][0-9]*$/.test(route.method)));
    push("restart.escape_recall", id, { karma, town, route }, { closesTowns: closes, townFor: closes ? "Floran Village" : town, allowed }, "boolean+integer", "reference_formula", {
      note: "recall/escape dispatch itself is D3b; this rule owns destination/route policy (Karma.townFor/meetingRouteAllowed).",
      currentL2SoloBehavior: "native has no Scroll of Escape/recall/escape skill/item dispatch; only gatekeeper refusal and bot-travel policy exist.",
    });
  }
  addFile("restart-locations.json", makeFile(rules, { generator: "verification/c4/gen-oracle-vectors.mjs", referenceCommit: ctx.JS_REF_COMMIT, methods: ["reference_formula"], citationIds: [] }, vectors));
}

// ---- NPC AI boundaries ----
function refCategory(skill) {
  const e = String(skill.effect || "").toLowerCase();
  if (e === "stun" || e === "paralyze") return "hard_control";
  if (e === "sleep") return "sleep";
  if (e === "root") return "root";
  if (["silence", "physical_mute", "magic_mute", "mute"].includes(e) || skill.physicalMute || skill.magicMute) return "mute";
  if (skill.effectType === "debuff") return "debuff";
  return "damage";
}
function refChance(kind, close, aiType, targetAiType) {
  if (kind === "hard_control") return close ? 10 : 7;
  if (kind === "sleep") return 1;
  if (kind === "root") return 8;
  if (kind === "mute") return (targetAiType === "mage" || targetAiType === "balanced") ? 8 : 3;
  if (kind === "debuff") {
    let v = 5;
    if (aiType === "fighter" && ["mage", "archer"].includes(targetAiType)) v = 3;
    if (aiType === "mage" && targetAiType !== "mage") v = 4;
    if (close) v += 3;
    return v;
  }
  if (aiType === "mage") return close ? 35 : 25;
  if (aiType === "balanced") return close ? 12 : (targetAiType === "mage" ? 2 : 5);
  if (aiType === "archer") return close ? 12 : 3;
  if (close) return 12;
  return targetAiType === "mage" ? 1 : 3;
}
function refAiTypeFor(explicit, skills, attackRadius) {
  if (explicit && ["fighter", "mage", "balanced", "archer"].includes(explicit)) return explicit;
  const caster = skills.some((s) => s.target === "enemy" && s.spell === true && (Number(s.distance) || 0) >= 200 && !s.effect);
  if (caster) return "mage";
  if (Number(attackRadius) >= 200) return "archer";
  return "fighter";
}
function refSelectSkill(input) {
  const skills = input.skills || [];
  const usable = new Set(input.usable || []);
  const needed = new Set(input.buffNeeded || []);
  const rng = [...(input.rng || [])];
  const nextRoll = () => (rng.length ? rng.shift() : 1);
  const buffs = skills.filter((s) => s.target === "self" && s.effectType === "buff" && s.effect);
  const buff = buffs.find((s) => usable.has(s.id) && needed.has(s.id));
  if (buff) return { skill: buff.id, category: "buff" };
  if (input.hasTarget === false) return null;
  const enemy = Object.fromEntries(["hard_control", "sleep", "root", "mute", "debuff", "damage"].map((k) => [k, []]));
  for (const s of skills) if (s.target === "enemy") enemy[refCategory(s)].push(s);
  const imp = input.impairments || {};
  const aiType = input.aiType || "fighter";
  const targetAiType = input.targetAiType || "fighter";
  const pick = (kind, allowed = true) => {
    if (!allowed) return null;
    const selected = enemy[kind].find((s) => {
      if (!usable.has(s.id)) return false;
      return nextRoll() * 100 <= refChance(kind, (Number(s.distance) || 0) < 200, aiType, targetAiType);
    });
    return selected ? { skill: selected.id, category: kind } : null;
  };
  return pick("hard_control", !imp.disabled) || pick("sleep", !imp.disabled) || pick("root", !imp.rooted)
    || pick("mute", !imp.silenced) || pick("debuff", input.debuffReady !== false) || pick("damage");
}
function buildNpcAi(ctx) {
  const { vec, makeFile, addFile, readRepoJson } = ctx;
  const cite = [C.npcCombatChoice, C.npcWander, "l2solo-js-npc", C.dataWander, C.attackRequest, C.lisvusAttackableAi, C.rustColdWorld, C.rustCombat, C.rustNpcWorld];
  const rules = ["npc.ai.combat_skill_choice", "npc.ai.combat_loop", "npc.ai.wander_return", "npc.ai.control_suspend"];
  const vectors = [];
  const push = (ruleId, id, inputs, expected, arithmetic, method = "reference_formula", extra = {}) =>
    vectors.push({ ...vec(ruleId, id, inputs, expected, arithmetic, cite, method), ...extra });
  const chanceCases = [
    ["hard-close", "hard_control", true, "fighter", "fighter"], ["hard-far", "hard_control", false, "fighter", "fighter"],
    ["sleep", "sleep", true, "fighter", "fighter"], ["root", "root", true, "fighter", "fighter"],
    ["mute-mage-target", "mute", true, "fighter", "mage"], ["mute-balanced-target", "mute", true, "fighter", "balanced"], ["mute-fighter-target", "mute", true, "fighter", "fighter"],
    ["debuff-fighter-mage-close", "debuff", true, "fighter", "mage"], ["debuff-fighter-mage-far", "debuff", false, "fighter", "mage"],
    ["debuff-fighter-archer-far", "debuff", false, "fighter", "archer"], ["debuff-fighter-fighter-close", "debuff", true, "fighter", "fighter"],
    ["debuff-mage-fighter-close", "debuff", true, "mage", "fighter"], ["debuff-mage-fighter-far", "debuff", false, "mage", "fighter"],
    ["debuff-mage-mage-close", "debuff", true, "mage", "mage"],
    ["damage-mage-close", "damage", true, "mage", "fighter"], ["damage-mage-far", "damage", false, "mage", "fighter"],
    ["damage-balanced-close", "damage", true, "balanced", "fighter"], ["damage-balanced-far-mage", "damage", false, "balanced", "mage"], ["damage-balanced-far", "damage", false, "balanced", "fighter"],
    ["damage-archer-close", "damage", true, "archer", "fighter"], ["damage-archer-far", "damage", false, "archer", "fighter"],
    ["damage-fighter-close", "damage", true, "fighter", "fighter"], ["damage-fighter-far-mage", "damage", false, "fighter", "mage"], ["damage-fighter-far", "damage", false, "fighter", "fighter"],
  ];
  for (const [id, kind, close, aiType, targetAiType] of chanceCases) {
    push("npc.ai.combat_skill_choice", "chance-" + id, { kind, close, aiType, targetAiType }, { chancePct: refChance(kind, close, aiType, targetAiType) }, "integer");
  }
  for (const [id, explicit, skills, radius] of [
    ["explicit-archer", "archer", [], 50], ["caster-mage", null, [{ target: "enemy", spell: true, distance: 300, effect: "" }], 50],
    ["archer-radius", null, [], 200], ["fighter-radius", null, [], 199], ["explicit-overrides", "fighter", [{ target: "enemy", spell: true, distance: 300, effect: "" }], 300],
  ]) {
    push("npc.ai.combat_skill_choice", "ai-type-" + id, { explicit, skills, attackRadius: radius }, { aiType: refAiTypeFor(explicit, skills, radius) }, "integer");
  }
  for (const [id, reuse] of [["reuse-0", 0], ["reuse-500", 500], ["reuse-1000", 1000], ["reuse-5000", 5000]]) {
    push("npc.ai.combat_skill_choice", id, { reuse }, { reuseMs: Math.max(1000, reuse) }, "integer");
  }
  const skill = (id, extra) => ({ id, target: "enemy", effect: "", effectType: "damage", distance: 300, spell: false, ...extra });
  const selfBuff = (id) => ({ id, target: "self", effect: "pAtk", effectType: "buff", distance: 0, spell: false });
  for (const [id, input] of [
    ["self-buff-first", { skills: [selfBuff("b1"), skill("d1")], usable: ["b1", "d1"], buffNeeded: ["b1"], hasTarget: true, aiType: "fighter", targetAiType: "fighter", rng: [] }],
    ["self-buff-not-needed-falls-through", { skills: [selfBuff("b1"), skill("d1")], usable: ["b1", "d1"], buffNeeded: [], hasTarget: true, aiType: "fighter", targetAiType: "fighter", rng: [0.9, 0] }],
    ["hard-control-pass", { skills: [skill("h1", { effect: "stun", distance: 50 }), skill("d1")], usable: ["h1", "d1"], buffNeeded: [], hasTarget: true, aiType: "fighter", targetAiType: "fighter", rng: [0.09] }],
    ["hard-control-fail-damage-pass", { skills: [skill("h1", { effect: "stun", distance: 50 }), skill("d1")], usable: ["h1", "d1"], buffNeeded: [], hasTarget: true, aiType: "fighter", targetAiType: "fighter", rng: [0.11, 0] }],
    ["disabled-skips-control-takes-root", { skills: [skill("h1", { effect: "stun", distance: 50 }), skill("r1", { effect: "root" })], usable: ["h1", "r1"], buffNeeded: [], hasTarget: true, impairments: { disabled: true }, aiType: "fighter", targetAiType: "fighter", rng: [0] }],
    ["rooted-skips-root", { skills: [skill("r1", { effect: "root" }), skill("d1")], usable: ["r1", "d1"], buffNeeded: [], hasTarget: true, impairments: { rooted: true }, aiType: "fighter", targetAiType: "fighter", rng: [0.9, 0] }],
    ["silenced-skips-mute", { skills: [skill("m1", { effect: "silence" }), skill("d1")], usable: ["m1", "d1"], buffNeeded: [], hasTarget: true, impairments: { silenced: true }, aiType: "fighter", targetAiType: "mage", rng: [0.9, 0] }],
    ["debuff-gap-blocks-debuff", { skills: [skill("db1", { effectType: "debuff" }), skill("d1")], usable: ["db1", "d1"], buffNeeded: [], hasTarget: true, debuffReady: false, aiType: "fighter", targetAiType: "fighter", rng: [0.9, 0] }],
    ["no-target-no-enemy-action", { skills: [skill("d1")], usable: ["d1"], buffNeeded: [], hasTarget: false, aiType: "fighter", targetAiType: "fighter", rng: [0] }],
    ["nothing-usable-melee", { skills: [skill("d1")], usable: [], buffNeeded: [], hasTarget: true, aiType: "fighter", targetAiType: "fighter", rng: [] }],
  ]) {
    push("npc.ai.combat_skill_choice", id, input, { selected: refSelectSkill(input) }, "f64+integer");
  }
  push("npc.ai.combat_skill_choice", "debuff-gap-ms", { source: "NpcCombatChoice.DEBUFF_GAP_MS" }, { debuffGapMs: 6000, reuseFloorMs: 1000 }, "integer", "reference_data_comparison", {
    currentL2SoloBehavior: "cold l2-cold-world-core npc_choice is an exact port and is used by cold mob_action/fight_loop; hot NPC loop only melee-swings and never selects combat skills (#191).",
  });

  // combat loop thresholds and actions
  for (const [id, distance] of [["out-of-reach-3999", 3999], ["out-of-reach-4000", 4000], ["out-of-reach-4001", 4001]]) {
    push("npc.ai.combat_loop", id, { distance2d: distance }, { forgetTarget: distance >= 4000 }, "boolean+integer");
  }
  for (const [id, elapsed] of [["timeout-119999", 119999], ["timeout-120000", 120000], ["timeout-120001", 120001]]) {
    push("npc.ai.combat_loop", id, { elapsedMs: elapsed }, { timeout: elapsed >= 120000 }, "boolean+integer");
  }
  for (const [id, dist3d, atkRange] of [["range-exact-plus-1", 101, 100], ["range-plus-2", 102, 100]]) {
    push("npc.ai.combat_loop", id, { dist3d, atkRange }, { inAttackRange: dist3d <= atkRange + 1 }, "boolean+integer");
  }
  push("npc.ai.combat_loop", "loop-timing-constants", { source: "l2-hot-world-core/npc_ai.rs + l2-hot-world-core/multi_rate.rs" }, {
    combatStartDelayMs: 1000,
    nativeTickHz: 32,
    chaseGiveUpRange: 4000,
    chaseMaxZDiff: 500,
    attackTimeoutMs: 120000,
    invalidTargetEndsFight: true,
    deadTargetEndsFight: true,
    fakeDeadTargetEndsFight: true,
    inRangeAttacks: true,
  }, "boolean+integer", "reference_data_comparison");
  for (const [id, input, expected] of [
    ["target-invalid-ends", { targetValid: false }, { action: "end_fight" }],
    ["target-dead-ends", { targetDead: true }, { action: "end_fight" }],
    ["target-fake-dead-ends", { targetFakeDead: true }, { action: "end_fight" }],
    ["distance-4000-forgets-one-target", { distance2d: 4000, hatedCount: 2 }, { action: "forget_target_retarget", nativeAction: "end_fight" }],
    ["timeout-forgets-one-target", { elapsedMs: 120000, hatedCount: 2 }, { action: "forget_target_retarget", nativeAction: "end_fight" }],
    ["no-los-no-straight-walk-path", { sees: false, straightWalk: false }, { action: "request_astar_path" }],
    ["no-los-straight-walk", { sees: false, straightWalk: true }, { action: "move_straight" }],
    ["in-range-attacks", { sees: true, inRange: true }, { action: "attack_or_skill" }],
    ["control-suspends", { impaired: true }, { action: "wait_preserve_target" }],
  ]) {
    push("npc.ai.combat_loop", "action-" + id, input, expected, "boolean+integer", "reference_formula", {
      currentL2SoloBehavior: "hot loop keeps one target, melee-only, no LOS/A* pathing; timeout/out-of-reach ends fight.",
    });
  }

  for (const [id, distance3d, dz] of [
    ["chase-3d-below-4000", 3999, 500],
    ["chase-3d-diagonal-4005", 4005.36, 450],
    ["chase-dz-501-drops", 501, 501],
    ["chase-dz-neg-501-drops", 501, -501],
  ]) {
    push("npc.ai.combat_loop", id, { distance3d, dz }, { forgetTarget: distance3d >= 4000 || Math.abs(dz) > 500 }, "boolean+float");
  }

  // wander / return-home
  const wanderData = readRepoJson("data/Npcs/wander-exclusions.json");
  const excluded = new Set(Object.values(wanderData.groups).flat());
  const excludedByGroup = Object.fromEntries(Object.entries(wanderData.groups).map(([g, ids]) => [g, ids[0]]));
  function refWanderEligible(i) {
    return i.kind === "Monster" && (i.hasSpawnDef || i.siegeGuard) && !excluded.has(i.selfId)
      && !i.raidBoss && !i.summon && !i.pet && !i.minion && !i.questMonster && !i.townGuard
      && i.alive && !i.inCombat && !i.inMotion && !i.blocked && !i.invisible && i.walkSpd > 0;
  }
  const wanderBase = { selfId: 20001, kind: "Monster", hasSpawnDef: true, siegeGuard: false, raidBoss: false, summon: false, pet: false, minion: false, questMonster: false, townGuard: false, alive: true, inCombat: false, inMotion: false, blocked: false, invisible: false, walkSpd: 40 };
  for (const [id, patch] of [
    ["eligible-monster", {}], ["town-guard", { townGuard: true }], ["raid-boss", { raidBoss: true }], ["minion", { minion: true }],
    ["quest-monster", { questMonster: true }], ["dead", { alive: false }], ["in-combat", { inCombat: true }], ["in-motion", { inMotion: true }],
    ["blocked", { blocked: true }], ["invisible", { invisible: true }], ["zero-walk-speed", { walkSpd: 0 }], ["siege-guard-without-spawn", { hasSpawnDef: false, siegeGuard: true }],
  ]) {
    const input = { ...wanderBase, ...patch };
    push("npc.ai.wander_return", "eligible-" + id, input, { eligible: refWanderEligible(input) }, "boolean+integer");
  }
  for (const [group, selfId] of Object.entries(excludedByGroup)) {
    const input = { ...wanderBase, selfId };
    push("npc.ai.wander_return", "excluded-" + group.toLowerCase(), input, { excluded: excluded.has(selfId), eligible: refWanderEligible(input) }, "boolean+integer", "reference_data_comparison");
  }
  for (const [id, distance] of [["away-fixed-400", 400], ["away-fixed-401", 401]]) {
    push("npc.ai.wander_return", id, { distance2d: distance }, { awayFromHome: distance > 400 }, "boolean+integer");
  }
  for (const [id, distance, insideFrom, homeInside] of [["away-territory-300", 300, true, true], ["away-territory-301", 301, true, true], ["outside-polygon", 0, false, true], ["home-outside-no-return", 500, true, false]]) {
    const away = (distance > 300 || !insideFrom) && homeInside;
    push("npc.ai.wander_return", id, { distance2d: distance, insideFrom, homeInside }, { awayFromHome: away }, "boolean+integer");
  }
  function refLimitStep(from, to, maxDistance) {
    const distance = Math.hypot(to.locX - from.locX, to.locY - from.locY);
    const ratio = Math.min(1, maxDistance / Math.max(1, distance));
    return { locX: Math.round(from.locX + (to.locX - from.locX) * ratio), locY: Math.round(from.locY + (to.locY - from.locY) * ratio), locZ: from.locZ };
  }
  for (const [id, from, home, random] of [
    ["drift-at-home-low", { locX: 1000, locY: 1000, locZ: 0 }, { locX: 1000, locY: 1000 }, 0],
    ["drift-at-home-mid", { locX: 1000, locY: 1000, locZ: 0 }, { locX: 1000, locY: 1000 }, 0.5],
    ["return-home-step-limited", { locX: 1600, locY: 1000, locZ: 0 }, { locX: 1000, locY: 1000 }, 0.5],
  ]) {
    const away = Math.hypot(from.locX - home.locX, from.locY - home.locY) > 400;
    const target = away ? { locX: home.locX, locY: home.locY } : { locX: home.locX + Math.floor(random * 400) - 200, locY: home.locY + Math.floor(random * 400) - 200 };
    const dest = refLimitStep(from, target, 400);
    push("npc.ai.wander_return", id, { from, home, random, maxStep: 400 }, { away, destination: dest }, "f64+integer", "reference_formula", {
      note: "L2Solo caps DRIFT_RANGE*2=400 step, 32 geo checks and 128 active walks; C4/Lisvus values are WALK_RATE=30, MaxDriftRange=200 and territory/home rules.",
      currentL2SoloBehavior: "no wander/return-home state or tick in hot server; NPCs stand at spawn until aggro and stay at the last chase point after a fight.",
    });
  }
  for (const [id, random] of [["walk-roll-0-triggers", 0], ["walk-roll-0-03-triggers", 0.03], ["walk-roll-0-04-skipped", 0.04]]) {
    push("npc.ai.wander_return", id, { random, walkRate: 30 }, { wanderThisTick: Math.floor(random * 30) === 0 }, "boolean+integer");
  }
  push("npc.ai.wander_return", "wander-exclusions-audit", { source: "data/Npcs/wander-exclusions.json" }, {
    totalExcluded: excluded.size, groups: Object.fromEntries(Object.entries(wanderData.groups).map(([g, ids]) => [g, ids.length])),
    walkRate: 30, driftRange: 200, territoryRadius: 300, awayThreshold: 400, maxGeoChecks: 32, maxActiveWalks: 128,
  }, "integer", "reference_data_comparison");

  // control / impairment
  for (const [id, flags] of [
    ["none", {}], ["stun", { stun: true }], ["sleep", { sleep: true }], ["paralyze", { paralyze: true }], ["fear", { fear: true }],
    ["root", { root: true }], ["physical-mute", { physicalMute: true }], ["silence", { silence: true }], ["root-plus-stun", { root: true, stun: true }],
  ]) {
    const loop = !!(flags.stun || flags.sleep || flags.paralyze || flags.fear);
    const rootOnly = !!flags.root && !loop;
    push("npc.ai.control_suspend", id, flags, {
      canMove: !loop && !rootOnly, canAttack: !loop, loopSuspended: loop, meleeAllowed: !loop,
      castBlocked: loop || !!flags.physicalMute || !!flags.silence, targetPreserved: true,
    }, "boolean");
  }
  for (const [id, input, expected] of [
    ["fake-death-target-ends", { targetFakeDead: true }, { action: "end_fight_preserve_aggro" }],
    ["control-end-restarts-chase", { controlExpired: true, pendingPath: true }, { action: "restart_chase_reset_retries", preserveAggro: true }],
    ["physical-mute-does-not-block-melee", { physicalMute: true }, { meleeAllowed: true, physicalSkillsBlocked: true }],
  ]) {
    push("npc.ai.control_suspend", id, input, expected, "boolean");
  }
  addFile("npc-ai.json", makeFile(rules, { generator: "verification/c4/gen-oracle-vectors.mjs", referenceCommit: ctx.JS_REF_COMMIT, methods: ["reference_formula", "reference_data_comparison"], citationIds: [] }, vectors));
}

// ---- D4 prototype boundary ----
function readLeanTheorems(repoRoot, rel) {
  const text = fs.readFileSync(path.join(repoRoot, rel), "utf8");
  return [...text.matchAll(/^theorem ([A-Za-z0-9_]+)/gm)].map((m) => m[1]);
}
function buildD4Prototype(ctx) {
  const { vec, makeFile, addFile, readRepoJson } = ctx;
  const cite = [C.geoLean, C.geoVerified, C.rustPlannerLean, C.rustWishLean, C.rustCombatLean, C.geoRelease, C.dataAggro, C.dataWander];
  const rules = ["prototype.geodata_model"];
  const vectors = [];
  const push = (ruleId, id, inputs, expected, arithmetic, method = "reference_data_comparison", extra = {}) =>
    vectors.push({ ...vec(ruleId, id, inputs, expected, arithmetic, cite, method), ...extra });
  const geoTheorems = readLeanTheorems(ctx.REPO_ROOT, "formal/aeneas/geodata/GeodataLean/Proofs.lean");
  const plannerTheorems = readLeanTheorems(ctx.REPO_ROOT, "formal/aeneas/planner/PlannerLean/Proofs.lean");
  const wishTheorems = readLeanTheorems(ctx.REPO_ROOT, "formal/aeneas/wish/WishLean/Proofs.lean");
  const combatTheorems = readLeanTheorems(ctx.REPO_ROOT, "formal/aeneas/combat/CombatLean/Proofs.lean");
  const manifest = readRepoJson("scripts/geodata-release.json").manifest;
  push("prototype.geodata_model", "geodata-proof-inventory", { module: "formal/aeneas/geodata/GeodataLean/Proofs.lean" }, {
    theorems: geoTheorems, count: geoTheorems.length,
    rules: ["geodata.cell_decode", "geodata.cell_step_rule", "geodata.region_cell_index", "geodata.los", "geodata.astar_heuristic"],
    verifiedFunctions: ["decode_cell_z", "decode_cell_nswe", "cell_step_allowed", "block_index_in_region", "cell_in_block", "vertical_heuristic_units", "see_over_clear"],
  }, "integer", "reference_data_comparison", {
    note: "Promoted Aeneas-verified pair l2-geodata-verified -> l2-geodata-lean; geodata-manifest audit records 141 regions + excluded 15_21.",
    unproven: ["block-type dispatch/nearest-layer fallback", "full LOS sampling", "straight-walk/A* chains", "barriers/obstacles/data loading"],
    geodataManifest: { regions: manifest.regions.length, excludedRegions: manifest.excludedRegions, bytes: manifest.regions.reduce((s, r) => s + r.bytes, 0), releaseSha256: readRepoJson("scripts/geodata-release.json").sha256 },
  });
  addFile("d4-prototype-boundary.json", makeFile(rules, { generator: "verification/c4/gen-oracle-vectors.mjs", referenceCommit: ctx.JS_REF_COMMIT, methods: ["reference_data_comparison"], citationIds: [] }, vectors));
}

// ---- D5: PvP flag/kill-credit/relation/suppression/config ----
function refFlagPhase(now, expiry, blink) {
  if (expiry <= now) return "inactive";
  if (blink && expiry - now <= 5000) return "blink";
  return "active";
}
function refFlagTrigger(i) {
  return i.attackerPlayable && i.targetPlayable && !i.sameActingPlayer && i.triggerAllowed && !i.suppression && !(i.targetKarma > 0);
}
function refKillOutcome(killerKarma, victimKarma, victimFlagged, mutualWar, victimIsPlayer) {
  const killerWhite = !(killerKarma > 0), victimWhite = !(victimKarma > 0);
  const onlyPlayer = (o) => (victimIsPlayer ? o : "none");
  if (killerWhite && victimWhite && victimFlagged) return onlyPlayer("pvp");
  if (mutualWar) return onlyPlayer("pvp");
  if (!victimWhite) return onlyPlayer("pvp");
  if (!victimFlagged) return victimIsPlayer ? "pk" : "karma";
  return "none";
}
function refCreditKill(i) {
  if (!i.killerPlayable || !i.victimPlayable || i.sameActingPlayer || i.arenaDuel || i.siegeFieldDefeat) {
    return { outcome: "none", applyTally: false, clearVictimFlag: false };
  }
  let outcome = refKillOutcome(i.killerKarma, i.victimKarma, i.victimFlagged, i.mutualWar, i.victimIsPlayer);
  if (i.pvpZone) outcome = "none";
  else if (i.siegeBattlefield && (outcome === "pk" || outcome === "karma")) outcome = "none";
  return { outcome, applyTally: outcome !== "none", clearVictimFlag: !!i.victimIsPlayer };
}
function refRelationMask(i) {
  let mask = 0;
  if (i.pvpFlag) mask |= 2;
  if (i.karma > 0) mask |= 4;
  if (i.clan) mask |= 64;
  if (i.clanLeader) mask |= 128;
  if (i.sameParty) { mask |= 32; mask |= [16, 8, 7, 6, 5, 4, 3, 2, 1][i.partyIndex]; }
  if (i.siegeState !== 0) {
    mask |= 512;
    mask |= i.siegeState !== i.targetSiegeState ? 4096 : 2048;
    if (i.siegeState === 1) mask |= 1024;
  }
  if (i.targetAtWarWithMyClan) { mask |= 65536; if (i.myClanAtWarWithTarget) mask |= 32768; }
  return mask;
}
function refAutoAttackable(i) {
  if (i.attackerNull || i.attackerSelf || i.attackerOwnPet) return false;
  if (i.attackerMonster) return true;
  if (i.sameParty) return false;
  if (i.sameCommandChannel) return false;
  if (i.sameEvent) return !i.sameEventTeam;
  if (i.peaceZone) return false;
  if (i.sameSiegeSide) return false;
  if (i.bothPvpZone) return true;
  if (i.sameClan || i.sameAlly) return false;
  if (i.mutualWar) return true;
  if (i.karma > 0 || i.pvpFlag > 0) return true;
  return false;
}
function refZoneSuppression(i) {
  return {
    flagAllowed: !(i.attackerPvpZone && i.victimPvpZone),
    nonOffensiveCastFlagAllowed: !i.attackerPvpZone,
    tallySuppressed: i.attackerPvpZone || i.victimPvpZone,
    pkDropSuppressed: (i.victimPvpZone && i.killerPlayable) || (i.gm && !i.gmCanDrop) ||
      (!i.victimHasKarma && i.killerPlayable && i.bothClans && i.eitherDirectionWar),
    karmaWashSuppressed: i.victimPvpZone && !i.gm,
    deathPenaltySuppressed: i.victimPvpZone && (i.siegeZone
      ? (i.victimSiegeParticipant && (i.killerPlayable || i.killerSiegeNpc))
      : i.killerPlayable),
  };
}
function buildPvpFlags(ctx) {
  const { vec, makeFile, addFile } = ctx;
  const cite = [C.pvpFlag, C.pvpRules, C.receivedHit, C.dieJs, C.enterWorld, C.botLifeState, C.lisvusPvpProperties, C.lisvusCharacterPvp, C.lisvusPlayable, C.lisvusRelation, C.lisvusPcDeath, C.lisvusAltSettings, C.lisvusOtherProperties, C.lisvusRequestTimeout, C.lisvusRatesProperties, C.responseIndex, C.rustPvp, C.rustC4RulesPvp, C.rustClan, C.rustBotVisibility];
  const rules = ["pvp.flag_state", "pvp.flag_trigger", "pvp.kill_credit", "pvp.relation_state", "pvp.zone_suppression", "pvp.config_defaults"];
  const vectors = [];
  const push = (ruleId, id, inputs, expected, arithmetic, method = "reference_formula", extra = {}) =>
    vectors.push({ ...vec(ruleId, id, inputs, expected, arithmetic, cite, method), ...extra });
  // flag state
  for (const [id, now, markAt, duration, blink, extra] of [
    ["l2solo-active-at-mark", 1000, 1000, 15000, false, { expected: "active", expiry: 16000 }],
    ["l2solo-active-1ms-before-expiry", 15999, 1000, 15000, false, { expected: "active", expiry: 16000 }],
    ["l2solo-inactive-at-expiry", 16000, 1000, 15000, false, { expected: "inactive", expiry: 16000 }],
    ["l2solo-refresh-extends", 10000, 10000, 15000, false, { expected: "active", expiry: 25000 }],
    ["l2solo-repeat-trigger-idempotent", 6000, 6000, 15000, false, { expected: "active", expiry: 21000 }],
    ["c4-normal-active-early", 34999, 0, 40000, true, { expected: "active", expiry: 40000 }],
    ["c4-normal-blink-last-5s", 35000, 0, 40000, true, { expected: "blink", expiry: 40000 }],
    ["c4-normal-expired", 40000, 0, 40000, true, { expected: "inactive", expiry: 40000 }],
    ["c4-pvp-blink-last-5s", 15000, 0, 20000, true, { expected: "blink", expiry: 20000 }],
    ["c4-pvp-expired", 20000, 0, 20000, true, { expected: "inactive", expiry: 20000 }],
  ]) {
    const expiry = markAt + duration;
    push("pvp.flag_state", id, { now, markAt, durationMs: duration, blink }, { phase: refFlagPhase(now, expiry, blink), expiry, flagged: now < expiry }, "boolean+integer", "reference_formula", {
      l2soloParityMs: 15000, c4NormalMs: 40000, c4PvpMs: 20000, blinkWindowMs: 5000,
      currentL2SoloBehavior: "native uses 15 s and only flag=1 then 0; no blink, no restore, and clears the victim flag on any death.",
    });
  }
  for (const [id, input, expected] of [
    ["clear-on-credited-playable-kill", { creditedPlayableKill: true, clearedByNpcDeath: false }, { cleared: true, jsRule: "cleared in creditKill only for playable kills" }],
    ["npc-death-keeps-flag-until-timer", { creditedPlayableKill: false, clearedByNpcDeath: false }, { cleared: false, jsRule: "NPC kill does not clear the victim flag; timer expires it", nativeRule: "native clears the victim flag on any player death" }],
    ["restore-cold-bot-flag", { restoreUntilMs: 16000, nowMs: 1000 }, { restored: true, expiry: 16000 }],
    ["restore-expired-cold-bot-flag", { restoreUntilMs: 500, nowMs: 1000 }, { restored: false, expiry: 0 }],
    ["relogin-native-starts-zero", { nativeRelogin: true, restoredUntilMs: 0 }, { expiry: 0, note: "native has no cold-bot flag restore" }],
  ]) {
    push("pvp.flag_state", id, input, expected, "boolean+integer", "reference_formula", {
      currentL2SoloBehavior: "native clears victim flag on any death; session-only flag starts at 0 on enter_world; no cold-bot restore.",
    });
  }
  // flag trigger
  const trigBase = { attackerPlayable: true, targetPlayable: true, sameActingPlayer: false, triggerAllowed: true, suppression: false, targetKarma: 0, trigger: "melee_swing" };
  for (const [id, patch] of [
    ["melee-swing-white-target", {}], ["offensive-skill-landing", { trigger: "offensive_skill_landing" }], ["offensive-skill-resisted", { trigger: "offensive_skill_landing", resisted: true }],
    ["non-offensive-cast-js", { trigger: "non_offensive_cast", triggerAllowed: false }], ["target-karma-1", { targetKarma: 1 }], ["target-karma-240", { targetKarma: 240 }],
    ["target-karma-negative", { targetKarma: -5 }], ["self-same-acting-player", { sameActingPlayer: true }], ["own-pet-same-acting-player", { sameActingPlayer: true }],
    ["summon-attacker-owner", { summonAttacker: true }], ["target-summon-owner", { targetSummon: true }], ["siege-enemy-suppressed", { suppression: true, suppressionKind: "siege_enemy" }],
    ["arena-suppressed", { suppression: true, suppressionKind: "arena" }], ["peace-suppressed", { suppression: true, suppressionKind: "peace" }], ["non-playable-attacker", { attackerPlayable: false }],
  ]) {
    const input = { ...trigBase, ...patch };
    push("pvp.flag_trigger", id, input, { flagged: refFlagTrigger(input) }, "boolean", "reference_formula", {
      currentL2SoloBehavior: "player-vs-bot only: known_actors targets have no enemy attack path; no arena/siege-enemy/PvP-zone suppression; summon owner not resolved in flag/tally.",
      c4Difference: patch.trigger === "non_offensive_cast" ? "C4/Lisvus flags the caster of a non-offensive skill on a flagged/karma playable or non-guard attackable; pre-cutover JS does not." : undefined,
    });
  }
  // kill credit
  const creditBase = { killerPlayable: true, victimPlayable: true, sameActingPlayer: false, arenaDuel: false, siegeFieldDefeat: false, pvpZone: false, siegeBattlefield: false, mutualWar: false, victimFlagged: false, victimIsPlayer: true, killerKarma: 0, victimKarma: 0 };
  for (const [id, patch] of [
    ["white-kills-unflagged-white-player", {}], ["white-kills-flagged-player", { victimFlagged: true }], ["mutual-war", { mutualWar: true }],
    ["one-way-war-not-mutual", { mutualWar: false }], ["white-kills-karma-player", { victimKarma: 240 }], ["karma-killer-kills-flagged-player", { killerKarma: 240, victimFlagged: true }],
    ["summon-victim-white-unflagged-karma-only", { victimIsPlayer: false, victimFlagged: false, killerKarma: 0 }], ["summon-victim-flagged-none", { victimIsPlayer: false, victimFlagged: true, killerKarma: 0 }], ["arena-duel-suppressed", { arenaDuel: true }],
    ["siege-field-defeat-suppressed", { siegeFieldDefeat: true }], ["siege-battlefield-pk-none", { siegeBattlefield: true }], ["siege-battlefield-pvp-kept", { siegeBattlefield: true, victimFlagged: true }],
    ["pvp-zone-suppressed", { pvpZone: true, victimKarma: 240 }], ["non-playable-source", { killerPlayable: false }], ["same-acting-player", { sameActingPlayer: true }],
  ]) {
    const input = { ...creditBase, ...patch };
    push("pvp.kill_credit", id, input, refCreditKill(input), "boolean+integer", "reference_formula", {
      currentL2SoloBehavior: "native on_bot_killed always passes victim_flagged=false, derives mutual war from one bot-clan direction and has no arena/siege/PvP-zone suppression; no player-victim credit path; clears victim flag on any player death.",
    });
  }
  // relation mask + auto-attackable
  const relBase = { pvpFlag: false, karma: 0, clan: true, clanLeader: false, sameParty: false, partyIndex: 0, siegeState: 0, targetSiegeState: 0, targetAtWarWithMyClan: false, myClanAtWarWithTarget: false };
  for (const [id, patch] of [
    ["pvp-flag-bit", { pvpFlag: true }], ["karma-bit", { karma: 240 }], ["clan-member-bit", { clan: true }], ["clan-leader-bit", { clan: true, clanLeader: true }],
    ["party-leader-index-0", { sameParty: true, partyIndex: 0 }], ["party-index-1", { sameParty: true, partyIndex: 1 }], ["party-index-2", { sameParty: true, partyIndex: 2 }],
    ["party-index-3", { sameParty: true, partyIndex: 3 }], ["party-index-8", { sameParty: true, partyIndex: 8 }],
    ["siege-attacker-vs-defender", { siegeState: 1, targetSiegeState: 0 }], ["siege-ally", { siegeState: 1, targetSiegeState: 1 }],
    ["war-one-sided", { targetAtWarWithMyClan: true, myClanAtWarWithTarget: false }], ["war-mutual", { targetAtWarWithMyClan: true, myClanAtWarWithTarget: true }],
    ["non-clan", { clan: false }],
  ]) {
    const input = { ...relBase, ...patch };
    push("pvp.relation_state", "mask-" + id, input, { relationMask: refRelationMask(input), bits: { pvpFlag: !!(input.pvpFlag), hasKarma: input.karma > 0, hasParty: input.sameParty, partyLeader: input.sameParty && input.partyIndex === 0, clanMember: input.clan, clanLeader: input.clanLeader, inSiege: input.siegeState !== 0, attacker: input.siegeState === 1, ally: input.siegeState !== 0 && input.siegeState === input.targetSiegeState, enemy: input.siegeState !== 0 && input.siegeState !== input.targetSiegeState, mutualWar: input.targetAtWarWithMyClan && input.myClanAtWarWithTarget, oneSidedWar: input.targetAtWarWithMyClan } }, "integer");
  }
  const autoBase = { attackerNull: false, attackerSelf: false, attackerOwnPet: false, attackerMonster: false, sameParty: false, sameCommandChannel: false, sameEvent: false, sameEventTeam: false, peaceZone: false, sameSiegeSide: false, bothPvpZone: false, sameClan: false, sameAlly: false, mutualWar: false, karma: 0, pvpFlag: 0 };
  for (const [id, patch] of [
    ["attacker-null", { attackerNull: true }], ["self", { attackerSelf: true }], ["own-pet", { attackerOwnPet: true }], ["monster-attacker", { attackerMonster: true }],
    ["same-party", { sameParty: true, mutualWar: true }], ["same-command-channel", { sameCommandChannel: true, karma: 240 }],
    ["same-event-different-team", { sameEvent: true, sameEventTeam: false }], ["same-event-same-team", { sameEvent: true, sameEventTeam: true }],
    ["peace-zone", { peaceZone: true, pvpFlag: 1 }], ["same-siege-side", { sameSiegeSide: true, mutualWar: true }], ["both-pvp-zone", { bothPvpZone: true }],
    ["same-clan", { sameClan: true, karma: 240 }], ["same-ally", { sameAlly: true, mutualWar: true }], ["mutual-war", { mutualWar: true }], ["karma", { karma: 240 }], ["pvp-flag", { pvpFlag: 1 }],
    ["no-cause", {}],
  ]) {
    const input = { ...autoBase, ...patch };
    push("pvp.relation_state", "auto-" + id, input, { autoAttackable: refAutoAttackable(input) }, "boolean", "reference_formula", {
      note: "Lisvus isAutoAttackable order: null/self/own pet -> false; monster -> true; same party/CC -> false; same event -> different team true / same team false; peace -> false; same siege side -> false; both in PvP zone -> true; same clan/ally -> false; mutual war / karma / PvP flag -> true; no separate siege-enemy branch. Pre-cutover JS relationChanged omits clan war from autoAttackable; native bot relation sets auto=1 for a one-way declared war.",
    });
  }
  // zone suppression
  const supBase = { attackerPvpZone: false, victimPvpZone: false, killerPlayable: false, victimHasKarma: false, bothClans: false, eitherDirectionWar: false, siegeZone: false, victimSiegeParticipant: false, killerSiegeNpc: false, gm: false, gmCanDrop: false };
  for (const [id, patch] of [
    ["clean-outside-pvp-zone", {}],
    ["attacker-in-pvp-zone", { attackerPvpZone: true }],
    ["both-in-pvp-zone", { attackerPvpZone: true, victimPvpZone: true }],
    ["victim-in-pvp-zone-playable-killer", { victimPvpZone: true, killerPlayable: true }],
    ["victim-in-pvp-zone-mob-killer", { victimPvpZone: true, killerPlayable: false }],
    ["pvp-zone-siege-nonparticipant-playable-killer", { victimPvpZone: true, killerPlayable: true, siegeZone: true, victimSiegeParticipant: false }],
    ["pvp-zone-siege-participant-playable-killer", { victimPvpZone: true, killerPlayable: true, siegeZone: true, victimSiegeParticipant: true }],
    ["pvp-zone-siege-participant-siege-npc", { victimPvpZone: true, killerPlayable: false, killerSiegeNpc: true, siegeZone: true, victimSiegeParticipant: true }],
    ["gm-in-pvp-zone-no-tally-guard-and-wash-bypass", { victimPvpZone: true, gm: true }],
    ["gm-default-blocks-pk-drop", { gm: true }],
    ["gm-config-allows-pk-drop", { gm: true, gmCanDrop: true }],
    ["gm-death-penalty-no-guard", { victimPvpZone: true, killerPlayable: true, gm: true }],
    ["clan-war-no-karma-pk-drop-skipped", { killerPlayable: true, victimHasKarma: false, bothClans: true, eitherDirectionWar: true }],
    ["clan-war-with-karma-pk-drop-not-early-skipped", { killerPlayable: true, victimHasKarma: true, bothClans: true, eitherDirectionWar: true }],
    ["killer-in-pvp-zone", { attackerPvpZone: true, killerPlayable: true }],
  ]) {
    const input = { ...supBase, ...patch };
    push("pvp.zone_suppression", id, input, refZoneSuppression(input), "boolean", "reference_formula", {
      currentL2SoloBehavior: "native has no PvP-zone data/loader/runtime; pvp_zone flag is never set at hot call sites; PK drop/tally have no suppression inputs.",
    });
  }
  // config defaults data audit
  push("pvp.config_defaults", "lisvus-and-native-config-audit", { source: "l2-c4-rules-core/pvp.rs + l2-cold-world-core/{karma,pk_drop}.rs + l2-party-core/{shares,roster}.rs" }, {
    pvpProperties: { MinKarma: 240, MaxKarma: 14400, KarmaWashDivisor: 15, KarmaWashLevelTableSize: 80, PvPVsPvPTime: 20000, PvPFlagBlinkTime: 5000, MinimumPKRequiredToDrop: 6 },
    ratesProperties: { KarmaDropLimit: 5, KarmaRateDrop: 100, KarmaRateDropItem: 30, KarmaRateDropEquip: 30, KarmaRateDropEquipWeapon: 10 },
    altSettings: { AltKarmaPlayerCanUseGK: false, AltKarmaPlayerCanBeKilledInPeaceZone: false, AltKarmaPlayerCanUseTownServicesOutsideFloran: false, AltKarmaPlayerCanUseTownServicesInFloran: true },
    requestTimeoutSeconds: 15,
    nativeVsReference: {
      flagMs: { native: 20000, blinkMs: 5000 },
      partyRewardRadius: { native: 1500, canonical: 1500, strict3d: true },
    },
  }, "boolean+integer", "reference_data_comparison");
  addFile("pvp-flags.json", makeFile(rules, { generator: "verification/c4/gen-oracle-vectors.mjs", referenceCommit: ctx.JS_REF_COMMIT, methods: ["reference_formula", "reference_data_comparison"], citationIds: [] }, vectors));
}

// ---- D5: karma state, guard, access, bot travel ----
function refPkKillKarma(pk, _level, _victimLevel) {
  const after = Math.min(10000, Math.max(0, Math.max(0, Number(pk) || 0) + 1));
  if (after < 100) return Math.trunc(((after - 1) * 0.5 + 1.0) * 240.0);
  if (after < 180) return Math.trunc(((after + 1) * 0.125 + 37.5) * 240.0);
  return 14400;
}
function buildKarmaPk(ctx) {
  const { vec, makeFile, addFile } = ctx;
  const cite = [C.karmaJs, C.pvpRules, C.receivedHit, C.townGuard, C.teleporterRefusal, C.lisvusPvpProperties, C.lisvusAltSettings, C.lisvusPcDeath, C.rustPvp, C.rustTeleport, C.rustColdWorld, C.rustBotTravel, C.rustC4RulesPvp];
  const rules = ["karma.pk_state", "karma.guard_engagement", "karma.access_restrictions", "karma.town_travel_bot"];
  const vectors = [];
  const push = (ruleId, id, inputs, expected, arithmetic, method = "reference_formula", extra = {}) =>
    vectors.push({ ...vec(ruleId, id, inputs, expected, arithmetic, cite, method), ...extra });
  // pk state: award, thresholds, total caps, overflow, no decay
  for (const [id, pk, level, victimLevel] of [["award-pk0", 0, 10, 10], ["award-pk1", 1, 10, 10], ["award-pk2", 2, 10, 10], ["award-pk4", 4, 10, 10], ["award-level-ratio", 0, 50, 10], ["award-victim-higher", 0, 10, 60], ["award-cap", 100, 78, 1], ["award-negative-pk", -3, 10, 10]]) {
    push("karma.pk_state", id, { pk, killerLevel: level, victimLevel }, { award: refPkKillKarma(pk, level, victimLevel), minKarma: 240, maxKarma: 14400 }, "integer");
  }
  for (const [id, karma, pk] of [["threshold-karma-0", 0, 6], ["threshold-karma-1", 1, 0], ["threshold-karma-240", 240, 5], ["threshold-pk-4", 240, 4], ["threshold-pk-5", 240, 5], ["threshold-pk-6", 240, 6], ["threshold-karma-10000", 10000, 6], ["threshold-karma-10001", 10001, 6]]) {
    push("karma.pk_state", "pred-" + id, { karma, pk }, { chaotic: karma > 0, pkDropEnabled: karma > 0 && pk >= 6, targetFreeToAttack: !(karma > 0), minimumPkRequiredToDrop: 6 }, "boolean+integer");
  }
  for (const [id, karma, award] of [["total-exceeds-per-award-cap", 10000, 10000], ["overflow-saturates", 2147483646, 240], ["normal-add", 240, 240], ["no-decay-on-death", 500, 0]]) {
    push("karma.pk_state", id, { karma, award }, { after: Math.min(2147483647, karma + award), perAwardCap: 14400, deathKeeps: karma }, "integer", "reference_formula", {
      note: "MAX_KARMA caps one award, not the character total; Lisvus overflow guard limits the award to i32::MAX-currentKarma, matching i32-saturating addition in normal C4 ranges.",
    });
  }
  push("karma.pk_state", "persistence-audit", { source: "characters pvp/pk/karma + l2-server WorldStore" }, {
    persistedColumns: ["pvp", "pk", "karma"], survivesReloginRestart: true, passiveDecay: false, counterSet: ["pvp", "pk", "karma"],
  }, "boolean+integer", "reference_data_comparison");
  // guard engagement
  for (const [id, patch] of [
    ["giran-guard-karma240-dist999", { kind: "Citizen", name: "Giran Guard", karma: 240, dist: 999 }],
    ["giran-guard-karma240-dist1000", { kind: "Citizen", name: "Giran Guard", karma: 240, dist: 1000 }],
    ["giran-guard-karma240-dist1001", { kind: "Citizen", name: "Giran Guard", karma: 240, dist: 1001 }],
    ["giran-guard-karma0", { kind: "Citizen", name: "Giran Guard", karma: 0, dist: 100 }],
    ["giran-guard-dead", { kind: "Citizen", name: "Giran Guard", karma: 240, dist: 100, dead: true }],
    ["giran-guard-in-combat", { kind: "Citizen", name: "Giran Guard", karma: 240, dist: 100, inCombat: true }],
    ["giran-guard-no-los", { kind: "Citizen", name: "Giran Guard", karma: 240, dist: 100, los: false }],
    ["siege-guard-excluded", { kind: "Guard", name: "Giran Guard", siegeType: "guard", karma: 240, dist: 100 }],
    ["guardian-name-not-guard", { kind: "Citizen", name: "Guardian", karma: 240, dist: 100 }],
  ]) {
    const input = { kind: "Citizen", name: "Giran Guard", siegeType: undefined, karma: 240, dist: 999, dz: 0, dead: false, inCombat: false, los: true, ...patch };
    push("karma.guard_engagement", id, input, { isTownGuard: refIsTownGuard(input), canEngage: refGuardEngages(input) }, "boolean+integer", "reference_formula", {
      currentL2SoloBehavior: "native guard loop uses 2-D <=1000 and no LOS; siegeType guard exclusion absent (NpcTemplate has no siege type).",
    });
  }
  // access restrictions
  for (const [id, karma, expected, note] of [
    ["gatekeeper-karma-0", 0, false, "allowed"], ["gatekeeper-karma-1", 1, true, "refused"], ["gatekeeper-karma-240", 240, true, "refused"], ["gatekeeper-karma-negative", -5, false, "allowed"],
  ]) {
    push("karma.access_restrictions", "gatekeeper-" + id, { karma, adena: 1000, destinationChosen: true }, { refused: expected, text: expected ? "Go away, you're not welcome here." : null, actionFailed: expected, adenaUnchanged: expected, order: "speak then ActionFailed before Adena" }, "boolean+integer", "reference_formula", {
      note, currentL2SoloBehavior: "native teleport.rs refuse_karma_teleport implements the same speak + ActionFailed before Adena and has a unit test.",
    });
  }
  push("karma.access_restrictions", "alt-karma-defaults", { source: "l2-c4-rules-core/pvp.rs + l2-world-data/restart.rs closesTowns policy" }, {
    gatekeeperRefused: true,
    peaceZoneKillRedAllowed: false,
    shopOutsideFloranAllowed: false,
    warehouseOutsideFloranAllowed: false,
    symbolMakerOutsideFloranAllowed: false,
    servicesInsideFloranAllowed: true,
    closesTownsWhenKarmaPositive: true,
  }, "boolean", "reference_data_comparison");
  push("karma.access_restrictions", "peace-zone-red-targetability", { attackerKarma: 240, targetKarma: 240, bothInTownPeaceZone: true }, { attackRefused: true, c4DefaultKillInPeaceZone: false }, "boolean");
  // town travel bot extension
  for (const [id, karma, town, route] of [
    ["bot-karma-0-giran-walk", 0, "Giran", { fee: 0, scroll: false, method: "walk" }],
    ["bot-karma-1-giran-walk", 1, "Giran", { fee: 0, scroll: false, method: "walk" }],
    ["bot-karma-1-giran-meeting", 1, "Giran", { fee: 0, scroll: false, method: "meeting:3" }],
    ["bot-karma-240-floran-walk", 240, "Floran Village", { fee: 0, scroll: false, method: "walk" }],
    ["bot-karma-240-floran-meeting", 240, "Floran Village", { fee: 0, scroll: false, method: "meeting:3" }],
    ["bot-karma-240-floran-scroll", 240, "Floran Village", { fee: 0, scroll: true, method: "walk" }],
  ]) {
    const closes = karma > 0;
    const allowed = !closes || (town === "Floran Village" && route.fee === 0 && !route.scroll && (route.method === "walk" || /^meeting:[1-9][0-9]*$/.test(route.method)));
    push("karma.town_travel_bot", id, { karma, town, route }, { closesTowns: closes, townFor: closes ? "Floran Village" : town, routeAllowed: allowed, townTripAllowed: !closes }, "boolean+integer", "reference_formula", {
      note: "L2Solo bot/sim extension, not C4 player rule; C4 player rule is karma.access_restrictions. Wired in l2-bot-travel-core cold_trip_safety.",
      currentL2SoloBehavior: "implementation extension (bot travel policy); no C4 authority claimed.",
    });
  }
  addFile("karma-pk.json", makeFile(rules, { generator: "verification/c4/gen-oracle-vectors.mjs", referenceCommit: ctx.JS_REF_COMMIT, methods: ["reference_formula", "reference_data_comparison"], citationIds: [] }, vectors));
}

// ---- D5: arena/duel extension ----
const GIRAN_ARENA_POLYGON = [
  [72493, 142263],
  [73493, 142264],
  [73493, 143261],
  [72495, 143258],
];
function refArenaInside(x, y, z) {
  if (!Number.isFinite(x) || !Number.isFinite(y) || !Number.isFinite(z)) return false;
  if (z < -3850 || z > -3350) return false;
  let inside = false;
  for (let i = 0, j = GIRAN_ARENA_POLYGON.length - 1; i < GIRAN_ARENA_POLYGON.length; j = i++) {
    const [xi, yi] = GIRAN_ARENA_POLYGON[i];
    const [xj, yj] = GIRAN_ARENA_POLYGON[j];
    if ((yi > y) !== (yj > y) && x < ((xj - xi) * (y - yi)) / (yj - yi) + xi) {
      inside = !inside;
    }
  }
  return inside;
}
function refDuelTransition(state, action) {
  if (action === "release") return state === "NONE" ? null : "NONE";
  const table = {
    "NONE|select": "PREPARED", "PREPARED|enter": "READY", "PREPARED|leave": "NONE", "PREPARED|timeout": "NONE",
    "READY|go": "FIGHTING", "READY|leave": "NONE", "FIGHTING|botDeath": "READY", "FIGHTING|playerDeath": "FINISHED", "FIGHTING|leave": "NONE",
  };
  return table[state + "|" + action] ?? null;
}
function refArenaCanInteract(i) {
  if (i.aEqB) return false;
  if (!i.duelActive) return !i.aArenaParticipant && !i.bArenaParticipant;
  if (i.state === "PREPARED" && !i.entered) return !i.aEphemeral && !i.bEphemeral;
  return i.state === "FIGHTING" && i.aResolves && i.bResolves;
}
function refArenaSuppress(i) { return i.duelActive && i.aResolves && i.bResolves && !i.aEqB; }
function refAutomaticArenaBuff(i) {
  return !i.passive && !i.notUsedInC4 && i.selfTarget && i.buffEffect && i.effectOrHealPct && !i.toggle
    && !i.selfEffect && !i.condition && !i.possession && !i.daggerFocus && !i.badStat && i.durationPositive && i.hasBonus;
}
function buildArenaDuel(ctx) {
  const { vec, makeFile, addFile, readRepoJson } = ctx;
  const cite = [C.giranArena, C.arenaDuelService, C.arenaCombatRules, C.arenaBuff, C.siegeRules, C.dieJs, C.pvpFlag, C.receivedHit, C.summonPvp, C.lisvusArenaZones, C.lisvusArenaZone, C.dataCastleServices, C.rustSiegeCatalog, C.rustInteraction];
  const rules = ["arena.giran_zone", "arena.duel_state_machine", "arena.combat_isolation", "arena.buff_eligibility"];
  const vectors = [];
  const push = (ruleId, id, inputs, expected, arithmetic, method = "reference_formula", extra = {}) =>
    vectors.push({ ...vec(ruleId, id, inputs, expected, arithmetic, cite, method), ...extra });
  const nativeNote = "native has no arena/duel runtime or arena-zone loader; Arena Manager NPC 8225/spawn exist as inert data; arena/duel death contexts are never set.";
  for (const [id, x, y, z] of [
    ["lower-corner", 72494, 142264, -3850], ["upper-corner", 73492, 143260, -3350], ["center", 73000, 142760, -3700],
    ["x-plus-1", 73494, 142400, -3700], ["x-minus-1", 72492, 142400, -3700], ["y-plus-1", 73000, 143262, -3700],
    ["z-above", 73000, 142400, -3349], ["z-below", 73000, 142400, -3851], ["nan-x", NaN, 142400, -3700],
    ["restart-point-outside", 73890, 142656, -3778], ["manager-outside", 73579, 142709, -3768],
  ]) {
    push("arena.giran_zone", id, { x, y, z }, { inside: refArenaInside(x, y, z) }, "boolean+integer", "reference_formula", { note: "L2Solo Giran Arena extension; pinned C4/Lisvus has no formal duel system, only arenaZones.xml geometry." });
  }
  push("arena.giran_zone", "arena-data-audit", { source: "data/World/c4_castle_services.json + data/Npcs/Spawns/spawns.json + Lisvus arenaZones.xml" }, {
    bounds: { minX: 72493, maxX: 73493, minY: 142263, maxY: 143261, minZ: -3850, maxZ: -3350 }, restart: { locX: 73890, locY: 142656, locZ: -3778 },
    npc: { locX: 73579, locY: 142709, locZ: -3768 }, managerNpcSelfId: 8225, managerSpawnGroup: "giran_arena_manager",
    lisvusArenaZones: [11010, 11011, 11012, 11013],
  }, "integer", "reference_data_comparison");
  for (const [state, action] of [["NONE", "select"], ["PREPARED", "enter"], ["PREPARED", "leave"], ["PREPARED", "timeout"], ["READY", "go"], ["READY", "leave"], ["READY", "timeout"], ["FIGHTING", "botDeath"], ["FIGHTING", "playerDeath"], ["FIGHTING", "leave"], ["FIGHTING", "timeout"], ["FINISHED", "release"], ["FINISHED", "select"], ["NONE", "enter"], ["READY", "playerDeath"], ["NONE", "release"]]) {
    push("arena.duel_state_machine", "transition-" + state.toLowerCase() + "-" + action.toLowerCase(), { state, action }, { next: refDuelTransition(state, action) }, "boolean", "reference_formula", { currentL2SoloBehavior: nativeNote });
  }
  for (const [id, input, expected] of [
    ["select-while-active-keeps-active", { activeDuel: 7, candidate: 9 }, { activeDuel: 7, refused: "The Giran arena is occupied" }],
    ["select-when-idle-creates", { activeDuel: null, candidate: 9 }, { activeDuel: 9 }],
    ["manager-usable-outside-arena", { inArena: false, distance: 100 }, { canUseManager: true }],
    ["manager-refused-inside-arena", { inArena: true, distance: 100 }, { canUseManager: false }],
    ["manager-distance-250", { inArena: false, distance: 250 }, { canUseManager: true }],
    ["manager-distance-251", { inArena: false, distance: 251 }, { canUseManager: false }],
    ["buff-mode-only-prepared", { state: "PREPARED", enteredArena: false }, { canChooseBuffMode: true }],
    ["buff-mode-after-entry-refused", { state: "PREPARED", enteredArena: true }, { canChooseBuffMode: false }],
    ["buff-mode-fighting-refused", { state: "FIGHTING", enteredArena: true }, { canChooseBuffMode: false }],
    ["heal-refused-after-entry", { state: "PREPARED", enteredArena: true }, { managerHealAllowed: false }],
    ["heal-allowed-before-entry", { state: "PREPARED", enteredArena: false }, { managerHealAllowed: true }],
    ["prepare-timeout-at-600000-not-fired", { state: "PREPARED", elapsedMs: 600000 }, { timeoutFires: false }],
    ["prepare-timeout-600001-fires", { state: "PREPARED", elapsedMs: 600001 }, { timeoutFires: true }],
    ["fighting-no-prepare-timeout", { state: "FIGHTING", elapsedMs: 600001 }, { timeoutFires: false }],
    ["player-death-finishes", { playerDies: true }, { state: "FINISHED", arenaDeath: true, botSurvives: true }],
    ["bot-death-returns-ready", { botDies: true }, { state: "READY", botRevived: true }],
  ]) {
    push("arena.duel_state_machine", id, input, expected, "boolean+integer", "reference_formula", { currentL2SoloBehavior: nativeNote });
  }
  const interactBase = { duelActive: false, state: "NONE", entered: false, aArenaParticipant: false, bArenaParticipant: false, aResolves: false, bResolves: false, aEphemeral: false, bEphemeral: false, aEqB: false };
  for (const [id, patch] of [
    ["no-duel-outsiders-interact", {}],
    ["no-duel-arena-participant-blocked", { aArenaParticipant: true, aEphemeral: true }],
    ["prepared-unentered-normal-interaction", { duelActive: true, state: "PREPARED", entered: false, bArenaParticipant: true, bResolves: true }],
    ["prepared-unentered-bot-clone-blocked", { duelActive: true, state: "PREPARED", entered: false, aArenaParticipant: true, bArenaParticipant: true, aResolves: true, bResolves: true, bEphemeral: true }],
    ["prepared-unentered-ephemeral-outsider-blocked", { duelActive: true, state: "PREPARED", entered: false, aArenaParticipant: true, bArenaParticipant: true, aResolves: false, bResolves: true, aEphemeral: true }],
    ["prepared-entered-nonparticipants-blocked", { duelActive: true, state: "PREPARED", entered: true, aArenaParticipant: true, bArenaParticipant: true, aResolves: false, bResolves: true }],
    ["fighting-bot-clone-interacts", { duelActive: true, state: "FIGHTING", entered: true, aArenaParticipant: true, bArenaParticipant: true, aResolves: true, bResolves: true, aEphemeral: false, bEphemeral: true }],
    ["fighting-ephemeral-outsider-blocked", { duelActive: true, state: "FIGHTING", entered: true, aArenaParticipant: true, bArenaParticipant: true, aResolves: false, bResolves: true, aEphemeral: true }],
    ["fighting-nonparticipant-blocked", { duelActive: true, state: "FIGHTING", entered: true, aArenaParticipant: true, bArenaParticipant: false, aResolves: true, bResolves: false }],
    ["self-blocked", { duelActive: true, state: "FIGHTING", entered: true, aArenaParticipant: true, bArenaParticipant: true, aResolves: true, bResolves: true, aEqB: true }],
    ["finished-blocked", { duelActive: true, state: "FINISHED", entered: true, aArenaParticipant: true, bArenaParticipant: true, aResolves: true, bResolves: true, bEphemeral: true }],
  ]) {
    const input = { ...interactBase, ...patch };
    push("arena.combat_isolation", "interact-" + id, input, { canInteract: refArenaCanInteract(input), suppressConsequences: refArenaSuppress(input) }, "boolean", "reference_formula", {
      currentL2SoloBehavior: nativeNote, note: "participantFor resolves duel.player/duel.bot by identity and owners by id; the real opponent clone is duel.bot with session.arenaEphemeral=true, so FIGHTING interaction/suppression allow it, while an unresolved ephemeral outsider is blocked. Only the PREPARED-unentered branch checks raw isEphemeral.",
    });
  }
  for (const [id, input, expected] of [
    ["summon-of-participant-is-participant", { attackerKind: "summon_of_player", victimKind: "bot", state: "FIGHTING", entered: true }, { canInteract: true, suppressConsequences: true }],
    ["bot-summon-of-player", { attackerKind: "player", victimKind: "summon_of_bot", state: "FIGHTING", entered: true }, { canInteract: true, suppressConsequences: true }],
    ["outsider-vs-participant-in-fighting", { attackerKind: "outsider", victimKind: "player", state: "FIGHTING", entered: true }, { canInteract: false, suppressConsequences: false }],
    ["arena-pvp-zone-consequence-suppression", { attackerKind: "player", victimKind: "bot", state: "FIGHTING", entered: true }, { flagSuppressed: true, tallySuppressed: true, pkDropSkipped: true, deathPenaltySuppressed: true }],
  ]) {
    push("arena.combat_isolation", id, input, expected, "boolean", "reference_formula", { currentL2SoloBehavior: nativeNote });
  }
  const buffBase = { passive: false, notUsedInC4: false, selfTarget: true, buffEffect: true, effectOrHealPct: true, toggle: false, selfEffect: false, condition: false, possession: false, daggerFocus: false, badStat: false, durationPositive: true, hasBonus: true };
  for (const [id, patch] of [
    ["valid-self-buff", {}], ["passive-excluded", { passive: true }], ["not-used-in-c4", { notUsedInC4: true }], ["not-self-target", { selfTarget: false }],
    ["not-buff-effect", { buffEffect: false }], ["not-effect-or-heal-percent", { effectOrHealPct: false }], ["toggle-excluded", { toggle: true }],
    ["self-effect-excluded", { selfEffect: true }], ["condition-excluded", { condition: true }], ["possession-stack-excluded", { possession: true }],
    ["dagger-focus-excluded", { daggerFocus: true }], ["immobile-fake-death-relaxing-silent-excluded", { badStat: true }],
    ["zero-duration-excluded", { durationPositive: false }], ["no-bonus-excluded", { hasBonus: false }],
  ]) {
    const input = { ...buffBase, ...patch };
    push("arena.buff_eligibility", id, input, { eligible: refAutomaticArenaBuff(input) }, "boolean", "reference_formula", { currentL2SoloBehavior: nativeNote });
  }
  addFile("arena-duel.json", makeFile(rules, { generator: "verification/c4/gen-oracle-vectors.mjs", referenceCommit: ctx.JS_REF_COMMIT, methods: ["reference_formula", "reference_data_comparison"], citationIds: [], overrideNote: "Giran Arena polygon envelope (X 72493..73493, Y 142263..143261) and Z bounds (-3850..-3350) match canonical C4 giran_pvp_battle and adjacent giran_pvp_peace1..4 bounds." }, vectors));
}

// ---- D5: party / loot / command channel ----
const PARTY_BONUS_PCT = [100, 100, 130, 139, 150, 154, 158, 163, 167, 172];
function refPartyBonusPct(size) { return PARTY_BONUS_PCT[Math.max(0, Math.min(9, size))]; }
function refMembership(i) {
  if (i.scenario === "invite") {
    const allowed = (i.requesterInParty ? i.requesterLeader : true) && i.targetOnline && !i.targetSelf && !i.targetInParty && !i.targetPending && i.partySize < 9;
    return { allowed, createsNewParty: allowed && !i.requesterInParty, partySizeAfter: allowed ? (i.requesterInParty ? i.partySize + 1 : 2) : i.partySize };
  }
  if (i.scenario === "accept") {
    const accepted = i.requesterOnline && i.requesterLeader && i.partySize < 9 && !i.targetInParty && i.pendingAgeMs < 15000;
    return { accepted, responseToRequester: accepted ? 1 : 0, partySizeAfter: accepted ? i.partySize + 1 : i.partySize, reason: accepted ? null : (i.pendingAgeMs >= 15000 ? "timeout" : "revalidation_failed") };
  }
  if (i.scenario === "decline") return { rosterChanged: false, responseToRequester: 0 };
  if (i.scenario === "leave" || i.scenario === "logout") {
    if (i.size <= 2) return { outcome: "disband", remainingSize: 0, newLeader: null, cleared: true, pendingInvitesCleared: i.scenario === "logout" };
    if (i.isLeader) return { outcome: "promote", remainingSize: i.size - 1, newLeader: i.nextMemberId ?? 2, pendingInvitesCleared: i.scenario === "logout" };
    return { outcome: "remove", remainingSize: i.size - 1, newLeader: i.leaderId ?? 1, pendingInvitesCleared: i.scenario === "logout" };
  }
  if (i.scenario === "oust") {
    const allowed = i.isLeader && !i.targetSelf && i.targetKnown;
    if (!allowed) return { allowed: false, outcome: "rejected", remainingSize: i.size };
    if (i.size <= 2) return { allowed: true, outcome: "disband", remainingSize: 0, newLeader: null };
    return { allowed: true, outcome: "remove", remainingSize: i.size - 1, newLeader: i.leaderId ?? 1 };
  }
  if (i.scenario === "dismiss") { const allowed = i.isLeader; return { allowed, disbanded: allowed, remainingSize: allowed ? 0 : i.size }; }
  if (i.scenario === "change_leader") { const allowed = i.isLeader && i.targetMember; return { allowed, newLeader: allowed ? i.targetMemberId : (i.leaderId ?? 1), nativeMissing: true }; }
  if (i.scenario === "dismiss_0x2d") return { nativeDisbands: i.isLeader, lisvusNoOp: true, preCutoverJsHandler: false };
  if (i.scenario === "timeout") return { expired: i.pendingAgeMs >= 15000, blocksNewTransaction: i.pendingAgeMs < 15000 };
  if (i.scenario === "chat") return { delivered: i.isMember, failure: i.isMember ? null : "ActionFailed" };
  return {};
}
function refNonHostility(i) {
  return !!(i.sameParty || i.sameCommandChannel || i.sameEventTeam || i.sameClan || i.sameAlly || i.sameSiegeSide);
}
function refRewardScope(i) {
  // v2.1 canonical strict 3-D 1500 reward range; quest credit keeps 2-D 2500/400.
  const within3d = (m) => {
    const dx = Number(m.dx ?? 0), dy = Number(m.dy ?? 0), dz = Number(m.dz ?? 0);
    return dx * dx + dy * dy + dz * dz < 1500 * 1500;
  };
  const participants = i.partyMembers.filter((m) => m.alive && m.inWorld && within3d(m));
  const levels = participants.map((m) => Math.max(1, Number(m.level ?? 1)));
  const maxLevel = levels.length ? Math.max(...levels) : 0;
  const lowLevelCount = levels.filter((l) => maxLevel - l >= 20).length;
  const bonusIndex = Math.max(0, levels.length - lowLevelCount);
  const bonusPct = (levels.length === 0 || levels.length > 9) ? 100 : PARTY_BONUS_PCT[bonusIndex];
  return {
    participants: participants.map((m) => m.id),
    lowLevelCount, bonusIndex, bonusPct,
    ccMembersIncluded: false, raidBossSamePipeline: true,
    questRecipients: i.partyMembers.filter((m) => m.alive && m.inWorld
      && Math.hypot(Number(m.dx ?? 0), Number(m.dy ?? 0)) <= 2500
      && Math.abs(Number(m.dz ?? 0)) <= 400 && m.id !== i.killerId).map((m) => m.id),
  };
}
function refDistribution(i) {
  if (i.scenario === "new_party") { const stored = Math.max(0, i.raw); return { stored, echoed: stored, validated: stored <= 4, modes: [0, 1, 2, 3, 4] }; }
  if (i.scenario === "existing_party") return { stored: i.existingDistribution, echoed: i.existingDistribution, ignoresInviteValue: true };
  if (i.scenario === "negative") return { stored: 0, echoed: 0 };
  if (i.scenario === "over") return { stored: i.raw, echoed: i.raw, rejected: false, note: "Lisvus/native do not validate >4; client UI restricts" };
  return {};
}
function refLootAllocation(i) {
  const alloc = (mode) => {
    if (mode === 0) return i.fallback;
    if (mode === 1) return i.isSpoil ? i.fallback : (i.eligible.length ? i.eligible[i.roll % i.eligible.length] : i.fallback);
    if (mode === 2) return i.eligible.length ? i.eligible[i.roll % i.eligible.length] : i.fallback;
    if (mode === 3) return i.isSpoil ? i.fallback : (i.eligible.length ? i.eligible[i.cursor % i.eligible.length] : i.fallback);
    if (mode === 4) return i.eligible.length ? i.eligible[i.cursor % i.eligible.length] : i.fallback;
    return i.fallback;
  };
  const orderMode = i.mode === 3 || i.mode === 4;
  const recipient = alloc(i.mode);
  const cursorAfter = orderMode && i.eligible.length ? i.cursor + 1 : i.cursor;
  return { recipient, cursorAfter, eligible: i.eligible };
}
function refCommandChannel(i) {
  if (i.scenario === "create") return { allowed: i.isClanLeader && i.clanLevel > 4 && !i.inChannel };
  if (i.scenario === "add") {
    const allowed = i.requesterLeader && i.targetIsLeader && i.targetInParty && !i.targetInChannel && !i.sameParty && i.parties < 50;
    return { allowed, partiesAfter: allowed ? i.parties + 1 : i.parties };
  }
  if (i.scenario === "activation") { const effective = Math.max(2, i.configured); return { effectiveActivation: effective, active: effective <= i.parties }; }
  if (i.scenario === "remove") {
    if (i.parties - 1 < 2) return { outcome: "disband_channel", partiesAfter: 0 };
    if (i.removedPartyHeldLeader) return { outcome: "disband_channel", partiesAfter: 0 };
    return { outcome: "remove_party", partiesAfter: i.parties - 1 };
  }
  if (i.scenario === "leader_change") return { channelLeaderChanged: i.partyHeldChannelLeader && i.partyLeaderChanged };
  if (i.scenario === "non_hostility") return { nonHostile: i.sameCommandChannel };
  if (i.scenario === "rewards") return { rewardMembers: i.partyMembers, ccMembersIncluded: false, bonusPctUnchanged: true };
  if (i.scenario === "oust") { const allowed = i.requesterIsChannelLeader; return { allowed, partiesAfter: allowed ? (i.parties - 1 < 2 ? 0 : i.parties - 1) : i.parties, disbanded: allowed && i.parties - 1 < 2 }; }
  return {};
}
function buildPartyState(ctx) {
  const { vec, makeFile, addFile } = ctx;
  const cite = [C.lisvusReqJoin, C.lisvusReqAnswer, C.lisvusReqWithdraw, C.lisvusReqOust, C.lisvusReqChangeLeader, C.lisvusReqMpcc, C.lisvusRequestTimeout, C.lisvusRelationHandler, C.lisvusParty, C.lisvusCommandChannel, C.lisvusAltSettings, C.lisvusOtherProperties, C.lisvusPcDeath, C.partyMath, C.npcDied, C.rustParty, C.rustPartyCore, C.rustCombat, C.rustPvp];
  const rules = ["party.membership_invariants", "party.non_hostility", "party.reward_scope", "party.distribution_mode", "party.loot_allocation", "command_channel.membership_invariants"];
  const vectors = [];
  const push = (ruleId, id, inputs, expected, arithmetic, method = "reference_formula", extra = {}) =>
    vectors.push({ ...vec(ruleId, id, inputs, expected, arithmetic, cite, method), ...extra });
  // membership
  for (const [id, input] of [
    ["invite-solo-requestor-creates-party", { scenario: "invite", partySize: 0, requesterInParty: false, requesterLeader: false, targetOnline: true, targetSelf: false, targetInParty: false, targetPending: false }],
    ["invite-leader-adds-member", { scenario: "invite", partySize: 2, requesterInParty: true, requesterLeader: true, targetOnline: true, targetSelf: false, targetInParty: false, targetPending: false }],
    ["invite-non-leader-rejected", { scenario: "invite", partySize: 2, requesterInParty: true, requesterLeader: false, targetOnline: true, targetSelf: false, targetInParty: false, targetPending: false }],
    ["invite-full-rejected", { scenario: "invite", partySize: 9, requesterInParty: true, requesterLeader: true, targetOnline: true, targetSelf: false, targetInParty: false, targetPending: false }],
    ["invite-self-rejected", { scenario: "invite", partySize: 2, requesterInParty: true, requesterLeader: true, targetOnline: true, targetSelf: true, targetInParty: false, targetPending: false }],
    ["invite-target-in-party-rejected", { scenario: "invite", partySize: 2, requesterInParty: true, requesterLeader: true, targetOnline: true, targetSelf: false, targetInParty: true, targetPending: false }],
    ["invite-target-pending-rejected", { scenario: "invite", partySize: 2, requesterInParty: true, requesterLeader: true, targetOnline: true, targetSelf: false, targetInParty: false, targetPending: true }],
    ["invite-target-offline-rejected", { scenario: "invite", partySize: 2, requesterInParty: true, requesterLeader: true, targetOnline: false, targetSelf: false, targetInParty: false, targetPending: false }],
    ["accept-valid", { scenario: "accept", requesterOnline: true, requesterLeader: true, partySize: 2, targetInParty: false, pendingAgeMs: 100 }],
    ["accept-expired-15s", { scenario: "accept", requesterOnline: true, requesterLeader: true, partySize: 2, targetInParty: false, pendingAgeMs: 15000 }],
    ["accept-requester-left", { scenario: "accept", requesterOnline: false, requesterLeader: true, partySize: 2, targetInParty: false, pendingAgeMs: 100 }],
    ["decline-no-roster-change", { scenario: "decline" }],
    ["leave-nonleader-2-member-disbands", { scenario: "leave", size: 2, isLeader: false, memberIndex: 1 }],
    ["leave-nonleader-3-member-remove", { scenario: "leave", size: 3, isLeader: false, memberIndex: 2, leaderId: 1 }],
    ["leave-leader-2-member-disbands", { scenario: "leave", size: 2, isLeader: true, memberIndex: 0 }],
    ["leave-leader-3-member-promotes", { scenario: "leave", size: 3, isLeader: true, memberIndex: 0, nextMemberId: 2 }],
    ["oust-nonleader-rejected", { scenario: "oust", size: 3, isLeader: false, targetSelf: false, targetKnown: true, leaderId: 1 }],
    ["oust-self-rejected", { scenario: "oust", size: 3, isLeader: true, targetSelf: true, targetKnown: true }],
    ["oust-unknown-rejected", { scenario: "oust", size: 3, isLeader: true, targetSelf: false, targetKnown: false }],
    ["oust-3-member-removes", { scenario: "oust", size: 3, isLeader: true, targetSelf: false, targetKnown: true, leaderId: 1 }],
    ["oust-last-other-2-member-disbands", { scenario: "oust", size: 2, isLeader: true, targetSelf: false, targetKnown: true }],
    ["dismiss-leader-disbands", { scenario: "dismiss", size: 3, isLeader: true }],
    ["dismiss-nonleader-rejected", { scenario: "dismiss", size: 3, isLeader: false }],
    ["change-leader-leader-only", { scenario: "change_leader", isLeader: true, targetMember: true, targetMemberId: 2, leaderId: 1 }],
    ["change-leader-nonleader-rejected", { scenario: "change_leader", isLeader: false, targetMember: true, targetMemberId: 2, leaderId: 1 }],
    ["change-leader-nonmember-rejected", { scenario: "change_leader", isLeader: true, targetMember: false, targetMemberId: 9, leaderId: 1 }],
    ["dismiss-0x2d-native-extension", { scenario: "dismiss_0x2d", size: 3, isLeader: true }],
    ["invite-timeout-14999", { scenario: "timeout", pendingAgeMs: 14999 }], ["invite-timeout-15000", { scenario: "timeout", pendingAgeMs: 15000 }],
    ["logout-clears-member-and-invites", { scenario: "logout", size: 3, isLeader: false, memberIndex: 2, leaderId: 1 }],
    ["party-chat-member", { scenario: "chat", isMember: true }], ["party-chat-nonmember", { scenario: "chat", isMember: false }],
  ]) {
    push("party.membership_invariants", id, input, refMembership(input), "boolean+integer", "reference_formula", {
      note: "C4/Lisvus party state; pre-cutover JS has no player-vs-player party state machine (bot-companion party is an extension, out of scope).",
      currentL2SoloBehavior: "native implements 0x29/0x2a/0x2b/0x2c/0x2d (0x2d extension); no 0xEE ChangePartyLeader; distribution >4 unvalidated; invite timeout 15 s; no live 9-member/logout tests.",
    });
  }
  // non-hostility
  const nhBase = { sameParty: false, sameCommandChannel: false, sameEventTeam: false, sameClan: false, sameAlly: false, sameSiegeSide: false };
  for (const [id, patch] of [["same-party", { sameParty: true }], ["same-cc", { sameCommandChannel: true }], ["same-event-team", { sameEventTeam: true }], ["same-clan", { sameClan: true }], ["same-ally", { sameAlly: true }], ["same-siege-side", { sameSiegeSide: true }], ["none", {}]]) {
    const input = { ...nhBase, ...patch };
    push("party.non_hostility", id, input, { nonHostile: refNonHostility(input), autoAttackable: !refNonHostility(input) }, "boolean", "reference_formula", {
      note: "C4 isAutoAttackable blocks same party/CC/event team/clan/ally/siege side; player-vs-player is absent natively so this is vacuously unenforced; bot same-party is handled in JS SummonPvp/BotPvpRisk (extension).",
    });
  }
  // reward scope (v2.1 canonical strict 3-D 1500 reward range; quest credit 2500/400 kept)
  for (const [id, partyMembers, ccMembers] of [
    ["party-3-cc-5-ignored", [{ id: 1, level: 40, alive: true, inWorld: true, dx: 100, dy: 0, dz: 0 }, { id: 2, level: 38, alive: true, inWorld: true, dx: 200, dy: 0, dz: 0 }, { id: 3, level: 35, alive: true, inWorld: true, dx: 300, dy: 0, dz: 0 }], [{ id: 4, level: 40 }, { id: 5, level: 40 }, { id: 6, level: 40 }, { id: 7, level: 40 }, { id: 8, level: 40 }]],
    ["party-9-cc-10-ignored", Array.from({ length: 9 }, (_, idx) => ({ id: idx + 1, level: 40, alive: true, inWorld: true, dx: 100, dy: 0, dz: 0 })), Array.from({ length: 10 }, (_, idx) => ({ id: 100 + idx, level: 40 }))],
    ["dead-offline-boundary-3d-excluded", [{ id: 1, level: 40, alive: true, inWorld: true, dx: 1499, dy: 0, dz: 0 }, { id: 2, level: 40, alive: false, inWorld: true, dx: 100, dy: 0, dz: 0 }, { id: 3, level: 40, alive: true, inWorld: false, dx: 100, dy: 0, dz: 0 }, { id: 4, level: 40, alive: true, inWorld: true, dx: 1500, dy: 0, dz: 0 }, { id: 5, level: 40, alive: true, inWorld: true, dx: 1490, dy: 0, dz: 170 }, { id: 6, level: 40, alive: true, inWorld: true, dx: 2501, dy: 0, dz: 0 }, { id: 7, level: 40, alive: true, inWorld: true, dx: 2500, dy: 0, dz: 0 }], []],
    ["low-level-excluded-from-bonus-count", [{ id: 1, level: 40, alive: true, inWorld: true, dx: 100, dy: 0, dz: 0 }, { id: 2, level: 20, alive: true, inWorld: true, dx: 100, dy: 0, dz: 0 }], []],
  ]) {
    push("party.reward_scope", id, { partyMembers, ccMembers, killerId: 1, isRaidBoss: false }, refRewardScope({ partyMembers, ccMembers, killerId: 1 }), "integer", "reference_formula", {
      note: "v2.1 canonical scope: only the attacker party shares; command-channel members never change bonus/low-level count/shares; reward range is strict 3-D < 1500^2 (boundary 1500 excluded); low-level >=20 members are excluded from bonus count only; raid bosses use the same attackable pipeline; quest credit keeps its separate 2-D 2500 radius and 400 height gate (Lisvus AltPartyRange 1600/1400; frozen runtime 2500 divergence).",
    });
  }
  push("party.reward_scope", "raid-boss-same-pipeline", { isRaidBoss: true, partyMembers: [{ id: 1, level: 40, alive: true, inWorld: true, dx: 100, dy: 0, dz: 0 }], killerId: 1 }, { ...refRewardScope({ partyMembers: [{ id: 1, level: 40, alive: true, inWorld: true, dx: 100, dy: 0, dz: 0 }], killerId: 1 }), raidPipeline: "ordinary attackable" }, "integer");
  push("party.reward_scope", "quest-height-400", { partyMembers: [{ id: 2, alive: true, inWorld: true, dx: 100, dy: 0, dz: 400 }, { id: 3, alive: true, inWorld: true, dx: 100, dy: 0, dz: 401 }], killerId: 1 }, { ...refRewardScope({ partyMembers: [{ id: 2, alive: true, inWorld: true, dx: 100, dy: 0, dz: 400 }, { id: 3, alive: true, inWorld: true, dx: 100, dy: 0, dz: 401 }], killerId: 1 }), questMaxHeightDiff: 400 }, "integer");
  push("party.reward_scope", "radius-constants", { source: "l2-party-core/shares.rs" }, { partyRewardRadius: 1500, strict3d: true, questCreditRadius: 2500, questMaxHeightDiff: 400, lisvusAltPartyRange: 1600, lisvusAltPartyRange2: 1400, nativeRuntimeFrozenPartyRewardRadius: 2500 }, "integer", "reference_data_comparison");
  // distribution mode
  for (const [id, input] of [
    ["new-party-mode-0", { scenario: "new_party", raw: 0 }], ["new-party-mode-4", { scenario: "new_party", raw: 4 }], ["new-party-negative-clamps-0", { scenario: "negative", raw: -1 }],
    ["new-party-over-4-unvalidated", { scenario: "over", raw: 5 }], ["existing-party-keeps-value", { scenario: "existing_party", raw: 5, existingDistribution: 1 }],
  ]) {
    push("party.distribution_mode", id, input, refDistribution(input), "integer", "reference_formula", {
      note: "distribution is set at new-party creation from inviter value (negative clamps 0), inherited on later invites, echoed in PartySmallWindowAll/Add; >4 not rejected by Lisvus/native.",
    });
  }
  // loot allocation
  for (const [id, input] of [
    ["looter-mode-keeps", { mode: 0, isSpoil: false, eligible: [10, 20, 30], cursor: 0, roll: 0, fallback: 99 }],
    ["random-mode-non-spoil", { mode: 1, isSpoil: false, eligible: [10, 20, 30], cursor: 0, roll: 4, fallback: 99 }],
    ["random-mode-spoil-keeps", { mode: 1, isSpoil: true, eligible: [10, 20, 30], cursor: 0, roll: 4, fallback: 99 }],
    ["random-spoil-mode-non-spoil", { mode: 2, isSpoil: false, eligible: [10, 20, 30], cursor: 0, roll: 4, fallback: 99 }],
    ["random-spoil-mode-spoil", { mode: 2, isSpoil: true, eligible: [10, 20, 30], cursor: 0, roll: 4, fallback: 99 }],
    ["order-mode-round-robin-0", { mode: 3, isSpoil: false, eligible: [10, 20, 30], cursor: 0, roll: 0, fallback: 99 }],
    ["order-mode-round-robin-3", { mode: 3, isSpoil: false, eligible: [10, 20, 30], cursor: 3, roll: 0, fallback: 99 }],
    ["order-spoil-mode-round-robin", { mode: 4, isSpoil: true, eligible: [10, 20, 30], cursor: 4, roll: 0, fallback: 99 }],
    ["empty-eligible-fallback", { mode: 2, isSpoil: true, eligible: [], cursor: 0, roll: 4, fallback: 99 }],
  ]) {
    push("party.loot_allocation", id, input, refLootAllocation(input), "integer", "reference_formula", {
      note: "C4/Lisvus L2Party loot modes 0..4; eligible = capacity-valid + AltPartyRange2 (default 1400, 3-D); fallback to killer when none. Unimplemented natively (issue 298 item 2); pre-cutover JS PartyLootAllocator is a bot extension, not this rule.",
      currentL2SoloBehavior: "native party drops remain killer-visible ground items; distribution field is state-only.",
    });
  }
  // command channel
  for (const [id, input] of [
    ["create-clan-leader-level5", { scenario: "create", isClanLeader: true, clanLevel: 5, inChannel: false }],
    ["create-clan-level4-rejected", { scenario: "create", isClanLeader: true, clanLevel: 4, inChannel: false }],
    ["create-not-clan-leader-rejected", { scenario: "create", isClanLeader: false, clanLevel: 8, inChannel: false }],
    ["create-already-in-channel-rejected", { scenario: "create", isClanLeader: true, clanLevel: 8, inChannel: true }],
    ["add-party-valid", { scenario: "add", parties: 2, requesterLeader: true, targetIsLeader: true, targetInParty: true, targetInChannel: false, sameParty: false }],
    ["add-same-party-rejected", { scenario: "add", parties: 2, requesterLeader: true, targetIsLeader: true, targetInParty: true, targetInChannel: false, sameParty: true }],
    ["add-target-in-channel-rejected", { scenario: "add", parties: 2, requesterLeader: true, targetIsLeader: true, targetInParty: true, targetInChannel: true, sameParty: false }],
    ["add-at-50-rejected", { scenario: "add", parties: 50, requesterLeader: true, targetIsLeader: true, targetInParty: true, targetInChannel: false, sameParty: false }],
    ["activation-default-5", { scenario: "activation", configured: 5, parties: 5 }], ["activation-below-5", { scenario: "activation", configured: 5, parties: 4 }],
    ["activation-min-2", { scenario: "activation", configured: 1, parties: 2 }], ["activation-min-2-below", { scenario: "activation", configured: 1, parties: 1 }],
    ["remove-party-below-2-disbands", { scenario: "remove", parties: 2, removedPartyHeldLeader: false }],
    ["remove-leader-party-disbands", { scenario: "remove", parties: 5, removedPartyHeldLeader: true }],
    ["remove-ordinary-party", { scenario: "remove", parties: 5, removedPartyHeldLeader: false }],
    ["leader-change-propagates", { scenario: "leader_change", partyHeldChannelLeader: true, partyLeaderChanged: true }],
    ["leader-change-other-party-no-propagation", { scenario: "leader_change", partyHeldChannelLeader: false, partyLeaderChanged: true }],
    ["same-cc-non-hostility", { scenario: "non_hostility", sameCommandChannel: true }],
    ["no-reward-change", { scenario: "rewards", partyMembers: [1, 2], ccMembers: [3, 4, 5] }],
    ["oust-leader-only", { scenario: "oust", requesterIsChannelLeader: true, parties: 5 }],
    ["cc-oust-nonleader-rejected", { scenario: "oust", requesterIsChannelLeader: false, parties: 5 }],
    ["oust-below-2-disbands", { scenario: "oust", requesterIsChannelLeader: true, parties: 2 }],
  ]) {
    push("command_channel.membership_invariants", id, input, refCommandChannel(input), "boolean+integer", "reference_formula", {
      note: "C4/Lisvus command channel: parties <= 50, activation default 5 (Config min 2), leader/oust/disband, same-CC non-hostility, no EXP/SP/loot change. Entirely absent in native and pre-cutover JS.",
      currentL2SoloBehavior: "no protocol/state/config/model in native; D1 command-channel-rewards row remains open.",
    });
  }
  addFile("party-state.json", makeFile(rules, { generator: "verification/c4/gen-oracle-vectors.mjs", referenceCommit: ctx.JS_REF_COMMIT, methods: ["reference_formula", "reference_data_comparison"], citationIds: [] }, vectors));
}

// ---- driver ----
export function buildD45(ctx) {
  buildGeodataCodecStep(ctx);
  buildGeodataBarriers(ctx);
  buildMovementDestination(ctx);
  buildZonesWater(ctx);
  buildAggroDetection(ctx);
  buildAggroHate(ctx);
  buildSpawnRespawn(ctx);
  buildRestartLocations(ctx);
  buildNpcAi(ctx);
  buildD4Prototype(ctx);
  buildPvpFlags(ctx);
  buildKarmaPk(ctx);
  buildArenaDuel(ctx);
  buildPartyState(ctx);
}

export function crossCheckD45({ loadPreCutover, readRepoJson, assertClose, files, REPO_ROOT }) {
  const vf = (name) => JSON.parse(files.get("oracle-vectors/" + name));
  const byRule = (name, ruleId) => vf(name).vectors.filter((v) => v.ruleId === ruleId);
  const need = (mod, label) => { if (!mod) throw new Error(label + " unavailable for D4/D5 cross-check"); return mod; };

  // --- NpcHate (pure) ---
  const realHate = need(loadPreCutover("src/GameServer/Npc/NpcHate.js"), "NpcHate.js");
  for (const v of byRule("aggro-hate.json", "aggro.hate_table")) {
    if (v.id.startsWith("from-damage-")) assertClose(realHate.fromDamage(v.inputs.damage), v.expected.hate, "NpcHate.fromDamage " + v.id);
    else if (v.id.startsWith("add-")) assertClose(realHate.add(v.inputs.hate, v.inputs.aggro), v.expected.hate, "NpcHate.add " + v.id);
    else if (v.id.startsWith("most-hated-")) { const best = realHate.mostHated(v.inputs.entries); assertClose(best ? best.id : null, v.expected.selected, "NpcHate.mostHated " + v.id); }
    else if (v.expected.entries) {
      const best = realHate.mostHated(v.expected.entries);
      assertClose(best ? best.id : null, v.expected.selected, "NpcHate transition " + v.id);
      if (v.inputs.action.type === "attack") {
        const before = (v.inputs.entries.find((e) => e.id === v.inputs.action.target) || { hate: 0 }).hate;
        const after = v.expected.entries.find((e) => e.id === v.inputs.action.target).hate;
        assertClose(realHate.add(before, v.inputs.action.aggro), after, "NpcHate attack add " + v.id);
      }
    }
  }

  // --- SocialAggro.canAssist (pure except LOS stub) ---
  let socialLos = true;
  const realSocial = need(loadPreCutover("src/GameServer/Npc/SocialAggro.js", {
    invoke: (name) => {
      if (name === "GameServer/World/World") return {};
      if (name === "GameServer/SpeckMath") return { Point: class { constructor(x, y) { this.x = x; this.y = y; } distance(p) { return Math.hypot(this.x - p.x, this.y - p.y); } } };
      if (name === "GameServer/Geodata/GeodataEngine") return { hasLineOfSight: () => socialLos };
      throw new Error("unexpected invoke " + name);
    },
  }), "SocialAggro.js");
  for (const v of byRule("aggro-hate.json", "aggro.social_assist")) {
    const i = v.inputs; socialLos = i.los;
    const mk = (x, y, z, o) => ({ fetchId: () => o.id ?? 0, fetchAttackable: () => o.attackable ?? true, isDead: () => o.dead ?? false, state: { fetchDead: () => o.dead ?? false, fetchCombats: () => o.inCombat ?? false }, fetchClanName: () => o.clan ?? "", fetchDestId: () => o.dest ?? 0, fetchLocX: () => x, fetchLocY: () => y, fetchLocZ: () => z });
    const helper = mk(i.helperX, i.helperY, i.helperZ, { id: i.helperId, attackable: i.helperAttackable, dead: i.helperDead, inCombat: i.helperInCombat, clan: i.helperClan, dest: i.helperDestId });
    const attacked = mk(i.attackedX, i.attackedY, i.attackedZ, { id: i.attackedId, clan: i.attackedClan });
    const attacker = { fetchId: () => i.attackerId, state: { fetchDead: () => false } };
    const actual = realSocial.canAssist(helper, i.helperIsAttacked ? helper : attacked, attacker, i.attackedClan, i.radius, i.scriptCall);
    assertClose(actual, v.expected.assist, "SocialAggro.canAssist " + v.id);
  }

  // --- TownGuard classification and engagement ---
  let guardLos = true;
  const realGuard = need(loadPreCutover("src/GameServer/Npc/TownGuard.js", {
    invoke: (name) => { if (name === "GameServer/Geodata/GeodataEngine") return { hasLineOfSight: () => guardLos }; throw new Error("unexpected invoke " + name); },
  }), "TownGuard.js");
  for (const v of [...byRule("aggro-detection.json", "aggro.town_guard"), ...byRule("karma-pk.json", "karma.guard_engagement")]) {
    const i = v.inputs; guardLos = i.los === undefined ? true : i.los;
    const guard = { kind: i.kind, fetchKind: () => i.kind, fetchName: () => i.name, siegeType: i.siegeType, state: { fetchDead: () => i.dead ?? false, fetchCombats: () => i.inCombat ?? false }, fetchLocX: () => 0, fetchLocY: () => 0, fetchLocZ: () => 0 };
    assertClose(realGuard.isTownGuard(guard), v.expected.isTownGuard, "TownGuard.isTownGuard " + v.id);
    if (v.expected.canEngage !== undefined) {
      const actor = { fetchKarma: () => i.karma, fetchLocX: () => i.dist, fetchLocY: () => 0, fetchLocZ: () => -(i.dz ?? 0) };
      assertClose(realGuard.canEngage(guard, actor), v.expected.canEngage, "TownGuard.canEngage " + v.id);
    }
  }

  // --- NpcAggro.engages (pure except LOS/AttackRange stubs) ---
  const aggroRanges = readRepoJson("data/Npcs/aggro-ranges.json").ranges;
  const aggroMax = Math.max(500, ...Object.values(aggroRanges));
  let aggroLos = true;
  const realAggro = need(loadPreCutover("src/GameServer/Npc/NpcAggro.js", {
    require: (p) => {
      if (p === "../World/HotWorldNative") return { ENTITY_SPEC_STRIDE: 1 };
      if (p === "../Siege/Runtime") return { canGuardAttack: () => true };
      throw new Error("unexpected require " + p);
    },
    invoke: (name) => {
      if (name === "GameServer/Npc/NpcAggroRange") return { of: (id, fb) => aggroRanges[id] ?? fb, DEFAULT_RANGE: 500, MAX_RANGE: aggroMax };
      if (name === "GameServer/Actor/AttackRange") return { effectiveRange: (npc, _actor, range) => npc._attackRange ?? range };
      if (name === "GameServer/Geodata/GeodataEngine") return { hasLineOfSight: () => aggroLos };
      if (name === "GameServer/Npc/TownGuard") return realGuard;
      throw new Error("unexpected invoke " + name);
    },
  }), "NpcAggro.js");
  for (const v of [...byRule("aggro-detection.json", "aggro.detection"), ...byRule("aggro-detection.json", "aggro.festival_swarm")]) {
    if (v.expected.engages === undefined) continue;
    const i = v.inputs; aggroLos = i.los;
    const npc = { fetchHostile: () => i.hostile, fetchKind: () => i.townGuard ? "Guard" : undefined, fetchName: () => i.townGuard ? "Guard" : undefined, siegeType: i.siegeGuard ? "guard" : undefined, state: { fetchDead: () => i.dead, fetchCombats: () => i.inCombat }, aggroEligibleAt: i.eligible ? 0 : 1e12, fetchLocX: () => 0, fetchLocY: () => 0, fetchLocZ: () => 0, fetchSelfId: () => i.selfId, fetchIsRaidBoss: () => i.raidBoss, fetchAtkRadius: () => i.baseRange, _attackRange: i.attackRange, festivalRun: i.festivalActive ? { members: [i.festivalMember ? 1 : 2], swarmAt: i.festivalSwarm ? 0 : 20000 } : undefined };
    const actor = { isDead: () => false, state: { fetchDead: () => false }, fakeDeath: false, fetchLocX: () => i.horizontal, fetchLocY: () => 0, fetchLocZ: () => -i.dz, silentMoving: i.silent, effects: {}, fetchId: () => 1 };
    assertClose(realAggro.canEngage(npc, actor, 1000), v.expected.engages, "NpcAggro.canEngage " + v.id);
  }

  // --- GrandBossRules.respawnDelayMs ---
  const grandData = readRepoJson("data/RaidBoss/c4_grand_bosses.json");
  const realGrand = need(loadPreCutover("src/GameServer/RaidBoss/GrandBossRules.js", {
    require: (p) => { if (p.endsWith("c4_grand_bosses.json")) return grandData; throw new Error("unexpected require " + p); },
  }), "GrandBossRules.js");
  for (const v of byRule("spawn-respawn.json", "spawn.grand_boss_respawn")) {
    if (v.inputs.npcId === undefined || v.inputs.roll === undefined) continue;
    assertClose(realGrand.respawnDelayMs({ selfId: v.inputs.npcId }, () => v.inputs.roll), v.expected.delayMs, "GrandBossRules.respawnDelayMs " + v.id);
  }

  // --- Karma + PvpRules ---
  const realKarma = need(loadPreCutover("src/GameServer/Karma.js"), "Karma.js");
  const realPvp = need(loadPreCutover("src/GameServer/PvpRules.js", { require: (p) => { if (p === "./Karma") return realKarma; throw new Error("unexpected require " + p); } }), "PvpRules.js");
  assertClose(realPvp.FLAG_MS, 15000, "PvpRules.FLAG_MS");
  for (const v of byRule("pvp-flags.json", "pvp.flag_trigger")) {
    const i = v.inputs;
    if (i.attackerPlayable && i.targetPlayable && !i.sameActingPlayer && i.triggerAllowed && !i.suppression) {
      assertClose(realPvp.flagsAttacker(i.targetKarma), v.expected.flagged, "PvpRules.flagsAttacker " + v.id);
    }
  }
  for (const v of byRule("pvp-flags.json", "pvp.kill_credit")) {
    const i = v.inputs;
    if (i.killerPlayable && i.victimPlayable && !i.sameActingPlayer && !i.arenaDuel && !i.siegeFieldDefeat && !i.pvpZone && !i.siegeBattlefield) {
      const actual = realPvp.killOutcome({ killerKarma: i.killerKarma, victimKarma: i.victimKarma, victimFlagged: i.victimFlagged, mutualWar: i.mutualWar, victimIsPlayer: i.victimIsPlayer });
      assertClose(actual, v.expected.outcome, "PvpRules.killOutcome " + v.id);
    }
  }
  const expectedC4PkAwards = {
    "award-pk0": 240,
    "award-pk1": 360,
    "award-pk2": 480,
    "award-pk4": 720,
    "award-level-ratio": 240,
    "award-victim-higher": 240,
    "award-cap": 12060,
    "award-negative-pk": 240,
  };
  for (const v of byRule("karma-pk.json", "karma.pk_state")) {
    if (v.id.startsWith("award-")) {
      const i = v.inputs;
      const jsPkMul = Math.max(1, Math.floor(i.pk / 2));
      const jsLvMul = Math.max(1, Math.floor(Math.max(1, i.killerLevel) / Math.max(1, i.victimLevel)));
      const jsExpected = Math.min(10000, 240 * jsPkMul * jsLvMul);
      const actual = realKarma.pkKillKarma({ fetchPk: () => i.pk, fetchLevel: () => i.killerLevel }, { fetchLevel: () => i.victimLevel });
      assertClose(actual, jsExpected, "pre-cutover js Karma.pkKillKarma " + v.id);
      if (!(v.id in expectedC4PkAwards)) throw new Error("missing literal check for c4 pkKillKarma " + v.id);
      assertClose(v.expected.award, expectedC4PkAwards[v.id], "c4 canonical pkKillKarma " + v.id);
      if (!(v.expected.award >= 240 && v.expected.award <= 14400)) throw new Error("c4 pkKillKarma out of bounds " + v.id);
    } else if (v.id === "total-exceeds-per-award-cap" || v.id === "overflow-saturates" || v.id === "normal-add") {
      const i = v.inputs;
      assertClose(Math.min(2147483647, i.karma + i.award), v.expected.after, "karma-after-award " + v.id);
    }
  }
  for (const v of byRule("karma-pk.json", "karma.town_travel_bot")) {
    const i = v.inputs;
    assertClose(realKarma.closesTowns(i.karma), v.expected.closesTowns, "Karma.closesTowns " + v.id);
    assertClose(realKarma.townFor(i.karma, i.town), v.expected.townFor, "Karma.townFor " + v.id);
    assertClose(realKarma.meetingRouteAllowed(i.karma, i.town, i.route), v.expected.routeAllowed, "Karma.meetingRouteAllowed " + v.id);
  }
  for (const v of byRule("restart-locations.json", "restart.escape_recall")) {
    const i = v.inputs;
    assertClose(realKarma.closesTowns(i.karma), v.expected.closesTowns, "Karma.closesTowns " + v.id);
    assertClose(realKarma.townFor(i.karma, i.town), v.expected.townFor, "Karma.townFor " + v.id);
    assertClose(realKarma.meetingRouteAllowed(i.karma, i.town, i.route), v.expected.allowed, "Karma.meetingRouteAllowed " + v.id);
  }
  const realRefusal = need(loadPreCutover("src/GameServer/World/Generics/TeleporterKarmaRefusal.js", {
    invoke: (name) => {
      if (name === "GameServer/Network/Response") return { speak: (_actor, opts) => ({ kind: "speak", text: opts.text }), actionFailed: () => ({ kind: "actionFailed" }) };
      if (name === "GameServer/Karma") return realKarma;
      throw new Error("unexpected invoke " + name);
    },
  }), "TeleporterKarmaRefusal.js");
  for (const v of byRule("karma-pk.json", "karma.access_restrictions")) {
    if (!v.id.startsWith("gatekeeper-")) continue;
    const packets = [];
    const session = { dataSendToMe: (p) => packets.push(p) };
    const actor = { fetchKarma: () => v.inputs.karma };
    const refused = realRefusal(session, actor);
    assertClose(refused, v.expected.refused, "TeleporterKarmaRefusal " + v.id);
    if (refused) {
      assertClose(packets.map((p) => p.kind), ["speak", "actionFailed"], "TeleporterKarmaRefusal packet order " + v.id);
      assertClose(packets[0].text, v.expected.text, "TeleporterKarmaRefusal text " + v.id);
    }
  }

  // --- GiranArena + UnderwaterCheck ---
  // Pre-cutover GiranArena.js used the inset cuboid (X 72496..73472, Y 142272..143248,
  // Z -3800..-3600), whereas canonical C4 zone geometry uses the polygon envelope
  // (X 72493..73493, Y 142263..143261, Z -3850..-3350). Cross-check both explicitly.
  const PRE_CUTOVER_ARENA_BOUNDS = { minX: 72496, maxX: 73472, minY: 142272, maxY: 143248, minZ: -3800, maxZ: -3600 };
  const C4_ARENA_ENVELOPE = { minX: 72493, maxX: 73493, minY: 142263, maxY: 143261, minZ: -3850, maxZ: -3350 };
  const inPreCutoverArena = (x, y, z) =>
    Number.isFinite(x) && Number.isFinite(y) && Number.isFinite(z) &&
    x >= PRE_CUTOVER_ARENA_BOUNDS.minX && x <= PRE_CUTOVER_ARENA_BOUNDS.maxX &&
    y >= PRE_CUTOVER_ARENA_BOUNDS.minY && y <= PRE_CUTOVER_ARENA_BOUNDS.maxY &&
    z >= PRE_CUTOVER_ARENA_BOUNDS.minZ && z <= PRE_CUTOVER_ARENA_BOUNDS.maxZ;
  // Independent convex-CCW half-plane test for the 4-vertex polygon (distinct from ray-casting).
  const C4_ARENA_VERTS = [[72493, 142263], [73493, 142264], [73493, 143261], [72495, 143258]];
  for (let idx = 0; idx < C4_ARENA_VERTS.length; idx++) {
    const a = C4_ARENA_VERTS[idx];
    const b = C4_ARENA_VERTS[(idx + 1) % C4_ARENA_VERTS.length];
    const c = C4_ARENA_VERTS[(idx + 2) % C4_ARENA_VERTS.length];
    if ((b[0] - a[0]) * (c[1] - b[1]) - (b[1] - a[1]) * (c[0] - b[0]) <= 0) {
      throw new Error("C4 Giran Arena polygon is not strictly convex CCW");
    }
  }
  const inC4ArenaConvex = (x, y, z) => {
    if (!Number.isFinite(x) || !Number.isFinite(y) || !Number.isFinite(z)) return false;
    if (z < -3850 || z > -3350) return false;
    for (let idx = 0; idx < C4_ARENA_VERTS.length; idx++) {
      const a = C4_ARENA_VERTS[idx];
      const b = C4_ARENA_VERTS[(idx + 1) % C4_ARENA_VERTS.length];
      if ((b[0] - a[0]) * (y - a[1]) - (b[1] - a[1]) * (x - a[0]) <= 0) return false;
    }
    return true;
  };
  const realArena = need(loadPreCutover("src/GameServer/World/GiranArena.js"), "GiranArena.js");
  for (const v of [...byRule("arena-duel.json", "arena.giran_zone"), ...byRule("zones-water.json", "zone.arena_giran")]) {
    if (v.inputs.x === undefined) continue;
    const preInside = realArena.isInside(v.inputs.x, v.inputs.y, v.inputs.z);
    assertClose(preInside, inPreCutoverArena(v.inputs.x, v.inputs.y, v.inputs.z), "pre-cutover js GiranArena.isInside " + v.id);
    assertClose(v.expected.inside, inC4ArenaConvex(v.inputs.x, v.inputs.y, v.inputs.z), "c4 canonical GiranArena.isInside " + v.id);
    if (preInside) assertClose(v.expected.inside, true, "pre-cutover arena subset of c4 polygon " + v.id);
  }
  for (const v of byRule("arena-duel.json", "arena.giran_zone")) {
    if (v.id !== "arena-data-audit") continue;
    assertClose(realArena.RESTART, v.expected.restart, "GiranArena.RESTART");
    assertClose(realArena.NPC, v.expected.npc, "GiranArena.NPC");
    assertClose(realArena.BOUNDS, PRE_CUTOVER_ARENA_BOUNDS, "pre-cutover js GiranArena.BOUNDS");
    assertClose(v.expected.bounds, C4_ARENA_ENVELOPE, "c4 canonical GiranArena.BOUNDS");
  }
  for (const v of byRule("restart-locations.json", "restart.arena_death")) {
    if (v.id === "arena-restart-point") assertClose(realArena.RESTART, v.expected.destination, "GiranArena.RESTART arena death");
  }
  const waterData = readRepoJson("data/World/c4_water_zones.json");
  const realUnderwater = need(loadPreCutover("src/GameServer/Actor/Generics/UnderwaterCheck.js", {
    require: (p) => { if (p.endsWith("c4_water_zones.json")) return waterData; throw new Error("unexpected require " + p); },
    invoke: () => ({}),
  }), "UnderwaterCheck.js");
  for (const v of byRule("zones-water.json", "zone.water_underwater")) {
    if (!v.inputs.zone) continue;
    assertClose(realUnderwater.inWaterZone(v.inputs.x, v.inputs.y, v.inputs.z), v.expected.inWaterZone, "UnderwaterCheck.inWaterZone " + v.id);
  }

  // --- NpcCombatChoice (pure) ---
  const realChoice = need(loadPreCutover("src/GameServer/Npc/NpcCombatChoice.js"), "NpcCombatChoice.js");
  const toChoiceSkill = (s) => ({ _id: s.id, fetchTargetKind: () => s.target ?? "enemy", fetchSpell: () => s.spell === true, fetchDistance: () => Number(s.distance) || 0, fetchSemantic: () => ({ effect: s.effect || "", effectType: s.effectType || "", physicalMute: s.physicalMute === true, magicMute: s.magicMute === true }), fetchReuseTime: () => Number(s.reuse) || 0 });
  for (const v of byRule("npc-ai.json", "npc.ai.combat_skill_choice")) {
    const i = v.inputs;
    if (v.id.startsWith("chance-")) {
      const stub = { fetchDistance: () => i.close ? 100 : 300, fetchSemantic: () => ({}) };
      assertClose(realChoice.chance(stub, i.kind, i.aiType, i.targetAiType), v.expected.chancePct, "NpcCombatChoice.chance " + v.id);
    } else if (v.id.startsWith("ai-type-")) {
      assertClose(realChoice.aiTypeFor(i.explicit, (i.skills || []).map(toChoiceSkill), i.attackRadius), v.expected.aiType, "NpcCombatChoice.aiTypeFor " + v.id);
    } else if (v.id.startsWith("reuse-")) {
      assertClose(realChoice.reuseMs({ fetchReuseTime: () => i.reuse }), v.expected.reuseMs, "NpcCombatChoice.reuseMs " + v.id);
    } else if (i.skills) {
      const skills = i.skills.map(toChoiceSkill);
      const usableSet = new Set(i.usable || []); const neededSet = new Set(i.buffNeeded || []);
      const rolls = [...(i.rng || [])];
      const actual = realChoice.select({ skills, usable: (s) => usableSet.has(s._id ?? s), buffNeeded: (s) => neededSet.has(s._id ?? s), hasTarget: i.hasTarget !== false, impairments: i.impairments || {}, aiType: i.aiType || "fighter", targetAiType: i.targetAiType || "fighter", debuffReady: i.debuffReady !== false, rng: () => (rolls.length ? rolls.shift() : 1) });
      assertClose(actual ? { skill: actual.skill._id, category: actual.category } : null, v.expected.selected, "NpcCombatChoice.select " + v.id);
    }
  }

  // --- Arena interaction + buff predicates ---
  let arenaDuel = null;
  const realArenaRules = need(loadPreCutover("src/GameServer/World/ArenaCombatRules.js", {
    invoke: (name) => {
      if (name === "GameServer/World/ArenaDuelService") return { duelForActor: (actor) => {
        if (!arenaDuel) return null;
        const id = actor?.fetchId?.();
        if (arenaDuel.player === actor || arenaDuel.bot === actor) return arenaDuel;
        if (id !== undefined && (arenaDuel.player.fetchId() === id || arenaDuel.bot.fetchId() === id)) return arenaDuel;
        return null;
      } };
      throw new Error("unexpected invoke " + name);
    },
  }), "ArenaCombatRules.js");
  const mkArenaActor = (id, { ephemeral = false, duelId = null, ownerId = 0 } = {}) => ({ fetchId: () => id, fetchOwnerId: () => ownerId, session: { arenaEphemeral: ephemeral, arenaDuelId: duelId } });
  for (const v of byRule("arena-duel.json", "arena.combat_isolation")) {
    if (!v.id.startsWith("interact-")) continue;
    const i = v.inputs;
    const player = mkArenaActor(1, { duelId: 1 });
    const bot = mkArenaActor(2, { ephemeral: true, duelId: 1 }); // real opponent clone: duel.bot with session.arenaEphemeral=true
    arenaDuel = i.duelActive ? { player, bot, state: i.state, enteredArena: i.entered } : null;
    const sideActor = (resolves, ephemeral, arenaParticipant, id) => {
      if (resolves) return ephemeral ? bot : player;
      if (arenaParticipant || ephemeral) return mkArenaActor(id, { ephemeral, duelId: arenaParticipant ? 1 : null });
      return mkArenaActor(id);
    };
    let attacker, victim;
    if (i.aEqB) { attacker = player; victim = player; }
    else {
      attacker = sideActor(i.aResolves, i.aEphemeral, i.aArenaParticipant, 11);
      victim = sideActor(i.bResolves, i.bEphemeral, i.bArenaParticipant, 12);
    }
    const resolvesFor = (actor) => {
      if (!arenaDuel) return false;
      if (actor === player || actor === bot) return true;
      const ownerId = Number(actor.fetchOwnerId?.()) || 0;
      return ownerId > 0 && [player, bot].some((p) => Number(p.fetchId()) === ownerId);
    };
    assertClose(!!(resolvesFor(attacker) || resolvesFor(victim)), i.duelActive, "ArenaCombatRules duelForActor resolution " + v.id);
    assertClose(realArenaRules.canInteract(attacker, victim), v.expected.canInteract, "ArenaCombatRules.canInteract " + v.id);
    assertClose(realArenaRules.suppressConsequences(attacker, victim), v.expected.suppressConsequences, "ArenaCombatRules.suppressConsequences " + v.id);
  }
  const realArenaBuff = need(loadPreCutover("src/GameServer/World/ArenaBuffEligibility.js", {
    require: (p) => { if (p === "../Skills/C4SkillRules") return { EFFECT: "effect", HEAL_PERCENT: "healPercent" }; throw new Error("unexpected require " + p); },
  }), "ArenaBuffEligibility.js");
  for (const v of byRule("arena-duel.json", "arena.buff_eligibility")) {
    const i = v.inputs;
    const semantic = { notUsedInC4: i.notUsedInC4, effectType: i.buffEffect ? "buff" : "damage", skillType: i.effectOrHealPct ? "effect" : "other", operateType: i.toggle ? "toggle" : "active", selfEffect: i.selfEffect, condition: i.condition, stackFamily: i.possession ? "possession" : "normal", effect: i.daggerFocus ? "dagger_focus" : "pAtk", stats: i.badStat ? { immobile: true } : (i.hasBonus ? { pAtk: 0.1 } : {}) };
    const skill = { fetchSemantic: () => semantic, fetchPassive: () => i.passive, fetchTargetKind: () => i.selfTarget ? "self" : "enemy", fetchBuffTime: () => i.durationPositive ? 1000 : 0 };
    assertClose(realArenaBuff.isAutomaticArenaBuff(skill), v.expected.eligible, "ArenaBuffEligibility " + v.id);
  }

  // --- data / boundary audits ---
  const spawnAudit = scanSpawnCatalogue(REPO_ROOT);
  for (const v of byRule("spawn-respawn.json", "spawn.territory_point")) {
    if (v.id === "spawn-catalogue-audit") assertClose(spawnAudit, v.expected, "spawn catalogue audit");
  }
  for (const v of byRule("spawn-respawn.json", "spawn.day_night_period")) {
    if (v.id === "period-data-audit") { assertClose(spawnAudit.nightDefinitions, v.expected.nightDefinitions, "night definitions"); assertClose(spawnAudit.dayDefinitions, v.expected.dayDefinitions, "day definitions"); assertClose(spawnAudit.nightInstances, v.expected.nightInstances, "night instances"); assertClose(spawnAudit.dayInstances, v.expected.dayInstances, "day instances"); }
  }
  for (const v of byRule("d4-prototype-boundary.json", "prototype.geodata_model")) {
    if (v.id === "geodata-proof-inventory") {
      assertClose(v.expected.theorems, readLeanTheorems(REPO_ROOT, "formal/aeneas/geodata/GeodataLean/Proofs.lean"), "geodata theorem inventory");
      const manifest = readRepoJson("scripts/geodata-release.json").manifest;
      assertClose(v.geodataManifest.regions, manifest.regions.length, "geodata manifest regions");
      assertClose(v.geodataManifest.excludedRegions, manifest.excludedRegions, "geodata manifest excluded");
      assertClose(v.geodataManifest.bytes, manifest.regions.reduce((s, r) => s + r.bytes, 0), "geodata manifest bytes");
    }
  }
  for (const v of byRule("d4-prototype-boundary.json", "prototype.bot_planner_wish_boundary")) {
    if (v.id === "planner-wish-boundary-inventory") {
      assertClose(v.expected.plannerTheorems, readLeanTheorems(REPO_ROOT, "formal/aeneas/planner/PlannerLean/Proofs.lean"), "planner theorem inventory");
      assertClose(v.expected.wishTheorems, readLeanTheorems(REPO_ROOT, "formal/aeneas/wish/WishLean/Proofs.lean"), "wish theorem inventory");
      assertClose(v.expected.combatTheorems, readLeanTheorems(REPO_ROOT, "formal/aeneas/combat/CombatLean/Proofs.lean"), "combat theorem inventory");
    }
  }
  const waterAudit = byRule("zones-water.json", "zone.water_underwater").find((v) => v.id === "water-zone-table-audit");
  assertClose(waterAudit.expected.zones, waterData.zones.length, "water zone count");
  const townAudit = byRule("zones-water.json", "zone.town_peace_containment").find((v) => v.id === "zone-table-audit");
  const townData = readRepoJson("data/World/c4_town_zones.json");
  assertClose(townAudit.expected.towns, townData.towns.length, "town count");
  assertClose(townAudit.expected.peaceZones, townData.peaceZones.length, "peace zone count");
}
