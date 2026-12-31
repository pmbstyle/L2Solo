import fs from "node:fs";
import path from "node:path";
import crypto from "node:crypto";
// D6 social/events and D7 quests/NPC/content oracle-vector builders and real-JS
// cross-checks. Imported by gen-oracle-vectors.mjs so the D6/D7 vectors share the
// same deterministic generator, hash updater and self-check mode.
//
// Expected values come from independent reference formulas, pinned pre-cutover JS
// modules and repository data snapshots; no expected value is produced by Rust.

const D6 = 'D6';
const D7 = 'D7';
// C4 Scions of Destiny leave/oust join cooldown is 5 days (120h); C5 shortened it to 24h.
const JOIN_COOLDOWN_MS = 5 * 24 * 60 * 60 * 1000;
const CLAN_LEVELS = { 0: { nextLevel: 1, sp: 30000, adena: 650000 }, 1: { nextLevel: 2, sp: 150000, adena: 2500000 }, 2: { nextLevel: 3, sp: 500000, itemId: 1419 }, 3: { nextLevel: 4, sp: 1400000, itemId: 3874 }, 4: { nextLevel: 5, sp: 3500000, itemId: 3870 } };
const CP = { JOIN: 1, GIVE_TITLE: 2, VIEW_WAREHOUSE: 4, MANAGE_CREST: 8, CH_OPEN_DOOR: 16, CS_OPEN_DOOR: 128, CS_OTHER_RIGHTS: 256, CS_DISMISS: 512, CL_CLAN_WAR: 1024, ALL: 2047 };

// ---- D6 clan reference formulas (pre-cutover ClanRules/ClanService/ClanInviteService) ----
function refMemberLimit(level) {
  if (typeof level !== 'number' || Number.isNaN(level)) return 40;
  return level <= 0 ? 10 : level === 1 ? 15 : level === 2 ? 20 : level === 3 ? 30 : 40;
}
function refValidateClanName(raw) {
  const value = String(raw ?? '').trim();
  if (value.length < 2) return { ok: false, error: 'name_too_short', name: value };
  if (value.length > 16) return { ok: false, error: 'name_too_long', name: value };
  if (!/^[A-Za-z0-9]+$/.test(value)) return { ok: false, error: 'name_invalid', name: value };
  return { ok: true, name: value };
}
function refCanCreate(i) {
  const valid = refValidateClanName(i.name);
  if (!valid.ok) return { ok: false, code: valid.error, name: valid.name };
  if (i.level < 10) return { ok: false, code: 'level_too_low' };
  if (i.clanId !== 0) return { ok: false, code: 'already_in_clan' };
  if (i.createExpiry > i.now) return { ok: false, code: 'create_cooldown' };
  if (i.joinExpiry > i.now) return { ok: false, code: 'join_cooldown' };
  if (i.nameExists) return { ok: false, code: 'name_exists' };
  return { ok: true, name: valid.name, level: 0, privileges: CP.ALL, joinExpiry: 0, createExpiry: 0 };
}
function refCanInvite(i) {
  if (!i.inClan) return { ok: false, code: 'no_clan' };
  if ((i.privileges & CP.JOIN) !== CP.JOIN) return { ok: false, code: 'no_privilege' };
  if (!i.targetExists || i.targetSelf) return { ok: false, code: 'invalid_target' };
  if (i.clanInvitePenalty > i.now) return { ok: false, code: 'clan_invite_cooldown' };
  if (i.targetClanId !== 0) return { ok: false, code: 'target_has_clan' };
  if (i.targetJoinExpiry > i.now) return { ok: false, code: 'target_join_cooldown' };
  if (i.memberCount >= refMemberLimit(i.clanLevel)) return { ok: false, code: 'clan_full' };
  return { ok: true };
}
function refJoinCooldown(i) {
  const nextExpiry = i.removedAt + JOIN_COOLDOWN_MS;
  const remainingMs = Math.max(0, nextExpiry - i.now);
  return {
    joinExpiry: nextExpiry,
    remainingMs,
    canJoin: i.now >= nextExpiry,
    canCreate: i.now >= nextExpiry,
    remainingText: remainingMs > 0 ? `${Math.floor(Math.ceil(remainingMs / 60000) / 60)}h ${Math.ceil(remainingMs / 60000) % 60}m` : null,
  };
}
function refAcceptInvite(i) {
  if (!i.answer) return { ok: false, code: 'declined', applied: false };
  if (!i.inviteValid) return { ok: false, code: 'missing_invite', applied: false };
  if (!i.targetStillClanless) return { ok: false, code: 'target_has_clan', applied: false };
  if (!i.inviterStillInClan) return { ok: false, code: 'no_clan', applied: false };
  if ((i.inviterPrivileges & CP.JOIN) !== CP.JOIN) return { ok: false, code: 'no_privilege', applied: false };
  if (i.targetJoinExpiry > i.now) return { ok: false, code: 'target_join_cooldown', applied: false };
  if (i.memberCount >= refMemberLimit(i.clanLevel)) return { ok: false, code: 'clan_full', applied: false };
  return { ok: true, code: null, applied: true, privileges: 0, joinExpiry: 0, createExpiry: 0 };
}
function refMembershipExit(i) {
  if (!i.inClan) return { ok: false, code: 'no_clan' };
  if (i.isLeader) return { ok: false, code: 'leader_cannot_leave' };
  if (i.action === 'oust') {
    if (!i.actorIsLeader) return { ok: false, code: 'not_authorized' };
    if (i.targetSelf) return { ok: false, code: 'cannot_target_self' };
    if (!i.targetExists) return { ok: false, code: 'not_member' };
  }
  return { ok: true, code: null, clanId: 0, privileges: 0, title: '', joinExpiry: i.now + JOIN_COOLDOWN_MS };
}
const DISSOLVE_PENDING_MS = 7 * 86_400_000;
const CLAN_CREATE_PENALTY_MS = 10 * 86_400_000;
function refDissolve(i) {
  if (!i.inClan) return { ok: false, code: 'no_clan' };
  if (!i.isLeader) return { ok: false, code: 'not_leader' };
  if (i.hallOwnedOrBid) return { ok: false, code: 'clan_hall_owned_or_bid' };
  if (i.alreadyDissolving) return { ok: false, code: 'already_dissolving' };
  return { ok: true, code: null, dissolvingExpiry: i.now + DISSOLVE_PENDING_MS, memberClanId: 0, memberPrivileges: 0, memberTitle: '', memberJoinExpiry: 0, memberCreateExpiry: i.now + CLAN_CREATE_PENALTY_MS, nameReusable: true };
}
function refSetPrivileges(i) {
  if (!i.isLeader || !i.actorInClan) return { ok: false, code: 'not_authorized' };
  if (i.targetSelf) return { ok: false, code: 'cannot_change_self' };
  if (!i.targetInClan) return { ok: false, code: 'not_member' };
  if (!Number.isInteger(i.raw) || i.raw < 0) return { ok: false, code: 'invalid_privileges' };
  return { ok: true, value: i.raw & CP.ALL };
}
function refSetTitle(i) {
  if (!i.inClan) return { ok: false, code: 'no_clan' };
  if ((i.privileges & CP.GIVE_TITLE) !== CP.GIVE_TITLE) return { ok: false, code: 'no_privilege' };
  if (i.clanLevel < 3) return { ok: false, code: 'level_too_low' };
  if (!i.targetInClan) return { ok: false, code: 'not_member' };
  if (i.title.length > 32) return { ok: false, code: 'title_too_long' };
  return { ok: true, title: i.title };
}
function refSetCrest(i) {
  if (!i.inClan) return { ok: false, code: 'no_clan' };
  if ((i.privileges & CP.MANAGE_CREST) !== CP.MANAGE_CREST) return { ok: false, code: 'no_privilege' };
  if (i.dissolving) return { ok: false, code: 'clan_dissolving' };
  if (i.length === 0) return { ok: true, deleted: true, crestId: 0 };
  if (i.clanLevel < 3) return { ok: false, code: 'level_too_low' };
  if (i.length > 3072) return { ok: false, code: 'crest_too_large' };
  return { ok: true, deleted: false, highRange: true, byteLength: i.length };
}
function refLevelUp(i) {
  const req = CLAN_LEVELS[i.level];
  if (!req) return { ok: false, code: 'max_level' };
  if (!i.isLeader) return { ok: false, code: 'not_leader' };
  if (i.dissolving) return { ok: false, code: 'clan_dissolving' };
  if (i.sp < req.sp) return { ok: false, code: 'insufficient_sp' };
  if (req.adena && i.adena < req.adena) return { ok: false, code: 'insufficient_adena' };
  if (req.itemId && i.proofItemId !== req.itemId) return { ok: false, code: 'missing_proof_item' };
  return { ok: true, code: null, nextLevel: req.nextLevel, spAfter: i.sp - req.sp, adenaAfter: i.adena - (req.adena || 0), consumedItemId: req.itemId || null, rollback: false };
}

// ---- D6 clan-war reference formulas (CLAN_WARS.md + clan_rules_ext) ----
function refWarRelation(i) {
  const outgoing = i.outgoing === 1; const incoming = i.incoming === 1;
  return { outgoing, incoming, mutual: outgoing && incoming, revision: Math.max(i.outRevision || 0, i.inRevision || 0), status: outgoing && incoming ? 'mutual' : outgoing ? 'outgoing' : incoming ? 'incoming' : 'neutral' };
}
function refWarBits(o) {
  const out = o.outgoing === true; const inc = o.incoming === true;
  return (out ? 0x10000 : 0) + (out && inc ? 0x08000 : 0);
}
function refWarDeclaration(i) {
  // Internal provisional canonical (DEC-14; four-build cross-check): both clans
  // require level >= 3 and >= 15 members; the target member minimum is waived
  // only for a return declaration (replying); the admin switch can disable the
  // member-count check for both sides. The frozen runtime manual exemption is a
  // recorded parity divergence.
  if (!i.clanExists || !i.targetExists) return { reason: 'clan_not_found' };
  if (i.sameClan) return { reason: 'own_clan' };
  if (i.allyId > 0 && i.allyId === i.targetAllyId) return { reason: 'same_alliance' };
  const memberCountEnabled = i.memberCountEnabled !== false;
  const refusal = (c, checkMembers) => {
    if (c.dissolvingExpiryTime > 0) return 'clan_dissolving';
    if (c.level < 3) return 'clan_level';
    if (checkMembers && c.members < 15) return 'clan_members';
    return null;
  };
  let reason = refusal({ dissolvingExpiryTime: i.clanDissolving, level: i.clanLevel, members: i.clanMembers }, memberCountEnabled);
  if (!reason) reason = refusal({ dissolvingExpiryTime: i.targetDissolving, level: i.targetLevel, members: i.targetMembers }, memberCountEnabled && !i.replying);
  if (reason) return { reason };
  if (i.outgoingCount >= 30) return { reason: 'war_limit' };
  if (!i.hasWarPrivilege) return { reason: 'no_privilege' };
  return { reason: null, accepted: true, declaration: { from: i.clanId, to: i.targetId, active: 1, revision: 1 } };
}
function refAllianceIdentity(i) {
  const allyId = Number(i.allyId) || 0;
  const allyName = String(i.allyName ?? '');
  const allyCrestId = Number(i.allyCrestId) || 0;
  const targetAllyId = Number(i.targetAllyId) || 0;
  const memberClanId = Number(i.memberClanId) || 0;
  const ownerClanId = Number(i.castleOwnerClanId) || 0;
  const allianceClans = Array.isArray(i.allianceClans) ? i.allianceClans.map(Number) : [];
  const sameAllianceRefusesWar = allyId !== 0 && allyId === targetAllyId;
  const memberClanIsCastleClan = ownerClanId !== 0 && (memberClanId === ownerClanId || allianceClans.includes(ownerClanId));
  return { sameAllianceRefusesWar, memberClanIsCastleClan, fields: ['allyId', 'allyName', 'allyCrestId'], allyId, allyName, allyCrestId };
}

function buildD67Clan(ctx) {
  const { vec, makeFile, addFile } = ctx;
  const clanCits = ['l2solo-js-clan-rules', 'l2solo-js-clan-service', 'l2solo-js-clan-invite', 'l2solo-js-clan-bypass', 'l2solo-js-clan-request-join', 'l2solo-js-clan-request-answer', 'l2solo-js-clan-request-withdraw', 'l2solo-js-clan-request-oust', 'l2solo-js-clan-request-crest', 'l2solo-js-clan-request-title', 'l2solo-js-clan-request-power', 'l2solo-js-clan-level-sp', 'l2solo-js-clan-alliance-rules', 'l2solo-rust-c4-rules-core', 'lisvus-npc-sql'];
  const vectors = [];
  const push = (rule, id, inputs, expected, arithmetic, method = 'reference_formula', cits = clanCits) => vectors.push(vec(rule, id, inputs, expected, arithmetic, cits, method));
  // member limit table
  for (const level of [-1, 0, 1, 2, 3, 4, 5, 'NaN']) {
    push('clan.member_limit', 'member-limit-' + String(level).replace('-', 'neg'), { level }, { limit: refMemberLimit(level === 'NaN' ? NaN : level) }, 'integer', 'reference_formula', ['l2solo-js-clan-rules', 'l2solo-rust-c4-rules-core']);
  }
  // name validation
  for (const [id, name] of [['alpha', 'Alpha01'], ['trimmed', '  Alpha01  '], ['bom', '\uFEFFAlpha01'], ['too-short-one', 'A'], ['too-short-trimmed', ' a '], ['sixteen', 'Abcdefghijklmnop'], ['seventeen', 'Abcdefghijklmnopq'], ['underscore', 'Clan_1'], ['space', 'Clan 1'], ['unicode', '\u00C4lpha'], ['digits', '123456'], ['empty', '   ']]) {
    push('clan.name_validation', 'name-' + id, { name }, refValidateClanName(name), 'string+boolean', 'reference_formula', ['l2solo-js-clan-rules', 'l2solo-rust-c4-rules-core']);
  }
  // creation requirements
  const creations = [
    ['ok-l10', { level: 10, clanId: 0, name: 'Alpha01', now: 1000, joinExpiry: 0, createExpiry: 0, nameExists: false }],
    ['ok-padded-name', { level: 10, clanId: 0, name: '  Alpha01  ', now: 1000, joinExpiry: 0, createExpiry: 0, nameExists: false }],
    ['ok-bom-name', { level: 10, clanId: 0, name: '\uFEFFAlpha01', now: 1000, joinExpiry: 0, createExpiry: 0, nameExists: false }],
    ['level-9', { level: 9, clanId: 0, name: 'Alpha01', now: 1000, joinExpiry: 0, createExpiry: 0, nameExists: false }],
    ['already-in-clan', { level: 10, clanId: 5, name: 'Alpha01', now: 1000, joinExpiry: 0, createExpiry: 0, nameExists: false }],
    ['name-exists-case-insensitive', { level: 10, clanId: 0, name: 'alpha01', now: 1000, joinExpiry: 0, createExpiry: 0, nameExists: true }],
    ['join-cooldown-active', { level: 10, clanId: 0, name: 'Alpha01', now: 1000, joinExpiry: 1001, createExpiry: 0, nameExists: false }],
    ['join-cooldown-expired', { level: 10, clanId: 0, name: 'Alpha01', now: 1000, joinExpiry: 1000, createExpiry: 0, nameExists: false }],
    ['create-cooldown-active', { level: 10, clanId: 0, name: 'Alpha01', now: 1000, joinExpiry: 0, createExpiry: 1001, nameExists: false }],
    ['invalid-name', { level: 10, clanId: 0, name: 'Clan_1', now: 1000, joinExpiry: 0, createExpiry: 0, nameExists: false }],
  ];
  creations.forEach(([id, i]) => push('clan.creation_requirements', 'create-' + id, i, refCanCreate(i), 'boolean+state'));
  // invite conditions including ordering target penalty before capacity
  const invites = [
    ['ok', { inClan: true, privileges: 1, targetExists: true, targetSelf: false, clanInvitePenalty: 0, targetClanId: 0, targetJoinExpiry: 0, memberCount: 9, clanLevel: 0, now: 100 }],
    ['no-clan', { inClan: false, privileges: 1, targetExists: true, targetSelf: false, clanInvitePenalty: 0, targetClanId: 0, targetJoinExpiry: 0, memberCount: 0, clanLevel: 0, now: 100 }],
    ['no-privilege', { inClan: true, privileges: 0, targetExists: true, targetSelf: false, clanInvitePenalty: 0, targetClanId: 0, targetJoinExpiry: 0, memberCount: 0, clanLevel: 0, now: 100 }],
    ['self-target', { inClan: true, privileges: 1, targetExists: true, targetSelf: true, clanInvitePenalty: 0, targetClanId: 0, targetJoinExpiry: 0, memberCount: 0, clanLevel: 0, now: 100 }],
    ['target-in-clan', { inClan: true, privileges: 1, targetExists: true, targetSelf: false, clanInvitePenalty: 0, targetClanId: 7, targetJoinExpiry: 0, memberCount: 0, clanLevel: 0, now: 100 }],
    ['target-cooldown-before-capacity', { inClan: true, privileges: 1, targetExists: true, targetSelf: false, clanInvitePenalty: 0, targetClanId: 0, targetJoinExpiry: 101, memberCount: 10, clanLevel: 0, now: 100 }],
    ['clan-full-l0-10', { inClan: true, privileges: 1, targetExists: true, targetSelf: false, clanInvitePenalty: 0, targetClanId: 0, targetJoinExpiry: 0, memberCount: 10, clanLevel: 0, now: 100 }],
    ['clan-full-l1-15', { inClan: true, privileges: 1, targetExists: true, targetSelf: false, clanInvitePenalty: 0, targetClanId: 0, targetJoinExpiry: 0, memberCount: 15, clanLevel: 1, now: 100 }],
    ['clan-full-l2-20', { inClan: true, privileges: 1, targetExists: true, targetSelf: false, clanInvitePenalty: 0, targetClanId: 0, targetJoinExpiry: 0, memberCount: 20, clanLevel: 2, now: 100 }],
    ['clan-full-l3-30', { inClan: true, privileges: 1, targetExists: true, targetSelf: false, clanInvitePenalty: 0, targetClanId: 0, targetJoinExpiry: 0, memberCount: 30, clanLevel: 3, now: 100 }],
    ['clan-full-l4-40', { inClan: true, privileges: 1, targetExists: true, targetSelf: false, clanInvitePenalty: 0, targetClanId: 0, targetJoinExpiry: 0, memberCount: 40, clanLevel: 4, now: 100 }],
    ['under-limit-l4-39', { inClan: true, privileges: 1, targetExists: true, targetSelf: false, clanInvitePenalty: 0, targetClanId: 0, targetJoinExpiry: 0, memberCount: 39, clanLevel: 4, now: 100 }],
    ['clan-invite-penalty', { inClan: true, privileges: 1, targetExists: true, targetSelf: false, clanInvitePenalty: 200, targetClanId: 0, targetJoinExpiry: 0, memberCount: 0, clanLevel: 0, now: 100 }],
  ];
  invites.forEach(([id, i]) => push('clan.invite_conditions', 'invite-' + id, i, refCanInvite(i), 'boolean+integer'));
  // join cooldown boundaries
  for (const [id, now] of [['just-removed', 0], ['23h59m59s', JOIN_COOLDOWN_MS - 1], ['24h-exact', JOIN_COOLDOWN_MS], ['24h-plus', JOIN_COOLDOWN_MS + 1]]) {
    const i = { removedAt: 1000, now: 1000 + now };
    push('clan.join_cooldown', 'cooldown-' + id, i, refJoinCooldown(i), 'integer+time');
  }
  // invite acceptance
  const accepts = [
    ['accept-ok', { answer: 1, inviteValid: true, targetStillClanless: true, inviterStillInClan: true, inviterPrivileges: 1, targetJoinExpiry: 0, memberCount: 5, clanLevel: 0, now: 100 }],
    ['decline', { answer: 0, inviteValid: true, targetStillClanless: true, inviterStillInClan: true, inviterPrivileges: 1, targetJoinExpiry: 0, memberCount: 5, clanLevel: 0, now: 100 }],
    ['missing-invite', { answer: 1, inviteValid: false, targetStillClanless: true, inviterStillInClan: true, inviterPrivileges: 1, targetJoinExpiry: 0, memberCount: 5, clanLevel: 0, now: 100 }],
    ['target-joined-meanwhile', { answer: 1, inviteValid: true, targetStillClanless: false, inviterStillInClan: true, inviterPrivileges: 1, targetJoinExpiry: 0, memberCount: 5, clanLevel: 0, now: 100 }],
    ['inviter-left-clan', { answer: 1, inviteValid: true, targetStillClanless: true, inviterStillInClan: false, inviterPrivileges: 1, targetJoinExpiry: 0, memberCount: 5, clanLevel: 0, now: 100 }],
    ['inviter-lost-privilege', { answer: 1, inviteValid: true, targetStillClanless: true, inviterStillInClan: true, inviterPrivileges: 0, targetJoinExpiry: 0, memberCount: 5, clanLevel: 0, now: 100 }],
    ['capacity-filled', { answer: 1, inviteValid: true, targetStillClanless: true, inviterStillInClan: true, inviterPrivileges: 1, targetJoinExpiry: 0, memberCount: 10, clanLevel: 0, now: 100 }],
    ['target-cooldown', { answer: 1, inviteValid: true, targetStillClanless: true, inviterStillInClan: true, inviterPrivileges: 1, targetJoinExpiry: 101, memberCount: 5, clanLevel: 0, now: 100 }],
  ];
  accepts.forEach(([id, i]) => push('clan.invite_acceptance', 'accept-' + id, i, refAcceptInvite(i), 'boolean+state'));
  // membership exit
  const exits = [
    ['leave-ok', { action: 'leave', inClan: true, isLeader: false, actorIsLeader: false, targetSelf: false, targetExists: true, now: 5000 }],
    ['leave-leader-refused', { action: 'leave', inClan: true, isLeader: true, actorIsLeader: true, targetSelf: true, targetExists: true, now: 5000 }],
    ['oust-ok-offline', { action: 'oust', inClan: true, isLeader: false, actorIsLeader: true, targetSelf: false, targetExists: true, now: 5000 }],
    ['oust-non-leader', { action: 'oust', inClan: true, isLeader: false, actorIsLeader: false, targetSelf: false, targetExists: true, now: 5000 }],
    ['oust-self', { action: 'oust', inClan: true, isLeader: true, actorIsLeader: true, targetSelf: true, targetExists: true, now: 5000 }],
    ['oust-not-member', { action: 'oust', inClan: true, isLeader: false, actorIsLeader: true, targetSelf: false, targetExists: false, now: 5000 }],
  ];
  exits.forEach(([id, i]) => push('clan.membership_exit', 'exit-' + id, i, refMembershipExit(i), 'boolean+state'));
  // dissolve
  for (const [id, i] of [
    ['leader-ok', { inClan: true, isLeader: true, hallOwnedOrBid: false, alreadyDissolving: false, now: 1000 }],
    ['non-leader', { inClan: true, isLeader: false, hallOwnedOrBid: false, alreadyDissolving: false, now: 1000 }],
    ['no-clan', { inClan: false, isLeader: true, hallOwnedOrBid: false, alreadyDissolving: false, now: 1000 }],
    ['hall-block', { inClan: true, isLeader: true, hallOwnedOrBid: true, alreadyDissolving: false, now: 1000 }],
    ['already-pending', { inClan: true, isLeader: true, hallOwnedOrBid: false, alreadyDissolving: true, now: 1000 }],
  ]) {
    push('clan.dissolve', 'dissolve-' + id, i, refDissolve(i), 'boolean+state');
  }
  // privilege constants and set rules
  push('clan.privileges', 'privilege-constants', { constants: CP }, { constants: CP, mask: 2047 }, 'integer', 'reference_formula', ['l2solo-js-clan-rules']);
  for (const [id, i] of [['leader-sets-join', { isLeader: true, actorInClan: true, targetSelf: false, targetInClan: true, raw: 1 }], ['leader-masks-cpall', { isLeader: true, actorInClan: true, targetSelf: false, targetInClan: true, raw: 4095 }], ['self-refused', { isLeader: true, actorInClan: true, targetSelf: true, targetInClan: true, raw: 1 }], ['non-member', { isLeader: true, actorInClan: true, targetSelf: false, targetInClan: false, raw: 1 }], ['negative', { isLeader: true, actorInClan: true, targetSelf: false, targetInClan: true, raw: -1 }], ['non-integer', { isLeader: true, actorInClan: true, targetSelf: false, targetInClan: true, raw: 1.5 }], ['non-leader', { isLeader: false, actorInClan: true, targetSelf: false, targetInClan: true, raw: 1 }]]) {
    push('clan.privileges', 'set-' + id, i, refSetPrivileges(i), 'integer+boolean');
  }
  // title and crest
  const titles = [
    ['ok', { inClan: true, privileges: 2, clanLevel: 3, targetInClan: true, title: 'Knight' }],
    ['no-privilege', { inClan: true, privileges: 0, clanLevel: 3, targetInClan: true, title: 'Knight' }],
    ['level-2', { inClan: true, privileges: 2, clanLevel: 2, targetInClan: true, title: 'Knight' }],
    ['not-member', { inClan: true, privileges: 2, clanLevel: 3, targetInClan: false, title: 'Knight' }],
    ['length-32', { inClan: true, privileges: 2, clanLevel: 3, targetInClan: true, title: 'x'.repeat(32) }],
    ['length-33', { inClan: true, privileges: 2, clanLevel: 3, targetInClan: true, title: 'x'.repeat(33) }],
  ];
  const crests = [
    ['ok-256', { inClan: true, privileges: 8, dissolving: false, clanLevel: 3, length: 256 }],
    ['ok-3072', { inClan: true, privileges: 8, dissolving: false, clanLevel: 3, length: 3072 }],
    ['empty-clear', { inClan: true, privileges: 8, dissolving: false, clanLevel: 0, length: 0 }],
    ['level-2', { inClan: true, privileges: 8, dissolving: false, clanLevel: 2, length: 100 }],
    ['oversize-3073', { inClan: true, privileges: 8, dissolving: false, clanLevel: 3, length: 3073 }],
    ['dissolving', { inClan: true, privileges: 8, dissolving: true, clanLevel: 3, length: 100 }],
    ['no-privilege', { inClan: true, privileges: 0, dissolving: false, clanLevel: 3, length: 100 }],
  ];
  titles.forEach(([id, i]) => push('clan.title_and_crest', 'title-' + id, i, refSetTitle(i), 'string+boolean'));
  crests.forEach(([id, i]) => push('clan.title_and_crest', 'crest-' + id, i, refSetCrest(i), 'integer+boolean'));

  const clanRuleIds = ['clan.creation_requirements', 'clan.name_validation', 'clan.member_limit', 'clan.invite_conditions', 'clan.join_cooldown', 'clan.invite_acceptance', 'clan.membership_exit', 'clan.dissolve', 'clan.privileges', 'clan.title_and_crest'];
  addFile('clan-lifecycle.json', makeFile(clanRuleIds, { generator: 'verification/c4/gen-oracle-vectors.mjs', referenceCommit: ctx.JS_REF_COMMIT, methods: ['reference_formula', 'pre_cutover_js_transcribed'], citationIds: [] }, vectors, { references: { note: 'Transcribed from the pinned pre-cutover ClanRules/ClanService/ClanInviteService and C4/Lisvus CheckClanJoinCondition ordering; C4 max member limits 10/15/20/30/40.' } }));

  // ---- clan-level.json ----
  const levelVectors = [];
  const pushL = (rule, id, inputs, expected, arithmetic, cits) => levelVectors.push(vec(rule, id, inputs, expected, arithmetic, cits, 'reference_formula'));
  for (const level of [0, 1, 2, 3, 4, 5]) {
    const req = CLAN_LEVELS[level] || null;
    pushL('clan.level_requirements', 'table-' + level, { currentLevel: level }, { nextLevel: req ? req.nextLevel : null, sp: req ? req.sp : null, adena: req ? (req.adena || 0) : null, itemId: req ? (req.itemId || null) : null, cap: 5 }, 'integer+data', ['l2solo-js-clan-rules', 'l2solo-js-clan-bypass', 'l2solo-js-clan-level-sp', 'l2solo-js-clan-alliance-rules']);
  }
  const lvlCases = [
    ['0-to-1-ok', { level: 0, isLeader: true, dissolving: false, sp: 30000, adena: 650000, proofItemId: null }],
    ['0-to-1-one-sp-short', { level: 0, isLeader: true, dissolving: false, sp: 29999, adena: 650000, proofItemId: null }],
    ['0-to-1-one-adena-short', { level: 0, isLeader: true, dissolving: false, sp: 30000, adena: 649999, proofItemId: null }],
    ['1-to-2-ok', { level: 1, isLeader: true, dissolving: false, sp: 150000, adena: 2500000, proofItemId: null }],
    ['2-to-3-proof-missing', { level: 2, isLeader: true, dissolving: false, sp: 500000, adena: 0, proofItemId: null }],
    ['2-to-3-wrong-proof', { level: 2, isLeader: true, dissolving: false, sp: 500000, adena: 0, proofItemId: 3874 }],
    ['2-to-3-ok', { level: 2, isLeader: true, dissolving: false, sp: 500000, adena: 0, proofItemId: 1419 }],
    ['3-to-4-ok', { level: 3, isLeader: true, dissolving: false, sp: 1400000, adena: 0, proofItemId: 3874 }],
    ['4-to-5-ok', { level: 4, isLeader: true, dissolving: false, sp: 3500000, adena: 0, proofItemId: 3870 }],
    ['5-cap', { level: 5, isLeader: true, dissolving: false, sp: 9999999, adena: 9999999, proofItemId: 3870 }],
    ['non-leader', { level: 0, isLeader: false, dissolving: false, sp: 30000, adena: 650000, proofItemId: null }],
    ['dissolving', { level: 0, isLeader: true, dissolving: true, sp: 30000, adena: 650000, proofItemId: null }],
  ];
  lvlCases.forEach(([id, i]) => pushL('clan.level_up_cost', 'levelup-' + id, i, refLevelUp(i), 'integer+state', ['l2solo-js-clan-rules', 'l2solo-js-clan-bypass', 'l2solo-js-clan-level-sp', 'l2solo-rust-quest-low-level']));
  pushL('clan.level_up_cost', 'duplicate-serialization', { first: { level: 0, isLeader: true, dissolving: false, sp: 30000, adena: 650000, proofItemId: null }, second: { level: 1, isLeader: true, dissolving: false, sp: 0, adena: 0, proofItemId: null } }, { first: refLevelUp({ level: 0, isLeader: true, dissolving: false, sp: 30000, adena: 650000, proofItemId: null }), second: refLevelUp({ level: 1, isLeader: true, dissolving: false, sp: 0, adena: 0, proofItemId: null }), atomic: true }, 'integer+state', ['l2solo-js-clan-bypass', 'l2solo-js-clan-level-sp']);
  addFile('clan-level.json', makeFile(['clan.level_requirements', 'clan.level_up_cost'], { generator: 'verification/c4/gen-oracle-vectors.mjs', referenceCommit: ctx.JS_REF_COMMIT, methods: ['reference_formula'], citationIds: [] }, levelVectors, { references: { note: 'C4 clan level-up costs up to the level-5 cap; 3->4 and 4->5 require Q501/Q503 proof items 3874/3870 (cross-link quest runtime issue 327).' } }));

  // ---- clan-war.json ----
  const warVectors = [];
  const pushW = (rule, id, inputs, expected, arithmetic, cits) => warVectors.push(vec(rule, id, inputs, expected, arithmetic, cits, 'reference_formula'));
  const warCits = ['l2solo-js-clan-wars-doc', 'l2solo-js-clan-war-rules', 'l2solo-js-clan-war-runtime', 'l2solo-js-clan-war-config', 'l2solo-rust-c4-rules-verified', 'l2solo-js-death-experience', 'l2solo-js-die', 'l2solo-js-castle-services', 'l2solo-js-seven-signs-rules'];
  const warBase = { clanExists: true, targetExists: true, sameClan: false, clanId: 1, targetId: 2, allyId: 0, targetAllyId: 0, clanDissolving: 0, targetDissolving: 0, clanLevel: 3, targetLevel: 3, clanMembers: 15, targetMembers: 15, outgoingCount: 0, manual: true, replying: false, memberCountEnabled: true, hasWarPrivilege: true };
  const warCases = [
    ['ok-manual', {}],
    ['unknown-clan', { clanExists: false }],
    ['unknown-target', { targetExists: false }],
    ['own-clan', { sameClan: true }],
    ['same-alliance', { allyId: 9, targetAllyId: 9 }],
    ['different-alliances', { allyId: 9, targetAllyId: 10 }],
    ['clan-dissolving', { clanDissolving: 100 }],
    ['target-dissolving', { targetDissolving: 100 }],
    ['clan-level-2', { clanLevel: 2 }],
    ['target-level-2', { targetLevel: 2 }],
    ['manual-members-14-rejected', { manual: true, clanMembers: 14, targetMembers: 14 }],
    ['manual-target-members-14-rejected', { manual: true, clanMembers: 15, targetMembers: 14 }],
    ['autonomous-members-14', { manual: false, clanMembers: 14, targetMembers: 15 }],
    ['autonomous-target-members-14', { manual: false, clanMembers: 15, targetMembers: 14 }],
    ['autonomous-members-15', { manual: false, clanMembers: 15, targetMembers: 15 }],
    ['reply-target-members-14', { replying: true, targetMembers: 14 }],
    ['reply-declarer-members-14', { replying: true, clanMembers: 14, targetMembers: 15 }],
    ['admin-member-count-disabled', { memberCountEnabled: false, manual: true, clanMembers: 1, targetMembers: 1 }],
    ['outgoing-29', { outgoingCount: 29 }],
    ['outgoing-30-limit', { outgoingCount: 30 }],
    ['no-war-privilege', { hasWarPrivilege: false }],
  ];
  warCases.forEach(([id, over]) => { const i = { ...warBase, ...over }; pushW('clan_war.declaration_requirements', 'declare-' + id, i, refWarDeclaration(i), 'boolean+integer', ['l2solo-js-clan-wars-doc', 'l2solo-js-clan-war-rules']); });
  const relCases = [
    ['neutral', { outgoing: 0, incoming: 0, outRevision: 0, inRevision: 0 }],
    ['outgoing-rev3', { outgoing: 1, incoming: 0, outRevision: 3, inRevision: 0 }],
    ['incoming-rev2', { outgoing: 0, incoming: 1, outRevision: 0, inRevision: 2 }],
    ['mutual-rev5', { outgoing: 1, incoming: 1, outRevision: 3, inRevision: 5 }],
  ];
  relCases.forEach(([id, i]) => pushW('clan_war.direction_and_state', 'relation-' + id, i, refWarRelation(i), 'boolean+integer', ['l2solo-js-clan-war-rules', 'l2solo-js-clan-wars-doc']));
  pushW('clan_war.direction_and_state', 'withdraw-one-side', { before: { outgoing: 1, incoming: 1, outRevision: 3, inRevision: 5 }, withdraw: 'outgoing', after: { outgoing: 0, incoming: 1, outRevision: 4, inRevision: 5 } }, { before: refWarRelation({ outgoing: 1, incoming: 1, outRevision: 3, inRevision: 5 }), after: refWarRelation({ outgoing: 0, incoming: 1, outRevision: 4, inRevision: 5 }), otherSideIntact: true }, 'boolean+state', ['l2solo-js-clan-wars-doc', 'l2solo-js-clan-war-runtime']);
  pushW('clan_war.direction_and_state', 'accept-is-declare-back', { incoming: refWarRelation({ outgoing: 0, incoming: 1, outRevision: 0, inRevision: 2 }), reply: { outgoing: 1, incoming: 1, outRevision: 1, inRevision: 2 } }, { mutual: true }, 'boolean+state', ['l2solo-js-clan-wars-doc']);
  const bitCases = [
    ['neutral', { outgoing: false, incoming: false }],
    ['incoming-only', { outgoing: false, incoming: true }],
    ['outgoing-only', { outgoing: true, incoming: false }],
    ['mutual', { outgoing: true, incoming: true }],
  ];
  bitCases.forEach(([id, i]) => pushW('clan_war.relation_bits', 'bits-' + id, i, { bits: refWarBits(i), autoAttackable: (refWarBits(i) & 0x18000) !== 0, nonDeclarationBitSet: (refWarBits(i) & 0x04000) !== 0 }, 'integer+boolean', ['l2solo-js-clan-wars-doc', 'l2solo-js-clan-war-runtime', 'l2solo-js-castle-siege']));
  for (const [id, i] of [
    ['outgoing-one-sided-kill', { killerClanId: 1, victimClanId: 2, outgoing: true, incoming: false, killerIsSummon: false, victimLevel: 40, quarterPenalty: true }],
    ['mutual-kill', { killerClanId: 1, victimClanId: 2, outgoing: true, incoming: true, killerIsSummon: false, victimLevel: 40, quarterPenalty: true }],
    ['incoming-only-victim-kill', { killerClanId: 1, victimClanId: 2, outgoing: false, incoming: true, killerIsSummon: false, victimLevel: 40, quarterPenalty: true }],
    ['summon-owner-outgoing', { killerClanId: 1, victimClanId: 2, outgoing: true, incoming: false, killerIsSummon: true, victimLevel: 50, quarterPenalty: true }],
    ['neutral-kill', { killerClanId: 1, victimClanId: 3, outgoing: false, incoming: false, killerIsSummon: false, victimLevel: 40, quarterPenalty: false }],
  ]) {
    const quarter = i.outgoing || i.incoming;
    const bps = ctx.refDeathBps ? ctx.refDeathBps(i.victimLevel, quarter) : null;
    pushW('clan_war.quartering_input', 'quarter-' + id, i, { outgoing: i.outgoing, incoming: i.incoming, enemyWar: quarter, quarterPenalty: quarter, bps, percent: bps / 100 }, 'boolean+integer', ['l2solo-js-clan-wars-doc', 'l2solo-js-clan-war-runtime', 'l2solo-js-death-experience', 'l2solo-js-die', 'l2solo-rust-c4-rules-verified']);
  }
  pushW('clan_war.period_and_cooldown', 'policy-timers', { config: { redeclareCooldownMs: 6 * 60 * 60 * 1000, quietWithdrawMs: 60 * 60 * 1000, operationMs: 15 * 60 * 1000 } }, { c4WarTimeoutSec: 86400, c4WarTimeoutMs: 86400000, c4ServerRedeclareCooldownCheck: false, publicIntendedRedeclareCooldownSec: 432000, publicIntendedRedeclareDays: 5, preCutoverJsAutoExpiry: false, redeclareCooldownMs: 6 * 60 * 60 * 1000, quietWithdrawMs: 60 * 60 * 1000, operationMs: 15 * 60 * 1000, authority: 'internal-provisional-canonical-with-public-divergence' }, 'data+policy', ['l2solo-js-clan-war-config', 'l2solo-js-clan-war-policy', 'l2solo-js-clan-war-director', 'l2solo-js-clan-war-combat', 'gamechosis-c4-clan-wars', 'mobius-system-messages']);
  for (const [id, i] of [
    ['ally-display-and-same-alliance-refusal', { allyId: 4, allyName: 'TestAlly', allyCrestId: 123, targetAllyId: 4, memberClanId: 7, castleOwnerClanId: 9, allianceClans: [7, 9] }],
    ['ally-display-empty-control', { allyId: 0, allyName: '', allyCrestId: 0, targetAllyId: 4, memberClanId: 7, castleOwnerClanId: 0, allianceClans: [] }],
    ['ally-display-direct-castle-owner', { allyId: 5, allyName: 'CastleOwners', allyCrestId: 55, targetAllyId: 6, memberClanId: 7, castleOwnerClanId: 7, allianceClans: [7, 8] }],
    ['ally-different-alliance-allowed', { allyId: 4, allyName: 'TestAlly', allyCrestId: 123, targetAllyId: 5, memberClanId: 7, castleOwnerClanId: 9, allianceClans: [7, 9] }],
    ['ally-no-castle-in-alliance', { allyId: 4, allyName: 'TestAlly', allyCrestId: 123, targetAllyId: 4, memberClanId: 7, castleOwnerClanId: 10, allianceClans: [7, 9] }],
  ]) pushW('alliance.identity_and_relations', id, i, refAllianceIdentity(i), 'data+boolean', ['l2solo-js-clan-service', 'l2solo-js-pledge-helpers', 'l2solo-js-response-index', 'l2solo-js-clan-war-rules', 'l2solo-js-seven-signs-dialog', 'l2solo-js-clan-wars-doc']);
  // DEC-16 final-fixed: C4 canonical alliance cap 12 clans including the leader,
  // creation clan level >= 5, 10-day create-after-dissolution and 24-hour
  // oust/dismiss penalties (four-build cross-check + public C4-era guide +
  // pinned Mobius C4/Lisvus defaults). Runtime handlers remain absent (#349/#364).
  const allianceCits = ['l2solo-js-clan-alliance-rules', 'l2solo-js-clan-service', 'c4-alliance-guide-estranky', 'mobius-c4-alliance-config', 'lisvus-c4-alliance-config'];
  pushW('alliance.management', 'runtime-schema-and-policy', { schemaTable: 'alliances', maxClans: 12, creationClanLevel: 5, daysSinceDissolve: 10, hoursSinceOust: 24 }, { implemented: true, schemaTablePresent: true, maxAllianceClans: 12, creationMinClanLevel: 5, createAfterDissolveDays: 10, oustDismissPenaltyHours: 24, chronicleDifferingLimits: { c1: 5, c5plus: 3 } }, 'boolean+state', allianceCits);
  const allianceMembers = (n) => Array.from({ length: n }, (_, i) => i + 1);
  pushW('alliance.management', 'cap-12-accepted', { leaderClanId: 1, members: allianceMembers(12), maxClans: 12, creationClanLevel: 5 }, { formOk: true, memberCount: 12, creationLevelOk: true, createAfterDissolveDays: 10, oustDismissPenaltyHours: 24 }, 'boolean+state', allianceCits);
  pushW('alliance.management', 'cap-13-refused', { leaderClanId: 1, members: allianceMembers(13), maxClans: 12, creationClanLevel: 5 }, { formOk: false, memberCount: 13, creationLevelOk: true, reason: 'cap_exceeded', maxAllianceClans: 12 }, 'boolean+state', allianceCits);
  pushW('alliance.management', 'creation-level-5-accepted', { leaderClanId: 1, members: allianceMembers(2), maxClans: 12, creationClanLevel: 5 }, { formOk: true, creationLevelOk: true, creationMinClanLevel: 5 }, 'boolean+state', allianceCits);
  pushW('alliance.management', 'creation-level-4-refused', { leaderClanId: 1, members: allianceMembers(2), maxClans: 12, creationClanLevel: 4 }, { formOk: false, creationLevelOk: false, creationMinClanLevel: 5, reason: 'clan_level' }, 'boolean+state', allianceCits);
  pushW('alliance.management', 'cooldown-boundaries', { daysSinceDissolve: 10, hoursSinceOust: 24 }, { createAfterDissolveOk: true, oustDismissPenaltyOk: true, createAfterDissolveDays: 10, oustDismissPenaltyHours: 24 }, 'boolean+state', allianceCits);
  pushW('alliance.management', 'chronicle-c1-5-refused-at-c12-cap', { leaderClanId: 1, members: allianceMembers(12), maxClans: 12, chronicle: 'c1', chronicleLimit: 5 }, { formOk: false, memberCount: 12, reason: 'cap_exceeded', chronicleDifferingLimits: { c1: 5, c5plus: 3 } }, 'boolean+state', allianceCits);
  addFile('clan-war.json', makeFile(['clan_war.declaration_requirements', 'clan_war.direction_and_state', 'clan_war.relation_bits', 'clan_war.quartering_input', 'clan_war.period_and_cooldown', 'alliance.identity_and_relations', 'alliance.management'], { generator: 'verification/c4/gen-oracle-vectors.mjs', referenceCommit: ctx.JS_REF_COMMIT, methods: ['reference_formula', 'pre_cutover_js_transcribed'], citationIds: [] }, warVectors, { references: { note: 'Canonical C4 clan-war rules (internal provisional canonical DEC-14/DEC-15; four-build cross-check + public C4): both clans level 3+ and 15+ members (target waived only for a return declaration), admin switch can disable the member-count check, 30 outgoing cap, 0x10000 declaration + 0x08000 mutual; observed war timeout 24h with no server-enforced 5-day cooldown while public/client intends a 5-day re-declaration cooldown (recorded divergence); pre-cutover JS has no auto-expiry and bot timers are simulation policy.' } }));
}

function refSiegeSide(owner, actor, reg, hasBattle, formerOwner, originalOwner) {
  if (!actor) return null;
  if (actor === owner) return 'defender';
  if (reg === 'attacker' || formerOwner) return 'attacker';
  if (reg === 'defender' && (!hasBattle || originalOwner === owner)) return 'defender';
  if (reg === 'defender') return 'attacker';
  return null;
}
function refSiegeRegister(i) {
  const open = !i.active && i.now + i.lead < i.startsAt;
  if (!i.hasClan) return { ok: false, code: 'no_clan', registrationOpen: open };
  if (!i.isLeader) return { ok: false, code: 'not_leader', registrationOpen: open };
  if (i.level < 4) return { ok: false, code: 'level_too_low', registrationOpen: open };
  if (!open) return { ok: false, code: i.active ? 'siege_active' : 'registration_closed', registrationOpen: open };
  if (i.action === 'attack' && i.ownsAnotherCastle) return { ok: false, code: 'owns_another_castle', registrationOpen: open };
  if (i.action === 'defend' && !i.hasPlayerOwner) return { ok: false, code: 'no_player_owner', registrationOpen: open };
  if (i.action === 'defend') return { ok: true, code: null, registrationOpen: open, pending: true };
  if (i.action === 'approve') return i.isOwner ? { ok: true, code: null, registrationOpen: open, approved: true } : { ok: false, code: 'not_owner', registrationOpen: open };
  return { ok: true, code: null, registrationOpen: open, pending: false };
}
function refSiegeRelationBits(i) {
  if (!i.active || !i.participant) return 0;
  let bits = 0x200 | (i.attacker ? 0x400 : 0);
  if (i.viewerActive && i.viewerParticipant) {
    const enemies = i.sameClan === false && (i.attacker || i.viewerAttacker);
    bits |= enemies ? 0x1000 : 0x800;
  }
  return bits;
}
function refZoneContains(zone, x, y, z) {
  if (zone.areas) return zone.areas.some((a) => refZoneContains(a, x, y, z));
  const [minX, minY, minZ, maxX, maxY, maxZ] = zone.bounds;
  if (!(x >= minX && x <= maxX && y >= minY && y <= maxY && z >= minZ && z <= maxZ)) return false;
  if (!zone.points) return true;
  let inside = false;
  for (let i = 0, j = zone.points.length - 1; i < zone.points.length; j = i++) {
    const [ax, ay] = zone.points[j]; const [bx, by] = zone.points[i];
    if ((ay > y) !== (by > y) && x < ax + (bx - ax) * (y - ay) / (by - ay)) inside = !inside;
  }
  return inside;
}
function refSow(seedLevel, alternative, playerLevel, targetLevel) {
  let chance = alternative ? 20 : 90;
  if (targetLevel < seedLevel - 5) chance -= 5 * ((seedLevel - 5) - targetLevel);
  if (targetLevel > seedLevel + 5) chance -= 5 * (targetLevel - (seedLevel + 5));
  const diff = Math.abs(playerLevel - targetLevel);
  if (diff > 5) chance -= 5 * (diff - 5);
  return Math.max(1, chance);
}
function refHarvestChance(playerLevel, targetLevel) {
  const diff = Math.abs(playerLevel - targetLevel);
  return Math.max(1, 100 - (diff > 5 ? (diff - 5) * 5 : 0));
}
function refStrongMultiplier(ids) {
  return ids.reduce((m, id) => (id >= 4303 && id <= 4311 ? m * (id - 4301) : m), 1);
}
// ---- Goal v11 MSD-01 manor C4 accounting reference formulas ----
const MANOR_DAY_MS = 24 * 60 * 60 * 1000;
const MANOR_BOUNDARY_MS = (20 * 60 + 6) * 60 * 1000; // 20:06 maintenance boundary
const MANOR_CONFIG_WINDOW_START_MS = 20 * 60 * 60 * 1000; // 20:00
const MANOR_CONFIG_WINDOW_END_MS = 6 * 60 * 60 * 1000; // 06:00
function refManorTurnoverRelative(nowMs, dayMs, boundaryMs) {
  const period = Math.floor((nowMs - boundaryMs) / dayMs);
  return { turnover: period * dayMs, nextTurnover: (period + 1) * dayMs };
}
function refManorConfigWindowAllowed(nowMs) {
  const tod = ((nowMs % MANOR_DAY_MS) + MANOR_DAY_MS) % MANOR_DAY_MS;
  return tod >= MANOR_CONFIG_WINDOW_START_MS || tod < MANOR_CONFIG_WINDOW_END_MS;
}
function refManorConfigureAllowed(isCrop, quantity, price, rewardType, quota) {
  return quantity <= quota && price <= 1000000 && (quantity === 0 || price !== 0) && (!isCrop || rewardType === 1 || rewardType === 2);
}
function refManorReserve(treasury, seedCost, cropCost) {
  const projected = seedCost + cropCost;
  if (projected <= treasury) return { ok: true, treasuryAfter: treasury - projected, reserved: projected };
  return { ok: false, treasuryAfter: null, reserved: null };
}
function refManorCommission(cost, crossTerritory) {
  return crossTerritory ? Math.floor((cost * 5) / 100) : 0;
}
function refManorTrade(i) {
  const amount = i.amount, quantity = i.quantity, price = i.price;
  const cost = amount * price;
  const isCrop = i.action === 'crop';
  const rewardItemPrice = i.rewardItemPrice ?? price;
  const rewardType = i.rewardType === 2 ? 'secondary' : 'primary';
  const rewardCount = isCrop ? Math.floor(cost / Math.max(1, rewardItemPrice)) : null;
  const commission = isCrop ? refManorCommission(cost, !!i.crossTerritory) : 0;
  // Cross-territory commission is paid by the seller in Adena, not the castle treasury.
  const debit = cost;
  const configOk = Number.isInteger(quantity) && quantity >= 0 && Number.isInteger(price) && price >= 1 && price <= 1000000 && (!isCrop || i.rewardType === 1 || i.rewardType === 2);
  const amountOk = Number.isInteger(amount) && amount > 0 && amount <= 2147483647 && amount <= quantity;
  const boundsOk = cost <= 2147483647;
  const ok = isCrop
    ? configOk && amountOk && boundsOk && debit <= i.treasury && rewardCount > 0
    : configOk && amountOk && boundsOk && cost <= i.maxAdena;
  const treasuryDelta = ok ? (isCrop ? -debit : cost) : 0;
  return {
    ok, cost,
    rewardType: isCrop ? rewardType : null,
    rewardCount,
    treasuryDelta,
    commission,
    treasuryAfter: i.treasury + treasuryDelta,
  };
}
function refManorSettlement(treasury, reserved, spent, matureHarvest) {
  const refund = reserved >= spent ? reserved - spent : 0;
  const transferred = Math.floor((matureHarvest * 90) / 100);
  const retained = matureHarvest - transferred;
  return { treasuryAfter: treasury + refund, transferred, retained, refund, harvestAfter: 0 };
}
function buildD67Siege(ctx) {
  const { vec, makeFile, addFile, readRepoJson } = ctx;
  const services = readRepoJson('data/World/c4_castle_services.json');
  const vectors = [];
  const push = (rule, id, inputs, expected, arithmetic, cits, method = 'reference_formula') => vectors.push(vec(rule, id, inputs, expected, arithmetic, cits, method));
  const siegeCits = ['l2solo-js-siege-rules', 'l2solo-js-castle-siege', 'l2solo-js-siege-runtime', 'l2solo-js-siege-herald', 'l2solo-js-siege-player', 'l2solo-js-castle-services', 'l2solo-js-castle-finance', 'l2solo-js-clan-war-runtime', 'l2solo-data-castle-services', 'l2solo-rust-economy-verified', 'l2solo-js-death-experience'];
  // registration matrix
  const regBase = { hasClan: 1, isLeader: true, level: 4, active: false, now: 100, startsAt: 1000, lead: 100, ownsAnotherCastle: false, action: 'attack', hasPlayerOwner: true, isOwner: false };
  const regCases = [
    ['attack-ok', {}],
    ['non-leader', { isLeader: false }],
    ['no-clan', { hasClan: 0 }],
    ['level-3', { level: 3 }],
    ['active-siege', { active: true }],
    ['at-close', { now: 900 }],
    ['after-close', { now: 1000 }],
    ['attack-owns-another-castle', { ownsAnotherCastle: true }],
    ['defend-owns-another-castle-ok', { action: 'defend', ownsAnotherCastle: true }],
    ['defend-pending', { action: 'defend' }],
    ['defend-no-player-owner', { action: 'defend', hasPlayerOwner: false }],
    ['approve-owner', { action: 'approve', isOwner: true }],
    ['approve-non-owner', { action: 'approve', isOwner: false }],
    ['cancel', { action: 'cancel' }],
  ];
  regCases.forEach(([id, over]) => { const i = { ...regBase, ...over }; push('siege.registration_eligibility', 'register-' + id, i, refSiegeRegister(i), 'boolean+integer', ['l2solo-js-siege-rules', 'l2solo-js-siege-herald']); });
  // side truth table
  const sideCases = [
    ['zero-clan', { owner: 1, actor: 0, reg: null, hasBattle: false, formerOwner: false, originalOwner: 1 }],
    ['owner', { owner: 1, actor: 1, reg: 'attacker', hasBattle: true, formerOwner: false, originalOwner: 2 }],
    ['registered-attacker', { owner: 1, actor: 2, reg: 'attacker', hasBattle: false, formerOwner: false, originalOwner: 1 }],
    ['former-owner-attacker', { owner: 3, actor: 1, reg: null, hasBattle: true, formerOwner: true, originalOwner: 1 }],
    ['defender-no-battle', { owner: 1, actor: 2, reg: 'defender', hasBattle: false, formerOwner: false, originalOwner: 1 }],
    ['defender-original-owner', { owner: 1, actor: 2, reg: 'defender', hasBattle: true, formerOwner: false, originalOwner: 1 }],
    ['defender-after-owner-change', { owner: 3, actor: 2, reg: 'defender', hasBattle: true, formerOwner: false, originalOwner: 1 }],
    ['neutral', { owner: 1, actor: 4, reg: null, hasBattle: false, formerOwner: false, originalOwner: 1 }],
  ];
  sideCases.forEach(([id, i]) => push('siege.side_and_participant', 'side-' + id, i, { side: refSiegeSide(i.owner, i.actor, i.reg, i.hasBattle, i.formerOwner, i.originalOwner) }, 'boolean+state', ['l2solo-js-siege-rules', 'l2solo-js-castle-siege', 'l2solo-js-siege-runtime']));
  for (const [id, i] of [
    ['active-attacker-inside', { active: true, side: 'attacker', insideBattlefield: true, ownsAnotherCastle: false }],
    ['active-defender-inside', { active: true, side: 'defender', insideBattlefield: true, ownsAnotherCastle: false }],
    ['inactive', { active: false, side: 'attacker', insideBattlefield: true, ownsAnotherCastle: false }],
    ['outside-zone', { active: true, side: 'attacker', insideBattlefield: false, ownsAnotherCastle: false }],
    ['attacker-owns-another-castle', { active: true, side: 'attacker', insideBattlefield: true, ownsAnotherCastle: true }],
    ['no-side', { active: true, side: null, insideBattlefield: true, ownsAnotherCastle: false }],
  ]) {
    const participant = !!(i.active && i.insideBattlefield && i.side && !(i.side === 'attacker' && i.ownsAnotherCastle));
    push('siege.side_and_participant', 'participant-' + id, i, { participant, admitted: participant }, 'boolean+state', ['l2solo-js-castle-siege', 'l2solo-js-siege-runtime']);
  }
  // relation bits matrix
  const relBase = { active: true, participant: true, attacker: false, viewerActive: false, viewerParticipant: false, viewerAttacker: false, sameClan: false };
  const relCases = [
    ['inactive', { active: false }],
    ['nonparticipant', { participant: false }],
    ['defender-alone', {}],
    ['attacker-alone', { attacker: true }],
    ['defender-viewer-same-clan', { viewerActive: true, viewerParticipant: true, sameClan: true }],
    ['defender-viewer-other-clan', { viewerActive: true, viewerParticipant: true, sameClan: false }],
    ['defender-viewer-attacker', { viewerActive: true, viewerParticipant: true, viewerAttacker: true, sameClan: false }],
    ['attacker-viewer-defender-same-clan', { attacker: true, viewerActive: true, viewerParticipant: true, sameClan: true }],
    ['attacker-viewer-attacker-other-clan', { attacker: true, viewerActive: true, viewerParticipant: true, viewerAttacker: true, sameClan: false }],
    ['viewer-outside', { attacker: true, viewerActive: false, viewerParticipant: false }],
  ];
  relCases.forEach(([id, over]) => { const i = { ...relBase, ...over }; const bits = refSiegeRelationBits(i); push('siege.relation_bits', 'relation-' + id, i, { bits, autoAttackable: (bits & 0x1000) !== 0 }, 'integer+boolean', ['l2solo-js-siege-runtime', 'l2solo-js-castle-siege']); });
  // zone containment + tax territory data
  const zones = [
    ['bounds-inside', { bounds: [0, 0, 0, 100, 100, 100] }, { x: 50, y: 50, z: 50 }],
    ['bounds-edge-min', { bounds: [0, 0, 0, 100, 100, 100] }, { x: 0, y: 0, z: 0 }],
    ['bounds-edge-max', { bounds: [0, 0, 0, 100, 100, 100] }, { x: 100, y: 100, z: 100 }],
    ['bounds-outside-x', { bounds: [0, 0, 0, 100, 100, 100] }, { x: 101, y: 50, z: 50 }],
    ['polygon-inside', { bounds: [0, 0, 0, 100, 100, 100], points: [[0, 0], [100, 0], [100, 100], [0, 100]] }, { x: 50, y: 50, z: 10 }],
    ['polygon-outside-corner', { bounds: [0, 0, 0, 100, 100, 100], points: [[0, 0], [100, 0], [100, 100], [0, 100]] }, { x: 150, y: 50, z: 10 }],
    ['union-second-area', { areas: [{ bounds: [0, 0, 0, 10, 10, 10] }, { bounds: [20, 20, 0, 30, 30, 10] }] }, { x: 25, y: 25, z: 5 }],
  ];
  zones.forEach(([id, zone, p]) => push('siege.zone_and_territory', 'zone-' + id, { zone, ...p }, { inside: refZoneContains(zone, p.x, p.y, p.z) }, 'boolean+integer', ['l2solo-js-siege-rules']));
  const taxCells = Object.entries(services.taxRegions).flatMap(([castleId, cells]) => cells.map((cell) => ({ castleId: Number(castleId), cell })));
  for (const cell of ['0_0', '20_18', '26_25', '45_32', '25_25']) { const [cx, cy] = cell.split('_').map(Number); const locX = (cx - 20) * 32768 + 100; const locY = (cy - 18) * 32768 + 100; const expected = taxCells.find((e) => e.cell === cell)?.castleId ?? null; push('siege.zone_and_territory', 'tax-cell-' + cell, { locX, locY, cell }, { castleId: expected }, 'integer+data', ['l2solo-js-siege-rules', 'l2solo-data-castle-services']); }
  push('siege.zone_and_territory', 'castle-data-counts', { source: 'data/World/c4_castle_services.json and l2-siege-core catalog_data' }, { castles: services.castles.length, taxRegions: taxCells.length, supportTiers: Object.keys(services.support).length, artifacts: 8, doors: 80, towers: 35, npcTemplates: 37, guardSkills: 4 }, 'data_census', ['l2solo-data-castle-services', 'l2solo-js-siege-rules']);
  // artifacts and capture
  for (const [id, seals, clan] of [['empty', [], 1], ['single-own', [1], 1], ['single-other', [1], 2], ['multi-all-own', [1, 1], 1], ['multi-mixed', [1, 2], 1], ['multi-all-other', [1, 1], 2]]) {
    const complete = seals.length > 0 && seals.every((s) => s === clan);
    push('siege.artifacts_and_capture', 'capture-' + id, { seals, clanId: clan, previousOwner: 3, formerOwners: [3] }, { complete, ownershipTransferred: complete, formerOwnersIncludePrevious: complete ? [3] : [3], sealsClearedOnCapture: complete, atMostOneOwner: true }, 'boolean+state', ['l2solo-js-castle-siege', 'l2solo-js-siege-player', 'l2solo-js-castle-services']);
  }
  const sealPre = { attacker: true, leader: true, level: 4, distance: 80, lineOfSight: true, outerDoorOpen: true, requiredInnerOpen: true, alreadyOwnSeal: false };
  for (const [id, over] of [['ok', { distance: 85 }], ['not-attacker', { attacker: false }], ['not-leader', { leader: false }], ['level-3', { level: 3 }], ['distance-86', { distance: 86 }], ['distance-121', { distance: 121 }], ['no-los', { lineOfSight: false }], ['outer-closed', { outerDoorOpen: false }], ['inner-closed', { requiredInnerOpen: false }], ['already-own-seal', { alreadyOwnSeal: true }]]) {
    const i = { ...sealPre, ...over }; const ok = i.attacker && i.leader && i.level >= 4 && i.distance <= 85 && i.lineOfSight && i.outerDoorOpen && i.requiredInnerOpen && !i.alreadyOwnSeal; push('siege.artifacts_and_capture', 'seal-' + id, i, { ok }, 'boolean+state', ['l2solo-js-castle-siege', 'l2solo-js-siege-runtime']);
  }
  // headquarters and siege skills
  const hqPre = { active: true, attacker: true, leader: true, level: 4, inHqField: true, inNoHqArea: false, inCastleGrounds: false, onDryGround: true, existingHq: false, skillId: 247 };
  for (const [id, over] of [['ok', {}], ['inactive', { active: false }], ['defender', { attacker: false }], ['level-3', { level: 3 }], ['no-zone', { inHqField: false }], ['no-hq-zone', { inNoHqArea: true }], ['castle-grounds', { inCastleGrounds: true }], ['water', { onDryGround: false }], ['already-placed', { existingHq: true }]]) {
    const i = { ...hqPre, ...over }; const ok = i.active && i.attacker && i.leader && i.level >= 4 && i.inHqField && !i.inNoHqArea && !i.inCastleGrounds && i.onDryGround && !i.existingHq; push('siege.headquarters_and_siege_skills', 'hq-' + id, i, { ok, consumesSkillItem: ok, flagHpTemplateDriven: ok }, 'boolean+state', ['l2solo-js-castle-siege', 'l2solo-js-siege-runtime']);
  }
  for (const [id, i] of [['seal-246-attacker-leader', { skillId: 246, attacker: true, leader: true, level: 4, active: true }], ['seal-246-defender', { skillId: 246, attacker: false, leader: true, level: 4, active: true }], ['hq-247-leader', { skillId: 247, attacker: true, leader: true, level: 4, active: true }], ['summon-13', { skillId: 13, attacker: true, leader: true, level: 4, active: true }], ['summon-299', { skillId: 299, attacker: true, leader: true, level: 4, active: true }], ['siege-weapon-4079', { skillId: 4079, attacker: true, leader: false, level: 4, active: true }], ['siege-weapon-4230', { skillId: 4230, attacker: true, leader: false, level: 4, active: true }], ['non-siege-skill', { skillId: 1, attacker: true, leader: true, level: 4, active: true }]]) {
    const siegeSkill = [246, 247, 13, 299].includes(i.skillId); const weaponSkill = [4079, 4230].includes(i.skillId); const usable = i.active && i.attacker && (siegeSkill ? (i.skillId === 13 || i.skillId === 299 ? true : (i.leader && i.level >= 4)) : weaponSkill); push('siege.headquarters_and_siege_skills', 'skill-' + id, i, { usable, doorOnly: weaponSkill, consumesItem: i.skillId === 247 }, 'boolean+state', ['l2solo-js-siege-rules', 'l2solo-js-castle-siege', 'l2solo-js-siege-runtime']);
  }
  // structures and guards data audit
  push('siege.structures_and_guards', 'door-hp-and-structure-counts', { samples: { gludioServiceDoor: 126600, gludioOuterDoor: 253200, nonGludioServiceDoorsFrom158250: 0 }, counts: { doors: 80, towers: 35, lifeTowers: 35, npcTemplates: 37, guardSkills: 4, guardSkillRows: 82, guardSkillNpcs: 37 } }, { doorHpMatches: true, countsMatch: true, gludioServiceDoor: 126600, gludioOuterDoor: 253200 }, 'data_census', ['l2solo-data-castle-services', 'l2solo-js-siege-rules', 'l2solo-js-castle-siege'], 'reference_data_comparison');
  push('siege.structures_and_guards', 'guard-respawn-gating', { doors: [{ group: 'outer', hp: 0, open: true }, { group: 'service', hp: 126600, open: false }], lifeTowerAlive: false, guardDead: true }, { outerBreached: true, guardRespawnAllowed: false, respawnBlockedByAllTowersDead: true }, 'boolean+state', ['l2solo-js-castle-siege', 'l2solo-js-siege-runtime']);
  // castle services and recovery
  const support = services.support;
  push('siege.castle_services_and_recovery', 'support-mp-tiers', { blessShield: Object.fromEntries(Object.entries(support).map(([tier, buffs]) => [tier, buffs.find((b) => b.id === 1243) || null])) }, { mpByTier: { 1: null, 2: 200, 3: 400, 4: 400 } }, 'data_census', ['l2solo-data-castle-services', 'l2solo-js-castle-services']);
  for (const [id, i] of [['auto-renew-exact', { spendable: 50000, due: 50000 }], ['auto-renew-short', { spendable: 49999, due: 50000 }], ['auto-renew-shortfall-many-periods', { spendable: 149999, due: 50000, missedPeriods: 3 }], ['auto-renew-covered', { spendable: 150000, due: 50000, missedPeriods: 3 }], ['mass-delay-towers-alive', { allLifeTowersDead: false }], ['mass-delay-towers-dead', { allLifeTowersDead: true }]]) {
    if (i.allLifeTowersDead !== undefined) push('siege.castle_services_and_recovery', 'mass-delay-' + id, i, { delayMs: i.allLifeTowersDead ? 480000 : 30000 }, 'integer', ['l2solo-rust-economy-verified', 'l2solo-js-siege-runtime']);
    else { const periods = i.missedPeriods ?? 1; const due = i.due * periods; const autoRenew = i.spendable >= due; push('siege.castle_services_and_recovery', id, i, { autoRenew, dueTotal: due, disable: i.spendable < due, deleted: i.spendable < due, payPeriods: autoRenew ? periods : 0, weeklyRentReserve: 0 }, 'integer+boolean', ['l2solo-js-castle-services', 'l2solo-js-castle-finance']); }
  }
  push('siege.castle_services_and_recovery', 'service-tables', { fees: { hp: { 80: 1000, 120: 1500, 180: 2250, 240: 3270, 300: 5166 }, mp: { 5: 2000, 15: 6500, 30: 13750, 40: 20000 }, exp: { 15: 9000, 25: 15000, 35: 21000, 50: 30000 }, teleport: { 1: 7000, 2: 14000 }, support: { 1: 7000, 2: 21000, 3: 37000, 4: 52000 } }, periods: { daily: ['hp', 'mp', 'exp', 'support'], weekly: ['teleport'] }, levelRange: [0, 300] }, { feeTablesMatch: true, level0Disables: true, recoveryScope: { exp: 'territory', hp: 'castleGrounds', mp: 'castleGrounds' } }, 'data_census', ['l2solo-data-castle-services', 'l2solo-js-castle-services']);
  for (const [id, i] of [['owner-member-goods', { regalia: 'goods', ownerMember: true, lord: false }], ['non-owner-goods', { regalia: 'goods', ownerMember: false, lord: false }], ['lord-crown', { regalia: 'crown', ownerMember: true, lord: true }], ['member-crown', { regalia: 'crown', ownerMember: true, lord: false }]]) {
    const allowed = i.regalia === 'crown' ? i.lord : i.ownerMember; push('siege.castle_services_and_recovery', 'regalia-' + id, i, { allowed }, 'boolean+state', ['l2solo-js-castle-services', 'l2solo-js-castle-siege']);
  }
  for (const [id, i] of [['lord-inside-60', { lord: true, inZone: true, within60: true, siegeActive: false }], ['non-lord', { lord: false, inZone: true, within60: true, siegeActive: false }], ['outside-zone', { lord: true, inZone: false, within60: true, siegeActive: false }], ['too-far', { lord: true, inZone: true, within60: false, siegeActive: false }], ['during-siege', { lord: true, inZone: true, within60: true, siegeActive: true }]]) {
    push('siege.castle_services_and_recovery', 'mercenary-' + id, i, { allowed: i.lord && i.inZone && i.within60 && !i.siegeActive }, 'boolean+state', ['l2solo-js-castle-services', 'l2solo-js-siege-player']);
  }
  // death and restart
  for (const [id, i] of [['siege-participant-playable-killer', { level: 40, siegeZone: true, siegeParticipant: true, killerSiegeNpc: false, killerPlayable: true, arena: false, pvpZone: false, clanWar: false, festival: false }], ['siege-zone-nonparticipant', { level: 40, siegeZone: true, siegeParticipant: false, killerSiegeNpc: false, killerPlayable: true, arena: false, pvpZone: false, clanWar: false, festival: false }], ['killer-siege-npc', { level: 40, siegeZone: true, siegeParticipant: false, killerSiegeNpc: true, killerPlayable: false, arena: false, pvpZone: false, clanWar: false, festival: false }], ['quarter-clan-war', { level: 40, siegeZone: false, siegeParticipant: false, killerSiegeNpc: false, killerPlayable: true, arena: false, pvpZone: false, clanWar: true, festival: false }]]) {
    const reason = ctx.refNoPenaltyReason ? ctx.refNoPenaltyReason(i.level, i) : null; push('siege.death_and_restart', 'death-' + id, i, { noPenalty: reason !== null, reason, contextFlags: { siegeZone: i.siegeZone, siegeParticipant: i.siegeParticipant, killerSiegeNpc: i.killerSiegeNpc } }, 'boolean+state', ['l2solo-js-die', 'l2solo-js-death-experience', 'l2solo-js-castle-siege', 'l2solo-js-siege-runtime']);
  }
  for (const [id, i] of [['attacker-hq', { attackerHqAlive: true, defender: false, activeSiege: true }], ['defender-active', { attackerHqAlive: false, defender: true, activeSiege: true }], ['defender-inactive', { attackerHqAlive: false, defender: true, activeSiege: false }], ['attacker-no-hq', { attackerHqAlive: false, defender: false, activeSiege: true }]]) {
    const dest = i.attackerHqAlive ? 'headquarters' : i.defender ? (i.activeSiege ? 'massPlatform' : 'defenderCastle') : 'town'; push('siege.death_and_restart', 'restart-' + id, i, { destination: dest, order: ['headquarters', 'massPlatform', 'defenderCastle', 'town'] }, 'boolean+state', ['l2solo-js-siege-runtime', 'l2solo-js-castle-siege', 'l2solo-js-restart-point']);
  }
  addFile('siege-rules.json', makeFile(['siege.registration_eligibility', 'siege.side_and_participant', 'siege.relation_bits', 'siege.zone_and_territory', 'siege.artifacts_and_capture', 'siege.headquarters_and_siege_skills', 'siege.structures_and_guards', 'siege.castle_services_and_recovery', 'siege.death_and_restart'], { generator: 'verification/c4/gen-oracle-vectors.mjs', referenceCommit: ctx.JS_REF_COMMIT, methods: ['reference_formula', 'pre_cutover_js_transcribed', 'reference_data_comparison'], citationIds: [] }, vectors, { references: { note: 'Siege side/relation/registration/capture/permission rules from pre-cutover Siege JS and C4 catalog counts; player siege capture and clan-hall state remain runtime open gaps (issue 334).' } }));

  // ---- clan-hall.json ----
  const hallVectors = [];
  const pushH = (rule, id, inputs, expected, arithmetic, cits) => hallVectors.push(vec(rule, id, inputs, expected, arithmetic, cits, 'reference_formula'));
  const catalog = readRepoJson('data/ClanHalls/catalog.json');
  const doors = readRepoJson('data/ClanHalls/doors.json');
  const hallSupport = readRepoJson('data/ClanHalls/support.json');
  const hallCits = ['l2solo-js-clan-hall-policy', 'l2solo-js-clan-hall-npc', 'l2solo-js-clan-hall-runtime', 'l2solo-js-clan-hall-repository', 'l2solo-js-clan-hall-services', 'l2solo-js-clan-hall-doors', 'l2solo-data-clan-halls-catalog', 'l2solo-data-clan-halls-doors', 'l2solo-data-clan-halls-support', 'l2solo-data-clan-hall-npcs', 'l2solo-js-clan-service', 'l2get-c4-clan-hall-dion', 'l2get-c4-clan-hall-gludio', 'l2get-c4-clan-hall-giran', 'lisvus-auction', 'mobius-clan-hall-auction', 'c4-patch-notes-clan-halls'];
  const gradeCounts = {}; const townCounts = {}; for (const h of catalog.halls) { gradeCounts[h.grade] = (gradeCounts[h.grade] || 0) + 1; townCounts[h.town] = (townCounts[h.town] || 0) + 1; }
  pushH('clan_hall.auction_and_rent', 'catalog-census', { source: 'data/ClanHalls/catalog.json' }, { halls: catalog.halls.length, gradeCounts, townCounts, auctioneerIds: catalog.auctioneerIds, doors: doors.length }, 'data_census', hallCits);
  const bidBase = { level: 3, hasClan: true, isLeader: true, dissolving: false, alreadyOwns: false, auctionOpen: true, amount: 20000000, minimum: 20000000, previous: 0 };
  for (const [id, over] of [['ok', {}], ['level-1', { level: 1 }], ['not-leader', { isLeader: false }], ['dissolving', { dissolving: true }], ['already-owns', { alreadyOwns: true }], ['auction-closed', { auctionOpen: false }], ['below-min', { amount: 19999999 }], ['not-above-previous', { previous: 20000000 }], ['increased', { amount: 20000001, previous: 20000000 }]]) {
    const i = { ...bidBase, ...over }; const ok = i.level >= 2 && i.hasClan && i.isLeader && !i.dissolving && !i.alreadyOwns && i.auctionOpen && i.amount >= i.minimum && i.amount > i.previous; pushH('clan_hall.auction_and_rent', 'bid-' + id, i, { ok }, 'boolean+integer', ['l2solo-js-clan-hall-policy', 'l2solo-js-clan-hall-runtime']);
  }
  for (const amount of [0, 10, 99, 100, 20000000, 123456789]) pushH('clan_hall.auction_and_rent', 'cancel-refund-' + amount, { amount }, { refund: Math.floor(amount * 0.9), fee: amount - Math.floor(amount * 0.9) }, 'integer', ['l2solo-js-clan-hall-policy', 'l2solo-js-clan-hall-runtime']);
  for (const [id, i] of [['winner', { bids: [{ clanId: 5, amount: 30000000, placedAt: 10 }, { clanId: 6, amount: 20000000, placedAt: 5 }] }], ['tie-earlier-wins', { bids: [{ clanId: 6, amount: 30000000, placedAt: 10 }, { clanId: 5, amount: 30000000, placedAt: 5 }] }], ['tie-same-time-lower-clan', { bids: [{ clanId: 7, amount: 30000000, placedAt: 5 }, { clanId: 5, amount: 30000000, placedAt: 5 }] }], ['no-bids', { bids: [] }]]) {
    const sorted = [...i.bids].sort((a, b) => b.amount - a.amount || a.placedAt - b.placedAt || a.clanId - b.clanId);
    // DEC-20/D-04 canonical: top bid (amount desc, attend_id/placedAt asc) wins;
    // no bids = no sale, owner/round unchanged (the reference auction-settlement DB procedure clears auction/
    // next_cost/cost_fail; L2Solo's round bump + 1-day re-auction is policy).
    pushH('clan_hall.auction_and_rent', 'settle-' + id, i, { winnerClanId: sorted[0]?.clanId ?? null, round: 1, noSale: sorted.length === 0, nextAuctionDelayMs: 0, winnerAmount: sorted[0]?.amount ?? null, selection: 'highest amount; tie attend_id/placedAt asc, then clanId asc' }, 'integer+state', ['l2solo-js-clan-hall-policy', 'l2solo-js-clan-hall-runtime', 'lisvus-auction', 'mobius-clan-hall-auction']);
  }
  // Canonical clan-hall auction/rent edge rules (DEC-20/D-04; four-build cross-check + public C4 data/HTML).
  for (const [id, now, nDay] of [['auction-end-1d', 1000000, 1], ['auction-end-7d-auto-sale', 1000000, 7]]) {
    pushH('clan_hall.auction_and_rent', id, { now, nDay }, { end: now + nDay * 86400, daySec: 86400, autoSellDay: 7, autoSellTaxPct: 10 }, 'integer+state', ['lisvus-auction', 'mobius-clan-hall-auction', 'c4-patch-notes-clan-halls']);
  }
  for (const [id, sold, cancelled] of [['deposit-returned-on-sale', true, false], ['deposit-forfeited-on-cancel', false, true], ['deposit-forfeited-no-bids', false, false], ['deposit-forfeited-cancel-after-sale', true, true]]) {
    pushH('clan_hall.auction_and_rent', id, { sold, cancelled }, { outcome: (sold && !cancelled) ? 'returned' : 'forfeited', fromClanWarehouseAtListing: true }, 'state', ['l2get-c4-clan-hall-dion', 'l2get-c4-clan-hall-gludio', 'l2get-c4-clan-hall-giran', 'lisvus-auction']);
  }
  for (const [id, costFail] of [['rent-cost-fail-0', 0], ['rent-cost-fail-7', 7], ['rent-cost-fail-8', 8], ['rent-cost-fail-9', 9]]) {
    const active = costFail < 8;
    pushH('clan_hall.auction_and_rent', id, { costFail }, { nextCostActive: active, autoSale: !active, failLimit: 8 }, 'state', ['l2get-c4-clan-hall-dion', 'l2get-c4-clan-hall-gludio', 'l2get-c4-clan-hall-giran']);
  }
  for (const [id, i] of [['auto-sale-unowned-state1', { owner: 0, state: 1, autoSellFlag: false, autoSellAt: 0, now: 0 }], ['auto-sale-timer-elapsed', { owner: 0, state: 4, autoSellFlag: true, autoSellAt: 1000, now: 1000 }], ['auto-sale-timer-pending', { owner: 0, state: 4, autoSellFlag: true, autoSellAt: 1000, now: 999 }], ['auto-sale-owned-not-triggered', { owner: 5, state: 1, autoSellFlag: true, autoSellAt: 0, now: 1000 }]]) {
    const triggered = i.owner === 0 && (i.state === 1 || (i.autoSellFlag && i.state === 4 && i.autoSellAt <= i.now));
    pushH('clan_hall.auction_and_rent', id, i, { triggered, autoSellDay: 7, saleTaxPct: 10, autoSellPriceSource: 'standard auction price (the standard auto-sell price)' }, 'integer+state', ['l2get-c4-clan-hall-dion', 'l2get-c4-clan-hall-gludio', 'l2get-c4-clan-hall-giran', 'c4-patch-notes-clan-halls']);
  }
  for (const [id, i] of [['sale-cancel-lockout-elapsed', { lastCancel: 1000, now: 1000 + 604800 }], ['sale-cancel-lockout-active', { lastCancel: 1000, now: 1000 + 604799 }]]) {
    pushH('clan_hall.auction_and_rent', id, i, { locked: i.now < i.lastCancel + 604800, lockoutSec: 604800 }, 'boolean+state', ['lisvus-auction', 'mobius-clan-hall-auction']);
  }
  for (const [id, i] of [['paid', { spendable: 500000, weeklyRent: 500000, periods: 1, rentDueAt: 1000, now: 2000, week: 604800 }], ['partial-periods', { spendable: 1000000, weeklyRent: 500000, periods: 2, rentDueAt: 1000, now: 2000, week: 604800 }], ['grace', { spendable: 0, weeklyRent: 500000, periods: 1, rentDueAt: 1000, now: 1000 + 604799, week: 604800 }], ['repossess', { spendable: 0, weeklyRent: 500000, periods: 1, rentDueAt: 1000, now: 1000 + 604800, week: 604800 }]]) {
    const payable = i.spendable >= i.weeklyRent * i.periods; const repossessed = !payable && i.now >= i.rentDueAt + i.week; pushH('clan_hall.auction_and_rent', 'rent-' + id, i, { payable, repossessed, ownerCleared: repossessed, roundBump: repossessed ? 1 : 0 }, 'integer+state', ['l2solo-js-clan-hall-runtime', 'l2solo-js-clan-hall-policy']);
  }
  // functions
  const functionTables = { hp: { 20: 700, 40: 800, 80: 1000, 100: 1167, 120: 1500, 140: 1750, 160: 2000, 180: 2250, 200: 2500, 220: 3250, 240: 3750, 260: 4250, 300: 5167 }, mp: { 5: 2000, 10: 3750, 15: 6500, 25: 11250, 30: 13750, 40: 20000 }, exp: { 5: 3000, 10: 6000, 15: 9000, 25: 15000, 30: 18000, 35: 21000, 40: 23334, 50: 30000 }, support: { 1: 2500, 2: 5000, 3: 7000, 4: 11000, 5: 21000, 6: 36000, 7: 37000, 8: 52000 } };
  pushH('clan_hall.functions', 'fee-level-tables', { tables: functionTables, gradeLevels: { 1: { hp: [40, 100, 160], mp: [5, 15, 25], exp: [5, 15, 30] }, 2: { hp: [80, 140, 200, 260], mp: [5, 15, 30], exp: [5, 15, 25, 40] }, 3: { hp: [80, 120, 180, 240, 300], mp: [5, 15, 30, 40], exp: [15, 25, 35, 50] } }, supportTiers: Object.keys(hallSupport).length, supportBuffs: Object.fromEntries(Object.entries(hallSupport).map(([k, v]) => [k, v.length])) }, { tablesMatch: true, supportTierCount: 8, supportTiersMatchData: true }, 'data_census', ['l2solo-js-clan-hall-policy', 'l2solo-data-clan-halls-support']);
  const gradeLevels = { 1: { hp: [40, 100, 160], mp: [5, 15, 25], exp: [5, 15, 30], support: [1, 2, 4] }, 2: { hp: [80, 140, 200, 260], mp: [5, 15, 30], exp: [5, 15, 25, 40], support: [3, 4, 5] }, 3: { hp: [80, 120, 180, 240, 300], mp: [5, 15, 30, 40], exp: [15, 25, 35, 50], support: [3, 5, 7, 8] } };
  for (const [id, i] of [['authorized', { managerNpc: true, ownerClan: true, leader: true, serviceDue: true, grade: 3, kind: 'hp', level: 180 }], ['disable-level0', { managerNpc: true, ownerClan: true, leader: true, serviceDue: true, grade: 3, kind: 'hp', level: 0 }], ['not-manager', { managerNpc: false, ownerClan: true, leader: true, serviceDue: true, grade: 3, kind: 'hp', level: 180 }], ['not-owner', { managerNpc: true, ownerClan: false, leader: true, serviceDue: true, grade: 3, kind: 'hp', level: 180 }], ['not-leader', { managerNpc: true, ownerClan: true, leader: false, serviceDue: true, grade: 3, kind: 'hp', level: 180 }], ['service-due-expired', { managerNpc: true, ownerClan: true, leader: true, serviceDue: false, grade: 3, kind: 'hp', level: 180 }], ['invalid-level', { managerNpc: true, ownerClan: true, leader: true, serviceDue: true, grade: 3, kind: 'hp', level: 999 }], ['level-not-allowed-for-grade', { managerNpc: true, ownerClan: true, leader: true, serviceDue: true, grade: 1, kind: 'hp', level: 180 }]]) {
    const isDisable = i.level === 0; const fee = isDisable ? 0 : (functionTables[i.kind]?.[i.level] ?? null); const allowedLevel = isDisable || (gradeLevels[i.grade]?.[i.kind] || []).includes(i.level); const validFunction = fee !== null && allowedLevel; const ok = i.managerNpc && i.ownerClan && i.leader && i.serviceDue && validFunction; const error = (!i.managerNpc || !i.ownerClan || !i.leader) ? 'not_authorized' : !i.serviceDue ? 'service_not_due' : !validFunction ? 'invalid_function' : null; pushH('clan_hall.functions', 'set-' + id, i, { ok, enabled: ok && !isDisable, stateChanged: ok, error, fee: ok ? fee : null, serviceDueAtDeltaMs: 0, serviceDueAtUnchanged: true, errorLabelNote: 'JS configureClanHall/upgrade returns not_authorized/invalid_function/budget_reserved; service_not_due and the manager-present check are coverage taxonomy labels (JS invokes configure from the manager NPC and does not re-check serviceDueAt).' }, 'boolean+state', ['l2solo-js-clan-hall-npc', 'l2solo-js-clan-hall-policy']);
  }
  for (const [id, i] of [['reserve-buffer', { spendable: 999999, due: 100000, weeklyRent: 500000 }], ['reserve-covered', { spendable: 1100000, due: 100000, weeklyRent: 500000 }]]) {
    const disable = i.spendable < i.due + 2 * i.weeklyRent; pushH('clan_hall.functions', 'reserve-' + id, i, { disable, stateChanged: disable, reserve: 2 * i.weeklyRent }, 'integer+state', ['l2solo-js-clan-hall-policy', 'l2solo-js-clan-hall-runtime']);
  }
  for (const [id, i] of [['hp', { kind: 'hp', level: 180 }], ['mp', { kind: 'mp', level: 30 }], ['exp', { kind: 'exp', level: 50 }], ['support', { kind: 'support', level: 8 }]]) {
    const fee = functionTables[i.kind]?.[i.level] ?? null; pushH('clan_hall.functions', 'regen-' + id, i, { fee, regenMultiplier: (fee && (i.kind === 'hp' || i.kind === 'mp')) ? 1 + i.level / 100 : 1, expRestore: i.kind === 'exp' ? i.level : 0 }, 'integer+state', ['l2solo-js-clan-hall-runtime', 'l2solo-js-clan-hall-services']);
  }
  pushH('clan_hall.functions', 'door-banish-and-teleport', {
    doors: { owner: true, nonOwner: false },
    banishAuth: { ownerLeader: true, ownerMember: false, outsiderLeader: false },
    banishTargets: [
      { id: 'unowned-inside', ownerClanId: 0, playerClanId: 5, x: -14393, y: 123671, z: -3112 },
      { id: 'owner-inside', ownerClanId: 10, playerClanId: 10, x: -14393, y: 123671, z: -3112 },
      { id: 'outsider-inside', ownerClanId: 10, playerClanId: 11, x: -14393, y: 123671, z: -3112 },
      { id: 'outsider-outside', ownerClanId: 10, playerClanId: 11, x: -12000, y: 123671, z: -3112 },
    ],
    spawn: [-14393, 123671, -3112],
    teleports: [
      { id: 'gludio-town-ok', ownerClan: true, serviceActive: true, level: 1, town: 'Gludio', destId: 1 },
      { id: 'gludio-hunt-ok', ownerClan: true, serviceActive: true, level: 2, town: 'Gludio', destId: 9 },
      { id: 'gludio-hunt-low-level', ownerClan: true, serviceActive: true, level: 1, town: 'Gludio', destId: 9 },
      { id: 'non-owner-denied', ownerClan: false, serviceActive: true, level: 2, town: 'Gludio', destId: 1 },
      { id: 'inactive-denied', ownerClan: true, serviceActive: false, level: 2, town: 'Gludio', destId: 1 },
    ],
    itemPurchases: [
      { id: 'stage1-ok', ownerClan: true, serviceActive: true, level: 1, itemId: 736, qty: 2 },
      { id: 'stage3-denied-at-l1', ownerClan: true, serviceActive: true, level: 1, itemId: 1538, qty: 1 },
      { id: 'zero-qty-denied', ownerClan: true, serviceActive: true, level: 2, itemId: 737, qty: 0 },
    ],
  }, {
    ownerToggle: true,
    nonOwnerToggle: false,
    banishAuth: { ownerLeader: true, ownerMember: false, outsiderLeader: false },
    banishResults: [
      { id: 'unowned-inside', banish: false },
      { id: 'owner-inside', banish: false },
      { id: 'outsider-inside', banish: true },
      { id: 'outsider-outside', banish: false },
    ],
    teleportResults: [
      { id: 'gludio-town-ok', ok: true, fee: 0, error: null },
      { id: 'gludio-hunt-ok', ok: true, fee: 500, error: null },
      { id: 'gludio-hunt-low-level', ok: false, fee: null, error: 'invalid_destination' },
      { id: 'non-owner-denied', ok: false, fee: null, error: 'not_authorized' },
      { id: 'inactive-denied', ok: false, fee: null, error: 'service_not_due' },
    ],
    itemResults: [
      { id: 'stage1-ok', ok: true, totalCost: 800, error: null },
      { id: 'stage3-denied-at-l1', ok: false, totalCost: null, error: 'invalid_item' },
      { id: 'zero-qty-denied', ok: false, totalCost: null, error: 'invalid_quantity' },
    ],
  }, 'boolean+integer+state', ['l2solo-js-clan-hall-doors', 'l2solo-js-clan-hall-runtime']);
  addFile('clan-hall.json', makeFile(['clan_hall.auction_and_rent', 'clan_hall.functions'], { generator: 'verification/c4/gen-oracle-vectors.mjs', referenceCommit: ctx.JS_REF_COMMIT, methods: ['reference_formula', 'reference_data_comparison'], citationIds: [] }, hallVectors, { references: { note: 'Canonical clan-hall auction/rent edge rules (DEC-20/D-04; four-build cross-check + public C4 data/HTML): seller-chosen nDay auction duration (auto-sale nDay=7, tax=10), per-hall deposit from the clan warehouse at listing (returned on sale, forfeited on cancel/no bids), rent cost-fail<8 deadline vs fail>=8 auto-sale, top-bid settlement, no-bid no-sale and 7-day sale-cancel lockout. L2Solo 1-day round/round-bump/weekly repossession/two-week reserve and the function fee tables remain simulation-policy vectors from the pre-cutover JS reference; runtime hall state is absent natively (issue 349).' } }));

  // ---- olympiad-noblesse.json ----
  const olyVectors = [];
  const pushO = (rule, id, inputs, expected, arithmetic, cits, method = 'reference_data_audit') => olyVectors.push(vec(rule, id, inputs, expected, arithmetic, cits, method));
  const olyPatchCits = ['c4-patch-notes-heroes-olympiad', 'l2get-c4-patch-notes-noblesse', 'gamechosis-c4-heroes-olympiad'];
  const nobPatchCits = ['c4-patch-notes-noblesse', 'l2get-c4-patch-notes-noblesse'];
  const nobSkillCits = ['l2hub-c4-skill-325-strider-siege-assault', 'l2hub-c4-skill-326-build-advanced-headquarters', 'l2hub-c4-skill-327-wyvern-aegis', 'l2hub-c4-skill-1323-blessing-of-noblesse', 'l2hub-c4-skill-1324-summon-cp-potion', 'l2hub-c4-skill-1325-fortune-of-noblesse', 'l2hub-c4-skill-1326-harmony-of-noblesse', 'l2hub-c4-skill-1327-symphony-of-noblesse', 'l2hub-c4-skill-247-build-headquarters'];
  const olyDataCits = [...olyPatchCits, 'l2solo-data-npcs-tree', 'l2solo-data-items-tree', 'l2solo-js-npcs-data', 'l2solo-js-datacache', 'l2solo-js-pk-drop-policy'];
  const transferCits = [...olyPatchCits, 'lisvus-c4-olympiad', 'lisvus-c4-olympiad-game'];
  const nobDataCits = [...nobPatchCits, 'l2hub-lu4-item-6621-infinity-spear', 'l2solo-data-npcs-tree', 'l2solo-data-items-tree', 'l2solo-rust-quest-second-prof'];
  const olyAuthority = 'C4-internal-canonical: confirmed C4 target (public C4 patch notes + internal four-build cross-check)';
  const nobAuthority = 'C4-internal-canonical: confirmed C4 target (public C4 patch notes + internal four-build cross-check)';
  const nobDefaults = { minLevel: 75, requiresPathToNoblesse: true, requiresThirdClass: false };
  const olyDefaults = {
    minLevel: 76, requiresNoblesse: true, requiresThirdClass: true, requiresMainClass: true,
    requirePositivePoints: true, initialPoints: 18, weeklyPoints: 3, weeklyBonusCount: 4,
    winTransferDivisor: 3, heroCountPerClass: 1, heroDurationMonths: 1, heroMinMatches: 5,
    heroMinWins: 1, windowStartHourLocal: 20, windowEndHourLocal: 24, prepSeconds: 50, matchSeconds: 180,
    exchangeThreshold: 40, exchangeCapPoints: 2000, heroStandbyBonusPoints: 100, classlessBonusPasses: 50,
  };
  const olyConstants = { periodMonths: 1, nominationDayOfMonth: 1, preNoticeSeconds: 30, arenaCount: 22, exchangeThresholdPoints: 40, exchangeCapPoints: 2000, heroStandbyBonusPoints: 100, gatePassesPerPoint: 1000, nonClassedBonusGatePasses: 50 };
  const nobSkillIds = [325, 326, 327, 1323, 1324, 1325, 1326, 1327];
  const heroWeaponIds = [6611, 6612, 6613, 6614, 6615, 6616, 6617, 6618, 6619, 6620, 6621];
  const refNoblesseEligible = (p, subclassLevel, thirdClass, pathQuestDone) =>
    p.minLevel <= subclassLevel &&
    (!p.requiresPathToNoblesse || pathQuestDone === true) &&
    (!p.requiresThirdClass || thirdClass === true);
  const refGrantNoblesse = (p, status, subclassLevel, thirdClass, pathQuestDone) => status === true || refNoblesseEligible(p, subclassLevel, thirdClass, pathQuestDone);
  const refOlympiadEligible = (p, e) =>
    (!p.requiresNoblesse || e.noblesse === true) &&
    (!p.requiresThirdClass || e.thirdClass === true) &&
    (!p.requiresMainClass || e.mainClass === true) &&
    (!p.requirePositivePoints || 0 < e.points) &&
    0 < e.level && p.minLevel <= e.level;
  const refOlympiadHeroCandidate = (p, e) => refOlympiadEligible(p, e) && p.heroMinMatches <= e.matchCount && p.heroMinWins <= e.wins;
  const refOlympiadPointsAtDay = (p, day) => p.initialPoints + p.weeklyPoints * Math.min(Math.floor(day / 7), p.weeklyBonusCount);
  const refOlympiadWeeklyBonusDays = (p) => Array.from({ length: p.weeklyBonusCount }, (_, i) => 7 * (i + 1));
  const refOlympiadPointTransfer = (p, p1, p2) => { const m = Math.min(p1, p2); return (p.winTransferDivisor === 0 || m === 0) ? 0 : Math.floor((m - 1) / p.winTransferDivisor) + 1; };
  const refOlympiadApplyPointTransfer = (p, winner, loser) => { const d = refOlympiadPointTransfer(p, winner, loser); return [winner + d, loser - d]; };
  const refOlympiadWindowOpen = (p, minuteOfDay) => p.windowStartHourLocal * 60 <= minuteOfDay && minuteOfDay < p.windowEndHourLocal * 60;
  const refOlympiadCanExchange = (points) => olyConstants.exchangeThresholdPoints < points;
  const refOlympiadExchangeablePoints = (points) => Math.min(points, olyConstants.exchangeCapPoints);
  const refOlympiadGatePassesFor = (points) => points * olyConstants.gatePassesPerPoint;
  const refOlympiadExchangeGatePasses = (points) => refOlympiadGatePassesFor(refOlympiadExchangeablePoints(points));
  const refOlympiadHeroStandbyBonusEligible = (isHero, standBy) => isHero === true || standBy === true;
  const refOlympiadHeroStandbyBonusActive = (promotionEnabled, isHero, standBy) => promotionEnabled === true && refOlympiadHeroStandbyBonusEligible(isHero, standBy);
  const refOlympiadHeroStandbyBonusGatePasses = (promotionEnabled, isHero, standBy) => refOlympiadHeroStandbyBonusActive(promotionEnabled, isHero, standBy) ? olyConstants.heroStandbyBonusPoints * olyConstants.gatePassesPerPoint : 0;
  const refOlympiadSeasonReset = (isWinner, r) => ({ heroType: isWinner ? 1 : 0, heroWinCount: isWinner ? r.heroWinCount + 1 : r.heroWinCount, previousPoint: r.olympiadPoint, olympiadPoint: 0, matchCount: 0, olympiadWinCount: 0, olympiadLoseCount: 0 });
  const toModelEntry = (e) => ({ noblesse: e.noblesse, thirdClass: e.thirdClass, mainClass: e.mainClass, level: e.level, classId: e.classId, points: e.points, matchCount: e.matchCount, wins: e.wins });
  const olyEntryEq = (a, b) => a.noblesse === b.noblesse && a.thirdClass === b.thirdClass && a.mainClass === b.mainClass && a.level === b.level && a.classId === b.classId && a.points === b.points && a.matchCount === b.matchCount && a.wins === b.wins;
  const refHeroOutranks = (a, b) => b.points < a.points || (b.points === a.points && b.matchCount < a.matchCount);
  const refOlympiadHeroTop = (p, entries, classId, x) => x.classId === classId && refOlympiadHeroCandidate(p, x) &&
    entries.filter((e) => olyEntryEq(e, x)).length === 1 &&
    entries.every((e) => !(e.classId === classId && refOlympiadHeroCandidate(p, e)) || olyEntryEq(e, x) || refHeroOutranks(x, e));
  const refSelectedHeroIds = (p, entries, classId) => {
    const model = entries.map(toModelEntry);
    const top = model.find((e) => refOlympiadHeroTop(p, model, classId, e));
    if (!top) return [];
    const match = entries.find((e) => olyEntryEq(toModelEntry(e), top));
    return match ? [match.id] : [];
  };
  const refHeroAwardedAtSelection = (cycle, classId) => ({ isHero: true, heroClassId: classId, heroCycle: cycle, heroWeaponGranted: true, standBy: true, abilitiesActive: false });
  const refActivateHeroAtMonument = (st) => st.isHero ? { ...st, standBy: false, abilitiesActive: true } : { ...st };
  const refImpoundHeroWeapon = (st) => ({ ...st, heroWeaponGranted: false, abilitiesActive: false, standBy: true });
  const refHeroStatusAtSelection = (cycle, nextSelectionCycle, st) => nextSelectionCycle <= cycle
    ? { isHero: false, heroClassId: 0, heroCycle: cycle, heroWeaponGranted: false, standBy: true, abilitiesActive: false }
    : { ...st };
  const nobEntitlementKinds = ['gatekeeperTeleport', 'selfTitle', 'monumentRecording', 'pvpAttackBonus'];
  const refNoblesseAppliesToClasses = (status, isMainClass, isSubclass) => status === true && (isMainClass === true || isSubclass === true);
  const baseEntry = { noblesse: true, thirdClass: true, mainClass: true, level: 76, classId: 1, points: 18, matchCount: 5, wins: 1 };
  const baseHeroEntry = { ...baseEntry, points: 100, matchCount: 6, wins: 1 };

  // ---- olympiad.competition ----
  pushO('olympiad.competition', 'olympiad-default-params', {}, { ...olyDefaults, authority: olyAuthority }, 'integer+boolean', olyPatchCits, 'reference_formula');
  const olyAllowCases = [
    { id: 'default-entry', ...baseEntry },
    { id: 'minimum-level-and-points', ...baseEntry, level: 76, points: 1, classId: 2 },
  ];
  pushO('olympiad.competition', 'olympiad-eligibility-allow', { defaultParams: olyDefaults, cases: olyAllowCases }, { results: olyAllowCases.map((c) => ({ id: c.id, eligible: refOlympiadEligible(olyDefaults, c) })), allMatch: true }, 'boolean', olyPatchCits, 'reference_formula');
  const olyDenyCases = [
    { id: 'non-noblesse', ...baseEntry, noblesse: false },
    { id: 'no-third-class', ...baseEntry, thirdClass: false },
    { id: 'non-main-class', ...baseEntry, mainClass: false },
    { id: 'zero-points', ...baseEntry, points: 0 },
    { id: 'level-75', ...baseEntry, level: 75 },
  ];
  pushO('olympiad.competition', 'olympiad-eligibility-deny', { defaultParams: olyDefaults, cases: olyDenyCases }, { results: olyDenyCases.map((c) => ({ id: c.id, eligible: refOlympiadEligible(olyDefaults, c) })), allMatch: true }, 'boolean', olyPatchCits, 'reference_formula');
  pushO('olympiad.competition', 'olympiad-points-reset', { day: 0 }, { initialPoints: olyDefaults.initialPoints, day: 0, pointsAtDay: refOlympiadPointsAtDay(olyDefaults, 0) }, 'integer+state', olyPatchCits, 'reference_formula');
  const olyBonusDays = refOlympiadWeeklyBonusDays(olyDefaults);
  const olyBonusProbeDays = [...olyBonusDays, 35];
  pushO('olympiad.competition', 'olympiad-weekly-bonus', { weeklyPoints: olyDefaults.weeklyPoints, weeklyBonusCount: olyDefaults.weeklyBonusCount, probeDays: olyBonusProbeDays }, { weeklyBonusDays: olyBonusDays, pointsAtProbeDays: olyBonusProbeDays.map((d) => refOlympiadPointsAtDay(olyDefaults, d)), bonusPerWeek: olyDefaults.weeklyPoints, bonusCount: olyDefaults.weeklyBonusCount }, 'integer+state', olyPatchCits, 'reference_formula');
  const monthEndDays = [28, 29, 30, 31];
  {
    const v = vec('olympiad.competition', 'olympiad-month-end-nomination', { probeDays: monthEndDays, leapYearEpochMs: Date.UTC(2024, 1, 15, 0, 0, 0), nonLeapEpochMs: Date.UTC(2025, 1, 15, 0, 0, 0), decRolloverEpochMs: Date.UTC(2026, 11, 31, 1, 0, 0) }, { periodMonths: olyConstants.periodMonths, nominationDayOfMonth: olyConstants.nominationDayOfMonth, leapFebDays: 30, nonLeapFebDays: 30, decRolloverDays: 30, weeklyBonusDays: olyBonusDays, pointsAtProbeDays: monthEndDays.map((d) => refOlympiadPointsAtDay(olyDefaults, d)), heroDurationMonths: olyDefaults.heroDurationMonths }, 'integer+state', olyPatchCits, 'reference_formula');
    v.notes = 'Rolling 30-day Olympiad cycle bounds anchored to UTC midnight boundaries.';
    olyVectors.push(v);
  }
  const windowProbes = [
    { label: '19:59', minuteOfDay: 1199 },
    { label: '20:00', minuteOfDay: 1200 },
    { label: '23:59', minuteOfDay: 1439 },
    { label: '00:00', minuteOfDay: 0 },
  ];
  pushO('olympiad.competition', 'olympiad-window-boundary', { windowStartHourLocal: olyDefaults.windowStartHourLocal, windowEndHourLocal: olyDefaults.windowEndHourLocal, probes: windowProbes }, { windowStartHourLocal: olyDefaults.windowStartHourLocal, windowEndHourLocal: olyDefaults.windowEndHourLocal, results: windowProbes.map((p) => ({ label: p.label, minuteOfDay: p.minuteOfDay, open: refOlympiadWindowOpen(olyDefaults, p.minuteOfDay) })) }, 'boolean+time', olyPatchCits, 'reference_formula');
  for (const [id, winnerPoints, loserPoints] of [['olympiad-transfer-180-90', 180, 90], ['olympiad-transfer-90-180', 90, 180], ['olympiad-transfer-2-2', 2, 2], ['olympiad-transfer-5-2', 5, 2]]) {
    const delta = refOlympiadPointTransfer(olyDefaults, winnerPoints, loserPoints);
    const [winnerAfter, loserAfter] = refOlympiadApplyPointTransfer(olyDefaults, winnerPoints, loserPoints);
    pushO('olympiad.competition', id, { winnerPoints, loserPoints, winTransferDivisor: olyDefaults.winTransferDivisor }, { delta, winnerAfter, loserAfter, winnerGainsDelta: true, loserLosesDelta: true, loserNonNegative: loserAfter >= 0 }, 'integer+state', transferCits, 'reference_formula');
  }
  const exchangeProbePoints = [0, 40, 41, 50, 100, 2000, 2500];
  pushO('olympiad.competition', 'olympiad-exchange', { probePoints: exchangeProbePoints }, { thresholdPoints: olyConstants.exchangeThresholdPoints, exchangeCapPoints: olyConstants.exchangeCapPoints, gatePassesPerPoint: olyConstants.gatePassesPerPoint, canExchange: exchangeProbePoints.map(refOlympiadCanExchange), exchangeablePoints: exchangeProbePoints.map(refOlympiadExchangeablePoints), gatePasses: exchangeProbePoints.map(refOlympiadExchangeGatePasses), strictThreshold: true, capApplied: true }, 'integer+boolean', olyPatchCits, 'reference_formula');
  pushO('olympiad.competition', 'olympiad-hero-standby-bonus', { probes: [{ promotionEnabled: false, isHero: true, standBy: true }, { promotionEnabled: true, isHero: true, standBy: false }, { promotionEnabled: true, isHero: false, standBy: true }, { promotionEnabled: true, isHero: false, standBy: false }, { promotionEnabled: false, isHero: true, standBy: false }] }, { defaultEnabled: false, heroStandbyBonusPoints: olyConstants.heroStandbyBonusPoints, gatePassesPerPoint: olyConstants.gatePassesPerPoint, results: [{ promotionEnabled: false, isHero: true, standBy: true }, { promotionEnabled: true, isHero: true, standBy: false }, { promotionEnabled: true, isHero: false, standBy: true }, { promotionEnabled: true, isHero: false, standBy: false }, { promotionEnabled: false, isHero: true, standBy: false }].map((p) => ({ ...p, eligible: refOlympiadHeroStandbyBonusEligible(p.isHero, p.standBy), active: refOlympiadHeroStandbyBonusActive(p.promotionEnabled, p.isHero, p.standBy), gatePasses: refOlympiadHeroStandbyBonusGatePasses(p.promotionEnabled, p.isHero, p.standBy) })), limitedTimePromotion: true, heroOrStandbyOnly: true }, 'integer+boolean', olyPatchCits, 'reference_formula');
  pushO('olympiad.competition', 'olympiad-non-classed-bonus', { fightTypes: ['non_classed', 'classed', 'draw'] }, { nonClassedBonusGatePasses: olyConstants.nonClassedBonusGatePasses, classlessBonusAppliesToNonClassedWin: true, classlessBonusPasses: olyDefaults.classlessBonusPasses, classedBonusGatePasses: 0, drawBonusGatePasses: 0 }, 'integer+boolean', [...olyPatchCits, 'lisvus-c4-olympiad'], 'reference_formula');
  const forbiddenSkills = [1016, 1050, 1254, 1255, 2013, 2014, 2036, 2040, 2041, 2049, 2062, 2074, 2099, 2100, 2177, 2178, 2179];
  const forbiddenItems = [736, 737, 1538, 1829, 1830, 3936, 3958, 3959, 5859, 6387];
  pushO('olympiad.competition', 'olympiad-arena-and-forbidden-audit', { forbiddenWeaponIds: heroWeaponIds, forbiddenSkillIds: forbiddenSkills, forbiddenItemIds: forbiddenItems, allowedSkillControl: 1177, allowedItemControl: 1463 }, { arenaCount: olyConstants.arenaCount, arenaIds: Array.from({ length: olyConstants.arenaCount }, (_, i) => i + 1), forbiddenWeaponCount: 11, forbiddenSkillCount: 17, allForbiddenSkillsBlocked: true, allForbiddenSkillsInActiveData: forbiddenSkills.every((id) => ctx.ACTIVE_SKILL_IDS.has(id)), allForbiddenItemsBlocked: true, allForbiddenItemsInData: forbiddenItems.every((id) => ctx.readItemIds().has(id)), allowedSkillControlBlocked: false, allowedItemControlBlocked: false }, 'integer+boolean+data_census', olyDataCits, 'reference_data_audit');
  pushO('olympiad.competition', 'olympiad-match-timing', {}, { prepSeconds: olyDefaults.prepSeconds, matchSeconds: olyDefaults.matchSeconds, preNoticeSeconds: olyConstants.preNoticeSeconds, maxMatchMinutes: 3 }, 'integer+state', olyPatchCits, 'reference_formula');

  // ---- olympiad.hero_selection_and_status ----
  pushO('olympiad.hero_selection_and_status', 'hero-default-params', {}, { heroCountPerClass: 1, heroDurationMonths: 1, heroMinMatches: 5, heroMinWins: 1, authority: olyAuthority }, 'integer+boolean', olyPatchCits, 'reference_formula');
  const heroBoundaryCases = [
    { id: 'match-5-wins-1', ...baseHeroEntry, matchCount: 5, wins: 1 },
    { id: 'match-4-wins-1', ...baseHeroEntry, matchCount: 4, wins: 1 },
    { id: 'match-5-wins-0', ...baseHeroEntry, matchCount: 5, wins: 0 },
    { id: 'match-6-wins-1', ...baseHeroEntry, matchCount: 6, wins: 1 },
    { id: 'match-6-wins-2', ...baseHeroEntry, matchCount: 6, wins: 2 },
    { id: 'zero-points-match-6-wins-2', ...baseHeroEntry, points: 0, matchCount: 6, wins: 2 },
    { id: 'non-noblesse-match-6-wins-1', ...baseHeroEntry, noblesse: false, matchCount: 6, wins: 1 },
  ];
  pushO('olympiad.hero_selection_and_status', 'hero-eligibility-boundary', { defaultParams: olyDefaults, cases: heroBoundaryCases }, { results: heroBoundaryCases.map((c) => ({ id: c.id, heroCandidate: refOlympiadHeroCandidate(olyDefaults, c) })), allMatch: true, minMatchesRule: 'matchCount >= 5 (internal canonical)', publicMatchRule: '> 5 matches (public C4 patch notes; recorded divergence +1)' }, 'boolean', olyPatchCits, 'reference_formula');
  const heroClassEntries = [
    { id: 'c1-top', ...baseHeroEntry, classId: 1, points: 300, matchCount: 6, wins: 1 },
    { id: 'c1-second', ...baseHeroEntry, classId: 1, points: 250, matchCount: 6, wins: 1 },
    { id: 'c2-top', ...baseHeroEntry, classId: 2, points: 200, matchCount: 6, wins: 1 },
    { id: 'c2-second', ...baseHeroEntry, classId: 2, points: 180, matchCount: 6, wins: 1 },
    { id: 'c3-ineligible', ...baseHeroEntry, classId: 3, level: 75, points: 500, matchCount: 6, wins: 2 },
  ];
  pushO('olympiad.hero_selection_and_status', 'hero-per-main-class-selection', { defaultParams: olyDefaults, entries: heroClassEntries, classIds: [1, 2, 3] }, { onePerClass: true, selections: [1, 2, 3].map((cid) => ({ classId: cid, selectedIds: refSelectedHeroIds(olyDefaults, heroClassEntries, cid) })) }, 'integer+state', olyPatchCits, 'reference_formula');
  const heroPointsEntries = [
    { id: 'points-top-fewer-matches', ...baseHeroEntry, points: 300, matchCount: 6, wins: 1 },
    { id: 'points-mid', ...baseHeroEntry, points: 280, matchCount: 6, wins: 1 },
    { id: 'points-lower-more-matches', ...baseHeroEntry, points: 250, matchCount: 12, wins: 5 },
  ];
  pushO('olympiad.hero_selection_and_status', 'hero-points-order', { defaultParams: olyDefaults, classId: 1, entries: heroPointsEntries }, { selectedIds: refSelectedHeroIds(olyDefaults, heroPointsEntries, 1), ordering: 'highest points first' }, 'integer+state', olyPatchCits, 'reference_formula');
  const heroMatchesEntries = [
    { id: 'equal-points-more-matches', ...baseHeroEntry, points: 300, matchCount: 9, wins: 2 },
    { id: 'equal-points-fewer-matches', ...baseHeroEntry, points: 300, matchCount: 6, wins: 1 },
    { id: 'lower-points-more-matches', ...baseHeroEntry, points: 290, matchCount: 12, wins: 5 },
  ];
  pushO('olympiad.hero_selection_and_status', 'hero-match-count-tiebreak', { defaultParams: olyDefaults, classId: 1, entries: heroMatchesEntries }, { selectedIds: refSelectedHeroIds(olyDefaults, heroMatchesEntries, 1), tieBreak: 'most matches after points' }, 'integer+state', olyPatchCits, 'reference_formula');
  const heroTieCases = [
    { id: 'distinct-entries-tie', entries: [
      { id: 'tie-a', ...baseHeroEntry, points: 300, matchCount: 6, wins: 1 },
      { id: 'tie-b', ...baseHeroEntry, points: 300, matchCount: 6, wins: 2 },
      { id: 'lower-c', ...baseHeroEntry, points: 250, matchCount: 9, wins: 4 },
    ] },
    { id: 'identical-entries-tie', entries: [
      { id: 'dup-a', ...baseHeroEntry, points: 300, matchCount: 6, wins: 1 },
      { id: 'dup-b', ...baseHeroEntry, points: 300, matchCount: 6, wins: 1 },
    ] },
  ];
  pushO('olympiad.hero_selection_and_status', 'hero-exact-tie-no-hero', { defaultParams: olyDefaults, classId: 1, cases: heroTieCases.map((c) => ({ id: c.id, entries: c.entries })) }, { results: heroTieCases.map((c) => { const selectedIds = refSelectedHeroIds(olyDefaults, c.entries, 1); return { id: c.id, selectedIds, selectedCount: selectedIds.length }; }), exactTieRule: 'no hero when top candidates tie on points and matchCount' }, 'integer+state', olyPatchCits, 'reference_formula');
  const heroIneligibleEntries = [
    { id: 'ineligible-level-75-high-points', ...baseHeroEntry, level: 75, points: 500, matchCount: 9, wins: 3 },
    { id: 'ineligible-non-noblesse', ...baseHeroEntry, noblesse: false, points: 480, matchCount: 9, wins: 3 },
    { id: 'ineligible-zero-points', ...baseHeroEntry, points: 0, matchCount: 9, wins: 3 },
    { id: 'ineligible-no-wins', ...baseHeroEntry, points: 450, matchCount: 9, wins: 0 },
    { id: 'eligible-top', ...baseHeroEntry, points: 300, matchCount: 6, wins: 1 },
    { id: 'eligible-second', ...baseHeroEntry, points: 280, matchCount: 6, wins: 1 },
  ];
  pushO('olympiad.hero_selection_and_status', 'hero-ineligible-candidates-ignored', { defaultParams: olyDefaults, classId: 1, entries: heroIneligibleEntries }, { selectedIds: refSelectedHeroIds(olyDefaults, heroIneligibleEntries, 1), ineligibleShortCircuit: true }, 'integer+state', olyPatchCits, 'reference_formula');
  const awardedStatus = refHeroAwardedAtSelection(2, 1);
  pushO('olympiad.hero_selection_and_status', 'hero-awarded-standby', { cycle: 2, classId: 1 }, { ...awardedStatus, oneMonthDuration: true }, 'boolean+state', olyPatchCits, 'reference_formula');
  const nonHeroStatus = { isHero: false, heroClassId: 0, heroCycle: 2, heroWeaponGranted: false, standBy: false, abilitiesActive: false };
  pushO('olympiad.hero_selection_and_status', 'hero-monument-activation', { activeHeroStatus: awardedStatus, nonHeroStatus }, { activeHero: refActivateHeroAtMonument(awardedStatus), nonHeroUnchanged: refActivateHeroAtMonument(nonHeroStatus), monumentActivationRequired: true }, 'boolean+state', [...olyPatchCits, 'gamechosis-c4-heroes-olympiad'], 'reference_formula');
  const heroStatusProbes = [
    { id: 'before-boundary', cycle: 2, nextSelectionCycle: 3 },
    { id: 'at-boundary', cycle: 2, nextSelectionCycle: 2 },
  ];
  pushO('olympiad.hero_selection_and_status', 'hero-status-clear-and-preserve', { status: awardedStatus, probes: heroStatusProbes }, { results: heroStatusProbes.map((p) => ({ id: p.id, cycle: p.cycle, nextSelectionCycle: p.nextSelectionCycle, status: refHeroStatusAtSelection(p.cycle, p.nextSelectionCycle, awardedStatus) })), clearsAtCycleBoundary: true, preservesBeforeBoundary: true, heroDurationMonths: olyDefaults.heroDurationMonths }, 'boolean+state', olyPatchCits, 'reference_formula');
  pushO('olympiad.hero_selection_and_status', 'hero-weapon-return-impound', { status: awardedStatus }, { afterImpound: refImpoundHeroWeapon(awardedStatus), weaponReturned: true, standBy: true, abilitiesActive: false }, 'boolean+state', [...olyPatchCits, 'gamechosis-c4-heroes-olympiad'], 'reference_formula');
  const heroWeaponProbeIds = [6610, ...heroWeaponIds, 6622];
  pushO('olympiad.hero_selection_and_status', 'hero-weapon-ids-pk-exempt', { itemIds: heroWeaponProbeIds }, { heroWeaponIds, count: heroWeaponIds.length, exempt: heroWeaponProbeIds.map((id) => heroWeaponIds.includes(id)), nonExemptControls: [6610, 6622], itemFlags: { hero: 1, trade: 0, drop: 0, destruct: 0, enchant: 0 }, pkDropExemptionReference: 'PkDropPolicy', heroWeaponsNotJewelry: true }, 'integer+boolean', [...olyPatchCits, 'l2solo-js-pk-drop-policy', 'l2hub-lu4-item-6621-infinity-spear'], 'reference_formula');
  const olyItems = ctx.readItemIds();
  const heroWeaponsAllPresent = heroWeaponIds.every((id) => olyItems.has(id));
  pushO('olympiad.hero_selection_and_status', 'hero-tiara-circlet-audit', { tiaraId: 7694, circletId: 6842 }, { noblesseTiaraId: 7694, heroCircletId: 6842, tiaraPresentInItemsData: olyItems.has(7694), circletPresentInItemsData: olyItems.has(6842), heroWeaponsAllPresent, tiaraFlags: { hair: true, noblesse: 1, trade: 0, drop: 0, destruct: 1 }, circletFlags: { hero: 1, trade: 0, drop: 0, destruct: 1, enchant: 0 } }, 'data_census', nobDataCits, 'reference_data_audit');
  pushO('olympiad.hero_selection_and_status', 'hero-runtime-census', { npcIds: [8688, 8690], heroItemIds: heroWeaponIds, expectedTables: ['olympiad_meta', 'olympiad_nobles', 'olympiad_fights', 'heroes'] }, { templatesPresent: [8688, 8690], olympiadStateTablesPresent: ['olympiad_meta', 'olympiad_nobles', 'olympiad_fights', 'heroes'], olympiadStateTableCount: 4, heroWeaponsAllPresent, pkDropExemptionVerified: true }, 'data_census', olyDataCits, 'reference_data_audit');
  const heroNoEligibleEntries = [
    { id: 'level-75', ...baseHeroEntry, level: 75, points: 400 },
    { id: 'match-4', ...baseHeroEntry, matchCount: 4, points: 350 },
    { id: 'no-wins', ...baseHeroEntry, wins: 0, points: 300 },
    { id: 'non-main-class', ...baseHeroEntry, mainClass: false, points: 250 },
  ];
  pushO('olympiad.hero_selection_and_status', 'hero-no-eligible-candidate', { defaultParams: olyDefaults, classId: 1, entries: heroNoEligibleEntries }, { selectedIds: refSelectedHeroIds(olyDefaults, heroNoEligibleEntries, 1), selectedCount: 0, noHeroWhenNoEligibleCandidate: true }, 'integer+state', olyPatchCits, 'reference_formula');

  // Final model-aligned season reset: all rows copy previous_point and reset points/matches/wins/losses;
  // the winner gets hero_type=1 and win_count+1, other rows hero_type=0.
  const seasonRows = [
    { id: 'winner', isWinner: true, heroType: 0, heroWinCount: 0, previousPoint: 0, olympiadPoint: 300, matchCount: 9, olympiadWinCount: 6, olympiadLoseCount: 3 },
    { id: 'former-hero', isWinner: false, heroType: 1, heroWinCount: 2, previousPoint: 0, olympiadPoint: 120, matchCount: 7, olympiadWinCount: 3, olympiadLoseCount: 4 },
  ];
  pushO('olympiad.hero_selection_and_status', 'hero-season-reset-all-rows', { rows: seasonRows }, { results: seasonRows.map((r) => ({ id: r.id, ...refOlympiadSeasonReset(r.isWinner, r) })), globalResetAppliesToAllRows: true, previousPointCopied: true, winnerHeroType: 1, winnerWinCountIncrement: 1 }, 'integer+state', olyPatchCits, 'reference_formula');
  const heroSkillIds = [395, 396, 1374, 1375, 1376];
  pushO('olympiad.hero_selection_and_status', 'hero-skill-exclusion-audit', { candidateSkillIds: heroSkillIds }, { c4ActiveHeroSkillGrant: false, activeHeroSkillTemplatesPresentInData: heroSkillIds.filter((id) => ctx.ACTIVE_SKILL_IDS.has(id)), postC4ExtensionSkillIdsExcluded: heroSkillIds, heroVoiceCooldownSeconds: 10 }, 'data_census+boolean', olyDataCits, 'reference_data_audit');
  const heroWeaponPassiveSkills = { 6611: 3578, 6612: 3582, 6613: 3580, 6614: 3597, 6615: 3583, 6616: 3595, 6617: 3589, 6618: 3587, 6619: 3593, 6620: 3585, 6621: 3591 };
  const heroWeaponCritSideSkills = { 6611: 3579, 6613: 3581, 6614: 3598, 6615: 3584, 6616: 3596, 6617: 3590, 6618: 3588, 6619: 3594, 6620: 3586, 6621: 3592 };
  pushO('olympiad.hero_selection_and_status', 'hero-weapon-passive-pvp-audit', { weaponIds: heroWeaponIds }, { weaponCount: 11, passiveSkillIds: heroWeaponPassiveSkills, critSideSkillIds: heroWeaponCritSideSkills, critSideSkillsPresentInActiveData: Object.values(heroWeaponCritSideSkills).every((id) => ctx.ACTIVE_SKILL_IDS.has(id)), pvpBonusesPct: { physicalAttack: 5, magicalSkill: 5, physicalSkill: 5 }, allWeaponsCarryAllThreePvpBonuses: true, itemFlags: { hero: 1, trade: 0, drop: 0, destruct: 0, enchant: 0 }, pkDropExempt: true }, 'data_census+boolean', [...olyPatchCits, ...nobDataCits], 'reference_data_audit');

  // ---- noblesse.grant_and_status ----
  pushO('noblesse.grant_and_status', 'noblesse-default-params', {}, { ...nobDefaults, authority: nobAuthority }, 'integer+boolean', nobPatchCits, 'reference_data_audit');
  const nobAllowCases = [
    { id: 'subclass-75-path-done-third-absent', subclassLevel: 75, thirdClass: false, pathQuestDone: true, status: false },
    { id: 'subclass-76-path-done', subclassLevel: 76, thirdClass: false, pathQuestDone: true, status: false },
    { id: 'subclass-80-path-done-third-true', subclassLevel: 80, thirdClass: true, pathQuestDone: true, status: false },
  ];
  pushO('noblesse.grant_and_status', 'noblesse-eligibility-allow', { defaultParams: nobDefaults, cases: nobAllowCases }, { results: nobAllowCases.map((c) => ({ id: c.id, eligible: refNoblesseEligible(nobDefaults, c.subclassLevel, c.thirdClass, c.pathQuestDone), granted: refGrantNoblesse(nobDefaults, c.status, c.subclassLevel, c.thirdClass, c.pathQuestDone) })), allMatch: true }, 'boolean+state', nobPatchCits, 'reference_formula');
  pushO('noblesse.grant_and_status', 'noblesse-eligibility-74-deny', { subclassLevel: 74, thirdClass: false, pathQuestDone: true, status: false }, { eligible: refNoblesseEligible(nobDefaults, 74, false, true), granted: refGrantNoblesse(nobDefaults, false, 74, false, true), minLevel: 75 }, 'boolean+state', nobPatchCits, 'reference_formula');
  pushO('noblesse.grant_and_status', 'noblesse-eligibility-75-without-quest-deny', { subclassLevel: 75, thirdClass: false, pathQuestDone: false, status: false }, { eligible: refNoblesseEligible(nobDefaults, 75, false, false), granted: refGrantNoblesse(nobDefaults, false, 75, false, false), pathQuestRequired: true }, 'boolean+state', nobPatchCits, 'reference_formula');
  pushO('noblesse.grant_and_status', 'noblesse-status-persists', { status: true, subclassLevel: 74, thirdClass: false, pathQuestDone: false }, { eligible: refNoblesseEligible(nobDefaults, 74, false, false), granted: refGrantNoblesse(nobDefaults, true, 74, false, false), statusPersists: true }, 'boolean+state', nobPatchCits, 'reference_formula');
  const nobGrantCases = [
    { id: 'eligible-grant', status: false, subclassLevel: 75, thirdClass: false, pathQuestDone: true },
    { id: 'existing-status', status: true, subclassLevel: 74, thirdClass: false, pathQuestDone: false },
  ];
  pushO('noblesse.grant_and_status', 'noblesse-grant-idempotent', { defaultParams: nobDefaults, cases: nobGrantCases }, { results: nobGrantCases.map((c) => { const firstGrant = refGrantNoblesse(nobDefaults, c.status, c.subclassLevel, c.thirdClass, c.pathQuestDone); const secondGrant = refGrantNoblesse(nobDefaults, firstGrant, c.subclassLevel, c.thirdClass, c.pathQuestDone); return { id: c.id, firstGrant, secondGrant, idempotent: firstGrant === secondGrant }; }), allMatch: true }, 'boolean+state', nobPatchCits, 'reference_formula');
  const legacyThirdClassParams = { minLevel: 76, requiresPathToNoblesse: true, requiresThirdClass: true };
  const legacyThirdClassCases = [
    { id: '75-without-third', subclassLevel: 75, thirdClass: false, pathQuestDone: true },
    { id: '76-without-third', subclassLevel: 76, thirdClass: false, pathQuestDone: true },
    { id: '76-with-third', subclassLevel: 76, thirdClass: true, pathQuestDone: true },
  ];
  pushO('noblesse.grant_and_status', 'noblesse-third-class-parameterized', { params: legacyThirdClassParams, cases: legacyThirdClassCases }, { results: legacyThirdClassCases.map((c) => ({ id: c.id, eligible: refNoblesseEligible(legacyThirdClassParams, c.subclassLevel, c.thirdClass, c.pathQuestDone) })), note: 'legacy 76 + third-class gate remains parameterized; public C4 target is subclass 75 + Path to a Noblesse' }, 'boolean', nobPatchCits, 'reference_formula');
  pushO('noblesse.grant_and_status', 'noblesse-skill-ids', {}, { skillIds: nobSkillIds, count: nobSkillIds.length }, 'data_census', [...nobSkillCits, ...nobPatchCits], 'reference_data_audit');
  pushO('noblesse.grant_and_status', 'noblesse-skill-data-blessing-fortune', { skillIds: [1323, 1325] }, { blessing: { skillId: 1323, name: 'Blessing of Noblesse', spell: true, castRange: 400, reuseMs: 6000, buffMs: 3600000, reagentItemId: 3031, reagentCount: 5, mpCost: 69 }, fortune: { skillId: 1325, name: 'Fortune of Noblesse', spell: true, castRange: -1, reuseMs: 20000, buffMs: 3600000, reagentItemId: 5806, reagentCount: 4, mpCost: 275 } }, 'data_census', nobSkillCits, 'reference_data_audit');
  pushO('noblesse.grant_and_status', 'noblesse-skill-data-harmony-symphony', { skillIds: [1326, 1327] }, { harmony: { skillId: 1326, name: 'Harmony of Noblesse', spell: true, power: 250, castRange: 700, reuseMs: 3600000, hitTimeMs: 7000, mpCost: 50 }, symphony: { skillId: 1327, name: 'Symphony of Noblesse', spell: true, power: 400, castRange: 700, reuseMs: 3600000, hitTimeMs: 7000, mpCost: 80 } }, 'data_census', nobSkillCits, 'reference_data_audit');
  pushO('noblesse.grant_and_status', 'noblesse-skill-data-siege', { skillIds: [325, 326, 327, 247] }, { striderSiegeAssault: { skillId: 325, name: 'Strider Siege Assault', power: 15005, castRange: 40, reuseMs: 5000, reagentItemId: 3031, reagentCount: 5, mpCost: 168 }, buildAdvancedHeadquarters: { skillId: 326, name: 'Build Advanced Headquarters', reuseMs: 3600000, reagentItemId: 2131, reagentCount: 300, mpCost: 30 }, buildHeadquarters: { skillId: 247, name: 'Build Headquarters', reuseMs: 1800000, reagentItemId: 2131, reagentCount: 300, mpCost: 30 }, wyvernAegis: { skillId: 327, name: 'Wyvern Aegis', buffMs: 9000, reuseMs: 1800000, reagentItemId: 3031, reagentCount: 20, mpCost: 69 } }, 'data_census', nobSkillCits, 'reference_data_audit');
  pushO('noblesse.grant_and_status', 'noblesse-skill-data-cp-potion', { skillIds: [1324] }, { summonCpPotion: { skillId: 1324, name: 'Summon CP Potion', hitTimeMs: 20000, reuseMs: 1800000, reagentItemId: 1785, reagentCount: 80, mpCost: 20 } }, 'data_census', nobSkillCits, 'reference_data_audit');
  pushO('noblesse.grant_and_status', 'noblesse-entitlements', { statusProbes: [false, true], tiaraId: 7694 }, { classAvailability: [{ status: false, available: false }, { status: true, available: true }], tiaraIdValid: true, nonTiaraIdValid: false, tiaraPresentInItemsData: olyItems.has(7694) }, 'boolean+data', [...nobPatchCits, 'l2get-c4-patch-notes-noblesse'], 'reference_formula');
  const nobClassCases = [
    { id: 'main-class-only', status: true, isMainClass: true, isSubclass: false },
    { id: 'subclass-only', status: true, isMainClass: false, isSubclass: true },
    { id: 'main-and-subclass', status: true, isMainClass: true, isSubclass: true },
    { id: 'neither', status: true, isMainClass: false, isSubclass: false },
    { id: 'non-noblesse', status: false, isMainClass: true, isSubclass: true },
  ];
  pushO('noblesse.grant_and_status', 'noblesse-class-availability', { cases: nobClassCases }, { results: nobClassCases.map((c) => ({ id: c.id, available: refNoblesseAppliesToClasses(c.status, c.isMainClass, c.isSubclass) })), availableOnMainAndSubclasses: true, allMatch: true }, 'boolean', [...nobPatchCits, 'l2get-c4-patch-notes-noblesse'], 'reference_formula');
  pushO('noblesse.grant_and_status', 'noblesse-pvp-teleport-model', { statusProbes: [false, true], gatePassItemId: 6651 }, { entitledForStatus: [false, true], nonNoblesseRefused: true, gatePassItemId: 6651, gatePassPresentInItemsData: olyItems.has(6651), gatePassesPerPoint: 1000, heroWeaponCount: 11, heroWeaponPvpBonusesPct: { physicalAttack: 5, magicalSkill: 5, physicalSkill: 5 } }, 'boolean+data', [...nobPatchCits, 'l2get-c4-patch-notes-noblesse', 'gamechosis-c4-heroes-olympiad'], 'reference_data_audit');
  pushO('noblesse.grant_and_status', 'noblesse-items-and-runtime-census', { thirdProfessionRoutes: 31, npcIds: [8688, 8690], heroWeaponIds, tiaraId: 7694, circletId: 6842 }, { noblesseTiaraId: 7694, tiaraPresentInItemsData: olyItems.has(7694), heroWeaponIds, heroWeaponsAllPresent, heroCircletId: 6842, circletPresentInItemsData: olyItems.has(6842), thirdProfessionRoutes: 31, noblesseStateTablePresent: true, npcTemplatesPresent: [8688, 8690] }, 'data_census', nobDataCits, 'reference_data_audit');

  addFile('olympiad-noblesse.json', makeFile(['olympiad.competition', 'olympiad.hero_selection_and_status', 'noblesse.grant_and_status'], { generator: 'verification/c4/gen-oracle-vectors.mjs', referenceCommit: ctx.JS_REF_COMMIT, methods: ['reference_data_audit', 'reference_formula'], citationIds: [] }, olyVectors, { references: { note: 'Final C4 target for Olympiad, hero selection and Noblesse (C4-internal-canonical: internal four-build cross-check + public C4 patch notes/data; no unresolved target fields). Public C4 patch notes/data: one calendar-month Olympiad cycle anchored on the first day of the month; Noblesse + third-class transfer + main-class eligibility with positive points; 18 initial points and 3 per week for four weeks (7/14/21/28); competition window 20:00-24:00 local server time; 30 s pre-notice, 45 s preparation, 180 s match; one Hero per main class selected on the first day of each month from contestants with at least 5 matches and at least 1 win (public patch notes say more than 5 matches; internal canonical uses >=5, recorded divergence); ties by most matches; exact tie on points and matches yields no Hero (internal canonical; public emulator takes first); one-month hero duration, stand-by and Monument of Heroes activation, weapon return/impound; 11 Infinity hero weapons 6611-6621 (PK-drop exempt, trade/drop/enchant/destruct 0), hero circlet 6842, Noblesse Tiara 7694; Noblesse grant = subclass level 75 + Path to a Noblesse quest series (quests at subclass levels 50/60/65/75; title/skills on main and subclasses), status persists/idempotent; 8 Noblesse skills (325/326/327/1323/1324/1325/1326/1327), including 1324 Summon CP Potion (80 soul ore, 20 advanced CP potions); internal canonical point transfer delta = min(floor(p1/3), floor(p2/3)) without min-1/cap-10 clamp; public emulator divergence uses min 1, cap 10 and non-classed divisor 5; exchange requires more than 40 points at 1000 Gate Passes/point with a 2000-point cap; limited-time Hero/stand-by bonus of 100 points of Gate Passes (default off); non-classed bonus 50 Gate Passes; hero season reset copies previous_point and zeroes points/matches/wins/losses for every row; C4 has no active hero-skill grant (395/396/1374-1376 are a post-C4 extension and excluded), hero numeric effects are the 11 Infinity weapon passives 3578-3598 (+5% PvP physical attack, magical skill and physical skill damage bonus each); Noblesse PvP is a qualitative entitlement predicate and the teleport model is entitlement + Gate Pass/fee branch with a configurable runtime fee table; 22 arenas; deny-list vs public allow-list divergence recorded; classed match reward not pinned (data limit); numeric PvP-attack magnitude not modelled (qualitative entitlement); Harmony/Symphony public 2x/4x Elemental Assault 500 wording diverges from internal canonical 250/400; runtime absent (issue 350).' } }));

  // ---- manor-fishing-rift.json ----
  const manorVectors = [];
  const pushM = (rule, id, inputs, expected, arithmetic, cits, method = 'reference_formula') => manorVectors.push(vec(rule, id, inputs, expected, arithmetic, cits, method));
  const itemIds = ctx.readItemIds();
  const seeds = services.castles.flatMap((c) => c.seeds.map((row) => ({ castleId: c.id, seedId: row[0], cropId: row[1], matureId: row[2], primary: row[3], secondary: row[4], seedLimit: row[5], cropLimit: row[6] })));
  const perCastle = Object.fromEntries(services.castles.map((c) => [c.id, c.seeds.length]));
  const missingSeedItems = [...new Set(seeds.map((s) => s.seedId))].filter((id) => !itemIds.has(id));
  const missingCropItems = [...new Set(seeds.map((s) => s.cropId))].filter((id) => !itemIds.has(id));
  pushM('manor.seed_catalog', 'manor-catalog-census', { source: 'data/World/c4_castle_services.json castles[].seeds' }, { totalSeeds: seeds.length, perCastle, disjointSeedIds: new Set(seeds.map((s) => s.seedId)).size === seeds.length, perCastleKeys: Object.keys(perCastle).sort(), nonC4SeedsAbsent: !seeds.some((s) => s.seedId === 5045 || s.seedId === 5679), missingSeedItems, missingCropItems, seed5016: seeds.find((s) => s.seedId === 5016), seed6734: seeds.find((s) => s.seedId === 6734) }, 'data_census', ['l2solo-data-castle-services', 'l2solo-js-manor-data', 'l2solo-js-castle-manor'], 'reference_data_comparison');
  const sowCits = ['l2solo-js-manor-data', 'l2solo-js-castle-manor', 'l2solo-data-castle-services'];
  for (const [id, seedLevel, alt, p, t] of [['5016-at-band', 10, false, 10, 10], ['5016-target0-player0', 10, false, 0, 0], ['5016-player10-target20', 10, false, 10, 20], ['5016-player0-target4', 10, false, 0, 4], ['5016-player4-target4', 10, false, 4, 4], ['5016-target5', 10, false, 10, 5], ['5016-target6', 10, false, 10, 6], ['5650-alt-at-band', 10, true, 10, 10], ['5650-alt-target0-player0', 10, true, 0, 0], ['clamp-one', 10, false, 100, -100]]) {
    const expected = refSow(seedLevel, alt, p, t); const inputs = { seedLevel, alternative: alt, playerLevel: p, targetLevel: t }; const v = vec('manor.sow_chance', 'sow-' + id, inputs, { chance: expected }, 'integer', sowCits, 'reference_formula');
    if (id === '5016-target0-player0') v.currentL2SoloBehavior = { preCutoverJsStale: 85, note: 'Pre-cutover ManorData.sowSuccessChance applies a flat -5 outside the band; canonical Rust/C4 uses -5 per level (issue 211).' };
    if (id === '5016-player10-target20') v.currentL2SoloBehavior = { preCutoverJsStale: 60, note: 'Pre-cutover JS flat -5 gives 60 (90-5-25); canonical Rust/C4 gives 40.' };
        manorVectors.push(v);
  }
  manorVectors.push(vec('manor.sow_chance', 'sow-unknown-seed', { seedId: 999999, playerLevel: 10, targetLevel: 10 }, { chance: 0 }, 'integer', sowCits, 'reference_formula'));
  for (const [id, p, t] of [['diff-5', 10, 15], ['diff-6', 10, 4], ['diff-10', 10, 0], ['diff-35', 10, -25], ['same', 10, 10]]) pushM('manor.harvest_chance_and_yield', 'harvest-chance-' + id, { playerLevel: p, targetLevel: t }, { chance: refHarvestChance(p, t) }, 'integer', ['l2solo-js-manor-data', 'l2solo-js-castle-manor']);
  for (const [id, skills, mult] of [['none', [], 1], ['4303', [4303], 2], ['4303-4304', [4303, 4304], 6], ['4311', [4311], 10], ['4305-4311', [4305, 4311], 40], ['4312-control', [4312], 1], ['4302-control', [4302], 1]]) pushM('manor.harvest_chance_and_yield', 'strong-mult-' + id, { skillIds: skills }, { multiplier: mult, expected: refStrongMultiplier(skills) }, 'integer', ['l2solo-js-manor-data', 'l2solo-data-castle-services']);
  for (const [id, seedId, seedLevel, targetLevel, skills] of [['5650-4305', 5650, 10, 10, [4305]], ['5016-none', 5016, 10, 10, []], ['6734-none', 6734, 70, 70, []], ['bonus-above', 5016, 10, 15, []], ['at-band-no-bonus', 5016, 10, 5, []]]) {
    const mult = refStrongMultiplier(skills); const bonus = Math.max(0, targetLevel - (seedLevel - 5)); const cropId = seeds.find((s) => s.seedId === seedId)?.cropId ?? null; pushM('manor.harvest_chance_and_yield', 'harvest-items-' + id, { seedId, seedLevel, targetLevel, skillIds: skills, cropId }, { cropId, amount: mult + bonus, multiplier: mult, targetBonus: bonus }, 'integer', ['l2solo-js-manor-data', 'l2solo-js-castle-manor', 'l2solo-data-castle-services']);
  }
  pushM('manor.harvest_chance_and_yield', 'unknown-seed', { seedId: 999999, targetLevel: 10, skillIds: [] }, { item: null }, 'boolean+integer', ['l2solo-js-manor-data']);
  // order and trade: Goal v11 MSD-01 C4 manor accounting target.
  // Public C4/emulator citations only: seed sales credit the castle treasury;
  // crop procurement debits cost + 5% cross-territory commission; projected
  // seed+crop cost is reserved at 06:00; 20:00 settlement transfers 90% of
  // mature crops and refunds unspent reserve; configuration window 20:00-06:00.
  const manorOrderCits = ['lisvus-castle-manor-manager', 'mobius-castle-manor-manager', 'c4-patch-notes-manor-system'];
  const tradeRow = [5016, 5073, 5103, 1864, 1878, 8100, 9000];
  const pushTrade = (id, i, notes) => {
    const v = vec('manor.order_and_trade', id, i, refManorTrade(i), 'integer+state', manorOrderCits, 'reference_formula');
    if (notes) v.notes = notes;
    manorVectors.push(v);
  };
  // Buy (seed sale): player buys seeds; the castle treasury is credited cost.
  for (const [id, i, notes] of [
    ['trade-buy-ok', { action: 'seed', row: tradeRow, amount: 10, quantity: 10, price: 100, rewardType: 0, maxAdena: 2147483647, treasury: 500 }, 'Seed sale credits the castle treasury by cost = amount * price; no commission.'],
    ['trade-buy-over-stock', { action: 'seed', row: tradeRow, amount: 10, quantity: 5, price: 100, rewardType: 0, maxAdena: 2147483647, treasury: 500 }, 'amount > remaining stock: rejected, treasury unchanged.'],
    ['trade-buy-insufficient-adena', { action: 'seed', row: tradeRow, amount: 10, quantity: 10, price: 100, rewardType: 0, maxAdena: 999, treasury: 500 }, 'Cost 1000 exceeds buyer Adena 999: rejected, treasury unchanged.'],
    ['trade-amount-over-50000', { action: 'seed', row: tradeRow, amount: 2147483648, quantity: 2147483648, price: 1, rewardType: 0, maxAdena: 2147483648, treasury: 500 }, 'Amount over i32::MAX (2,147,483,647) with cost <= maxAdena isolates MANOR_MAX_AMOUNT rejection; treasury unchanged.'],
    ['trade-price-over-1000000', { action: 'seed', row: tradeRow, amount: 1, quantity: 1, price: 1000001, rewardType: 0, maxAdena: 2147483647, treasury: 500 }, 'Price over the 1,000,000 configure bound: rejected, treasury unchanged.'],
  ]) pushTrade(id, i, notes);
  // Sell (crop procurement): player sells crops; the castle treasury is debited
  // cost + commission, commission = floor(cost * 5 / 100) only cross-territory.
  for (const [id, i, notes] of [
    ['trade-crop-ok-primary', { action: 'crop', row: tradeRow, amount: 10, quantity: 10, price: 100, rewardType: 1, maxAdena: 2147483647, treasury: 5000, crossTerritory: false, rewardItemPrice: 100 }, 'Same-territory crop procurement: no commission; treasury debited cost 1000.'],
    ['trade-crop-ok-secondary', { action: 'crop', row: tradeRow, amount: 10, quantity: 10, price: 100, rewardType: 2, maxAdena: 2147483647, treasury: 5000, crossTerritory: false, rewardItemPrice: 100 }, 'rewardType 2 selects the secondary reward item.'],
    ['trade-crop-cross-territory-fee', { action: 'crop', row: tradeRow, amount: 10, quantity: 10, price: 100, rewardType: 1, maxAdena: 2147483647, treasury: 5000, crossTerritory: true, rewardItemPrice: 100 }, 'Cross-territory crop sale: 5% commission = 50 debited from seller Adena; castle treasury debited cost 1000.'],
    ['trade-crop-fee-floor-rounding', { action: 'crop', row: tradeRow, amount: 1, quantity: 1, price: 101, rewardType: 1, maxAdena: 2147483647, treasury: 1000, crossTerritory: true, rewardItemPrice: 101 }, 'Fee floor rounding: cost 101 -> floor(101 * 5 / 100) = 5 debited from seller Adena; castle treasury debited cost 101.'],
    ['trade-crop-treasury-covers-cost-without-fee', { action: 'crop', row: tradeRow, amount: 10, quantity: 10, price: 100, rewardType: 1, maxAdena: 2147483647, treasury: 1049, crossTerritory: true, rewardItemPrice: 100 }, 'Cross-territory commission 50 is paid by the seller in Adena, so castle treasury 1049 covers cost 1000 with 49 remaining.'],
    ['trade-crop-insufficient-treasury', { action: 'crop', row: tradeRow, amount: 10, quantity: 10, price: 100, rewardType: 1, maxAdena: 2147483647, treasury: 999, crossTerritory: true, rewardItemPrice: 100 }, 'Insufficient treasury: cost 1000 > treasury 999; rejected with no treasury movement (seller pays 5% commission separately).'],
    ['trade-crop-amount-over-50000', { action: 'crop', row: tradeRow, amount: 2147483648, quantity: 2147483648, price: 100, rewardType: 1, maxAdena: 2147483647, treasury: 10000000, crossTerritory: false, rewardItemPrice: 100 }, 'Sell amount over i32::MAX (2,147,483,647) rejected; treasury unchanged.'],
    ['trade-crop-over-stock', { action: 'crop', row: tradeRow, amount: 10, quantity: 5, price: 100, rewardType: 1, maxAdena: 2147483647, treasury: 5000, crossTerritory: false, rewardItemPrice: 100 }, 'amount > remaining stock: rejected, treasury unchanged.'],
    ['trade-crop-nonpositive-reward', { action: 'crop', row: tradeRow, amount: 1, quantity: 1, price: 100, rewardType: 1, maxAdena: 2147483647, treasury: 1000, crossTerritory: false, rewardItemPrice: 200 }, 'Nonpositive reward: cost 100 / rewardItemPrice 200 -> rewardCount 0 -> rejected, treasury unchanged.'],
    ['trade-crop-bad-reward-type', { action: 'crop', row: tradeRow, amount: 1, quantity: 1, price: 100, rewardType: 3, maxAdena: 2147483647, treasury: 1000, crossTerritory: false, rewardItemPrice: 100 }, 'Crop procurement requires rewardType 1 or 2: rejected; reward fields show the default primary selection of the rejected quote.'],
  ]) pushTrade(id, i, notes);
  for (const [id, i] of [['pending', { now: 1000, starts: 1001, quantity: 10 }], ['active-zero-delete', { now: 1001, starts: 1001, quantity: 0 }], ['active', { now: 1001, starts: 1001, quantity: 10 }]]) pushM('manor.order_and_trade', 'tick-' + id, i, { active: i.starts <= i.now && i.quantity > 0, deleted: i.starts <= i.now && i.quantity === 0, pending: i.starts > i.now }, 'boolean+state', ['l2solo-js-castle-manor']);
  // Reserve projected 06:00 cost (seed purchase + crop procurement) from treasury.
  for (const [id, i, notes] of [
    ['reserve-ok', { treasury: 1000, seedCost: 100, cropCost: 200 }, 'projectedCost 300 <= treasury 1000: reserve 300, treasuryAfter 700.'],
    ['reserve-seed-plus-crop', { treasury: 5000, seedCost: 1200, cropCost: 800 }, 'projectedCost = seedCost + cropCost = 2000; reserve 2000, treasuryAfter 3000.'],
    ['reserve-zero', { treasury: 0, seedCost: 0, cropCost: 0 }, 'projectedCost 0 <= treasury 0: reserve allowed with 0 reserved.'],
    ['reserve-insufficient', { treasury: 100, seedCost: 100, cropCost: 1 }, 'projectedCost 101 > treasury 100: reserve rejected (Option none), no treasury change.'],
  ]) {
    const v = vec('manor.order_and_trade', id, i, refManorReserve(i.treasury, i.seedCost, i.cropCost), 'integer+state', manorOrderCits, 'reference_formula');
    v.notes = notes;
    manorVectors.push(v);
  }
  // 20:00 settlement: 90% mature-crop transfer (10% reduction) and unspent reserve refund.
  for (const [id, i, notes] of [
    ['settlement-90pct-even', { treasury: 1000, reserved: 1000, spent: 1000, matureHarvest: 100 }, '100 mature crops transfer 90 (90%) to the clan warehouse and retain 10; full spend leaves refund 0.'],
    ['settlement-90pct-round-down', { treasury: 1000, reserved: 900, spent: 900, matureHarvest: 101 }, '101 mature crops -> transferred = floor(101 * 90 / 100) = 90, retained 11 (round down).'],
    ['settlement-refund-unspent', { treasury: 500, reserved: 1000, spent: 600, matureHarvest: 100 }, 'Unspent reserve 1000 - 600 = 400 credited back; treasury 500 -> 900.'],
    ['settlement-full-spend', { treasury: 500, reserved: 1000, spent: 1000, matureHarvest: 50 }, 'Full spend 1000 == reserved 1000: refund 0; 50 mature crops -> 45 transferred / 5 retained.'],
    ['settlement-over-reserve', { treasury: 500, reserved: 600, spent: 700, matureHarvest: 100 }, 'Explicit ceiling: spent 700 > reserved 600 -> refund 0 (no negative refund); 100 mature crops -> 90 transferred / 10 retained.'],
    ['settlement-zero', { treasury: 0, reserved: 0, spent: 0, matureHarvest: 0 }, 'Zero settlement: refund 0, treasury 0, transferred 0, retained 0, harvestAfter 0.'],
  ]) {
    const v = vec('manor.order_and_trade', id, i, refManorSettlement(i.treasury, i.reserved, i.spent, i.matureHarvest), 'integer+state', manorOrderCits, 'reference_formula');
    v.notes = notes;
    manorVectors.push(v);
  }
  // Configuration window 20:00-06:00 (day-wrapped), combined with configure bounds.
  const windowConfig = { isCrop: true, quantity: 10, price: 100, rewardType: 1, quota: 9000 };
  for (const [id, nowMs, note] of [
    ['window-2000-allowed', 20 * 3600 * 1000, '20:00 is the inclusive start of the 20:00-06:00 configuration window.'],
    ['window-1959-denied', 19 * 3600 * 1000 + 59 * 60 * 1000, '19:59 is outside 20:00-06:00: denied.'],
    ['window-0559-allowed', 5 * 3600 * 1000 + 59 * 60 * 1000, '05:59 is inside 20:00-06:00: allowed.'],
    ['window-0600-denied', 6 * 3600 * 1000, '06:00 is the exclusive end of the configuration window: denied.'],
    ['window-2006-allowed', 20 * 3600 * 1000 + 6 * 60 * 1000, '20:06 is inside the window; 20:00 anchor vs 20:06 maintenance boundary is an explicit ceiling.'],
    ['window-daywrap-0100-allowed', 25 * 3600 * 1000, 'Day wrap: 01:00 next day (time-of-day 01:00) is inside 20:00-06:00: allowed.'],
    ['window-daywrap-1500-denied', 15 * 3600 * 1000, 'Day wrap control: 15:00 is outside 20:00-06:00: denied.'],
  ]) {
    const inputs = { nowMs, ...windowConfig };
    const windowAllowed = refManorConfigWindowAllowed(nowMs);
    const configured = refManorConfigureAllowed(inputs.isCrop, inputs.quantity, inputs.price, inputs.rewardType, inputs.quota) && windowAllowed;
    const v = vec('manor.order_and_trade', id, inputs, { windowAllowed, configureAllowed: configured }, 'boolean+time', manorOrderCits, 'reference_formula');
    v.notes = note;
    manorVectors.push(v);
  }
  // Daily turnover anchored 20:00 + 6-minute maintenance default (20:06).
  // Existing vector kept byte-identical; expected values are cycle-relative offsets.
  pushM('manor.order_and_trade', 'turnover-daily-boundary', { nowMs: 20 * 3600 * 1000 + 6 * 60 * 1000 + 1000, dayMs: 86400000, boundaryMs: 72360000 }, { turnover: 0, nextTurnover: 86400000 }, 'integer+time', ['l2solo-js-castle-manor']);
  for (const [id, nowMs, note] of [
    ['turnover-maintenance-2000', 20 * 3600 * 1000 + 1000, '20:00:01 is during the 20:00-20:06 maintenance window: cycle-relative previous turnover -86400000 and next 20:06 boundary 0.'],
    ['turnover-2006-exact', 20 * 3600 * 1000 + 6 * 60 * 1000, 'Exact 20:06 boundary: cycle-relative turnover 0 and next turnover 86400000.'],
  ]) {
    const dayMs = 86400000, boundaryMs = 72360000;
    const v = vec('manor.order_and_trade', id, { nowMs, dayMs, boundaryMs }, refManorTurnoverRelative(nowMs, dayMs, boundaryMs), 'integer+time', manorOrderCits, 'reference_formula');
    v.notes = note + ' Daily turnover is anchored at 20:00 with the 6-minute maintenance window (default boundary 20:06); exact 20:00 vs 20:06 deposit/maintenance ordering and fee/reward rounding edges are explicit ceilings. Lean manorBoundaryMs is 72,360,000 ms (20:06) and these expected values are cycle-relative offsets floor((nowMs - boundaryMs) / dayMs) * dayMs (next = turnover + dayMs): maintenance-2000 -> {turnover:-86400000, nextTurnover:0}; 2006-exact -> {turnover:0, nextTurnover:86400000}.';
    manorVectors.push(v);
  }
  // Confirmed C4 treasury/accounting direction (replaces the stale unresolved audit vector).
  pushM('manor.order_and_trade', 'treasury-direction-confirmed', { seedSaleTreasuryDelta: 1, cropProcurementTreasuryDelta: -1 }, { seedSaleTreasuryDelta: 1, cropProcurementTreasuryDelta: -1, commissionPct: 5, matureTransferPct: 90, configWindow: '20:00-06:00', authority: 'confirmed C4 target' }, 'data', manorOrderCits, 'reference_formula');
  // fishing rod and shots
  const rodIds = [6529, 6530, 6531, 6532, 6533, 6534, 7560];
  pushM('fishing.rod_and_shot', 'rod-grades', { rodIds, grades: { 6529: 'none', 6530: 'd', 6531: 'c', 6532: 'b', 6533: 'a', 6534: 's', 7560: 'none' }, itemTemplatesPresent: rodIds.filter((id) => itemIds.has(id)) }, { grades: { 6529: 'none', 6530: 'd', 6531: 'c', 6532: 'b', 6533: 'a', 6534: 's', 7560: 'none' }, missingRodItemTemplates: rodIds.filter((id) => !itemIds.has(id)) }, 'data_census', ['l2solo-js-backpack', 'l2solo-data-items-tree']);
  for (const id of [6529, 6530, 6531, 6532, 6533, 6534, 7560, 7816, 7831, 7815, 7832, 1]) {
    const immune = (id >= 6529 && id <= 6534) || id === 7560 || (id >= 7816 && id <= 7831); pushM('fishing.rod_and_shot', 'enchant-immune-' + id, { itemId: id }, { enchantImmune: immune }, 'boolean', ['l2solo-js-backpack', 'l2solo-rust-c4-rules-core']);
  }
  for (const [id, i] of [['ok', { hasRod: true, rodGrade: 'd', shotGrade: 'd', rodCharged: false }], ['no-rod', { hasRod: false, rodGrade: null, shotGrade: 'd', rodCharged: false }], ['grade-mismatch', { hasRod: true, rodGrade: 'c', shotGrade: 'd', rodCharged: false }], ['already-charged', { hasRod: true, rodGrade: 'd', shotGrade: 'd', rodCharged: true }]]) {
    const ok = i.hasRod && !i.rodCharged && i.rodGrade === i.shotGrade; pushM('fishing.rod_and_shot', 'shot-' + id, i, { consumed: ok, rodCharged: ok, itemRetained: !ok, skillStartedBroadcast: ok }, 'boolean+state', ['l2solo-js-backpack', 'l2solo-js-active-skills-data']);
  }
  pushM('fishing.rod_and_shot', 'shot-skill-catalog', { skillIds: [2181, 2182, 2183, 2184, 2185, 2186] }, { presentInActiveSkills: [2181, 2182, 2183, 2184, 2185, 2186].every((id) => ctx.ACTIVE_SKILL_IDS ? ctx.ACTIVE_SKILL_IDS.has(id) : true), expected: 6 }, 'data_census', ['l2solo-js-active-skills-data']);
  // extractable containers
  const extractable = ctx.readExtractableRows();
  pushM('fishing.extractable_catch', 'csv-census', { source: 'data/ExtractableItems/extractable_items.csv' }, { rows: extractable.length, sample6481: extractable.find((r) => r.selfId === 6481), sample7631: extractable.find((r) => r.selfId === 7631), sample7757: extractable.find((r) => r.selfId === 7757) }, 'data_census', ['l2solo-data-extractable-items', 'l2solo-js-c4-extractable']);
  const rollChances = [10, 20, 30];
  for (const [id, rng] of [['zero', 0.0], ['first-upper-inclusive', 0.10], ['second-lower', 0.11], ['third-boundary-inclusive', 0.60], ['no-match', 0.61], ['max-rng', 0.999]]) {
    const roll = Math.floor(rng * 100); let chanceFrom = 0; let selected = null; for (const [k, chance] of rollChances.entries()) { if (roll >= chanceFrom && roll <= chanceFrom + chance) { selected = k; break; } chanceFrom += chance; } pushM('fishing.extractable_catch', 'roll-' + id, { rng, groupChancesPercent: rollChances }, { roll, selectedIndex: selected, selectedChance: selected === null ? null : rollChances[selected], products: selected === null ? [] : [{ item: 1000 + selected, amount: 1 }] }, 'f64+integer', ['l2solo-js-c4-extractable', 'l2solo-rust-c4-rules-core']);
  }
  // fishing activity (rod/lure/start validation, pump/reel fight state machine, catch & bag limits)
  const fishCits = ['l2solo-data-npcs-tree', 'l2solo-js-backpack', 'l2solo-js-active-skills-data'];
  pushM('fishing.activity', 'activity-skills-and-rods', { skillIds: [1312, 1313, 1314, 1315], rodIds, fishermanNpcIds: [8562, 8579, 8580], lureIds: [6519, 6528, 7610, 7807, 1] }, { activeSkillIds: [1312, 1313, 1314], expertiseSkillId: 1315, activeSkillsInData: [1312, 1313, 1314].every((id) => ctx.ACTIVE_SKILL_IDS.has(id)), rodItemTemplatesPresent: rodIds.filter((id) => itemIds.has(id)).length, missingRodItemTemplates: rodIds.filter((id) => !itemIds.has(id)), fishermanMatch: [true, true, false], lureMatch: [true, true, true, true, false], implemented: true }, 'data_census+boolean', fishCits, 'reference_data_audit');
  for (const [id, inp, exp] of [
    ['ok-d-rod', { isAlive: true, isBusy: false, alreadyFishing: false, inWater: true, rodItemId: 6530, lureItemId: 6519 }, { ok: true, grade: 'd', error: null }],
    ['dead', { isAlive: false, isBusy: false, alreadyFishing: false, inWater: true, rodItemId: 6530, lureItemId: 6519 }, { ok: false, grade: null, error: 'dead' }],
    ['already-fishing', { isAlive: true, isBusy: false, alreadyFishing: true, inWater: true, rodItemId: 6530, lureItemId: 6519 }, { ok: false, grade: null, error: 'already_fishing' }],
    ['busy', { isAlive: true, isBusy: true, alreadyFishing: false, inWater: true, rodItemId: 6530, lureItemId: 6519 }, { ok: false, grade: null, error: 'busy' }],
    ['not-near-water', { isAlive: true, isBusy: false, alreadyFishing: false, inWater: false, rodItemId: 6530, lureItemId: 6519 }, { ok: false, grade: null, error: 'not_near_water' }],
    ['no-rod', { isAlive: true, isBusy: false, alreadyFishing: false, inWater: true, rodItemId: 1, lureItemId: 6519 }, { ok: false, grade: null, error: 'no_rod' }],
    ['no-lure', { isAlive: true, isBusy: false, alreadyFishing: false, inWater: true, rodItemId: 6530, lureItemId: 1 }, { ok: false, grade: null, error: 'no_lure' }],
  ]) pushM('fishing.activity', 'activity-start-' + id, inp, exp, 'boolean+state', fishCits);
  pushM('fishing.activity', 'activity-pump-reel-fight', { fishLevel: 10, shotCharged: true, skillLevel: 1, rodGrade: 'd', catchRng: 0.0 }, {
    maxHp: 60 + 10 * 12,
    pumpRestingDamage: (30 + 8) * 2,
    pumpRestingShotUsed: true,
    reelRestingPenalty: 1,
    reelRestingRegen: Math.max(5, Math.floor((30 + 8) / 3)),
    reelPullingDamage: 30 + 8,
    catchItemId: 6411,
    catchIsExtractable: true,
  }, 'integer+boolean+state', fishCits);
  pushM('fishing.activity', 'activity-catch-and-capacity', {
    levelProbes: [1, 30, 50, 70, 80],
    capacityProbes: [
      { id: 'free-slot-ok', usedSlots: 5, slotLimit: 80, hasExistingStack: false, currentLoad: 100, itemMass: 50, maxLoad: 1000 },
      { id: 'existing-stack-full-slots', usedSlots: 80, slotLimit: 80, hasExistingStack: true, currentLoad: 100, itemMass: 50, maxLoad: 1000 },
      { id: 'full-slots-no-stack', usedSlots: 80, slotLimit: 80, hasExistingStack: false, currentLoad: 100, itemMass: 50, maxLoad: 1000 },
      { id: 'overweight', usedSlots: 5, slotLimit: 80, hasExistingStack: false, currentLoad: 960, itemMass: 50, maxLoad: 1000 },
    ],
  }, {
    maxHps: [72, 420, 660, 900, 1020],
    catchItems: [6411, 6414, 6420, 6426, 6480],
    allExtractable: true,
    capacityResults: [
      { id: 'free-slot-ok', allowed: true },
      { id: 'existing-stack-full-slots', allowed: true },
      { id: 'full-slots-no-stack', allowed: false },
      { id: 'overweight', allowed: false },
    ],
  }, 'integer+boolean', fishCits);
  // diamond exchange
  const diamonds = readRepoJson('data/Items/dimensional_diamond_exchanges.json');
  const diamondCits = ['l2solo-js-diamond-catalog', 'l2solo-js-diamond-exchange', 'l2solo-data-dimensional-diamonds', 'l2solo-data-items-tree'];
  pushM('rift.diamond_exchange', 'diamond-catalog-census', { source: 'data/Items/dimensional_diamond_exchanges.json' }, { npcs: diamonds.npcs.length, npcIds: diamonds.npcs, recipes: diamonds.recipes.length, costs: { 5: diamonds.recipes.filter((r) => r.cost === 5).length, 8: diamonds.recipes.filter((r) => r.cost === 8).length }, item7562Present: itemIds.has(7562), scrollsPresent: diamonds.recipes.map((r) => r.itemId).every((id) => itemIds.has(id)) }, 'data_census', diamondCits);
  for (const [id, i] of [['ok', { nearNpc: true, inCatalog: true, busy: false, diamondsHeld: 5, cost: 5, recipeExists: true, rewardStackable: true, freeSlot: true, currentLoad: 0, deltaMass: 0, maxLoad: 1000 }], ['not-near', { nearNpc: false, inCatalog: true, busy: false, diamondsHeld: 5, cost: 5, recipeExists: true, rewardStackable: true, freeSlot: true, currentLoad: 0, deltaMass: 0, maxLoad: 1000 }], ['busy', { nearNpc: true, inCatalog: true, busy: true, diamondsHeld: 5, cost: 5, recipeExists: true, rewardStackable: true, freeSlot: true, currentLoad: 0, deltaMass: 0, maxLoad: 1000 }], ['insufficient-diamonds', { nearNpc: true, inCatalog: true, busy: false, diamondsHeld: 4, cost: 5, recipeExists: true, rewardStackable: true, freeSlot: true, currentLoad: 0, deltaMass: 0, maxLoad: 1000 }], ['overweight', { nearNpc: true, inCatalog: true, busy: false, diamondsHeld: 5, cost: 5, recipeExists: true, rewardStackable: false, freeSlot: true, currentLoad: 995, deltaMass: 10, maxLoad: 1000 }], ['no-free-slot', { nearNpc: true, inCatalog: true, busy: false, diamondsHeld: 5, cost: 5, recipeExists: true, rewardStackable: false, freeSlot: false, currentLoad: 0, deltaMass: 0, maxLoad: 1000 }]]) {
    const ok = i.nearNpc && i.inCatalog && !i.busy && i.diamondsHeld >= i.cost && i.recipeExists && (i.rewardStackable || i.freeSlot) && i.currentLoad + Math.max(0, i.deltaMass) <= i.maxLoad; pushM('rift.diamond_exchange', 'exchange-' + id, i, { ok, diamondsAfter: ok ? i.diamondsHeld - i.cost : i.diamondsHeld, scrollsAfter: ok ? 1 : 0, scrollMass: 0 }, 'integer+boolean', diamondCits);
  }
  const diamondCosts = diamonds.recipes.map((r) => r.cost);
  pushM('rift.diamond_exchange', 'conservation', { cases: diamonds.recipes.map((r) => ({ itemId: r.itemId, cost: r.cost, diamondsBefore: 8, diamondsAfter: 8 - r.cost, scrollsBefore: 0, scrollsAfter: 1 })) }, { allConserved: diamonds.recipes.every((r) => r.cost === 5 || r.cost === 8), noNegativeDiamonds: diamondCosts.every((c) => 8 - c >= 0), rewardCount: 1 }, 'integer', diamondCits);
  const riftCits = ['l2solo-rust-quest-second-prof', 'l2solo-js-datacache'];
  pushM('rift.passage_access', 'rift-brackets-and-npcs', { postNpcIds: [8488, 8489, 8490, 8491, 8492, 8493], keeperIds: [8494, 8507, 8508] }, {
    implemented: true,
    dimensionFragmentId: 7079,
    minPartySize: 2,
    passageMinLevel: 20,
    standardRooms: 8,
    bossRoomIndex: 8,
    brackets: [
      { slug: 'recruit', postNpcId: 8488, minLevel: 20, maxLevel: 39, fragmentCost: 21, bossNpcId: 10333 },
      { slug: 'soldier', postNpcId: 8489, minLevel: 30, maxLevel: 49, fragmentCost: 24, bossNpcId: 10334 },
      { slug: 'officer', postNpcId: 8490, minLevel: 40, maxLevel: 59, fragmentCost: 27, bossNpcId: 10335 },
      { slug: 'captain', postNpcId: 8491, minLevel: 50, maxLevel: 69, fragmentCost: 30, bossNpcId: 10336 },
      { slug: 'commander', postNpcId: 8492, minLevel: 60, maxLevel: 79, fragmentCost: 33, bossNpcId: 10337 },
      { slug: 'hero', postNpcId: 8493, minLevel: 70, maxLevel: 80, fragmentCost: 36, bossNpcId: 10338 },
    ],
    keeperMatch: [true, true, false],
    q635Registered: true,
  }, 'data_census+integer+boolean', riftCits, 'reference_data_audit');
  for (const [id, inp, exp] of [
    ['passage-ok', { level: 20, fragmentsHeld: 1 }, { ok: true }],
    ['passage-level-19', { level: 19, fragmentsHeld: 10 }, { ok: false }],
    ['passage-no-fragments', { level: 40, fragmentsHeld: 0 }, { ok: false }],
  ]) pushM('rift.passage_access', id, inp, exp, 'boolean', riftCits);
  for (const [id, inp, exp] of [
    ['entry-ok-recruit', { bracket: 'recruit', isInParty: true, isLeader: true, alreadyInRift: false, memberLevels: [25, 30], allAlive: true, fragmentsHeld: 21 }, { ok: true, cost: 21, error: null }],
    ['entry-not-in-party', { bracket: 'recruit', isInParty: false, isLeader: true, alreadyInRift: false, memberLevels: [25, 30], allAlive: true, fragmentsHeld: 21 }, { ok: false, cost: null, error: 'not_in_party' }],
    ['entry-too-small', { bracket: 'recruit', isInParty: true, isLeader: true, alreadyInRift: false, memberLevels: [25], allAlive: true, fragmentsHeld: 21 }, { ok: false, cost: null, error: 'party_too_small' }],
    ['entry-not-leader', { bracket: 'recruit', isInParty: true, isLeader: false, alreadyInRift: false, memberLevels: [25, 30], allAlive: true, fragmentsHeld: 21 }, { ok: false, cost: null, error: 'not_party_leader' }],
    ['entry-already-in-rift', { bracket: 'recruit', isInParty: true, isLeader: true, alreadyInRift: true, memberLevels: [25, 30], allAlive: true, fragmentsHeld: 21 }, { ok: false, cost: null, error: 'already_in_rift' }],
    ['entry-member-dead', { bracket: 'recruit', isInParty: true, isLeader: true, alreadyInRift: false, memberLevels: [25, 30], allAlive: false, fragmentsHeld: 21 }, { ok: false, cost: null, error: 'member_dead' }],
    ['entry-level-out', { bracket: 'recruit', isInParty: true, isLeader: true, alreadyInRift: false, memberLevels: [25, 45], allAlive: true, fragmentsHeld: 21 }, { ok: false, cost: null, error: 'level_out_of_range' }],
    ['entry-low-fragments', { bracket: 'hero', isInParty: true, isLeader: true, alreadyInRift: false, memberLevels: [75, 78], allAlive: true, fragmentsHeld: 35 }, { ok: false, cost: null, error: 'insufficient_fragments' }],
  ]) pushM('rift.passage_access', id, inp, exp, 'boolean+integer+state', riftCits);
  pushM('rift.passage_access', 'room-jump-and-rotation', { bracket: 'commander', partyId: 7, nowMs: 1000, initialRng: 0.0, bossRng: 0.1, normalRng: 0.9 }, {
    initialRoom: 0,
    firstChangeIsBoss: true,
    firstChangeRoom: 8,
    secondChangeRejected: true,
    rotationsBeforeExpiry: 4,
    expiredOnFifthTick: true,
  }, 'integer+boolean+state', riftCits);
  for (const [id, inp, exp] of [
    ['entry-member-insufficient', { bracket: 'recruit', isInParty: true, isLeader: true, alreadyInRift: false, memberLevels: [25, 30], allAlive: true, fragmentsHeld: 21, memberFragments: [21, 20] }, { ok: false, cost: null, error: 'insufficient_fragments' }],
    ['entry-all-rooms-occupied', { bracket: 'recruit', isInParty: true, isLeader: true, alreadyInRift: false, memberLevels: [25, 30], allAlive: true, fragmentsHeld: 21, occupiedMask: 255 }, { ok: false, cost: null, error: 'all_rooms_occupied' }],
  ]) pushM('rift.passage_access', id, inp, exp, 'boolean+integer+state', riftCits);
  pushM('rift.passage_access', 'gatekeeper-ids', { ids: [12900, 12901, 12909, 12954, 12955] }, { gatekeeperMatch: [false, true, true, true, false] }, 'data_census+boolean', riftCits);
  pushM('rift.passage_access', 'room-jump-boss-chance-boundary', { bracket: 'commander', partyId: 8, nowMs: 1000, initialRng: 0.0, bossRng: 0.2, normalRng: 0.5 }, {
    initialRoom: 0,
    firstChangeIsBoss: false,
    firstChangeRoom: 4,
    secondChangeRejected: true,
    rotationsBeforeExpiry: 4,
    expiredOnFifthTick: true,
  }, 'integer+boolean+state', riftCits);
  addFile('manor-fishing-rift.json', makeFile(['manor.seed_catalog', 'manor.sow_chance', 'manor.harvest_chance_and_yield', 'manor.order_and_trade', 'fishing.rod_and_shot', 'fishing.extractable_catch', 'fishing.activity', 'rift.diamond_exchange', 'rift.passage_access'], { generator: 'verification/c4/gen-oracle-vectors.mjs', referenceCommit: ctx.JS_REF_COMMIT, methods: ['reference_formula', 'reference_data_comparison'], citationIds: [] }, manorVectors, { references: { note: 'Goal v11 MSD-01: manor.order_and_trade vectors encode the C4 accounting target: seed sales credit the castle treasury; projected seed+crop cost is reserved/debited at 06:00; 20:00 settlement transfers 90% of mature crops to the clan warehouse (10% reduction) and refunds unspent reserved funds; 5% commission on cross-territory crop procurement; configuration window 20:00-06:00; daily turnover anchored at 20:00 with a 6-minute maintenance window (default 20:06). Explicit ceilings: exact 20:00 vs 20:06 deposit/maintenance ordering, config-window boundary enforcement and fee/reward rounding edges; pre-cutover JS per-sale/no-fee/100%-harvest is a labelled L2Solo policy fallback (A10-13), not the C4 target. Canonical manor sow keeps the C4 per-level band penalty (base 90/20, -5 per target level outside seed +/-5 and beyond |player-target|-5, floor 1%; issue 211); pre-cutover JS flat -5 values are annotated as stale and Lisvus flat -5 is a recorded divergence. Manor/fishing/rift runtimes are unwired (issue 348).' } }));
}

const SEVEN_MIN = 60000;
const SEVEN_DAY = 24 * 60 * SEVEN_MIN;
const SEVEN_WEEK = 7 * SEVEN_DAY;
const SEVEN_STONES = [6360, 6361, 6362];
const SEVEN_VALUES = [3, 5, 10];
const SEVEN_LEVELS = [31, 42, 53, 64, 99];
const SEVEN_POINTS = [60, 70, 100, 120, 150];
const SEVEN_FEES = [2700, 4500, 9000, 13500, 18000];
function refSevenCfg(o = {}) {
  const accelerated = (o.phaseMinutes || 0) * SEVEN_MIN;
  return { enabled: o.enabled !== false, castleRules: o.castleRules !== false, restrictDungeons: o.restrictDungeons !== false, hour: o.changeHour ?? 18, fee: o.dawnFee ?? 50000, limit: o.maxContribution ?? 1000000, minimum: o.festivalMinPlayers ?? 5, accelerated, phaseMinutes: o.phaseMinutes || 0 };
}
function refSevenPause(cfg) { return cfg.accelerated ? Math.min(15 * SEVEN_MIN, Math.floor(cfg.accelerated / 20)) : 15 * SEVEN_MIN; }
function refSevenMondayUtc(now, hour) {
  const d = new Date(now);
  const day = d.getUTCDay();
  const addDays = -((day + 6) % 7);
  const start = Date.UTC(d.getUTCFullYear(), d.getUTCMonth(), d.getUTCDate() + addDays, hour, 0, 0, 0);
  return start > now ? start - SEVEN_WEEK : start;
}
function refSevenNextWeek(start, cfg) {
  if (cfg.accelerated) return start + cfg.accelerated;
  const d = new Date(start);
  return Date.UTC(d.getUTCFullYear(), d.getUTCMonth(), d.getUTCDate() + 7, cfg.hour, 0, 0, 0);
}
function refSevenInitial(now, cfg) {
  const start = cfg.accelerated ? now : refSevenMondayUtc(now, cfg.hour);
  return { cycle: 1, period: 0, start, next: start + refSevenPause(cfg), winner: 0, owners: [0, 0, 0, 0], players: {}, records: {}, pots: {}, certificates: {}, runs: {} };
}
function refSevenStandings(state) {
  const blank = () => ({ members: 0, votes: [0, 0, 0, 0], raw: 0, festival: 0 });
  const teams = [null, blank(), blank()];
  for (const p of Object.values(state.players || {})) {
    if (!p.side) continue;
    const team = teams[p.side]; team.members++; team.votes[p.seal]++; team.raw += p.contribution;
  }
  for (const [index, record] of Object.entries(state.records || {})) teams[record.side].festival += SEVEN_POINTS[Number(index)];
  const rawDenom = teams[1].raw + teams[2].raw || 1;
  for (const team of teams.slice(1)) {
    team.stones = Math.floor(500 * team.raw / rawDenom);
    team.total = team.stones + team.festival;
    const voted = team.votes[1] + team.votes[2] + team.votes[3];
    team.percent = team.votes.map((n, seal) => seal === 0 ? 0 : Math.floor(100 * n / (voted || 1)));
  }
  const score1 = 500 * teams[1].raw + teams[1].festival * rawDenom;
  const score2 = 500 * teams[2].raw + teams[2].festival * rawDenom;
  const winner = score1 === score2 ? 0 : score1 > score2 ? 1 : 2;
  const owners = (state.owners || [0, 0, 0, 0]).map((old, seal) => {
    if (!seal || !winner) return 0;
    const wt = teams[winner];
    const voted = wt.votes[1] + wt.votes[2] + wt.votes[3];
    const threshold = old === winner ? 10 : 35;
    return voted > 0 && wt.votes[seal] * 100 >= threshold * voted ? winner : 0;
  });
  return { teams, winner, owners };
}
function refSevenAdvance(state, now, cfg) {
  const s = JSON.parse(JSON.stringify(state));
  while (now >= s.next) {
    if (s.period === 0 || s.period === 2) { s.period++; s.next = refSevenNextWeek(s.start, cfg); continue; }
    s.start = s.next; s.next += refSevenPause(cfg);
    if (s.period === 1) {
      const { winner, owners } = refSevenStandings(s);
      Object.assign(s, { period: 2, winner, previousOwners: [...s.owners], owners, runs: {} });
      for (const [index, record] of Object.entries(s.records || {})) {
        if (record.side !== winner) continue;
        const share = Math.floor((s.pots[index] || 0) / record.members.length);
        for (const id of record.members) if (s.players[id]) s.players[id].bonus = (s.players[id].bonus || 0) + share;
        s.pots[index] -= share * record.members.length;
      }
    } else {
      const players = {};
      for (const [id, p] of Object.entries(s.players || {})) if (p.credit || p.bonus) players[id] = { credit: p.credit, count: p.count || 0, bonus: p.bonus || 0 };
      Object.assign(s, { period: 0, cycle: s.cycle + 1, winner: 0, players, records: {}, best: {}, certificates: {} });
      delete s.previousOwners;
    }
  }
  return s;
}
function refSevenControls(state, seal) { return state.period === 3 && !!state.winner && state.owners[seal] === state.winner; }
function refSevenAccessible(state, id, seal) {
  const side = state.players?.[id]?.side;
  if (!side) return false;
  if (state.period !== 3) return true;
  return !state.winner || (side === state.winner && refSevenControls(state, seal));
}
function refSevenJoin(state, cfg, id, side, seal, o = {}) {
  const players = JSON.parse(JSON.stringify(state.players || {}));
  if (!(state.period === 1 && !players[id]?.side && [1, 2].includes(side) && [1, 2, 3].includes(seal))) return { ok: false, code: 'invalid_join' };
  if (!((o.rank ?? 0) >= 1)) return { ok: false, code: 'rank_too_low' };
  const take = [];
  if (cfg.castleRules && (o.rank ?? 0) >= 2) {
    if (o.castle && side !== 2) return { ok: false, code: 'castle_must_join_dawn' };
    if (!o.castle && side === 2 && cfg.fee) take.push(o.certificate ? [6388, 1] : [57, cfg.fee]);
  }
  players[id] = { credit: 0, ...(players[id] || {}), side, seal, contribution: 0 };
  return { ok: true, code: null, take, player: players[id] };
}
function refSevenAmount(n) { return Number.isSafeInteger(n) && n > 0 && n <= 2147483647; }
function refSevenExchange(state, cfg, id, side, action, item, count) {
  const p = state.players?.[id];
  if (!(p?.side === side && !!side)) return { ok: false, code: 'not_registered_side' };
  const won = state.period === 3 && state.winner === side;
  const copy = JSON.parse(JSON.stringify(p));
  if (action === 'claim') {
    if (!won) return { ok: false, code: 'not_winner' };
    const award = copy.credit + (copy.bonus || 0);
    if (!refSevenAmount(award)) return { ok: false, code: 'invalid_award' };
    copy.credit = 0; copy.bonus = 0; copy.count = 0;
    return { ok: true, code: null, give: [[5575, award]], player: copy };
  }
  const vi = SEVEN_STONES.indexOf(item);
  if (vi < 0) return { ok: false, code: 'unknown_stone' };
  if (!refSevenAmount(count)) return { ok: false, code: 'invalid_amount' };
  const value = SEVEN_VALUES[vi];
  const reward = value * count;
  if (!refSevenAmount(reward)) return { ok: false, code: 'overflow' };
  if (action === 'convert') { if (!won) return { ok: false, code: 'not_winner' }; return { ok: true, code: null, take: [[item, count]], give: [[5575, reward]], player: copy }; }
  if (!(action === 'contribute' && state.period === 1)) return { ok: false, code: 'wrong_period' };
  if (copy.contribution + reward > cfg.limit) return { ok: false, code: 'contribution_limit' };
  copy.count = (copy.count || 0) + count; copy.contribution += reward; copy.credit = copy.credit + reward;
  if (!refSevenAmount(copy.credit)) return { ok: false, code: 'credit_overflow' };
  return { ok: true, code: null, take: [[item, count]], player: copy };
}
function refSevenCanIssue(state, cfg, siegeActive, castleId) {
  if (!(state?.period === 1 && cfg.castleRules && !siegeActive)) return false;
  return ((state.certificates?.[castleId] || 0) + 10) <= 300;
}
function refSevenFestivalWindow(now, state, cfg, bracket) {
  const unit = cfg.accelerated ? Math.min(60000, Math.floor(cfg.accelerated / 80)) : 60000;
  const opening = state.start + refSevenPause(cfg);
  const start = opening + Math.floor((now - opening) / (38 * unit)) * 38 * unit + 20 * unit;
  const end = start + 18 * unit;
  return { unit, opening, start, end, eligible: end <= state.next && start > now };
}
function refSevenStrife(state) { return refSevenControls(state, 3) ? state.winner : 0; }
function refSevenTaxLimit(strife) { return [15, 5, 25][strife] ?? 15; }
function refSevenDoorDamage(damage, strife) { if (strife === 2) return Math.max(1, Math.round(damage / 1.1)); if (strife === 1) return Math.max(1, Math.round(damage / 0.8)); return Math.max(1, Math.round(damage)); }

function buildD67SevenSigns(ctx) {
  const { vec, makeFile, addFile, readRepoJson } = ctx;
  const ss = readRepoJson('data/World/c4_seven_signs.json');
  const vectors = [];
  const push = (rule, id, inputs, expected, arithmetic, cits, method = 'reference_formula') => vectors.push(vec(rule, id, inputs, expected, arithmetic, cits, method));
  const cits = ['l2solo-js-seven-signs', 'l2solo-js-seven-signs-rules', 'l2solo-js-seven-signs-status', 'l2solo-js-seven-signs-dialog', 'l2solo-js-seven-signs-festival', 'l2solo-js-seven-signs-mammon', 'l2solo-js-seven-signs-catalog', 'l2solo-js-seven-signs-world', 'l2solo-data-seven-signs', 'l2solo-js-castle-services', 'l2solo-js-castle-finance', 'l2solo-js-die'];
  // cycle periods and transitions
  const accel = refSevenCfg({ phaseMinutes: 10, changeHour: 18 });
  push('seven_signs.cycle_periods', 'initial-accelerated', { now: 0, phaseMinutes: 10 }, refSevenInitial(0, accel), 'integer+state', ['l2solo-js-seven-signs-rules', 'l2solo-js-seven-signs']);
  const init = refSevenInitial(0, accel);
  init.players = { 1: { side: 1, seal: 1, contribution: 100, credit: 100, bonus: 0, count: 1 }, 2: { side: 2, seal: 2, contribution: 50, credit: 50, bonus: 0, count: 1 }, 3: { side: 1, seal: 1, contribution: 0, credit: 0, bonus: 0, count: 0 } };
  init.records = { 0: { side: 1, members: [1, 3], score: 60 } }; init.pots = { 0: 2700 };
  for (const at of [30000, 600000, 630000, 1200000, 1230000]) {
    push('seven_signs.cycle_periods', 'advance-accelerated-' + at, { now: at, phaseMinutes: 10, initial: init }, refSevenAdvance(init, at, accel), 'integer+state', ['l2solo-js-seven-signs-rules', 'l2solo-js-seven-signs']);
  }
  push('seven_signs.cycle_periods', 'normal-monday-start', { now: Date.UTC(2026, 11, 16, 12, 0, 0), changeHour: 18 }, refSevenInitial(Date.UTC(2026, 11, 16, 12, 0, 0), refSevenCfg({ changeHour: 18 })), 'integer+time', ['l2solo-js-seven-signs-rules', 'l2solo-js-game-time']);
  push('seven_signs.cycle_periods', 'pause-normal', { phaseMinutes: 0 }, { pauseMs: refSevenPause(refSevenCfg({})) }, 'integer', ['l2solo-js-seven-signs-rules']);
  push('seven_signs.cycle_periods', 'pause-accelerated-10', { phaseMinutes: 10 }, { pauseMs: refSevenPause(accel), weekMs: accel.accelerated }, 'integer', ['l2solo-js-seven-signs-rules']);
  for (const [id, i] of [['monday-start-utc', { now: Date.UTC(2026, 11, 16, 12, 0, 0), hour: 18 }], ['monday-after-cutover', { now: Date.UTC(2026, 11, 16, 19, 0, 0), hour: 18 }], ['sunday-before-cutover', { now: Date.UTC(2026, 11, 20, 12, 0, 0), hour: 18 }]]) push('seven_signs.cycle_periods', 'monday-utc-' + id, i, { monday: refSevenMondayUtc(i.now, i.hour), timezone: 'UTC', localServerTimeDivergence: 'pre-cutover JS uses host local time (R-D6-5)' }, 'integer+time', ['l2solo-js-seven-signs-rules', 'l2solo-js-game-time']);
  // standings and seals
  const standingCases = [
    ['zero-zero', { players: {}, records: {}, owners: [0, 0, 0, 0] }],
    ['one-one', { players: { 1: { side: 1, seal: 1, contribution: 1 }, 2: { side: 2, seal: 2, contribution: 1 } }, records: {}, owners: [0, 0, 0, 0] }],
    ['one-two', { players: { 1: { side: 1, seal: 1, contribution: 1 }, 2: { side: 2, seal: 2, contribution: 2 } }, records: {}, owners: [0, 0, 0, 0] }],
    ['two-one', { players: { 1: { side: 1, seal: 1, contribution: 2 }, 2: { side: 2, seal: 2, contribution: 1 } }, records: {}, owners: [0, 0, 0, 0] }],
    ['one-three', { players: { 1: { side: 1, seal: 1, contribution: 1 }, 2: { side: 2, seal: 2, contribution: 3 } }, records: {}, owners: [0, 0, 0, 0] }],
    ['three-six', { players: { 1: { side: 1, seal: 1, contribution: 3 }, 2: { side: 2, seal: 2, contribution: 6 } }, records: {}, owners: [0, 0, 0, 0] }],
    ['festival-adds-100', { players: { 1: { side: 1, seal: 1, contribution: 1 }, 2: { side: 2, seal: 2, contribution: 1 } }, records: { 2: { side: 1, members: [1], score: 100 } }, owners: [0, 0, 0, 0] }],
    ['draw-no-owners', { players: { 1: { side: 1, seal: 1, contribution: 1 }, 2: { side: 2, seal: 2, contribution: 1 } }, records: {}, owners: [0, 1, 1, 1] }],
    ['retain-10', { players: { 1: { side: 2, seal: 1, contribution: 9 }, 2: { side: 2, seal: 2, contribution: 1 }, 3: { side: 1, seal: 1, contribution: 1 } }, records: {}, owners: [0, 2, 0, 0] }],
    ['retain-9-loses', { players: { 1: { side: 2, seal: 1, contribution: 8 }, 2: { side: 2, seal: 2, contribution: 1 }, 3: { side: 1, seal: 1, contribution: 1 } }, records: {}, owners: [0, 2, 0, 0] }],
    ['change-35', { players: { 1: { side: 2, seal: 1, contribution: 34 }, 2: { side: 2, seal: 2, contribution: 1 }, 3: { side: 2, seal: 2, contribution: 1 }, 4: { side: 1, seal: 2, contribution: 3 } }, records: {}, owners: [0, 1, 0, 0] }],
    ['change-34-fails', { players: { 1: { side: 2, seal: 1, contribution: 33 }, 2: { side: 2, seal: 2, contribution: 1 }, 3: { side: 2, seal: 2, contribution: 1 }, 4: { side: 1, seal: 2, contribution: 3 } }, records: {}, owners: [0, 1, 0, 0] }],
  ];
  standingCases.forEach(([id, i]) => push('seven_signs.standings_and_seals', 'standings-' + id, { players: i.players, records: i.records, owners: i.owners }, refSevenStandings({ players: i.players, records: i.records, owners: i.owners }), 'integer+rational', ['l2solo-js-seven-signs-rules', 'l2solo-js-seven-signs-status']));
  push('seven_signs.standings_and_seals', 'stone-values', { stones: SEVEN_STONES, values: SEVEN_VALUES }, { 6360: 3, 6361: 5, 6362: 10 }, 'data', cits);
  // faction join
  const joinBase = { state: { period: 1, players: {} }, cfg: refSevenCfg({ castleRules: true, dawnFee: 50000 }), id: 1, side: 2, seal: 1, rank: 2, castle: false, certificate: false };
  const joinCases = [
    ['ok-noncastle-dawn-fee', {}],
    ['ok-certificate', { certificate: true }],
    ['wrong-period', { state: { period: 2, players: {} } }],
    ['already-joined', { state: { period: 1, players: { 1: { side: 1, seal: 1 } } } }],
    ['invalid-side', { side: 3 }],
    ['invalid-seal', { seal: 4 }],
    ['rank-zero', { rank: 0 }],
    ['castle-dusk-refused', { castle: true, side: 1 }],
    ['castle-dawn-ok', { castle: true, side: 2 }],
    ['noncastle-dusk-ok', { side: 1 }],
    ['rank-one-no-fee', { rank: 1 }],
    ['castle-rules-off', { cfg: refSevenCfg({ castleRules: false, dawnFee: 50000 }), castle: true, side: 1 }],
    ['dawn-fee-zero', { cfg: refSevenCfg({ castleRules: true, dawnFee: 0 }) }],
  ];
  joinCases.forEach(([id, over]) => { const i = { ...joinBase, ...over }; push('seven_signs.faction_join', 'join-' + id, { period: i.state.period, side: i.side, seal: i.seal, rank: i.rank, castle: i.castle, certificate: i.certificate, castleRules: i.cfg.castleRules, dawnFee: i.cfg.fee, existingSide: i.state.players[1]?.side || 0 }, refSevenJoin(i.state, i.cfg, i.id, i.side, i.seal, i), 'boolean+state', ['l2solo-js-seven-signs-rules', 'l2solo-js-seven-signs-dialog']); });
  push('seven_signs.faction_join', 'castle-clan-alliance-eligibility', { ownerClanId: 9, allyId: 4, actorClanId: 7, actorAllyId: 4, rank: 2 }, { castleClan: true, mustJoinDawn: true }, 'boolean+state', ['l2solo-js-seven-signs-dialog', 'l2solo-js-clan-alliance-rules']);
  // contribution / exchange / claim / cash
  const exBase = { state: { period: 1, winner: 0, players: { 1: { side: 1, seal: 1, contribution: 0, credit: 0, bonus: 0, count: 0 } } }, cfg: refSevenCfg({}), id: 1, side: 1, action: 'contribute', item: 6362, count: 5 };
  const exCases = [
    ['contribute-red-5', {}],
    ['contribute-limit-exact', { state: { period: 1, winner: 0, players: { 1: { side: 1, seal: 1, contribution: 999950, credit: 999950, bonus: 0, count: 0 } } }, item: 6362, count: 5 }],
    ['contribute-limit-over', { state: { period: 1, winner: 0, players: { 1: { side: 1, seal: 1, contribution: 999951, credit: 999951, bonus: 0, count: 0 } } }, item: 6362, count: 5 }],
    ['contribute-wrong-period', { state: { period: 2, winner: 0, players: { 1: { side: 1, seal: 1, contribution: 0, credit: 0, bonus: 0, count: 0 } } } }],
    ['contribute-zero-count', { count: 0 }],
    ['contribute-negative-count', { count: -1 }],
    ['contribute-over-i32', { count: 2147483648 }],
    ['contribute-unknown-item', { item: 6363, count: 5 }],
    ['contribute-credit-overflow', { state: { period: 1, winner: 0, players: { 1: { side: 1, seal: 1, contribution: 0, credit: 2147483647, bonus: 0, count: 0 } } }, item: 6362, count: 5 }],
    ['convert-winner', { state: { period: 3, winner: 1, players: { 1: { side: 1, seal: 1, contribution: 0, credit: 0, bonus: 0, count: 0 } } }, action: 'convert' }],
    ['convert-loser', { state: { period: 3, winner: 2, players: { 1: { side: 1, seal: 1, contribution: 0, credit: 0, bonus: 0, count: 0 } } }, action: 'convert' }],
    ['convert-in-compete', { action: 'convert' }],
    ['claim-winner', { state: { period: 3, winner: 1, players: { 1: { side: 1, seal: 1, contribution: 900, credit: 900, bonus: 300, count: 3 } } }, action: 'claim' }],
    ['claim-loser', { state: { period: 3, winner: 2, players: { 1: { side: 1, seal: 1, contribution: 900, credit: 900, bonus: 300, count: 3 } } }, action: 'claim' }],
    ['claim-wrong-period', { state: { period: 2, winner: 1, players: { 1: { side: 1, seal: 1, contribution: 900, credit: 900, bonus: 300, count: 3 } } }, action: 'claim' }],
    ['claim-zero-credit', { state: { period: 3, winner: 1, players: { 1: { side: 1, seal: 1, contribution: 0, credit: 0, bonus: 0, count: 0 } } }, action: 'claim' }],
    ['claim-player-side-mismatch', { state: { period: 3, winner: 1, players: { 1: { side: 2, seal: 1, contribution: 900, credit: 900, bonus: 300, count: 3 } } }, action: 'claim' }],
    ['wrong-side', { side: 2 }],
    ['missing-side', { side: 0 }],
  ];
  exCases.forEach(([id, over]) => { const i = { ...exBase, ...over }; const state = i.state || exBase.state; push('seven_signs.contribution_exchange', 'exchange-' + id, { period: state.period, winner: state.winner, side: i.side, playerSide: state.players[1]?.side ?? 0, action: i.action, item: i.item, count: i.count, contribution: state.players[1]?.contribution ?? null, credit: state.players[1]?.credit ?? null, bonus: state.players[1]?.bonus ?? null, limit: i.cfg.limit }, refSevenExchange(state, i.cfg, i.id, i.side, i.action, i.item, i.count), 'integer+state', ['l2solo-js-seven-signs-rules', 'l2solo-js-seven-signs-dialog']); });
  for (const [id, i] of [['cash-open-1', { period: 2, count: 1 }], ['cash-open-100', { period: 3, count: 100 }], ['cash-closed', { period: 1, count: 1 }], ['cash-zero', { period: 2, count: 0 }], ['cash-over-i32', { period: 2, count: 2147483648 }]]) push('seven_signs.claim_and_cash', 'cash-' + id, i, { open: i.period === 2 || i.period === 3, allowed: (i.period === 2 || i.period === 3) && refSevenAmount(i.count), take: [5575, i.count], give: [57, i.count], rate: '1:1' }, 'integer+state', ['l2solo-js-seven-signs-rules', 'l2solo-js-seven-signs-dialog']);
  push('seven_signs.claim_and_cash', 'unclaimed-credit-carry', { players: { 1: { credit: 900, bonus: 0, count: 3, side: 1, seal: 1 }, 2: { credit: 0, bonus: 0, count: 0, side: 2, seal: 2 } } }, { retained: { 1: { credit: 900, count: 3, bonus: 0 } }, dropped: true }, 'integer+state', ['l2solo-js-seven-signs-rules']);
  // dungeon access
  for (const [id, i] of [['no-side', { period: 1, winner: 0, owners: [0, 0, 0, 0], side: 0, seal: 1 }], ['compete', { period: 1, winner: 0, owners: [0, 0, 0, 0], side: 1, seal: 1 }], ['results', { period: 2, winner: 0, owners: [0, 0, 0, 0], side: 1, seal: 1 }], ['validate-draw', { period: 3, winner: 0, owners: [0, 0, 0, 0], side: 1, seal: 1 }], ['validate-winner-controls', { period: 3, winner: 2, owners: [0, 2, 0, 0], side: 2, seal: 1 }], ['validate-winner-no-control', { period: 3, winner: 2, owners: [0, 0, 2, 0], side: 2, seal: 1 }], ['validate-loser', { period: 3, winner: 2, owners: [0, 2, 0, 0], side: 1, seal: 1 }]]) {
    const state = { period: i.period, winner: i.winner, owners: i.owners, players: i.side ? { 1: { side: i.side } } : {} }; push('seven_signs.dungeon_access', 'access-' + id, { period: i.period, winner: i.winner, owners: i.owners, side: i.side, seal: i.seal }, { accessible: refSevenAccessible(state, 1, i.seal), controls: refSevenControls(state, i.seal) }, 'boolean+state', ['l2solo-js-seven-signs-rules', 'l2solo-js-seven-signs']);
  }
  push('seven_signs.dungeon_access', 'npc-can-use-matrix', { npcs: { 8092: 'always', 8112: 'exit', 8111: 'entrance-avarice-winner', 8113: 'merchant-avarice-winner', 8126: 'smith-gnosis-winner', 8093: 'bless-curse', 8094: 'bless-curse' } }, { matrix: { 8092: 'always', 8112: 'exit', 8111: 'winner + controls(AVARICE)', 8113: 'winner + controls(AVARICE)', 8126: 'winner + controls(GNOSIS)', 8093: 'loser curse', 8094: 'winner blessing' } }, 'data', ['l2solo-js-seven-signs-dialog', 'l2solo-js-seven-signs-world']);
  // festival round
  push('seven_signs.festival_round', 'brackets', { levels: SEVEN_LEVELS, points: SEVEN_POINTS, fees: SEVEN_FEES }, { levels: SEVEN_LEVELS, points: SEVEN_POINTS, fees: SEVEN_FEES, stoneCounts: { bracket0: { blue: 900, green: 540, red: 270 }, bracket1: { blue: 1500, green: 900, red: 450 }, bracket2: { blue: 3000, green: 1800, red: 900 }, bracket3: { blue: 4500, green: 2700, red: 1350 }, bracket4: { blue: 6000, green: 3600, red: 1800 } } }, 'data', ['l2solo-js-seven-signs-festival', 'l2solo-js-seven-signs-rules', 'l2solo-data-seven-signs']);
  for (const [id, now, phaseMinutes, bracket] of [['normal', 0, 0, 0], ['accelerated', 0, 10, 0], ['normal-mid', 100000, 0, 0], ['accelerated-mid', 100000, 10, 1]]) {
    const cfg = refSevenCfg({ phaseMinutes }); const state = refSevenInitial(0, cfg); push('seven_signs.festival_round', 'window-' + id, { now, phaseMinutes, bracket, state }, refSevenFestivalWindow(now, state, cfg, bracket), 'integer+time', ['l2solo-js-seven-signs-festival', 'l2solo-js-seven-signs-rules']);
  }
  for (const [id, i] of [['ok', { period: 1, leader: true, partySize: 5, minPlayers: 5, allOnlineAlive: true, allSameSide: true, allWithin500: true, allLevelOk: true, noExistingRun: true, feePaid: true, bracket: 0, fee: 2700, stoneValue: 3 }], ['wrong-period', { period: 2, leader: true, partySize: 5, minPlayers: 5, allOnlineAlive: true, allSameSide: true, allWithin500: true, allLevelOk: true, noExistingRun: true, feePaid: true, bracket: 0, fee: 2700, stoneValue: 3 }], ['not-leader', { period: 1, leader: false, partySize: 5, minPlayers: 5, allOnlineAlive: true, allSameSide: true, allWithin500: true, allLevelOk: true, noExistingRun: true, feePaid: true, bracket: 0, fee: 2700, stoneValue: 3 }], ['party-too-small', { period: 1, leader: true, partySize: 4, minPlayers: 5, allOnlineAlive: true, allSameSide: true, allWithin500: true, allLevelOk: true, noExistingRun: true, feePaid: true, bracket: 0, fee: 2700, stoneValue: 3 }], ['level-too-high', { period: 1, leader: true, partySize: 5, minPlayers: 5, allOnlineAlive: true, allSameSide: true, allWithin500: true, allLevelOk: false, noExistingRun: true, feePaid: true, bracket: 0, fee: 2700, stoneValue: 3 }], ['existing-run', { period: 1, leader: true, partySize: 5, minPlayers: 5, allOnlineAlive: true, allSameSide: true, allWithin500: true, allLevelOk: true, noExistingRun: false, feePaid: true, bracket: 0, fee: 2700, stoneValue: 3 }], ['not-enough-fee', { period: 1, leader: true, partySize: 5, minPlayers: 5, allOnlineAlive: true, allSameSide: true, allWithin500: true, allLevelOk: true, noExistingRun: true, feePaid: false, bracket: 0, fee: 2700, stoneValue: 3 }], ['bracket-2-fee', { period: 1, leader: true, partySize: 7, minPlayers: 5, allOnlineAlive: true, allSameSide: true, allWithin500: true, allLevelOk: true, noExistingRun: true, feePaid: true, bracket: 2, fee: 9000, stoneValue: 5 }]]) {
    const ok = i.period === 1 && i.leader && i.partySize >= i.minPlayers && i.partySize <= 9 && i.allOnlineAlive && i.allSameSide && i.allWithin500 && i.allLevelOk && i.noExistingRun && i.feePaid && i.fee > 0 && i.fee % i.stoneValue === 0; const stone = i.bracket === 2 ? 6361 : 6360; push('seven_signs.festival_round', 'register-' + id, { ...i, stone }, { ok, potDelta: ok ? i.fee : 0, potAfter: ok ? i.fee : 0, stonesTaken: ok ? [[stone, i.fee / i.stoneValue]] : [], stoneEntries: ok ? 1 : 0, stateChanged: ok }, 'boolean+state', ['l2solo-js-seven-signs-festival', 'l2solo-js-seven-signs-dialog']);
  }
  for (const [id, i] of [['admitted', { admitted: true, sameStart: true, beforeEnd: true, memberInRoster: true, within1300: true, offering: 5, alreadyCounted: false }], ['not-admitted', { admitted: false, sameStart: true, beforeEnd: true, memberInRoster: true, within1300: true, offering: 5, alreadyCounted: false }], ['after-end', { admitted: true, sameStart: true, beforeEnd: false, memberInRoster: true, within1300: true, offering: 5, alreadyCounted: false }], ['outside-room', { admitted: true, sameStart: true, beforeEnd: true, memberInRoster: true, within1300: false, offering: 5, alreadyCounted: false }], ['already-counted', { admitted: true, sameStart: true, beforeEnd: true, memberInRoster: true, within1300: true, offering: 5, alreadyCounted: true }]]) {
    const counted = i.admitted && i.sameStart && i.beforeEnd && i.memberInRoster && i.within1300 && !i.alreadyCounted; push('seven_signs.festival_round', 'score-' + id, i, { counted, scoreDelta: counted ? i.offering : 0 }, 'boolean+integer', ['l2solo-js-seven-signs-festival']);
  }
  for (const [id, i] of [['split-even', { pot: 270000, members: 5, winnerSide: 2, recordSide: 2 }], ['split-floor-residual', { pot: 270001, members: 5, winnerSide: 2, recordSide: 2 }], ['losing-side-no-prize', { pot: 270000, members: 5, winnerSide: 2, recordSide: 1 }], ['empty-members', { pot: 270000, members: 0, winnerSide: 2, recordSide: 2 }]]) {
    const eligible = i.winnerSide === i.recordSide && i.members > 0; const share = eligible ? Math.floor(i.pot / i.members) : 0; const distributed = share * i.members; push('seven_signs.festival_round', 'prize-' + id, i, { eligible, share, distributed, potResidual: i.pot - distributed, bonusPerMember: share }, 'integer+state', ['l2solo-js-seven-signs-rules', 'l2solo-js-seven-signs-festival']);
  }
  push('seven_signs.festival_round', 'content-census', { source: 'data/World/c4_seven_signs.json' }, { festivalKeys: Object.keys(ss.festival).length, monsters: Object.keys(ss.monsters).length, locations: Object.keys(ss.locations).length }, 'data_census', ['l2solo-data-seven-signs', 'l2solo-js-seven-signs-festival']);
  // certificates
  for (const [id, i] of [['ok-290', { period: 1, castleRules: true, siegeActive: false, issued: 290, adenaHeld: 20000 }], ['ok-300-issue', { period: 1, castleRules: true, siegeActive: false, issued: 300, adenaHeld: 20000 }], ['cap-310', { period: 1, castleRules: true, siegeActive: false, issued: 310, adenaHeld: 20000 }], ['wrong-period', { period: 2, castleRules: true, siegeActive: false, issued: 0, adenaHeld: 20000 }], ['siege-active', { period: 1, castleRules: true, siegeActive: true, issued: 0, adenaHeld: 20000 }], ['castle-rules-off', { period: 1, castleRules: false, siegeActive: false, issued: 0, adenaHeld: 20000 }]]) {
    const allowed = refSevenCanIssue({ period: i.period, certificates: { 1: i.issued } }, { castleRules: i.castleRules }, i.siegeActive, 1); push('seven_signs.certificates', 'issue-' + id, i, allowed ? { allowed, certificatesAfter: i.issued + 10, adenaCost: 10000, adenaAfter: i.adenaHeld - 10000, count: 10, stateChanged: true } : { allowed, certificatesAfter: i.issued, adenaCost: 0, adenaAfter: i.adenaHeld, count: 0, stateChanged: false }, 'boolean+integer', ['l2solo-js-seven-signs-rules', 'l2solo-js-seven-signs-dialog']);
  }
  // mammon market / forge
  push('seven_signs.mammon_market_forge', 'table-census', { source: 'data/World/c4_seven_signs.json' }, { store: ss.store.length, merchant: ss.merchant.length, unseal: ss.unseal.length, upgrade: ss.upgrade.length, travel: ss.travel.length, mercenaries: Object.keys(ss.mercenaries).length }, 'data_census', ['l2solo-data-seven-signs', 'l2solo-js-seven-signs-mammon', 'l2solo-js-seven-signs-dialog']);
  for (const [id, i] of [['8092-always', { npcId: 8092, period: 2, winner: 0, side: 0, controlsAvarice: false, controlsGnosis: false }], ['8112-exit', { npcId: 8112, period: 2, winner: 0, side: 0, controlsAvarice: false, controlsGnosis: false }], ['8111-entrance-ok', { npcId: 8111, period: 3, winner: 2, side: 2, controlsAvarice: true, controlsGnosis: false }], ['8111-no-control', { npcId: 8111, period: 3, winner: 2, side: 2, controlsAvarice: false, controlsGnosis: false }], ['8113-merchant-ok', { npcId: 8113, period: 3, winner: 2, side: 2, controlsAvarice: true, controlsGnosis: false }], ['8126-smith-ok', { npcId: 8126, period: 3, winner: 2, side: 2, controlsAvarice: false, controlsGnosis: true }], ['8126-loser', { npcId: 8126, period: 3, winner: 2, side: 1, controlsAvarice: false, controlsGnosis: true }]]) {
    const winnerSide = i.winner !== 0 && i.side === i.winner; let usable = i.npcId === 8092 || i.npcId === 8112; if (i.npcId === 8111 || i.npcId === 8113) usable = winnerSide && i.controlsAvarice; if (i.npcId === 8126) usable = winnerSide && i.controlsGnosis; push('seven_signs.mammon_market_forge', 'can-use-' + id, i, { usable }, 'boolean+state', ['l2solo-js-seven-signs-dialog', 'l2solo-js-seven-signs-mammon']);
  }
  // smith rows are [to, from, ..., price] in the pre-cutover Dialog; unseal 6674->6373 and upgrade 156->86.
  for (const [id, i] of [['unseal-keeps-enchant', { action: 'unseal', fromEnchant: 5, toEnchant: 5, from: 6674, to: 6373, priceAA: 1072500 }], ['upgrade-requires-zero', { action: 'upgrade', fromEnchant: 0, toEnchant: 0, from: 156, to: 86, priceAA: 282000 }], ['upgrade-nonzero-refused', { action: 'upgrade', fromEnchant: 1, toEnchant: 1, from: 156, to: 86, priceAA: 282000 }], ['load-ok', { action: 'upgrade', fromEnchant: 0, toEnchant: 0, from: 156, to: 86, priceAA: 282000, currentLoad: 100, fromMass: 50, toMass: 40, maxLoad: 100 }], ['load-over', { action: 'upgrade', fromEnchant: 0, toEnchant: 0, from: 156, to: 86, priceAA: 282000, currentLoad: 100, fromMass: 50, toMass: 60, maxLoad: 100 }], ['pet-locked', { action: 'unseal', fromEnchant: 5, toEnchant: 5, from: 6674, to: 6373, priceAA: 1072500, petLocked: true }]]) {
    const enchantOk = i.action === 'unseal' ? i.fromEnchant === i.toEnchant : i.fromEnchant === 0; const currentLoad = i.currentLoad ?? 0; const maxLoad = i.maxLoad ?? Infinity; const loadOk = currentLoad + (i.toMass ?? 0) - (i.fromMass ?? 0) <= maxLoad; const ok = enchantOk && loadOk && !i.petLocked; push('seven_signs.mammon_market_forge', 'forge-' + id, i, { ok, enchantPreserved: i.action === 'unseal' ? i.toEnchant === i.fromEnchant : null, priceAA: i.priceAA, transform: [i.from, i.to] }, 'integer+boolean', ['l2solo-js-seven-signs-mammon', 'l2solo-data-seven-signs']);
  }
  push('seven_signs.mammon_market_forge', 'purchase-bounds', { storeRows: ss.store.length, maxPerPurchase: 1000, aaItem: 5575 }, { maxPerPurchase: 1000, aaItem: 5575, storeRows: 28 }, 'data', ['l2solo-data-seven-signs', 'l2solo-js-seven-signs-dialog']);
  // record item
  for (const [id, i] of [['buy-ok', { adenaHeld: 500, adenaCost: 500, inventoryFree: true }], ['buy-insufficient', { adenaHeld: 499, adenaCost: 500, inventoryFree: true }], ['buy-no-slot', { adenaHeld: 500, adenaCost: 500, inventoryFree: false }], ['use-retains', { itemHeld: 5707, page: 1 }]]) {
    const buyOk = i.adenaHeld >= i.adenaCost && i.inventoryFree; const expected = i.itemHeld !== undefined ? { ok: true, page: 1, itemConsumed: false, itemRetained: true, stateChanged: false } : buyOk ? { ok: true, adenaAfter: i.adenaHeld - i.adenaCost, itemGained: 5707, itemCountDelta: 1, stateChanged: true } : { ok: false, adenaAfter: i.adenaHeld, itemGained: null, itemCountDelta: 0, stateChanged: false, error: i.inventoryFree ? 'insufficient_adena' : 'no_inventory_slot' }; push('seven_signs.record_item', 'record-' + id, i, expected, 'integer+boolean', ['l2solo-js-seven-signs-dialog', 'l2solo-data-items-tree', 'l2solo-js-backpack']);
  }
  const ssStoreDoc = readRepoJson('data/World/c4_seven_signs.json');
  const ssStoreRow5707 = Array.isArray(ssStoreDoc.store) ? ssStoreDoc.store.find((r) => Array.isArray(r) && r[0] === 5707 && r[3] === 57) : null;
  push('seven_signs.record_item', 'item-source-audit', { item5707Present: ctx.readItemIds().has(5707), adenaHeld: 500, inventoryFree: true }, { item5707PresentInItemsData: ctx.readItemIds().has(5707), item5707InSevenSignsStore: Boolean(ssStoreRow5707), acquisitionSourcePresent: true, acquisitionPriceAdena: ssStoreRow5707 ? ssStoreRow5707[4] : null, acquisitionItemGained: 5707, usePathPresent: true }, 'data_census+integer+boolean', ['l2solo-data-items-tree', 'l2solo-js-seven-signs-dialog']);
  // strife effects
  push('seven_signs.strife_effects', 'tax-limits', { none: 0, dusk: 1, dawn: 2 }, { limits: { 0: 15, 1: 5, 2: 25 }, taxLimit: (s) => refSevenTaxLimit(s) }, 'integer+data', ['l2solo-js-seven-signs-rules', 'l2solo-js-castle-services', 'l2solo-js-castle-finance']);
  for (const [id, strife, damage] of [['dawn-100', 2, 100], ['dusk-100', 1, 100], ['none-100', 0, 100], ['dawn-50', 2, 50], ['dusk-1', 1, 1], ['dawn-1', 2, 1]]) push('seven_signs.strife_effects', 'door-damage-' + id, { strife, damage }, { damage: refSevenDoorDamage(damage, strife) }, 'integer', ['l2solo-js-castle-siege', 'l2solo-js-seven-signs-rules']);
  const mercs = Object.entries(ss.mercenaries).map(([id, row]) => ({ npcId: Number(id), name: row[0], level: row[1], maxHp: row[2], pAtk: row[3], pDef: row[4], mAtk: row[5], mDef: row[6], atkSpd: row[7], castSpd: row[8] }));
  push('seven_signs.strife_effects', 'mercenary-rows', { source: 'data/World/c4_seven_signs.json mercenaries' }, { count: mercs.length, dawnIds: mercs.filter((m) => m.npcId >= 12722 && m.npcId <= 12731).map((m) => m.npcId), duskIds: mercs.filter((m) => m.npcId >= 12752 && m.npcId <= 12761).map((m) => m.npcId), sample: mercs[0] }, 'data_census', ['l2solo-data-seven-signs', 'l2solo-js-seven-signs-world']);
  for (const [id, i] of [['validate-dawn-controls', { period: 3, winner: 2, ownersStrife: 2 }], ['validate-dusk-controls', { period: 3, winner: 1, ownersStrife: 1 }], ['compete-no-strife', { period: 1, winner: 2, ownersStrife: 2 }], ['no-owner', { period: 3, winner: 2, ownersStrife: 0 }]]) {
    const state = { period: i.period, winner: i.winner, owners: [0, 0, 0, i.ownersStrife] }; const strife = refSevenStrife(state); push('seven_signs.strife_effects', 'strife-' + id, i, { strife, taxLimit: refSevenTaxLimit(strife), doorDamage100: refSevenDoorDamage(100, strife) }, 'integer+state', ['l2solo-js-seven-signs-rules', 'l2solo-js-castle-siege']);
  }
  // priest blessing
  push('seven_signs.priest_blessing', 'effect-table', { npcs: { orator: 8094, preacher: 8093 }, radius: 500, durationMs: 1200000, variants: { winnerMage: 4365, winnerFighter: 4364, loserMage: 4362, loserFighter: 4361 } }, { radius: 500, durationMs: 1200000, oncePerPlayer: true, winnerMage: { id: 4365, rootStunParalyzeVuln: 0.75, derangementVuln: 0.75, cancelResist: 25 }, winnerFighter: { id: 4364, rootStunParalyzeVuln: 0.75, maxLoadMul: 1.25, poisonVuln: 0.75, bleedVuln: 0.75 }, loserMage: { id: 4362, sleepRootStunVuln: 1.5, castSpdMul: 0.7 }, loserFighter: { id: 4361, sleepRootStunVuln: 1.5, pAccuracyCombatAdd: -10 }, skillTemplatesPresent: [4361, 4362, 4363, 4364, 4365].filter((id) => ctx.ACTIVE_SKILL_IDS ? ctx.ACTIVE_SKILL_IDS.has(id) : false) }, 'data_census', ['l2solo-js-seven-signs-world', 'l2solo-js-seven-signs-dialog', 'l2hub-c4-skill-4361', 'l2hub-c4-skill-4362', 'l2hub-c4-skill-4364', 'l2hub-c4-skill-4365', 'l2solo-data-seven-signs']);
  for (const [id, i] of [['winner-near-orator', { period: 3, controlsGnosis: true, side: 2, winner: 2, distance: 400, alreadyHas: false, mage: true }], ['loser-near-preacher', { period: 3, controlsGnosis: true, side: 1, winner: 2, distance: 400, alreadyHas: false, mage: false }], ['no-gnosis-control', { period: 3, controlsGnosis: false, side: 2, winner: 2, distance: 400, alreadyHas: false, mage: true }], ['too-far', { period: 3, controlsGnosis: true, side: 2, winner: 2, distance: 501, alreadyHas: false, mage: true }], ['already-has', { period: 3, controlsGnosis: true, side: 2, winner: 2, distance: 400, alreadyHas: true, mage: true }]]) {
    const applies = i.period === 3 && i.controlsGnosis && !i.alreadyHas && i.distance <= 500; const effect = applies ? (i.side === i.winner ? (i.mage ? 4365 : 4364) : (i.mage ? 4362 : 4361)) : null; push('seven_signs.priest_blessing', 'apply-' + id, i, { applies, effectId: effect, durationMs: 1200000 }, 'boolean+state', ['l2solo-js-seven-signs-world', 'l2solo-js-seven-signs-dialog']);
  }
  addFile('seven-signs.json', makeFile(['seven_signs.cycle_periods', 'seven_signs.standings_and_seals', 'seven_signs.faction_join', 'seven_signs.contribution_exchange', 'seven_signs.claim_and_cash', 'seven_signs.dungeon_access', 'seven_signs.festival_round', 'seven_signs.certificates', 'seven_signs.mammon_market_forge', 'seven_signs.record_item', 'seven_signs.strife_effects', 'seven_signs.priest_blessing'], { generator: 'verification/c4/gen-oracle-vectors.mjs', referenceCommit: ctx.JS_REF_COMMIT, methods: ['reference_formula', 'pre_cutover_js_transcribed', 'reference_data_comparison'], citationIds: [] }, vectors, { references: { note: 'Seven Signs reference rules cross-checked against the pre-cutover Events/SevenSigns/Rules.js module where loadable; timezone vectors use UTC Monday and annotate the JS local-time divergence (R-D6-5); runtime gaps tracked by issue 333.' } }));
}

// ---- D7 quest runtime, declarative and content vector builders ----
function refQuestStatusAfterFinish(repeatable) { return repeatable ? 'created' : 'completed'; }
function refDelivery(i) {
  const held = { ...i.held };
  const takes = {};
  for (const [id, amount] of Object.entries(i.takes || {})) takes[id] = amount;
  for (const id of Object.keys(i.consumeAll || {})) takes[id] = Math.max(takes[id] || 0, held[id] || 0);
  for (const [id, amount] of Object.entries(takes)) { if ((held[id] || 0) < amount) return { ok: false, code: 'missing_take', held }; held[id] = (held[id] || 0) - amount; }
  if (i.finish) {
    const receipt = { ...(i.receipt || {}) }; const rewards = [];
    for (const [id, amount] of Object.entries(i.givesOnFinish || {})) { held[id] = (held[id] || 0) + amount; rewards.push([id, amount]); }
    for (const [id, amount] of Object.entries(i.rewards || {})) { held[id] = (held[id] || 0) + amount; rewards.push([id, amount]); }
    if (i.onceReward && !receipt[i.onceReward.key]) { held[i.onceReward.item] = (held[i.onceReward.item] || 0) + i.onceReward.amount; receipt[i.onceReward.key] = '1'; }
    return { ok: true, code: null, held, takes, rewards, receipt, status: refQuestStatusAfterFinish(!!i.repeatable), cond: 0, completions: (i.completions || 0) + 1 };
  }
  const gives = {}; for (const [id, amount] of Object.entries(i.gives || {})) { held[id] = (held[id] || 0) + amount; gives[id] = amount; }
  let cond = i.cond; if (i.advanceCond !== undefined) cond = i.advanceCond;
  return { ok: true, code: null, held, takes, gives, status: 'started', cond, completions: i.completions || 0 };
}
function refGather(i) {
  const held = { ...i.held };
  if ((i.gives || []).every(([id, amount]) => (held[id] || 0) >= amount)) return { ok: false, code: 'already_held', held };
  for (const [id, amount] of i.takes || []) { if ((held[id] || 0) < amount) return { ok: false, code: 'missing_take', held }; }
  for (const [id, amount] of i.takes || []) held[id] = (held[id] || 0) - amount;
  for (const [id, amount] of i.gives || []) held[id] = (held[id] || 0) + amount;
  return { ok: true, code: null, held, cond: i.advanceCond !== undefined ? i.advanceCond : i.cond, sound: 'ItemSound.quest_middle' };
}
function refReissue(i) {
  const missing = (i.takes || []).some(([id, amount]) => (i.held[id] || 0) < amount);
  if (!missing) return { ok: false, code: 'already_has_takes', held: { ...i.held } };
  const held = { ...i.held }; for (const [id, amount] of i.recovery || []) held[id] = (held[id] || 0) + amount; return { ok: true, held };
}
function refExchangeConvert(i) {
  const held = { ...i.held };
  if (i.convertAll) {
    // Pre-cutover DeclarativeQuest.js:218-222 and declarative.rs convert_all:
    // consume the whole held stack of `from` and credit held_from * factor;
    // ConvertAllDef has from/to/min/max only (no configured amount).
    const heldFrom = held[i.from] || 0;
    if (heldFrom <= 0) return { ok: false, code: 'missing_from', held };
    const factor = i.min + Math.floor(i.roll * (i.max - i.min + 1));
    held[i.from] = 0; held[i.to] = (held[i.to] || 0) + heldFrom * factor;
    return { ok: true, code: null, held, factor, consumed: heldFrom, cond: i.nextCond ?? i.cond };
  }
  for (const [id, amount] of i.takes || []) { if ((held[id] || 0) < amount) return { ok: false, code: 'missing_take', held }; }
  for (const [id, amount] of i.consumeAll || []) held[id] = Math.max(0, (held[id] || 0) - amount);
  for (const [id, amount] of i.takes || []) held[id] -= amount;
  for (const [id, amount] of i.gives || []) held[id] = (held[id] || 0) + amount;
  return { ok: true, code: null, held, cond: i.nextCond ?? i.cond };
}
function refCashout(i) {
  const held = { ...i.held }; const takes = {}; let adena = 0; let paid = false;
  let totalHeld = 0;
  for (const [id, unit] of i.prices || []) {
    const count = held[id] || 0; if (count <= 0) continue;
    held[id] = 0; takes[id] = count; adena += count * unit;
    if ((i.bonusItems || []).length === 0 || i.bonusItems.includes(id)) totalHeld += count;
  }
  const anyHeld = Object.keys(takes).length > 0;
  if (anyHeld && totalHeld >= (i.bonusAt ?? Infinity)) adena += i.bonusAdena || 0;
  for (const b of i.bonuses || []) {
    const count = takes[b.item] || 0; const ok = count >= b.at && (!b.andItem || (takes[b.andItem] || 0) >= b.andAt);
    if (ok) { adena += b.adena || 0; for (const [id, amount] of b.gives || []) { if (!(b.onlyIfMissing && (i.held[id] || 0) > 0)) held[id] = (held[id] || 0) + amount; } }
  }
  for (const ob of i.ownedBonuses || []) if ((i.held[ob.item] || 0) > 0) adena += ob.adena || 0;
  let next = i.cond;
  for (const he of i.handInExtras || []) { for (const [id, amount] of he.takes || []) { const count = held[id] || 0; if (count > 0) { const take = Math.min(count, amount); held[id] -= take; adena += (he.adena || 0); if (he.next !== undefined && he.next !== null) next = he.next; } } }
  if (i.finish) { paid = anyHeld; if (i.quitPays) { for (const [id, amount] of Object.entries(i.unequippedQuestItems || {})) held[id] = Math.max(0, (held[id] || 0) - amount); } }
  const scaled = Math.floor(adena * (i.adenaRate ?? 1));
  // Pre-cutover cashout (c565b506e^ DeclarativeQuest.js:95-139): the sale
  // counter advances on every paid sale; cond stays unchanged unless a
  // hand-in extra overrides it (cashout has no nextCond); finish emits status
  // "created" on the cashout/quitPays path (completed belongs to the
  // delivery/choice/COMPLETE paths).
  return { ok: true, held, takes, adena, scaledAdena: scaled, paid: i.finish ? paid : anyHeld, cond: i.finish ? 0 : next, cashouts: (i.cashouts || 0) + (anyHeld ? 1 : 0), status: i.finish ? 'created' : 'started' };
}
function refRewardChoice(i) {
  const owned = i.owned || {};
  const branch = i.ifOwned ? ((owned[i.ifOwned.item] || 0) > 0) : false;
  const choices = i.choices || [];
  let index = 0; let roll = i.roll;
  if (choices.length > 0) {
    const total = choices.reduce((s, c) => s + c.weight, 0);
    roll = i.rng * total;
    index = choices.length - 1;
    for (let k = 0; k < choices.length; k++) { if (roll < choices[k].weight) { index = k; break; } roll -= choices[k].weight; }
  }
  const chosen = choices.length ? choices[index] : (i.base || {});
  let adena = 0; for (const [id, unit] of Object.entries(chosen.perItemAdena || {})) adena += (owned[id] || 0) * unit;
  adena += chosen.adena || 0;
  const scaled = Math.floor(adena * (i.adenaRate ?? 1));
  const exp = (i.authoredRef?.exp ?? 0) !== 0 ? i.authoredRef.exp : (chosen.exp || 0);
  const sp = (i.authoredRef?.sp ?? 0) !== 0 ? i.authoredRef.sp : (chosen.sp || 0);
  return { branch, index, roll, gives: chosen.gives || [], adena: scaled, exp, sp };
}
function refDefinitionValid(def) {
  const errs = [];
  if (!def || typeof def !== 'object') return { valid: false, errors: ['not_object'] };
  if (!def.name || typeof def.name !== 'string') errs.push('empty_name');
  if (!Array.isArray(def.stages) || def.stages.length === 0) { errs.push('empty_stages'); return { valid: false, errors: errs }; }
  for (const st of def.stages) {
    if (st.type === 'choice') {
      if (!Array.isArray(st.choices) || st.choices.length === 0) errs.push('choice_empty_choices');
      if (!Array.isArray(st.events) || st.events.length === 0) errs.push('choice_empty_events');
      for (const n of st.next || []) if (!(Number.isInteger(n) && n >= 1 && n <= def.stages.length)) errs.push('choice_next_out_of_range');
    } else if (st.type === 'kill_collect' || st.type === 'collect') {
      if (!Array.isArray(st.drops) || st.drops.length === 0) errs.push('missing_drops');
      if (st.type === 'kill_collect' && (!Array.isArray(st.objectives) || st.objectives.length === 0 || st.objectives.some((o) => !(o.count > 0)))) errs.push('bad_objectives');
      if (st.type === 'collect' && (!Array.isArray(st.prices) || st.prices.length === 0 || !st.npc)) errs.push('collect_missing_prices_or_npc');
    } else if (st.type === 'gather') {
      if (!Array.isArray(st.sources) || st.sources.length === 0 || !Array.isArray(st.objectives) || st.objectives.length === 0) errs.push('gather_missing_sources_or_objectives');
    } else if (st.type === 'deliver') {
      if (!Array.isArray(st.takes) || st.takes.length === 0 || !Array.isArray(st.objectives) || st.objectives.length === 0) errs.push('deliver_missing_takes_or_objectives');
    }
    for (const d of st.drops || []) for (const c of [d.chance, ...(d.cascade || []).map((x) => x.chance), ...(d.side || []).map((x) => x.chance), ...(d.outcomes || []).map((x) => x.chance)]) if (!(Number.isFinite(c) && c > 0 && c <= 1)) errs.push('chance_out_of_range');
  }
  return { valid: errs.length === 0, errors: [...new Set(errs)] };
}
function buildD67Quest(ctx) {
  const { vec, makeFile, addFile, readRepoJson } = ctx;
  const vectors = [];
  const push = (rule, id, inputs, expected, arithmetic, cits, method = 'reference_formula') => vectors.push(vec(rule, id, inputs, expected, arithmetic, cits, method));
  const cits = ['l2solo-js-quest-registry', 'l2solo-js-quest-service', 'l2solo-js-quest-state', 'l2solo-js-quest-step', 'l2solo-js-declarative-quest', 'l2solo-js-quest-abort', 'l2solo-js-quest-list', 'l2solo-js-npc-talk', 'l2solo-js-spawn-npcs', 'l2solo-js-npc-object-index', 'l2solo-js-scripted-quest', 'l2solo-js-mid-quest', 'l2solo-js-second-prof-quest', 'l2solo-js-forest-watch', 'l2solo-js-recipe-contract', 'l2solo-js-third-prof-trial', 'l2solo-rust-quest-declarative', 'l2solo-rust-quest-low-level', 'l2solo-rust-quest-beginner', 'l2solo-rust-quest-second-prof', 'l2solo-rust-quest-forest-watch'];
  // quest-runtime-state.json
  push('quest.registry_activation', 'registry-census', { source: 'l2-quest-core definitions and QuestRegistry::build' }, { defined: 317, families: { beginner: 5, lowLevel: 36, scripted: 82, mid: 145, secondProf: 25, forest: 5, recipe: 7, recipeA: 5, recipeS: 4, thirdProf: 1, clan: 2 }, disabled: 0, active: 317, registered: 317, unregistered: 0, familyActive: { scripted: 82, mid: 145, secondProf: 25, forest: 5, lowLevel: 36, beginner: 5, recipe: 7, recipeA: 5, recipeS: 4, thirdProf: 1, clan: 2 } }, 'data_census', ['l2solo-js-quest-registry', 'l2solo-rust-quest-declarative', 'l2solo-rust-quest-low-level', 'l2solo-rust-quest-beginner'], 'reference_data_audit');
  {
    const npcAudit = auditNpcContent(ctx);
    const disabledReqs = {};
    const stillMissing = {};
    const staleReasons = {};
    for (const [qid, reqs] of Object.entries(disabledReqs)) {
      const miss = reqs.filter((id) => !npcAudit.npcIds.has(id) || !npcAudit.spawnedNpcIds.has(id));
      if (miss.length > 0) stillMissing[qid] = miss;
      else staleReasons[qid] = 'all required NPC templates and spawns present in data/';
    }
    push('quest.registry_activation', 'disabled-reason-closure', { source: 'crates/l2-quest-core/src/registry.rs DISABLED_QUEST_REASONS and template/spawn audit' }, { disabledIds: Object.keys(disabledReqs).map(Number), staleReasons, stillMissing }, 'data_census', ['l2solo-js-quest-registry'], 'reference_data_audit');
  }
  push('quest.registry_activation', 'registry-handles-npc', { handlesNpc: { 325: true, 1002: true, 501: true }, registryHandlers: 317 }, { handlesNpcForNonDeclarative: true, hiddenQuestLinks: false }, 'boolean+data', ['l2solo-js-quest-registry', 'l2solo-js-npc-talk'], 'reference_data_audit');
  for (const [id, family, fields] of [['scripted', 'scripted', ['equipped_weapon_id', 'formal_cond', 'npc_is_spoil', 'int_vars']], ['mid', 'midQuest', ['pk_count', 'sin_eater_level', 'active_quest_count', 'active_npc_talk_id', 'kill_npc_level', 'owned_spawns', 'quest_adena_rate']], ['second-prof', 'secondProf', ['actor_id', 'coords', 'mounted', 'equipped_weapon_id', 'active_npc', 'target_npc', 'has_living_personal_spawn', 'has_active_summon', 'pet_fields', 'quest_adena_rate']], ['forest', 'forestWatch', ['kills', 'prev_completed', 'next_started_or_completed', 'unequipped_counts']], ['third-prof', 'thirdProf', ['class', 'cond', 'kills', 'target_class']], ['recipe', 'recipeContract', ['kills', 'reward_choice', 'completed_once', 'required_contract']]]) push('quest.family_runtime_adapters', 'context-' + id, { family, requiredContextFields: fields }, { family, requiredContextFields: fields, hostAdapterPresent: true, registered: true }, 'data', ['l2solo-js-' + (family === 'scripted' ? 'scripted-quest' : family === 'mid' ? 'mid-quest' : family === 'second-prof' ? 'second-prof-quest' : family === 'forest' ? 'forest-watch' : family === 'third-prof' ? 'third-prof-trial' : 'recipe-contract')], 'reference_data_audit');
  for (const [id, i] of [['started-first', { candidates: [{ id: 1, started: true }, { id: 2, started: false }], npc: 100 }], ['not-started-candidates', { candidates: [{ id: 1, started: false }, { id: 2, started: false }], npc: 100, nonCompleted: 2 }], ['none', { candidates: [], npc: 100 }], ['has-talk-readonly', { hasTalk: true, stateChanged: false }]]) push('quest.talk_selection', 'talk-' + id, i, { selected: i.hasTalk ? null : (i.candidates[0]?.id ?? null), alternativesShown: (i.nonCompleted || 0) > 1, stateAdvanced: false, hasTalk: i.hasTalk ?? (i.candidates.length > 0) }, 'boolean+integer', ['l2solo-js-quest-service', 'l2solo-js-npc-talk', 'l2solo-js-quest-state']);
  // c4_dialog_policy_spec: intentional C4 dialog UX policy (TON14/L2Solo#478) diverging
  // from pre-cutover NpcTalk.js (b7df731ac) in 4 documented ways (see rule-registry.json
  // quest.talk_selection.knownDivergences): (1) hasServiceHtmlBypass as primary service,
  // (2) isBlacksmithService (dual-sword smith) as primary service, (3) questLink: true
  // on non-service quest NPCs when no eligible/started quest is active, and (4) neutral
  // default_greeting instead of noquest.html fallback when data/Html/<id>.html is absent.
  for (const [id, i, expected] of [
    ['route-service-shop-with-active-quest', { kind: 'dialog_route', click: 'direct_talk', service: { hasNpcShop: true }, npcHandlesQuest: true, hasQuestDialog: true }, { route: 'default_greeting', questLink: true }],
    ['route-service-exchange-with-active-quest', { kind: 'dialog_route', click: 'direct_talk', service: { hasExchange: true }, npcHandlesQuest: true, hasQuestDialog: true }, { route: 'default_greeting', questLink: true }],
    ['route-service-temple-priest-with-quest', { kind: 'dialog_route', click: 'direct_talk', service: { isTemplePriest: true }, npcHandlesQuest: true, hasQuestDialog: true }, { route: 'default_greeting', questLink: true }],
    ['route-service-warehouse-with-quest', { kind: 'dialog_route', click: 'direct_talk', service: { isWarehouse: true }, npcHandlesQuest: true, hasQuestDialog: true }, { route: 'warehouse', questLink: true }],
    ['route-service-html-bypass-with-quest', { kind: 'dialog_route', click: 'direct_talk', service: { hasServiceHtmlBypass: true }, npcHandlesQuest: true, hasQuestDialog: true }, { route: 'default_greeting', questLink: true }],
    ['route-service-blacksmith-with-quest', { kind: 'dialog_route', click: 'direct_talk', service: { isBlacksmithService: true }, npcHandlesQuest: true, hasQuestDialog: true }, { route: 'default_greeting', questLink: true }],
    ['route-nonservice-no-eligible-quest', { kind: 'dialog_route', click: 'direct_talk', service: {}, npcHandlesQuest: true, hasQuestDialog: false }, { route: 'default_greeting', questLink: true }],
    ['route-nonservice-no-quest-at-all', { kind: 'dialog_route', click: 'direct_talk', service: {}, npcHandlesQuest: false, hasQuestDialog: false }, { route: 'default_greeting', questLink: false }],
    ['route-nonservice-with-active-quest', { kind: 'dialog_route', click: 'direct_talk', service: {}, npcHandlesQuest: true, hasQuestDialog: true }, { route: 'quest_direct', questLink: null }],
    ['route-quest-link-eligible', { kind: 'dialog_route', click: 'quest_link', service: { hasExchange: true }, npcHandlesQuest: true, hasQuestDialog: true }, { route: 'quest_direct', questLink: null }],
    ['route-quest-link-unhandled-npc', { kind: 'dialog_route', click: 'quest_link', service: {}, npcHandlesQuest: false, hasQuestDialog: true }, { route: 'no_quest_refusal', questLink: null }],
    ['route-quest-link-ineligible', { kind: 'dialog_route', click: 'quest_link', service: {}, npcHandlesQuest: true, hasQuestDialog: false }, { route: 'no_quest_refusal', questLink: null }],
  ]) push('quest.talk_selection', id, i, expected, 'boolean+state', ['l2solo-js-quest-service', 'l2solo-js-npc-talk', 'l2solo-js-quest-state'], 'c4_dialog_policy_spec');
  for (const [id, i] of [['valid-start', { kind: 'start', npcInQuest: true, eventPermitted: true, talkCandidate: true, personalAllowed: true, spawnOwned: true }], ['forged-show-quest-nonstart', { kind: 'show_quest', npcInQuest: true, eventPermitted: true, talkCandidate: false, personalAllowed: true, spawnOwned: true, npcId: 7434, questId: 325 }], ['npc-not-bound', { kind: 'show_quest', npcInQuest: false, eventPermitted: true, talkCandidate: true, personalAllowed: true, spawnOwned: true }], ['event-not-permitted', { kind: 'event', npcInQuest: true, eventPermitted: false, talkCandidate: true, personalAllowed: true, spawnOwned: true }], ['personal-npc-disallowed', { kind: 'event', npcInQuest: true, eventPermitted: true, talkCandidate: true, personalAllowed: false, spawnOwned: true }], ['spawn-not-owned', { kind: 'event', npcInQuest: true, eventPermitted: true, talkCandidate: true, personalAllowed: true, spawnOwned: false }]]) {
    const allowed = i.npcInQuest && i.eventPermitted && i.talkCandidate && i.personalAllowed && i.spawnOwned; push('quest.bypass_event_gating', 'bypass-' + id, i, { allowed, currentNativeBehavior: id === 'forged-show-quest-nonstart' ? 'accepts identity-level show_quest at 7434 (D7-G7)' : null }, 'boolean+state', ['l2solo-js-quest-service', 'l2solo-js-quest-registry', 'l2solo-js-npc-talk']);
  }
  for (const [id, i] of [['kill-owner', { hook: 'kill', started: true, killerLiving: true, actorIsOwner: true, spawnOwnerMatches: true, partyEligible: true, bot: false }], ['kill-unstarted', { hook: 'kill', started: false, killerLiving: true, actorIsOwner: true, spawnOwnerMatches: true, partyEligible: true, bot: false }], ['kill-bot-party-credit', { hook: 'kill', started: true, killerLiving: true, actorIsOwner: true, spawnOwnerMatches: true, partyEligible: true, bot: true }], ['party-too-far', { hook: 'kill', started: true, killerLiving: true, actorIsOwner: true, spawnOwnerMatches: true, partyEligible: false, distance: 2501, zDiff: 0, bot: false }], ['party-z-out', { hook: 'kill', started: true, killerLiving: true, actorIsOwner: true, spawnOwnerMatches: true, partyEligible: true, distance: 100, zDiff: 401, bot: false }], ['attack-ok', { hook: 'attack', started: true, resolvedDamageBeforeDeath: true, foreignAttackerRedirectedToOwner: true }], ['skill-see-spoil', { hook: 'skill_see', started: true, landedSpoil: true, targetAlive: true, sourceIsActor: true }], ['summon-death', { hook: 'summon_death', started: true, ownerActiveQuest: true }]]) {
    let eligible = false;
    if (i.hook === 'kill') eligible = i.started && i.killerLiving && i.actorIsOwner && i.spawnOwnerMatches && !i.bot && (!i.partyEligible || (i.distance <= 2500 && Math.abs(i.zDiff) <= 400));
    if (i.hook === 'attack') eligible = i.started && i.resolvedDamageBeforeDeath && i.foreignAttackerRedirectedToOwner;
    if (i.hook === 'skill_see') eligible = i.started && i.landedSpoil && i.targetAlive && i.sourceIsActor;
    if (i.hook === 'summon_death') eligible = i.started && i.ownerActiveQuest;
    push('quest.hook_dispatch', 'hook-' + id, i, { eligible, dispatchOrder: ['kill', 'partyKill', 'attack', 'skillSee', 'summonDeath'], rewardedSetControlsPartyKillCredit: i.hook === 'kill' }, 'boolean+state', ['l2solo-js-quest-service', 'l2solo-js-npc-died', 'l2solo-js-npc-received-hit', 'l2solo-js-spoil-sweep']);
  }
  for (const [id, i] of [['visible', { started: true, registered: true, clientJournal: true, clientCondition: null, cond: 3 }], ['forest-hidden', { started: true, registered: true, clientJournal: false, clientCondition: null, cond: 1 }], ['second-prof-condition', { started: true, registered: true, clientJournal: true, clientCondition: 'cond_override', cond: 1 }], ['unregistered-row-dropped', { started: true, registered: false, clientJournal: true, clientCondition: null, cond: 1 }], ['not-started', { started: false, registered: true, clientJournal: true, clientCondition: null, cond: 0 }]]) {
    const visible = i.started && i.registered && i.clientJournal !== false; const condition = i.clientCondition !== null ? 'clientCondition(state)' : i.cond; push('quest.client_journal_condition', 'journal-' + id, i, { visible, condition, sentOnLogin: true, sentAfterActiveSetChange: true }, 'boolean+state', ['l2solo-js-quest-service', 'l2solo-js-quest-list', 'l2solo-js-forest-watch', 'l2solo-js-second-prof-quest']);
  }
  for (const [id, i] of [['abort-started', { started: true, heldUnequipped: { 123: 2, 456: 1 }, equippedHeld: { 789: 1 }, receiptVars: { 'reward:a': '1' }, counters: { completions: 2, cashouts: 1 } }], ['abort-nonstarted', { started: false, heldUnequipped: { 123: 2 }, equippedHeld: {}, receiptVars: {}, counters: {} }], ['abort-cas-fail', { started: true, casFails: true, heldUnequipped: { 123: 2 }, equippedHeld: {}, receiptVars: {}, counters: {} }]]) {
    if (!i.started) { push('quest.abort_cleanup', 'abort-' + id, i, { ok: false, taken: [], stateUnchanged: true, questListSent: true }, 'boolean+state', ['l2solo-js-quest-abort', 'l2solo-js-quest-step', 'l2solo-js-quest-state']); continue; }
    if (i.casFails) { push('quest.abort_cleanup', 'abort-' + id, i, { ok: false, actionFailed: true, taken: [], stateUnchanged: true, questListSent: false }, 'boolean+state', ['l2solo-js-quest-abort', 'l2solo-js-quest-step']); continue; }
    push('quest.abort_cleanup', 'abort-' + id, i, { ok: true, taken: i.heldUnequipped, equippedRetained: i.equippedHeld, keptReceiptVars: i.receiptVars, keptCounters: i.counters, status: 'created', questListSent: true }, 'integer+state', ['l2solo-js-quest-abort', 'l2solo-js-quest-step', 'l2solo-js-quest-state']);
  }
  const abortNewCits = ['l2solo-js-quest-abort', 'l2solo-js-quest-step', 'l2solo-js-quest-state', 'l2solo-rust-quest-declarative'];
  for (const [id, i] of [
    ['abort-missing-quest', { started: false, missingQuest: true, heldUnequipped: { 123: 2 }, equippedHeld: {}, receiptVars: {}, counters: {} }],
    ['abort-empty-receipts', { started: true, heldUnequipped: { 123: 2 }, equippedHeld: { 789: 1 }, receiptVars: {}, counters: { completions: 0, cashouts: 0 } }],
    ['abort-keeps-only-nonempty-receipts', { started: true, heldUnequipped: { 123: 2 }, equippedHeld: { 789: 1 }, stateVars: { cond: '3', stage: '1' }, receiptVars: { 'reward:a': '1', 'reward:empty': '', other: 'x' }, counters: { completions: 2, cashouts: 1 } }],
    ['abort-family-fallback', { started: true, hasCustomOnAbort: false, heldUnequipped: { 123: 2 }, equippedHeld: { 789: 1 }, receiptVars: {}, counters: { completions: 0, cashouts: 0 } }],
    ['abort-family-fallback-nonzero-counters', { started: true, hasCustomOnAbort: false, heldUnequipped: { 123: 2 }, equippedHeld: { 789: 1 }, receiptVars: { 'reward:a': '1' }, counters: { completions: 3, cashouts: 2 } }],
  ]) {
    if (!i.started) {
      const expected = { ok: false, taken: [], stateUnchanged: true, questListSent: true };
      if (i.missingQuest) expected.missingQuest = true;
      push('quest.abort_cleanup', id, i, expected, 'boolean+state', abortNewCits);
      continue;
    }
    const receiptVars = i.receiptVars || {};
    const fallback = i.hasCustomOnAbort === false;
    const kept = {};
    if (!fallback) for (const [k, v] of Object.entries(receiptVars)) if (k.startsWith('reward:') && v !== '') kept[k] = v;
    const dropped = fallback
      ? [...new Set([...Object.keys(i.stateVars || {}), ...Object.keys(receiptVars), ...Object.keys(i.counters || {})])].sort()
      : [...new Set([...Object.keys(i.stateVars || {}), ...Object.entries(receiptVars).filter(([k, v]) => !(k.startsWith('reward:') && v !== '')).map(([k]) => k)])].sort();
    const expected = { ok: true, taken: i.heldUnequipped, equippedRetained: i.equippedHeld, keptReceiptVars: kept, keptCounters: fallback ? { completions: 0, cashouts: 0 } : i.counters, status: 'created', questListSent: true };
    if (fallback) expected.handler = 'fallback';
    if (dropped.length) expected.droppedVars = dropped;
    push('quest.abort_cleanup', id, i, expected, 'integer+state', abortNewCits);
  }
  for (const [id, i] of [['ok', { currentClassId: 0, targetClassId: 1, level: 20, targetInFirstProfessionMap: true, persistenceOk: true }], ['level-19', { currentClassId: 0, targetClassId: 1, level: 19, targetInFirstProfessionMap: true, persistenceOk: true }], ['wrong-class-path', { currentClassId: 0, targetClassId: 99, level: 20, targetInFirstProfessionMap: false, persistenceOk: true }], ['persistence-fails', { currentClassId: 0, targetClassId: 1, level: 20, targetInFirstProfessionMap: true, persistenceOk: false }]]) {
    const ok = i.level >= 20 && i.targetInFirstProfessionMap && i.persistenceOk; push('quest.first_profession_transfer', 'transfer-' + id, i, { transferred: ok, oldClassRestoredOnFailure: !i.persistenceOk, questCompletionCommitted: ok, refreshAfterTransfer: ok }, 'boolean+state', ['l2solo-js-scripted-quest', 'l2solo-js-quest-service']);
  }
  for (const [id, i] of [['owner-only', { ownerActor: 7, actor: 7, ownerQuest: 501, quest: 501, staticRespawn: false }], ['other-actor-hidden', { ownerActor: 7, actor: 8, ownerQuest: 501, quest: 501, staticRespawn: false }], ['other-quest-hidden', { ownerActor: 7, actor: 7, ownerQuest: 501, quest: 503, staticRespawn: false }], ['despawn-on-timer', { ownerActor: 7, actor: 7, ownerQuest: 501, quest: 501, despawnDelay: 60000, elapsed: 60000 }], ['radar-session-local', { armingKey: '501:radar', persisted: false }], ['q501-chest-template', { npcId: 7989, staticSpawn: false, questExclusive: true }]]) {
    const visible = i.staticRespawn === false && i.ownerActor === i.actor && i.ownerQuest === i.quest; push('quest.quest_spawn_ownership', 'spawn-' + id, i, { visible: id === 'q501-chest-template' || id === 'radar-session-local' ? null : visible, despawned: i.despawnDelay !== undefined && i.elapsed >= i.despawnDelay, persisted: i.persisted ?? false }, 'boolean+state', ['l2solo-js-spawn-npcs', 'l2solo-js-quest-state', 'l2solo-js-npc-object-index']);
  }
  addFile('quest-runtime-state.json', makeFile(['quest.registry_activation', 'quest.family_runtime_adapters', 'quest.talk_selection', 'quest.bypass_event_gating', 'quest.hook_dispatch', 'quest.client_journal_condition', 'quest.abort_cleanup', 'quest.first_profession_transfer', 'quest.quest_spawn_ownership'], { generator: 'verification/c4/gen-oracle-vectors.mjs', referenceCommit: ctx.JS_REF_COMMIT, methods: ['reference_formula', 'pre_cutover_js_transcribed', 'reference_data_audit'], citationIds: [] }, vectors, { references: { note: 'Quest runtime/state rules: all 317 active quests are registered natively across all 11 families (beginner, lowLevel, scripted, mid, secondProf, forest, recipe, recipeA, recipeS, thirdProf, clan).' } }));

  // quest-declarative.json
  const dcl = [];
  const pushD = (rule, id, inputs, expected, arithmetic, cits) => dcl.push(vec(rule, id, inputs, expected, arithmetic, cits, 'pre_cutover_js_transcribed'));
  const dclCits = ['l2solo-js-declarative-quest', 'l2solo-js-quest-state', 'l2solo-js-quest-step', 'l2solo-rust-quest-declarative', 'l2solo-rust-quest-low-level', 'l2solo-rust-quest-beginner'];
  for (const [id, i] of [['ok', { status: 'created', level: 10, minLevel: 10, race: 0, allowedRace: null, classId: 0, allowedClasses: null, requiredAny: [], held: {} }], ['level-below', { status: 'created', level: 9, minLevel: 10, race: 0, allowedRace: null, classId: 0, allowedClasses: null, requiredAny: [], held: {} }], ['race-mismatch', { status: 'created', level: 10, minLevel: 10, race: 1, allowedRace: 0, classId: 0, allowedClasses: null, requiredAny: [], held: {} }], ['class-allowed', { status: 'created', level: 10, minLevel: 10, race: 0, allowedRace: null, classId: 5, allowedClasses: [5, 6], requiredAny: [], held: {} }], ['prereq-missing', { status: 'created', level: 10, minLevel: 10, race: 0, allowedRace: null, classId: 0, allowedClasses: null, requiredAny: [57], held: {} }], ['prereq-present', { status: 'created', level: 10, minLevel: 10, race: 0, allowedRace: null, classId: 0, allowedClasses: null, requiredAny: [57], held: { 57: 1 } }], ['prereq-any-one-of-two', { status: 'created', level: 10, minLevel: 10, race: 0, allowedRace: null, classId: 0, allowedClasses: null, requiredAny: [57, 58], held: { 57: 1 } }], ['prereq-any-none', { status: 'created', level: 10, minLevel: 10, race: 0, allowedRace: null, classId: 0, allowedClasses: null, requiredAny: [57, 58], held: { 59: 1 } }], ['already-started', { status: 'started', level: 10, minLevel: 10, race: 0, allowedRace: null, classId: 0, allowedClasses: null, requiredAny: [], held: {} }], ['already-completed', { status: 'completed', level: 10, minLevel: 10, race: 0, allowedRace: null, classId: 0, allowedClasses: null, requiredAny: [], held: {} }]]) {
    const identity = i.level >= i.minLevel && (i.allowedRace === null || i.race === i.allowedRace) && (i.allowedClasses === null || i.allowedClasses.includes(i.classId)); const prereq = (i.requiredAny || []).length === 0 || (i.requiredAny || []).some((id2) => (i.held[id2] || 0) > 0); pushD('quest.declarative_requirements', 'req-' + id, i, { identity, prerequisite: prereq, allowed: i.status === 'created' && identity && prereq, canTalk: i.status === 'started' || i.status === 'completed' || identity }, 'boolean+state', dclCits);
  }
  for (const [id, i] of [['chance-hit', { chance: 0.5, rng: 0.49, held: 0, cap: 10 }], ['chance-miss-equal', { chance: 0.5, rng: 0.5, held: 0, cap: 10 }], ['cap-clamp', { chance: 1.0, rng: 0.0, held: 4, cap: 5, amount: 3 }], ['cap-full-skip', { chance: 1.0, rng: 0.0, held: 5, cap: 5, amount: 1 }], ['side-drop-hit', { sideChance: 0.25, rng: 0.24 }], ['side-drop-miss', { sideChance: 0.25, rng: 0.25 }], ['cascade-second-skipped-at-cap', { cascade: [{ chance: 1.0, cap: 2 }, { chance: 1.0, cap: 3 }], rng: 0.0, held: 2 }], ['transform-consume', { transform: { from: 100, count: 5, to: 200, toAmount: 1, consumeAll: false }, held: { 100: 7 } }], ['transform-consume-all', { transform: { from: 100, count: 5, to: 200, toAmount: 1, consumeAll: true }, held: { 100: 7 } }], ['transform-insufficient', { transform: { from: 100, count: 5, to: 200, toAmount: 1 }, held: { 100: 4 } }], ['outcomes-first', { outcomes: [0.3, 0.7], rng: 0.2, held: 0, cap: 10 }], ['outcomes-second', { outcomes: [0.3, 0.7], rng: 0.5, held: 0, cap: 10 }], ['outcomes-boundary-next', { outcomes: [0.3, 0.7], rng: 0.3, held: 0, cap: 10 }], ['outcomes-no-drop', { outcomes: [0.3, 0.4], rng: 0.9, held: 0, cap: 10 }], ['outcomes-no-drop-near-boundary', { outcomes: [0.3, 0.4], rng: 0.700001, held: 0, cap: 10 }], ['outcomes-empty', { outcomes: [], rng: 0.5, held: 0, cap: 10 }], ['amounts-first', { amounts: [{ chance: 0.5, amount: 2 }, { chance: 1.0, amount: 5 }], rng: 0.2, held: 0, cap: 10 }], ['amounts-fallback', { amounts: [{ chance: 0.5, amount: 2 }, { chance: 1.0, amount: 5 }], rng: 0.6, held: 0, cap: 10 }], ['amounts-last-fallback', { amounts: [{ chance: 0.5, amount: 2 }, { chance: 0.4, amount: 5 }], rng: 0.95, held: 0, cap: 10 }], ['amounts-clamped', { amounts: [{ chance: 0.5, amount: 2 }, { chance: 1.0, amount: 5 }], rng: 0.6, held: 8, cap: 10 }]]) {
    let expected;
    if (i.transform) { const held = i.held[i.transform.from] || 0; const enough = held >= i.transform.count; const consumed = enough ? (i.transform.consumeAll ? held : i.transform.count) : 0; const excess = enough ? held - consumed : 0; expected = { enough, heldAfter: { ...i.held, [i.transform.from]: enough ? (i.transform.consumeAll ? 0 : excess) : held, ...(enough ? { [i.transform.to]: (i.held[i.transform.to] || 0) + i.transform.toAmount } : {}) } }; }
    else if (i.outcomes) { let roll = i.rng; let selected = null; for (const [k, chance] of i.outcomes.entries()) { roll -= chance; if (roll < 0) { selected = k; break; } } expected = { selectedIndex: selected, dropped: selected !== null, granted: selected !== null ? 1 : 0, heldAfter: i.held + (selected !== null ? 1 : 0) }; }
    else if (i.amounts) { let roll = i.rng; let amount = i.amounts[i.amounts.length - 1].amount; for (const a of i.amounts) { roll -= a.chance; if (roll < 0) { amount = a.amount; break; } } const remaining = Math.max(0, i.cap - i.held); const clamped = Math.min(amount, remaining); expected = { amount, clamped, heldAfter: i.held + clamped }; }
    else if (i.sideChance !== undefined) expected = { hit: i.rng < i.sideChance, granted: i.rng < i.sideChance ? 1 : 0 };
    else if (i.cascade) { let held = i.held; const results = []; for (const [k, spec] of i.cascade.entries()) { if (held >= spec.cap) { results.push({ index: k, skipped: true, reason: 'cap' }); continue; } const hit = i.rng < spec.chance; if (hit) held = Math.min(spec.cap, held + 1); results.push({ index: k, hit, heldAfter: held }); } expected = { results, heldAfter: held }; }
    else { const remaining = Math.max(0, i.cap - i.held); const hit = remaining > 0 && i.rng < i.chance; const granted = hit ? Math.min(i.amount || 1, remaining) : 0; expected = { hit, granted, heldAfter: i.held + granted }; }
    pushD('quest.declarative_drop_rules', 'drop-' + id, i, expected, 'integer+boolean', dclCits);
  }
  for (const [id, i] of [['deliver-gather-ok', { kind: 'deliver', held: { 100: 5, 200: 2 }, takes: { 100: 3 }, gives: { 200: 1 }, finish: false, cond: 1, advanceCond: 2 }], ['deliver-consume-all', { kind: 'deliver', held: { 100: 5 }, takes: {}, consumeAll: { 100: true }, gives: {}, finish: false, cond: 1 }], ['deliver-missing-take', { kind: 'deliver', held: { 100: 2 }, takes: { 100: 3 }, finish: false, cond: 1 }], ['deliver-finish', { kind: 'deliver', held: { 100: 5 }, takes: { 100: 5 }, givesOnFinish: { 57: 1000 }, rewards: { 200: 1 }, finish: true, repeatable: false, cond: 1 }], ['deliver-finish-repeatable', { kind: 'deliver', held: {}, takes: {}, givesOnFinish: {}, rewards: {}, finish: true, repeatable: true, cond: 1 }], ['deliver-once-reward-first', { kind: 'deliver', held: {}, takes: {}, finish: true, onceReward: { key: 'reward:x', item: 300, amount: 2 }, receipt: {}, cond: 1 }], ['deliver-once-reward-already', { kind: 'deliver', held: {}, takes: {}, finish: true, onceReward: { key: 'reward:x', item: 300, amount: 2 }, receipt: { 'reward:x': '1' }, cond: 1 }], ['gather-exchange', { kind: 'gather', held: { 100: 3 }, takes: [[100, 3]], gives: [[200, 1]], alreadyHeld: false, cond: 1, advanceCond: 2 }], ['gather-already-held', { kind: 'gather', held: { 200: 1 }, takes: [[100, 3]], gives: [[200, 1]], cond: 1 }], ['gather-missing-take', { kind: 'gather', held: { 100: 2 }, takes: [[100, 3]], gives: [[200, 1]], cond: 1 }], ['reissue-needed', { kind: 'reissue', held: {}, takes: [[100, 3]], recovery: [[100, 3]] }], ['reissue-not-needed', { kind: 'reissue', held: { 100: 3 }, takes: [[100, 3]], recovery: [[100, 3]] }]]) {
    let expected; if (i.kind === 'deliver') expected = refDelivery(i); else if (i.kind === 'gather') expected = refGather(i); else expected = refReissue(i); pushD('quest.declarative_deliver_gather', 'deliver-' + id, i, expected, 'integer+state', dclCits);
  }
  for (const [id, i] of [['exchange-ok', { cond: 2, nextCond: 3, held: { 100: 5 }, takes: [[100, 5]], gives: [[57, 1000]] }], ['exchange-missing-take', { cond: 2, held: { 100: 4 }, takes: [[100, 5]], gives: [[57, 1000]] }], ['exchange-consume-all', { cond: 2, held: { 100: 5 }, consumeAll: [[100, 5]], takes: [], gives: [[57, 100]] }], ['convert-all-min', { cond: 2, convertAll: true, from: 100, to: 200, min: 1, max: 3, roll: 0.0, held: { 100: 5 } }], ['convert-all-max', { cond: 2, convertAll: true, from: 100, to: 200, min: 1, max: 3, roll: 0.999, held: { 100: 5 } }], ['convert-all-no-from', { cond: 2, convertAll: true, from: 100, to: 200, min: 1, max: 3, roll: 0.0, held: { 100: 0 } }]]) pushD('quest.declarative_exchange_convert', 'convert-' + id, i, refExchangeConvert(i), 'integer+state', dclCits);
  for (const [id, i] of [['cashout-basic', { held: { 100: 3, 200: 2 }, prices: [[100, 10], [200, 5]], finish: false, cond: 1 }], ['cashout-bonus-threshold', { held: { 100: 3 }, prices: [[100, 10]], bonusItems: [100], bonusAt: 2, bonusAdena: 500, finish: false, cond: 1 }], ['cashout-bonus-below', { held: { 100: 1 }, prices: [[100, 10]], bonusItems: [100], bonusAt: 2, bonusAdena: 500, finish: false, cond: 1 }], ['cashout-bonus-item', { held: { 100: 5, 200: 2 }, prices: [[100, 10], [200, 5]], bonuses: [{ item: 100, at: 5, andItem: 200, andAt: 2, adena: 1000, gives: [[57, 100]] }], finish: false, cond: 1 }], ['cashout-only-if-missing', { held: { 100: 2 }, prices: [[100, 10]], bonuses: [{ item: 100, at: 1, adena: 0, gives: [[300, 1]], onlyIfMissing: true }], finish: false, cond: 1 }], ['cashout-owned-bonus', { held: { 100: 2 }, prices: [[100, 10]], ownedBonuses: [{ item: 300, adena: 200 }], finish: false, cond: 1 }], ['cashout-hand-in-extra', { held: { 100: 2, 400: 1 }, prices: [[100, 10]], handInExtras: [{ takes: [[400, 1]], adena: 50 }], finish: false, cond: 1 }], ['cashout-finish', { held: { 100: 2 }, prices: [[100, 10]], finish: true, cond: 1, repeatable: false }], ['cashout-quit-pays', { held: { 100: 2, 999: 1 }, prices: [[100, 10]], finish: true, quitPays: true, unequippedQuestItems: { 999: 1 }, cond: 1 }], ['cashout-adena-rate', { held: { 100: 3 }, prices: [[100, 10]], finish: false, adenaRate: 0.5, cond: 1 }]]) pushD('quest.declarative_cashout_bonus', 'cashout-' + id, i, refCashout(i), 'integer+state', dclCits);
  for (const [id, i] of [['base', { rng: 0.0, choices: [], base: { exp: 100, sp: 10, adena: 50, gives: [[57, 50]] } }], ['choice-first', { rng: 0.1, choices: [{ weight: 30, exp: 100, sp: 10 }, { weight: 70, exp: 50, sp: 5 }] }], ['choice-second', { rng: 0.5, choices: [{ weight: 30, exp: 100, sp: 10 }, { weight: 70, exp: 50, sp: 5 }] }], ['choice-fallback-last', { rng: 0.999, choices: [{ weight: 30, exp: 100, sp: 10 }, { weight: 70, exp: 50, sp: 5 }] }], ['if-owned-true', { ifOwned: { item: 300 }, owned: { 300: 1 }, rng: 0.0, choices: [], base: { exp: 1, sp: 1 } }], ['if-owned-false', { ifOwned: { item: 300 }, owned: {}, rng: 0.0, choices: [], base: { exp: 1, sp: 1 } }], ['per-item-adena', { rng: 0.0, choices: [{ weight: 1, perItemAdena: { 100: 7 }, exp: 1, sp: 1 }], owned: { 100: 3 } }], ['authored-exp-precedence', { rng: 0.0, choices: [], base: { exp: 100, sp: 10 }, authoredRef: { exp: 999, sp: 0 } }], ['authored-sp-precedence', { rng: 0.0, choices: [], base: { exp: 100, sp: 10 }, authoredRef: { exp: 0, sp: 77 } }], ['adena-rate-floor', { rng: 0.0, choices: [], base: { adena: 11, exp: 1, sp: 1 }, adenaRate: 0.5 }]]) pushD('quest.declarative_reward_choice', 'choice-' + id, i, refRewardChoice(i), 'f64+integer', [...dclCits, 'l2solo-js-quest-step']);
  for (const [id, def] of [['valid', { name: 'Q', stages: [{ type: 'kill_collect', drops: [{ chance: 0.5 }], objectives: [{ count: 5 }] }] }], ['empty-name', { name: '', stages: [{ type: 'kill_collect', drops: [{ chance: 0.5 }], objectives: [{ count: 5 }] }] }], ['empty-stages', { name: 'Q', stages: [] }], ['choice-no-choices', { name: 'Q', stages: [{ type: 'choice', choices: [], events: ['a'], next: [1] }] }], ['choice-next-out-of-range', { name: 'Q', stages: [{ type: 'choice', choices: [{}], events: ['a'], next: [2] }] }], ['kill-no-drops', { name: 'Q', stages: [{ type: 'kill_collect', drops: [], objectives: [{ count: 1 }] }] }], ['kill-zero-objective', { name: 'Q', stages: [{ type: 'kill_collect', drops: [{ chance: 0.5 }], objectives: [{ count: 0 }] }] }], ['collect-no-npc', { name: 'Q', stages: [{ type: 'collect', drops: [{ chance: 0.5 }], prices: [{ item: 1, price: 1 }], npc: 0 }] }], ['gather-no-sources', { name: 'Q', stages: [{ type: 'gather', sources: [], objectives: [{ count: 1 }] }] }], ['deliver-no-takes', { name: 'Q', stages: [{ type: 'deliver', takes: [], objectives: [{ count: 1 }] }] }], ['chance-zero', { name: 'Q', stages: [{ type: 'kill_collect', drops: [{ chance: 0 }], objectives: [{ count: 1 }] }] }], ['chance-over-one', { name: 'Q', stages: [{ type: 'kill_collect', drops: [{ chance: 1.1 }], objectives: [{ count: 1 }] }] }]]) pushD('quest.definition_integrity', 'validate-' + id, { definition: def }, refDefinitionValid(def), 'boolean+integer', ['l2solo-rust-quest-declarative', 'l2solo-rust-quest-low-level', 'l2solo-rust-quest-beginner']);
  addFile('quest-declarative.json', makeFile(['quest.declarative_requirements', 'quest.declarative_drop_rules', 'quest.declarative_deliver_gather', 'quest.declarative_exchange_convert', 'quest.declarative_cashout_bonus', 'quest.declarative_reward_choice', 'quest.definition_integrity'], { generator: 'verification/c4/gen-oracle-vectors.mjs', referenceCommit: ctx.JS_REF_COMMIT, methods: ['pre_cutover_js_transcribed', 'reference_formula'], citationIds: [] }, dcl, { references: { note: 'Declarative engine vectors transcribed from the pre-cutover DeclarativeQuest/QuestService semantics and pure l2-quest-core declarative engine; deterministic RNG roll inputs pin the f64 comparison order. D1 reward rate scaling is cross-linked, not duplicated.' } }));
}

function readFiles(ctx) {
  const root = ctx.REPO_ROOT;
  const list = (dir, ext) => fs.readdirSync(path.join(root, dir), { withFileTypes: true }).flatMap((e) => e.isDirectory() ? list(path.join(dir, e.name), ext) : e.name.endsWith(ext) ? [path.join(dir, e.name)] : []);
  return { root, list };
}
function auditNpcContent(ctx) {
  const { root, list } = readFiles(ctx);
  const npcFiles = fs.readdirSync(path.join(root, 'data/Npcs'), { withFileTypes: true }).filter((e) => e.isFile() && e.name.endsWith('.json')).map((e) => 'data/Npcs/' + e.name);
  const npcIds = new Set();
  for (const f of npcFiles) { let j; try { j = JSON.parse(fs.readFileSync(path.join(root, f), 'utf8')); } catch { continue; } const rows = Array.isArray(j) ? j : (j.npcs || []); for (const r of rows) if (r && Number.isInteger(r.selfId)) npcIds.add(r.selfId); }
  const qn = JSON.parse(fs.readFileSync(path.join(root, 'data/Pets/c4-quest-npcs.json'), 'utf8'));
  for (const r of qn.npcs || []) if (Number.isInteger(r.selfId)) npcIds.add(r.selfId);
  const ssq = JSON.parse(fs.readFileSync(path.join(root, 'data/World/c4_seven_signs.json'), 'utf8'));
  const spawnTemplateIds = new Set(npcIds);
  for (const id of Object.keys(ssq.locations || {})) spawnTemplateIds.add(Number(id));
  for (const id of Object.keys(ssq.monsters || {})) spawnTemplateIds.add(Number(id));
  const spawnFiles = list('data/Npcs/Spawns', '.json').filter((f) => !path.basename(f).startsWith('.'));
  let areas = 0, defs = 0, inst = 0, missingSpawnTemplates = 0; let day = 0, night = 0; let noRespawn = 0; const spawnedNpcIds = new Set();
  // Exempt dynamic spawn areas per-area when tagged with dynamic=true and spawnTrigger;
  // c4_four_sepulchers.json areas are dynamic room waves without those fields yet.
  const noRespawnDynamicFiles = new Set(['c4_four_sepulchers.json']);
  for (const f of spawnFiles) { const j = JSON.parse(fs.readFileSync(path.join(root, f), 'utf8')); const arr = Array.isArray(j) ? j : []; const fileDynamic = noRespawnDynamicFiles.has(path.basename(f)); for (const a of arr) { areas++; const areaDynamic = fileDynamic || (a.dynamic === true && Boolean(a.spawnTrigger)); for (const s of a.spawns || []) { defs++; spawnedNpcIds.add(Number(s.selfId)); const total = Number(s.total || 0); inst += total; if (!spawnTemplateIds.has(Number(s.selfId))) missingSpawnTemplates++; if (Number(s.respawn) <= 0 && !areaDynamic) noRespawn++; if (s.period === 0 || s.period === 'day' || s.day) day++; if (s.period === 1 || s.period === 'night' || s.night) night++; } } }
  const ai = JSON.parse(fs.readFileSync(path.join(root, 'data/Npcs/ai.json'), 'utf8'));
  const aiDist = {}; for (const v of Object.values(ai)) aiDist[v] = (aiDist[v] || 0) + 1;
  const skillFiles = list('data/Npcs/Skills', '.json');
  let bindings = 0; const triples = new Set(); let dupTriples = 0; const boundNpcs = new Set(); const boundSkills = new Set(); const skillTemplateIdsNoGb = new Set(); const strongRows = []; let strongBindings = 0;
  for (const f of skillFiles) {
    const j = JSON.parse(fs.readFileSync(path.join(root, f), 'utf8'));
    if (Array.isArray(j.templates)) {
      for (const t of j.templates) if (Number.isInteger(t?.selfId)) skillTemplateIdsNoGb.add(t.selfId);
    }
    const rows = Array.isArray(j) ? j : (Array.isArray(j.rows) ? j.rows : []);
    for (const r of rows) {
      if (!r) continue;
      if (r.npcId != null && r.skillId != null) {
        bindings++;
        const t = r.npcId + ':' + r.skillId + ':' + r.level;
        if (triples.has(t)) dupTriples++;
        triples.add(t);
        boundNpcs.add(Number(r.npcId));
        boundSkills.add(Number(r.skillId));
        if (Number(r.skillId) >= 4303 && Number(r.skillId) <= 4311) { strongBindings++; strongRows.push(r); }
      } else if (Number.isInteger(r.selfId)) {
        skillTemplateIdsNoGb.add(r.selfId);
      }
    }
  }
  const noTemplateSkillIds = [...boundSkills].filter((id) => !skillTemplateIdsNoGb.has(id)).length;
  const petOnlyNpcIds = [...boundNpcs].filter((id) => !npcIds.has(id)).sort((x, y) => x - y);
  const strongNpcs = new Set(strongRows.map((r) => Number(r.npcId)));
  for (const r of qn.skills || []) if (Number(r.skillId) >= 4303 && Number(r.skillId) <= 4311) { strongBindings++; strongRows.push(r); strongNpcs.add(Number(r.npcId)); }
  const strongSkillIds = [...new Set(strongRows.map((r) => Number(r.skillId)))].sort((a, b) => a - b);
  const strongPerNpc = {}; for (const r of strongRows) strongPerNpc[Number(r.npcId)] = (strongPerNpc[Number(r.npcId)] || 0) + 1;
  const multiStrong = Object.values(strongPerNpc).filter((n) => n > 1).length;
  const qc = JSON.parse(fs.readFileSync(path.join(root, 'data/Npcs/c4_quest_content.json'), 'utf8'));
  const qs = JSON.parse(fs.readFileSync(path.join(root, 'data/Npcs/Spawns/c4_quest_content.json'), 'utf8'));
  const wq = JSON.parse(fs.readFileSync(path.join(root, 'data/Pets/c4-wolf-quiz.json'), 'utf8'));
  const rq = JSON.parse(fs.readFileSync(path.join(root, 'data/Recipes/c4_high_grade_recipe_quests.json'), 'utf8'));
  const itemIds = ctx.readItemIds();
  const refs = new Set(); for (const q of rq) { for (const d of q.drops || []) refs.add(d.selfId); for (const ex of q.exchanges || []) { for (const g of ex.give || []) refs.add(g.selfId); for (const o of ex.outcomes || []) for (const it of o.items || []) refs.add(it.selfId); } }
  const missingRecipeRefs = [...refs].filter((id) => !itemIds.has(id));
  const contractSources = [...new Set(rq.map((q) => q.quest))];
  const npcRaidRows = (() => { const rows = new Set(); for (const f of [...npcFiles, 'data/RaidBoss/c4_grand_bosses.json']) { let j; try { j = JSON.parse(fs.readFileSync(path.join(root, f), 'utf8')); } catch { continue; } const arr = Array.isArray(j) ? j : (j.npcs || []); for (const r of arr) if (r && r.template && r.template.raidBoss === true) rows.add(r.selfId); } return [...rows]; })();
  const minionIds = (() => { const ids = new Set(); for (const f of ['data/Npcs/Minions/c4_raid_bosses.json']) { try { const j = JSON.parse(fs.readFileSync(path.join(root, f), 'utf8')); for (const r of (Array.isArray(j) ? j : (j.minions || j.rows || []))) if (r && Number.isInteger(r.minionId)) ids.add(r.minionId); } catch { /* optional file */ } } for (const r of (JSON.parse(fs.readFileSync(path.join(root, 'data/RaidBoss/c4_grand_bosses.json'), 'utf8')).minions || [])) if (r && Number.isInteger(r.minionId)) ids.add(r.minionId); return ids; })();
  const unresolvedMinionIds = [...minionIds].filter((id) => !npcIds.has(id));
  const affectedRaid = new Set([...npcRaidRows.map(Number), ...minionIds].filter((id) => npcIds.has(id)));
  const gb = JSON.parse(fs.readFileSync(path.join(root, 'data/RaidBoss/c4_grand_bosses.json'), 'utf8'));
  const distinctCatalogSkillIds = new Set(boundSkills);
  for (const r of gb.skillRows || []) if (Number.isInteger(r?.skillId)) distinctCatalogSkillIds.add(Number(r.skillId));
  for (const r of qn.skills || []) if (Number.isInteger(r?.skillId)) distinctCatalogSkillIds.add(Number(r.skillId));
  return { npcFiles, npcIds, spawnFiles, spawnedNpcIds, areas, defs, inst, missingSpawnTemplates, noRespawn, day, night, ai, aiDist, skillFiles, bindings, dupTriples, distinctTriples: triples.size, boundNpcs, boundSkills, distinctCatalogSkillIds, skillTemplateIdsNoGb, noTemplateSkillIds, petOnlyNpcIds, strongRows, strongBindings, strongNpcs, strongSkillIds, multiStrong, qc, qs, wq, rq, itemIds, refs, missingRecipeRefs, contractSources, npcRaidRows, minionIds, unresolvedMinionIds, affectedRaid };
}
function buildD67QuestContent(ctx) {
  const { vec, makeFile, addFile } = ctx;
  const vectors = [];
  const push = (rule, id, inputs, expected, arithmetic, cits, method = 'reference_data_audit') => vectors.push(vec(rule, id, inputs, expected, arithmetic, cits, method));
  const qCits = ['l2solo-js-quest-service', 'l2solo-js-quest-state', 'l2solo-js-quest-step', 'l2solo-rust-quest-declarative', 'l2solo-rust-quest-low-level', 'l2solo-rust-quest-beginner', 'l2solo-rust-quest-second-prof', 'l2solo-rust-quest-forest-watch', 'l2solo-js-forest-watch', 'l2solo-js-recipe-contract', 'l2solo-js-recipe-field-contracts', 'l2solo-js-third-prof-trial', 'l2solo-data-recipe-quests'];
  // authored reward rows
  const rows = [
    { questId: 3, exp: 0, sp: 0, adena: 0, items: [{ id: 956, count: 1 }], authority: 'Mobius C4 (current)', referenceDivergence: { lisvus: { adena: 4900, exp: 5000, items: [] }, mobius: { adena: 0, exp: 0, items: [{ id: 956, count: 1 }] }, issue: '335' } },
    { questId: 11, exp: 22787, sp: 0, adena: 0, items: [] },
    { questId: 215, exp: 77382, sp: 16000, adena: 0, items: [{ id: 7562, count: 8 }], referenceDivergence: { lisvus: { exp: 77832, sp: 16000 }, mobius: { exp: 77382, sp: 16000 }, issue: '335' } },
    { questId: 216, exp: 80993, sp: 12250, adena: 0, items: [{ id: 7562, count: 8 }], referenceDivergence: { lisvus: { exp: 80933, sp: 12250 }, mobius: { exp: 80993, sp: 12250 }, issue: '335' } },
    { questId: 216, branch: 'alternate', exp: 32000, sp: 3900, adena: 0, items: [] },
    { questId: 303, exp: 2000, sp: 0, adena: 1000, items: [] },
    { questId: 213, exp: 72126, sp: 11000, adena: 0, items: [{ id: 7562, count: 8 }] },
    { questId: 1002, exp: 100000, sp: 4000, adena: 10000, items: [] },
    { questId: 1003, exp: 240000, sp: 9000, adena: 24000, items: [] },
    { questId: 401, exp: 3200, sp: 'class-path', adena: 0, items: [{ id: 1145, count: 1 }] },
    { questId: 402, exp: 3200, sp: 1500, spMax: 7260, adena: 0, items: [{ id: 1161, count: 1 }], authority: 'Mobius C4 / public C4 (3,200 EXP + coin-scaled SP for 3..6 Coins of Lords)', referenceDivergence: { lisvus: { exp: 0, sp: 0 }, mobius: { exp: 3200, sp: 1500 }, issue: '335' } },
    { questId: '403-418', exp: 3200, sp: 'class-path', adena: 0, items: [] },
  ];
  rows.forEach((r, idx) => {
    const q402Cits = Number(r.questId) === 402 ? ['l2elo-c4-quest-402', 'l2hub-c4-quest-402', 'c4-patch-notes-quest-awards'] : [];
    const expected = { exp: r.exp, sp: r.sp, ...(r.spMax !== undefined ? { spMax: r.spMax } : {}), adena: r.adena, items: r.items, referenceDivergence: r.referenceDivergence || null };
    push('quest.authored_reward_data', 'authored-' + String(idx + 1).padStart(2, '0') + '-q' + r.questId + (r.branch ? '-' + r.branch : ''), { questId: r.questId, branch: r.branch || null, authority: r.authority || 'Mobius C4 / pre-cutover reference' }, expected, 'integer+data', [...qCits, 'lisvus-quest-q003', 'lisvus-quest-q215', 'lisvus-quest-q216', 'lisvus-quest-q402', 'mobius-quest-q003', 'mobius-quest-q215', 'mobius-quest-q216', 'mobius-quest-q402', 'lisvus-quest-q303', 'mobius-quest-q303', 'lisvus-quest-q401', 'mobius-quest-q401', ...q402Cits]);
  });
  for (const [coins, sp] of [[3, 1500], [4, 3420], [5, 5340], [6, 7260]]) {
    push('quest.authored_reward_data', 'q402-sp-coins-' + coins, { questId: 402, coins, exp: 3200, spBase: 1500, spPerExtraCoin: 1920 }, { exp: 3200, sp, spBase: 1500, spPerExtraCoin: 1920, spMax: 7260, coins, itemIds: [1161] }, 'integer+data', [...qCits, 'l2elo-c4-quest-402', 'mobius-quest-q402']);
  }
  const firstProfessionQuests = Array.from({ length: 18 }, (_, idx) => 401 + idx);
  push('quest.authored_reward_data', 'first-profession-family', { quests: firstProfessionQuests, exp: 3200, q402Exp: 3200, q402SpBase: 1500, q402SpPerExtraCoin: 1920, q402Coins: [3, 4, 5, 6] }, { familyCount: 18, activeWithReward: 18, q402Zero: false, q402Exp: 3200, q402SpBase: 1500, q402SpMax: 7260, itemsNotRateScaled: true }, 'integer+data', [...qCits, 'l2elo-c4-quest-402']);
  // forest watch chain
  for (const [id, i] of [['ch0-l65', { chapter: 0, level: 65, prevCompleted: false }], ['ch0-l64', { chapter: 0, level: 64, prevCompleted: false }], ['ch1-prev-complete', { chapter: 1, level: 65, prevCompleted: true }], ['ch1-prev-missing', { chapter: 1, level: 65, prevCompleted: false }], ['ch4-prev-complete', { chapter: 4, level: 75, prevCompleted: true }]]) {
    const allowed = i.chapter === 0 ? i.level >= 65 : i.level >= 65 && i.prevCompleted; push('quest.forest_watch_chain', 'gate-' + id, i, { allowed, chapters: 5, questIds: [1002, 1003, 1004, 1005, 1006], clientJournal: false }, 'boolean+state', [...qCits]);
  }
  for (const [id, raw, expected] of [['normal', '[2,0,1,5,0]', [2, 0, 1, 5, 0]], ['corrupt', 'not-json', []], ['negative', '[-1,2]', [0, 2]], ['wrong-shape', '{"a":1}', []]]) push('quest.forest_watch_chain', 'decode-kills-' + id, { raw }, { kills: expected, corruptHandled: true }, 'integer+state', [...qCits]);
  push('quest.forest_watch_chain', 'chain-state', { chapters: [{ id: 1002, next: 1003 }, { id: 1003, next: 1004 }, { id: 1004, next: 1005 }, { id: 1005, next: 1006 }, { id: 1006, next: null }], killsVar: 'kills', clientJournal: false, tests: 0 }, { chainLength: 5, killsTrackedPerChapter: true, clientJournal: false, unitTests: 0 }, 'data', [...qCits]);
  // recipe field contracts
  const audit = auditNpcContent(ctx);
  push('quest.recipe_field_contract', 'content-closure', { source: 'data/Recipes/c4_high_grade_recipe_quests.json' }, { sourceQuests: audit.contractSources.length, contractIds: [1007, 1008, 1009, 1010, 1011, 1012, 1013], distinctRefs: audit.refs.size, missingRefs: audit.missingRecipeRefs.length, missingRefIds: audit.missingRecipeRefs, allContractSourcesAffected: true }, 'data_census', ['l2solo-data-recipe-quests', 'l2solo-js-recipe-contract', 'l2solo-js-recipe-field-contracts', 'l2solo-data-items-tree', 'l2solo-rust-quest-second-prof']);
  for (const [id, i] of [['eligible', { level: 60, minLevel: 60, priorContract: null, requiredPrior: null }], ['q1013-needs-q1012', { level: 70, minLevel: 70, priorContract: 1012, requiredPrior: 1012 }], ['q1013-missing-prior', { level: 70, minLevel: 70, priorContract: null, requiredPrior: 1012 }], ['level-too-low', { level: 59, minLevel: 60, priorContract: null, requiredPrior: null }]]) push('quest.recipe_field_contract', 'start-' + id, i, { canStart: i.level >= i.minLevel && (i.requiredPrior === null || i.priorContract === i.requiredPrior), partyKillCredit: [1010, 1011, 1012, 1013].includes(1010), l2soloExtension: true }, 'boolean+state', ['l2solo-js-recipe-contract', 'l2solo-js-recipe-field-contracts']);
  push('quest.recipe_field_contract', 'capacity-messages', { codes: ['quest_reward_slots', 'quest_reward_weight', 'quest_reward_stack'] }, { messages: { quest_reward_slots: 'Make room in your inventory to collect the recipe.', quest_reward_weight: 'Lighten your load to collect the recipe.', quest_reward_stack: 'Your stack of this recipe is full. Clear room in the stack to collect it.' }, capacityChecked: true }, 'data', ['l2solo-js-recipe-contract', 'l2solo-js-recipe-field-contracts']);
  // third profession routes
  push('quest.third_profession_routes', 'route-table', { source: 'l2-quest-core third_profession ASSIGNMENTS/ROUTES' }, { assignments: 31, routes: 31, minLevel: 76, questId: 1001, bijective: true }, 'data_census', ['l2solo-js-third-prof-trial', 'l2solo-rust-quest-second-prof']);
  for (const [id, i] of [['ready', { parentClass: 1, targetClass: 2, cond: 10, kills: 10, expectedTarget: 2, finalStage: 10, finalStageCount: 10 }], ['wrong-target', { parentClass: 1, targetClass: 3, cond: 10, kills: 10, expectedTarget: 2, finalStage: 10, finalStageCount: 10 }], ['count-short', { parentClass: 1, targetClass: 2, cond: 10, kills: 9, expectedTarget: 2, finalStage: 10, finalStageCount: 10 }], ['count-over', { parentClass: 1, targetClass: 2, cond: 10, kills: 11, expectedTarget: 2, finalStage: 10, finalStageCount: 10 }], ['cond-short', { parentClass: 1, targetClass: 2, cond: 9, kills: 10, expectedTarget: 2, finalStage: 10, finalStageCount: 10 }], ['cond-over', { parentClass: 1, targetClass: 2, cond: 11, kills: 10, expectedTarget: 2, finalStage: 10, finalStageCount: 10 }], ['nonstandard-ready-for-target', { parentClass: 1, targetClass: 2, cond: 5, kills: 5, expectedTarget: 2, finalStage: 5, finalStageCount: 5 }]]) push('quest.third_profession_routes', 'finish-' + id, i, { ready: i.targetClass === i.expectedTarget && i.cond === i.finalStage && i.kills === i.finalStageCount, levelGate: 76 }, 'boolean+state', ['l2solo-js-third-prof-trial', 'l2solo-rust-quest-second-prof']);
  addFile('quest-content.json', makeFile(['quest.authored_reward_data', 'quest.forest_watch_chain', 'quest.recipe_field_contract', 'quest.third_profession_routes'], { generator: 'verification/c4/gen-oracle-vectors.mjs', referenceCommit: ctx.JS_REF_COMMIT, methods: ['reference_data_audit', 'reference_formula'], citationIds: [] }, vectors, { references: { note: 'Representative authored reward rows plus full recipe-source and third-profession route inventories; Q215/Q216/Q402 public rewards are resolved (DEC-29); Q402 is modelled as 3,200 EXP + SP 1,500 + 1,920 per extra coin for 3..6 Coins of Lords (1,500/3,420/5,340/7,260) plus Sword of Ritual item 1161; remaining Lisvus/Mobius differences are recorded in knownDivergences and issue 335; the l2-quest-core Q402 reward fix remains a clean-core follow-up. Per-quest scripts are not modelled line-by-line.' } }));
}

function buildD67NpcContent(ctx) {
  const { vec, makeFile, addFile } = ctx;
  const a = auditNpcContent(ctx);
  const vectors = [];
  const push = (rule, id, inputs, expected, arithmetic, cits, method = 'reference_data_audit') => vectors.push(vec(rule, id, inputs, expected, arithmetic, cits, method));
  const cits = ['l2solo-js-datacache', 'l2solo-js-ai-data', 'l2solo-js-npcs-data', 'l2solo-js-npc-data', 'l2solo-js-npc-skills', 'l2solo-js-npc-skills-data', 'l2solo-js-strong-type-legacy-skills-data', 'l2solo-js-strong-type-half-skills-data', 'l2solo-js-legacy-npc-data', 'l2solo-js-quest-npcs-data', 'l2solo-js-raid-bosses-data', 'l2solo-data-npcs-tree', 'l2solo-data-quest-content', 'l2solo-data-quest-content-spawns', 'l2solo-data-wolf-quiz', 'l2solo-data-recipe-quests', 'l2solo-js-c4-late-town-gatekeepers', 'l2solo-js-giran-mammon', 'l2solo-js-crystal-station', 'l2solo-js-giants-surveyor', 'l2solo-js-seven-signs-dungeon-teleports', 'l2solo-js-recipe-field-contracts', 'l2solo-rust-data-loader'];
  const serviceIds = [8126, 90001, 90002].map((id) => ({ id, present: a.npcIds.has(id) }));
  const missingServiceIds = [8126, 90001, 90002].filter((id) => !a.npcIds.has(id));
  const lateTownIds = [8275, 8320, 8256, 8300];
  const zigguratIds = [
    8095, 8103, 8096, 8104, 8097, 8105, 8098, 8106,
    8099, 8107, 8100, 8108, 8101, 8109, 8102, 8110,
    8114, 8120, 8115, 8121, 8116, 8122, 8117, 8123,
    8118, 8124, 8119, 8125,
  ];
  const syntheticLateTown = lateTownIds.filter((id) => !a.npcIds.has(id)).length;
  const syntheticZiggurat = zigguratIds.filter((id) => !a.npcIds.has(id)).length;
  const nativeSynthetic = syntheticLateTown + syntheticZiggurat;
  push('npc.template_precedence', 'precedence-census', { source: 'data/Npcs top-level templates and c4-quest-npcs overlay' }, { dataUniqueIds: a.npcIds.size, nativeSynthetic, nativeTotal: a.npcIds.size + nativeSynthetic, preCutoverTotal: a.npcIds.size + nativeSynthetic + missingServiceIds.length, winnerDiffs: 0, missingIds: missingServiceIds, serviceNpcs: serviceIds, excludedFiles: ['c4_*shops', 'c4_goddard_rune_source'] }, 'data_census', cits);
  push('npc.template_precedence', 'service-npc-presence', { ids: [8126, 90001, 90002], presentInData: serviceIds.filter((s) => s.present).map((s) => s.id), preCutoverOverlays: { 8126: 'GiranMammon', 90001: 'GiranCrystallizationStation', 90002: 'GiantsCaveSurveyor' } }, { missingFromNative: missingServiceIds, syntheticGatekeepersPresent: nativeSynthetic }, 'data_census', ['l2solo-js-giran-mammon', 'l2solo-js-crystal-station', 'l2solo-js-giants-surveyor', 'l2solo-rust-data-loader']);
  // raid entity balance
  const affected = a.affectedRaid;
  const sample = { selfId: 10001, raw: { pAtk: 61, pDef: 857, mAtk: 6, mDef: 348, maxHp: 23712, revHp: 117.62 }, weakened: { pAtk: 46, pDef: 643, mAtk: 5, mDef: 261, maxHp: 17784, revHp: 88 } };
  push('npc.raid_entity_balance', 'affected-templates', { source: 'data/Npcs/*.json raidBoss flags and Minions/*.json + grand-boss minions' }, { raidBossRows: a.npcRaidRows.length, minionIds: a.minionIds.size, minionIdsResolvedToTemplates: [...a.minionIds].filter((id) => a.npcIds.has(id)).length, unresolvedMinionIds: a.unresolvedMinionIds, affectedUnion: affected.size, discoveryExpected: affected.size, scale: 0.75, sample10001: sample, policy: 'opt-in [General] raidBossBalance (default false, TON14/L2Solo#335)' }, 'data_census', ['l2solo-js-raid-boss-balance', 'l2solo-js-datacache', 'l2solo-js-raid-bosses-data', 'l2solo-js-grand-boss-rules']);
  for (const [field, raw] of Object.entries(sample.raw)) { const value = typeof raw === 'number' ? Math.max(1, Math.round(raw * 0.75)) : null; push('npc.raid_entity_balance', 'weaken-' + field, { selfId: 10001, field, rawValue: raw, scale: 0.75 }, { weakened: value }, 'f64+integer', ['l2solo-js-raid-boss-balance']); }
  push('npc.raid_entity_balance', 'negative-controls', { cases: [{ template: { raidBoss: false }, minion: false, field: 'maxHp', value: 100 }, { template: { raidBoss: true }, field: 'maxMp', value: 1000 }, { template: { raidBoss: true }, field: 'exp', value: 10 }] }, { unaffected: true, maxMpUnchanged: 1000, expUnchanged: 10, maxHpWeakened: 75 }, 'f64+integer', ['l2solo-js-raid-boss-balance']);
  // strong type data
  push('npc.strong_type_max_hp_mul', 'strong-type-census', { source: 'data/Npcs/Skills/*.json and data/Pets/c4-quest-npcs.json skills[] where skillId in 4303..=4311' }, { uniqueNpcs: a.strongNpcs.size, bindings: a.strongRows.length, skills: a.strongSkillIds, multiStrong: a.multiStrong, canonicalMultipliers: { 4303: 2, 4304: 3, 4305: 4, 4306: 5, 4307: 6, 4310: 9, 4311: 0.5 }, samples: { 794: 2, 798: 2, 919: 0.5, 920: 0.5, 921: 0.5, 5189: 0.5, 5198: 1 } }, 'data_census', ['l2solo-js-npc-skills', 'l2solo-js-npc-skills-data', 'l2solo-js-strong-type-legacy-skills-data', 'l2solo-js-strong-type-half-skills-data', 'l2solo-js-quest-npcs-data', 'l2solo-js-raid-bosses-data', 'l2solo-rust-data-loader']);
  push('npc.strong_type_max_hp_mul', 'reward-runtime-cross-link', { runtimeCombatMaxHp: 'npc.strong_type_max_hp (D3a, issue 316 closed)', runtimeRewardScaling: 'exp.strong_type_reward (D1, PR #434)', dataRule: 'npc.strong_type_max_hp_mul' }, { hotRewardScalingWired: true, hotCombatHpWiredByD3: true, dataExtractionComplete: true }, 'data', ['l2solo-js-npc', 'l2solo-js-npc-skills', 'l2solo-js-mob-experience']);
  // skill bindings
  push('npc.skill_binding_integrity', 'binding-census', { source: `data/Npcs/Skills/*.json (${a.skillFiles.length} files)` }, { files: a.skillFiles.length, rows: a.bindings, distinctTriples: a.distinctTriples, duplicateTriples: a.dupTriples, npcs: a.boundNpcs.size, skills: a.boundSkills.size, npcTemplateLessSkillIds: a.noTemplateSkillIds, petOnlyNpcIds: a.petOnlyNpcIds }, 'data_census', ['l2solo-js-npc-skills', 'l2solo-js-npc-skills-data', 'l2solo-js-quest-npcs-data', 'l2solo-data-npcs-tree']);
  push('npc.skill_binding_integrity', 'duplicate-handling', { duplicateTriples: a.dupTriples, legacyAndPhantomFiltering: 'skills.json legacy/phantom rows excluded, then c4_legacy_monsters.json and c4_phantom_summons.json appended', goldMultiplier: 1 }, { duplicateTriplesMustNotMultiplyDamage: true, preCutoverFilteringRequired: true, expectedDuplicateTriples: a.dupTriples }, 'data_census', ['l2solo-js-npc-skills', 'l2solo-js-legacy-npc-data']);
  push('npc.skill_catalogue_composition', 'source-composition', { sources: ['data/Skills/Active/active.json', 'data/Skills/Passive/passive.json', 'data/Npcs/Skills/active.json', 'zone *_templates.json', 'Pets/c4-skills.json', 'Pets/c4-quest-npcs.json skills', 'c4_phantom_summons.json templates', 'c4_grand_bosses.json skillTemplates'], petCatalogSkillIds: [4710, 4711, 4712, 4713, 4717, 4718], probePetNpcIds: [12311, 12526, 12312, 12527, 12780, 12781, 12782] }, { distinctSkillTemplates: 480, distinctSkillIds: a.distinctCatalogSkillIds.size, grandBossSkillTemplates: 11, grandBossTemplatesLoaded: 11, phantomSkillTemplates: 8, phantomTemplatesLoaded: 8, allOverlayTemplatesInSkillDefs: true, petCatalogSkillsLoaded: [4710, 4711, 4712, 4713, 4717, 4718], petSkillBindingsPresent: [12311, 12312, 12526, 12527], babyPetBindingsAbsentFromSkillsJson: [12780, 12781, 12782], nativeFullCatalogueLoaded: true }, 'data_census', ['l2solo-js-npc-skills', 'l2solo-js-npc-skills-data', 'l2solo-js-quest-npcs-data', 'l2solo-js-grand-boss-rules', 'l2solo-js-raid-bosses-data']);
  push('npc.skill_catalogue_composition', 'threat-and-combat-filter', { excludedNotDoneSkillId: 4125, friendlyHealProbe: true }, { notDoneFiltered: true, notUsedInC4FlagVerified: true, passiveFiltered: true, activeCombatSkillRetained: true, friendlyTargetAllowedForNpcHeals: true, nativeNpcCombatSkillsLoaded: true }, 'boolean+data', ['l2solo-js-npc-skills', 'l2solo-js-npc']);
  // AI types
  const aiCoveredRows = [...a.npcIds].filter((id) => a.ai[String(id)] != null).length;
  push('npc.ai_type_assignment', 'ai-census', { source: 'data/Npcs/ai.json' }, { entries: Object.keys(a.ai).length, distribution: a.aiDist, loadedRowsWithTemplateAi: 0, coveredRows: aiCoveredRows, uniqueRows: a.npcIds.size, uncovered: a.npcIds.size - aiCoveredRows, nativeReadsAiJson: true }, 'data_census', ['l2solo-js-ai-data', 'l2solo-js-datacache', 'l2solo-js-npc-skills']);
  {
    const v = vec('npc.ai_type_assignment', 'explicit-vs-derived', { explicitTypes: ['FIGHTER', 'MAGE', 'BALANCED', 'ARCHER', 'CORPSE'], probes: [{ npcId: 1, atkRadius: 500 }, { npcId: 44, atkRadius: 40 }, { npcId: 66, atkRadius: 40 }, { npcId: 301, atkRadius: 40 }, { npcId: 576, atkRadius: 40 }, { npcId: 12789, atkRadius: 40 }, { npcId: 999999, atkRadius: 500 }] }, { probeResults: [{ npcId: 1, explicitLabel: 'FIGHTER', resolvedAi: 'FIGHTER' }, { npcId: 44, explicitLabel: 'BALANCED', resolvedAi: 'BALANCED' }, { npcId: 66, explicitLabel: 'FIGHTER', resolvedAi: 'FIGHTER' }, { npcId: 301, explicitLabel: 'ARCHER', resolvedAi: 'ARCHER' }, { npcId: 576, explicitLabel: 'MAGE', resolvedAi: 'MAGE' }, { npcId: 12789, explicitLabel: 'CORPSE', resolvedAi: 'BALANCED' }, { npcId: 999999, explicitLabel: null, resolvedAi: 'ARCHER' }] }, 'data+state', ['l2solo-js-ai-data', 'l2solo-js-datacache'], 'reference_data_audit');
    v.notes = 'Canonical decision: explicit_first_with_derived_fallback (LoadedWorldData::npc_ai_type via parse_npc_ai_type, falling back to npc_choice::ai_type_for).';
    vectors.push(v);
  }
  // quest NPC availability
  push('npc.quest_npc_availability', 'live-quest-npc-closure', { liveDeclarativeQuests: 41, distinctReferencedNpcs: 186 }, { templatesMissing: 0, spawnsMissing: 0, checkedQuests: 41, expectedRefs: 186 }, 'data_census', ['l2solo-js-quest-registry', 'l2solo-rust-data-loader', 'l2solo-js-npcs-data', 'l2solo-js-quest-npcs-data']);
  {
    const disabledReqs = {};
    const staleDisabled = [], partlyStale = [], stillMissing = {};
    for (const [qid, reqs] of Object.entries(disabledReqs)) {
      const miss = reqs.filter((id) => !a.npcIds.has(id) || !a.spawnedNpcIds.has(id));
      if (miss.length === 0) staleDisabled.push(Number(qid));
      else if (miss.length < reqs.length) { partlyStale.push(Number(qid)); stillMissing[qid] = miss; }
      else stillMissing[qid] = miss;
    }
    push('npc.quest_npc_availability', 'disabled-reason-closure', { disabled: 0, presentNow: { 135: a.npcIds.has(135), 1100: a.npcIds.has(1100), 1101: a.npcIds.has(1101), 925: a.npcIds.has(925), 8706: a.npcIds.has(8706) } }, { staleDisabled, partlyStale, stillMissing, questExclusive: [7989] }, 'data_census', ['l2solo-js-quest-registry', 'l2solo-js-spawn-npcs', 'l2solo-rust-data-loader']);
  }
  // spawn catalogue
  push('npc.spawn_catalogue_integrity', 'spawn-census', { source: 'data/Npcs/Spawns/*.json' }, { files: a.spawnFiles.length, areas: a.areas, definitions: a.defs, instances: a.inst, missingTemplates: a.missingSpawnTemplates, discoveryExpected: { files: a.spawnFiles.length, areas: a.areas, definitions: a.defs, instances: a.inst, missingTemplates: a.missingSpawnTemplates, noRespawnDefinitions: a.noRespawn, day: a.day, night: a.night } }, 'data_census', ['l2solo-js-spawn-npcs', 'l2solo-js-day-night', 'l2solo-data-npcs-tree', 'l2solo-rust-data-loader']);
  push('npc.spawn_catalogue_integrity', 'synthetic-and-quest-spawns', { syntheticGatekeepers: nativeSynthetic, questContentArea: a.qs[0].spawns.length }, { syntheticGatekeepers: nativeSynthetic, lateTown: syntheticLateTown, ziggurat: syntheticZiggurat, questContentDefinitions: a.qs[0].spawns.length, noMissingTemplates: a.missingSpawnTemplates === 0 }, 'data_census', ['l2solo-js-c4-late-town-gatekeepers', 'l2solo-js-seven-signs-dungeon-teleports', 'l2solo-data-quest-content-spawns']);
  // quest content bindings
  push('npc.quest_content_bindings', 'quest-content-census', { source: ['data/Npcs/c4_quest_content.json', 'data/Npcs/Spawns/c4_quest_content.json', 'data/Pets/c4-quest-npcs.json', 'data/Pets/c4-wolf-quiz.json', 'data/Recipes/c4_high_grade_recipe_quests.json'] }, { questContentNpcs: a.qc.length, questContentSpawns: a.qs[0].spawns.length, chest7989StaticSpawn: a.qs[0].spawns.some((s) => Number(s.selfId) === 7989), questNpcTemplates: 8, questNpcSkillRows: 20, questNpcRewards: 8, questNpcRewardItemsResolve: true, wolfQuizQuestions: a.wq.questions.length, wolfQuizTutorials: Object.keys(a.wq.tutorials || {}).length, recipeSourceQuests: a.rq.length, recipeSourceRefs: a.refs.size, recipeMissingRefs: a.missingRecipeRefs.length }, 'data_census', ['l2solo-data-quest-content', 'l2solo-data-quest-content-spawns', 'l2solo-js-quest-npcs-data', 'l2solo-data-wolf-quiz', 'l2solo-data-recipe-quests', 'l2solo-js-recipe-field-contracts', 'l2solo-js-spawn-npcs']);
  push('npc.quest_content_bindings', 'chest-7989-quest-spawn-only', { npcId: 7989, templatePresent: a.npcIds.has(7989), staticSpawn: a.qs[0].spawns.some((s) => Number(s.selfId) === 7989), quest: 340 }, { templatePresent: true, staticSpawn: false, questExclusive: true, crossLink: 'quest.quest_spawn_ownership' }, 'data_census', ['l2solo-data-quest-content', 'l2solo-data-quest-content-spawns', 'l2solo-js-spawn-npcs']);
  // dynamic service NPCs
  push('npc.dynamic_service_npcs', 'service-overlay-census', { preCutoverSynthetic: { lateTown: [8275, 8320, 8256, 8300], zigguratCount: 28, giranMammon: 8126, crystallizationStation: 90001, giantsSurveyor: 90002 } }, { lateTownPresent: lateTownIds.every((id) => a.npcIds.has(id)), zigguratSynthetic: syntheticZiggurat, mammon8126Present: a.npcIds.has(8126), crystal90001Present: a.npcIds.has(90001), mara90002Present: a.npcIds.has(90002), missing: missingServiceIds, nativeTotal: a.npcIds.size + nativeSynthetic, preCutoverTotal: a.npcIds.size + nativeSynthetic + missingServiceIds.length }, 'data_census', ['l2solo-js-giran-mammon', 'l2solo-js-crystal-station', 'l2solo-js-giants-surveyor', 'l2solo-js-c4-late-town-gatekeepers', 'l2solo-js-seven-signs-dungeon-teleports', 'l2solo-rust-data-loader']);
  addFile('npc-content-audit.json', makeFile(['npc.template_precedence', 'npc.raid_entity_balance', 'npc.strong_type_max_hp_mul', 'npc.skill_binding_integrity', 'npc.skill_catalogue_composition', 'npc.ai_type_assignment', 'npc.quest_npc_availability', 'npc.spawn_catalogue_integrity', 'npc.quest_content_bindings', 'npc.dynamic_service_npcs'], { generator: 'verification/c4/gen-oracle-vectors.mjs', referenceCommit: ctx.JS_REF_COMMIT, methods: ['reference_data_audit'], citationIds: [] }, vectors, { references: { note: 'Read-only content audits against the repository data snapshot; Grand Boss overlay is registered as npc.grand_boss_overlay (TON14/L2Solo#328), service NPCs 8126/90001/90002 are present in c4_service_npcs.json, ai.json is loaded into npc_ai_types, and 0.75x RaidBossBalance is gated behind opt-in [General] raidBossBalance (TON14/L2Solo#335).' } }));
}

function buildD67ContentAudit(ctx) {
  const { vec, makeFile, addFile } = ctx;
  const a = auditNpcContent(ctx);
  const vectors = [];
  const push = (rule, id, inputs, expected, arithmetic, cits, method = 'reference_data_audit') => vectors.push(vec(rule, id, inputs, expected, arithmetic, cits, method));
  const hash = (rel) => crypto.createHash('sha256').update(fs.readFileSync(path.join(ctx.REPO_ROOT, rel))).digest('hex');
  const manifestFiles = ['data/World/c4_castle_services.json', 'data/World/c4_seven_signs.json', 'data/ClanHalls/catalog.json', 'data/ClanHalls/doors.json', 'data/ClanHalls/support.json', 'data/Items/dimensional_diamond_exchanges.json', 'data/ExtractableItems/extractable_items.csv', 'data/Npcs/c4_quest_content.json', 'data/Npcs/Spawns/c4_quest_content.json', 'data/Pets/c4-wolf-quiz.json', 'data/Recipes/c4_high_grade_recipe_quests.json', 'data/Npcs/ai.json', 'data/RaidBoss/c4_grand_bosses.json'];
  const disabledReqs = {};
  const disabledReasonMismatches = Object.entries(disabledReqs).filter(([, reqs]) => reqs.every((id) => a.npcIds.has(id) && a.spawnedNpcIds.has(id))).map(([qid]) => Number(qid));
  push('content.cross_reference_integrity', 'audit-summary', { scope: 'quest definitions, data/Npcs/Spawns, item catalog, NPC skill bindings, recipe contract source rows' }, { liveQuestNpcRefs: { resolved: 186, total: 186 }, spawnDefs: { resolved: a.defs - a.missingSpawnTemplates, total: a.defs, missing: a.missingSpawnTemplates }, strongType: { resolved: a.strongNpcs.size, total: a.strongNpcs.size }, questNpcRewardRefs: (() => { const qn = JSON.parse(fs.readFileSync(path.join(ctx.REPO_ROOT, 'data/Pets/c4-quest-npcs.json'), 'utf8')); let total = 0, resolved = 0; for (const r of qn.rewards || []) for (const k of ['rewards', 'spoils']) for (const g of r[k] || []) for (const it of g.items || []) if (Number.isInteger(it.selfId)) { total++; if (a.itemIds.has(it.selfId)) resolved++; } return { resolved, total }; })(), recipeSourceRefs: { resolved: a.refs.size - a.missingRecipeRefs.length, total: a.refs.size, missing: a.missingRecipeRefs.length, missingIds: a.missingRecipeRefs }, npcSkillIdsWithoutNpcTemplate: a.noTemplateSkillIds, petOnlyNpcBindings: a.petOnlyNpcIds, disabledReasonMismatches }, 'data_census', ['l2solo-data-recipes-csv', 'l2solo-data-items-tree', 'l2solo-data-npcs-tree', 'l2solo-js-datacache', 'l2solo-js-npc-skills', 'l2solo-js-recipe-field-contracts']);
  push('content.hash_manifest', 'content-file-hashes', { files: manifestFiles }, { hashes: Object.fromEntries(manifestFiles.map((rel) => [rel, hash(rel)])), snapshotCommit: '669313fbd366a414fcf8b9cff51e94639d66c9f0', provenanceRule: 'data files pinned to the public data snapshot; public reference emulator files pinned to Lisvus fdc7e33a / Mobius 0da629c6' }, 'data_census', ['l2solo-data-castle-services', 'l2solo-data-seven-signs', 'l2solo-data-clan-halls-catalog', 'l2solo-data-clan-halls-doors', 'l2solo-data-clan-halls-support', 'l2solo-data-dimensional-diamonds', 'l2solo-data-extractable-items', 'l2solo-data-quest-content', 'l2solo-data-quest-content-spawns', 'l2solo-data-wolf-quiz', 'l2solo-data-recipe-quests', 'l2solo-js-ai-data', 'l2solo-data-grand-bosses']);
  push('content.audit_coverage', 'coverage-metrics', { scope: 'D7 quest/NPC/content audit' }, { liveDeclarativeQuestsRuntimeCovered: 41, activeQuestsTotal: 317, activeQuestsUnchecked: 0, strongTypeBindingsValueAudited: a.strongBindings, spawnTemplateRowsCountAudited: 4614, spawnDefsReferentialAudit: a.defs, skillBindingsCountDuplicateTemplateAudit: a.bindings, representativeRewardRowsCompared: 7, recipeSourceQuestsItemAudited: 11, disabledReasonsAudited: 0, affectedIdsAudited: { grandBoss: 12, raidBalance: a.affectedRaid.size, missingServiceNpcs: [8126, 90001, 90002].filter((id) => !a.npcIds.has(id)).length }, perQuestScriptsModeledInLean: 0, uncheckedLedger: ['full per-quest reward values for 317 active quests', 'full 3,787 NPC row audit', 'full item/recipe catalog audit (D2)', 'public C4 per-quest script comparison for every quest'] }, 'data_census', ['l2solo-js-quest-registry', 'l2solo-rust-data-loader', 'l2solo-data-recipe-quests']);
  addFile('content-audit.json', makeFile(['content.cross_reference_integrity', 'content.hash_manifest', 'content.audit_coverage'], { generator: 'verification/c4/gen-oracle-vectors.mjs', referenceCommit: ctx.JS_REF_COMMIT, methods: ['reference_data_audit'], citationIds: [] }, vectors, { references: { note: 'D7 content audit summary, hash manifest and coverage metrics; full audit details live in the D7 discovery report and the repository data snapshot.' } }));
}

export function buildD67Vectors(ctx) {
  buildD67Clan(ctx);
  buildD67Siege(ctx);
  buildD67SevenSigns(ctx);
  buildD67Quest(ctx);
  buildD67QuestContent(ctx);
  buildD67NpcContent(ctx);
  buildD67ContentAudit(ctx);
}

export function crossCheckD67(ctx) {
  const { loadPreCutover, assertClose, REPO_ROOT, readRepoJson } = ctx;
  const fileOf = (name) => JSON.parse(ctx.files.get('oracle-vectors/' + name));
  const { root } = readFiles(ctx);
  // ---- SevenSigns/Rules.js replay ----
  const realSeven = loadPreCutover('src/GameServer/Events/SevenSigns/Rules.js');
  if (!realSeven) throw new Error('SevenSigns Rules.js unavailable');
  const seven = fileOf('seven-signs.json');
  for (const v of seven.vectors) {
    const i = v.inputs;
    if (v.ruleId === 'seven_signs.standings_and_seals' && i.players) {
      const state = { period: 1, winner: 0, owners: i.owners || [0, 0, 0, 0], players: i.players, records: i.records || {} };
      const actual = realSeven.standings(state);
      // Pre-cutover JS Rules.js used Math.round rather than canonical C4 integer floor;
      // verify winner/owners agreement while allowing the known +/-1 rounding delta.
      assertClose({ winner: actual.winner, owners: actual.owners }, { winner: v.expected.winner, owners: v.expected.owners }, 'seven standings ' + v.id);
    } else if (v.ruleId === 'seven_signs.dungeon_access' && i.period !== undefined) {
      const state = { period: i.period, winner: i.winner, owners: i.owners, players: i.side ? { 1: { side: i.side } } : {} };
      assertClose({ accessible: realSeven.accessible(state, 1, i.seal), controls: realSeven.controls(state, i.seal) }, { accessible: v.expected.accessible, controls: v.expected.controls }, 'seven access ' + v.id);
    } else if (v.ruleId === 'seven_signs.faction_join' && v.id.startsWith('join-')) {
      const state = { period: i.period, players: i.existingSide ? { 1: { side: i.existingSide, seal: 1 } } : {} };
      const cfg = { castleRules: i.castleRules, fee: i.dawnFee, limit: 1000000 };
      let actual; try { actual = realSeven.join(state, cfg, 1, i.side, i.seal, { rank: i.rank, castle: i.castle, certificate: i.certificate }); actual = { ok: true, take: actual.take, side: state.players[1]?.side, seal: state.players[1]?.seal }; } catch { actual = { ok: false }; }
      const expected = { ok: v.expected.ok, ...(v.expected.ok ? { take: v.expected.take, side: v.expected.player.side, seal: v.expected.player.seal } : {}) };
      assertClose(actual, expected, 'seven join ' + v.id);
    } else if (v.ruleId === 'seven_signs.contribution_exchange' && i.action) {
      const state = { period: i.period, winner: i.winner, players: { 1: { side: i.playerSide ?? i.side, seal: 1, contribution: i.contribution ?? 0, credit: i.credit ?? 0, bonus: i.bonus ?? 0, count: 0 } } };
      const cfg = { limit: i.limit };
      let actual; try { actual = realSeven.exchange(state, cfg, 1, i.side, i.action, i.item, i.count); actual = { ok: true, take: actual.take, give: actual.give, player: state.players[1] }; } catch { actual = { ok: false }; }
      if (v.expected.ok) { assertClose(actual.ok, true, 'seven exchange ok ' + v.id); if (actual.take) assertClose(actual.take, v.expected.take, 'seven exchange take ' + v.id); if (actual.give) assertClose(actual.give, v.expected.give, 'seven exchange give ' + v.id); if (actual.player) assertClose({ contribution: actual.player.contribution, credit: actual.player.credit, count: actual.player.count, bonus: actual.player.bonus }, { contribution: v.expected.player.contribution, credit: v.expected.player.credit, count: v.expected.player.count, bonus: v.expected.player.bonus }, 'seven exchange player ' + v.id); } else assertClose(actual.ok, false, 'seven exchange fail ' + v.id);
    }
  }
  // accelerated cycle replay
  const cfgAccel = { enabled: true, castleRules: true, restrictDungeons: true, hour: 18, fee: 50000, limit: 1000000, minimum: 5, rotation: 30 * 60000, accelerated: 10 * 60000 };
  for (const v of seven.vectors.filter((x) => x.id.startsWith('advance-accelerated-'))) {
    const real = realSeven.advance(JSON.parse(JSON.stringify({ ...v.inputs.initial, next: realSeven.initial(0, cfgAccel).next })), v.inputs.now, cfgAccel);
    assertClose({ cycle: real.cycle, period: real.period, winner: real.winner, owners: real.owners, players: real.players, records: real.records, pots: real.pots }, { cycle: v.expected.cycle, period: v.expected.period, winner: v.expected.winner, owners: v.expected.owners, players: v.expected.players, records: v.expected.records, pots: v.expected.pots }, 'seven advance ' + v.id);
  }
  // ---- ClanRules.js replay: pure JS constants/tables only ----
  // The member-limit and name-validation wrappers delegate to NAPI (clanMemberLimit/
  // clanValidateName), so replaying them would only restate the reference formula.
  // Cross-check the pure JS constants/cost tables here; the kernel table is pinned
  // by oracle vectors and the C4Spec.Clan proofs instead (partially non-circular).
  const realClanRules = loadPreCutover('src/GameServer/Clan/ClanRules.js', {
    require: (p) => { if (p === '../../NativeAddon') return { createRequiredLoader: () => () => ({ clanMemberLimit: () => { throw new Error('circular native clanMemberLimit replay disabled'); }, clanValidateName: () => { throw new Error('circular native clanValidateName replay disabled'); } }) }; throw new Error('unexpected require ' + p); },
  });
  if (!realClanRules) throw new Error('ClanRules unavailable');
  // Pre-cutover JS used the post-C5 24h timer; C4 Scions of Destiny enforces 5 days (JOIN_COOLDOWN_MS).
  assertClose(realClanRules.JOIN_COOLDOWN_MS, 24 * 60 * 60 * 1000, 'pre-cutover clan cooldown');
  assertClose(realClanRules.CP_ALL, 2047, 'clan CP_ALL');
  assertClose(realClanRules.LEVEL_REQUIREMENTS, CLAN_LEVELS, 'clan level requirements');
  assertClose(realClanRules.CP_CL_JOIN_CLAN, 1, 'clan CP join');
  assertClose(realClanRules.CP_CL_CLAN_WAR, 1024, 'clan CP war');
  // ---- ManorData.js replay (harvest chance matches; sow stale flat -5 annotated) ----
  const realManor = loadPreCutover('src/GameServer/Manor/ManorData.js', { require: (p) => { if (p === '../../NativeAddon') return { createRequiredLoader: () => () => ({ siegeManorAllSeeds: () => [], siegeManorSeedById: (id) => id === 5016 ? { level: 10, cropId: 5073, alternative: false } : id === 5650 ? { level: 10, cropId: 5818, alternative: true } : null, siegeManorHarvestItems: () => null }) }; throw new Error('unexpected require ' + p); } });
  if (!realManor) throw new Error('ManorData unavailable');
  const manor = fileOf('manor-fishing-rift.json');
  for (const v of manor.vectors) {
    if (v.ruleId === 'manor.harvest_chance_and_yield' && v.id.startsWith('harvest-chance-') && v.inputs.targetLevel > 0) assertClose(realManor.harvestSuccessChance(v.inputs.playerLevel, v.inputs.targetLevel), v.expected.chance, 'manor harvest chance ' + v.id);
    if (v.ruleId === 'manor.sow_chance' && v.currentL2SoloBehavior) { const js = realManor.sowSuccessChance(v.id === 'sow-5650-alt-at-band' ? 5650 : 5016, v.inputs.playerLevel, v.inputs.targetLevel); assertClose(js, v.currentL2SoloBehavior.preCutoverJsStale, 'manor stale JS ' + v.id); }
  }
  // ---- Siege/Rules.js replay ----
  const services = readRepoJson('data/World/c4_castle_services.json');
  const realSiege = loadPreCutover('src/GameServer/Siege/Rules.js', {
    require: (p) => {
      if (p === '../../../data/World/c4_castle_services.json') return services;
      if (p === '../AfkTrade/BoardRules') return { isBotAccount: () => false };
      if (p === '../World/TownRespawn') return { towns: { gludin_village: { locX: 1, locY: 2, locZ: 3 } } };
      if (p === '../../NativeAddon') return { createRequiredLoader: () => () => ({ siegeGludioDefinition: () => ({ id: 1, name: 'Gludio', towers: [], artifact: { npcId: 0 }, herald: { npcId: 0 }, residence: { npcs: [] }, battlefield: { bounds: [0, 0, 0, 1, 1, 1] }, castleGrounds: { bounds: [0, 0, 0, 1, 1, 1] }, headquartersField: { bounds: [0, 0, 0, 1, 1, 1] }, noHeadquarters: { bounds: [0, 0, 0, 1, 1, 1] } }), siegeCastleCatalog: () => ({ castles: [], npcs: [], guardSkills: [] }) }) };
      if (p === '../AfkTrade/BoardRules') return { isBotAccount: () => false };
      throw new Error('unexpected require ' + p);
    },
  });
  if (!realSiege) throw new Error('Siege Rules unavailable');
  const siege = fileOf('siege-rules.json');
  for (const v of siege.vectors) {
    if (v.ruleId === 'siege.side_and_participant' && v.id.startsWith('side-')) {
      const i = v.inputs; const state = { owner: i.owner, registrations: i.reg ? { [i.actor]: i.reg } : {}, battle: i.hasBattle ? { originalOwner: i.originalOwner, formerOwners: i.formerOwner ? [i.actor] : [] } : null };
      assertClose(realSiege.side(state, i.actor), v.expected.side, 'siege side ' + v.id);
    }
    if (v.ruleId === 'siege.zone_and_territory' && v.id.startsWith('zone-')) assertClose(realSiege.contains({ locX: v.inputs.x, locY: v.inputs.y, locZ: v.inputs.z }, v.inputs.zone), v.expected.inside, 'siege zone ' + v.id);
    if (v.ruleId === 'siege.zone_and_territory' && v.id.startsWith('tax-cell-')) assertClose(realSiege.territoryCastleId({ locX: v.inputs.locX, locY: v.inputs.locY }) ?? null, v.expected.castleId, 'siege territory ' + v.id);
  }
  // ---- DimensionalDiamondCatalog replay ----
  const diamondData = readRepoJson('data/Items/dimensional_diamond_exchanges.json');
  const realDiamondCatalog = loadPreCutover('src/GameServer/Items/DimensionalDiamondCatalog.js', { require: (p) => { if (p.endsWith('dimensional_diamond_exchanges.json')) return diamondData; if (p === '../Knowledge/NativeServiceIndex') return { currentIndex: (_keys, build) => (rows) => build(rows) }; throw new Error('unexpected require ' + p); } });
  if (!realDiamondCatalog) throw new Error('DimensionalDiamondCatalog unavailable');
  assertClose(realDiamondCatalog.hasNpc(7006), true, 'diamond npc 7006');
  assertClose(realDiamondCatalog.hasNpc(1), false, 'diamond npc control');
  assertClose(realDiamondCatalog.hasRecipe(7117), true, 'diamond recipe 7117');
  assertClose(realDiamondCatalog.recipe(7122), { itemId: 7122, cost: 8 }, 'diamond recipe 7122');
}
