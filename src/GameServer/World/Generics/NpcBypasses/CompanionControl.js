const { speech: botText } = require('../../../Bot/AI/BotSpeechLanguage');
const BotManager = invoke('GameServer/Bot/BotManager');
const ServerResponse = invoke('GameServer/Network/Response');
const TeleportTo = invoke('GameServer/Actor/Generics/TeleportTo');
const BotRoles = invoke('GameServer/Bot/AI/BotRoles');
const BotStatus = invoke('GameServer/Bot/AI/BotStatus');
const Html = invoke('GameServer/World/Generics/HtmlKit');
const PartyCompanionService = invoke('GameServer/Bot/AI/PartyCompanionService');

// C4 limits NpcHtmlMessage to 8192 characters. Five compact party cards fit
// safely; a full eight-member party therefore uses a second page.
const COMPANIONS_PER_PAGE = 5;
const PARTY_ROLE_PRIORITY = {
    tank: 0,
    buffer: 1,
    healer: 2
};

function companionSessions(session) {
    return PartyCompanionService.membersForLeader(session);
}

function orderedCompanionSessions(session) {
    return [...companionSessions(session)].sort((left, right) => {
        const leftRole = BotRoles.inferRole(left.actor);
        const rightRole = BotRoles.inferRole(right.actor);
        return (PARTY_ROLE_PRIORITY[leftRole] ?? 3) - (PARTY_ROLE_PRIORITY[rightRole] ?? 3);
    });
}

function findCompanion(session, botName) {
    const lookup = String(botName || '').trim().toLowerCase();
    if (!lookup) return null;
    return companionSessions(session).find((targetSession) => (
        targetSession.actor &&
        targetSession.actor.fetchName().toLowerCase() === lookup
    )) || null;
}

// Returns false when the companion is not held: one on a hidden supply errand
// keeps its errand (a Hold would store the hidden town position as the anchor
// and the errand's return would never clear it), as at summonNear.
function stayHere(targetSession) {
    const SupplyErrand = invoke('GameServer/Bot/AI/BotSupplyErrand');
    if (SupplyErrand.ownsCompanion(targetSession)) return false;
    const bot = targetSession.actor;
    targetSession.botStay = true;
    targetSession.stayLocation = {
        locX: bot.fetchLocX(),
        locY: bot.fetchLocY(),
        locZ: bot.fetchLocZ()
    };
    return true;
}

function followLeader(targetSession) {
    targetSession.botStay = false;
    targetSession.stayLocation = null;
}

function isAssignedPuller(targetSession, settings = PartyCompanionService.getSettings(targetSession?.followPlayerSession)) {
    return settings?.pullMode === 'bot' &&
        Number(settings.pullerId || 0) === Number(targetSession?.actor?.fetchId?.());
}

function stopPullAction(targetSession) {
    const bot = targetSession?.actor;
    if (!bot) return;
    bot.attack?.abortCast?.(targetSession, bot);
    bot.attack?.clearTimers?.();
    bot.state?.setHits?.(false);
    bot.state?.setCasts?.(false);
    bot.automation?.abortAll?.(bot);
    targetSession.currentTargetId = undefined;
    bot.unselect?.();
}

function assignedPullerSession(session) {
    const settings = PartyCompanionService.getSettings(session);
    return companionSessions(session).find((memberSession) => isAssignedPuller(memberSession, settings)) || null;
}

function clearAssignedPuller(session, { nextPullMode = 'auto' } = {}) {
    const settings = PartyCompanionService.getSettings(session);
    if (settings.pullMode !== 'bot') return false;

    stopPullAction(assignedPullerSession(session));
    PartyCompanionService.updateSettings(session, { pullMode: nextPullMode, pullerId: null });
    session.partyPullState = {};
    companionSessions(session).forEach((memberSession) => {
        memberSession.partyPuller = false;
        memberSession.autoTaunt = nextPullMode !== 'off';
    });
    return true;
}

// Returns false when the companion is not moved: one on a hidden supply
// errand stays on it (the errand's return places it beside the leader), as at
// the leader's teleport (TeleportTo.syncPartyCompanions).
function summonNear(session, targetSession, offset = 60) {
    const SupplyErrand = invoke('GameServer/Bot/AI/BotSupplyErrand');
    if (SupplyErrand.ownsCompanion(targetSession)) return false;
    const actor = session.actor;
    const bot = targetSession.actor;
    const loc = {
        locX: actor.fetchLocX() + offset,
        locY: actor.fetchLocY() + offset,
        locZ: actor.fetchLocZ()
    };
    TeleportTo(targetSession, bot, loc);
    if (targetSession.botStay) {
        targetSession.stayLocation = loc;
    }
    return true;
}

function setMovementMode(session, mode) {
    const members = companionSessions(session);
    if (mode === 'hold') clearAssignedPuller(session);
    PartyCompanionService.updateSettings(session, { movementMode: mode });
    members.forEach((memberSession) => {
        if (mode === 'hold') {
            stayHere(memberSession);
        } else {
            followLeader(memberSession);
        }
    });
}

function setCombatMode(session, mode) {
    const allowed = ['assist', 'protect', 'passive'];
    if (!allowed.includes(mode)) return;
    PartyCompanionService.updateSettings(session, { combatMode: mode });
    companionSessions(session).forEach((memberSession) => {
        memberSession.currentTargetId = undefined;
        memberSession.actor?.unselect?.();
    });
}

function setPullMode(session, mode) {
    const allowed = ['auto', 'leader', 'off'];
    const pullMode = allowed.includes(mode) ? mode : 'auto';
    stopPullAction(assignedPullerSession(session));
    PartyCompanionService.updateSettings(session, { pullMode, pullerId: null });
    session.partyPullState = {};
    companionSessions(session).forEach((memberSession) => {
        memberSession.autoTaunt = pullMode !== 'off';
        memberSession.partyPuller = false;
        memberSession.currentTargetId = undefined;
        memberSession.actor?.unselect?.();
    });
}

function setMemberPuller(session, targetSession) {
    const role = BotRoles.inferRole(targetSession?.actor);
    if (!['tank', 'dagger', 'dps'].includes(role)) return false;

    const previousPuller = assignedPullerSession(session);
    if (previousPuller && previousPuller !== targetSession) stopPullAction(previousPuller);
    PartyCompanionService.updateSettings(session, {
        pullMode: 'bot',
        pullerId: targetSession.actor.fetchId()
    });
    session.partyPullState = {};
    companionSessions(session).forEach((memberSession) => {
        memberSession.partyPuller = memberSession === targetSession;
        memberSession.autoTaunt = true;
        if (memberSession === targetSession) followLeader(memberSession);
    });
    BotManager.botSay(targetSession, botText("I'll pull the next mobs to the party."));
    return true;
}

// The panel Regroup is the leader's Regroup order (errands end, the formation
// directive is set) and moves the answering companions to the leader's side.
function regroup(session) {
    const result = PartyCompanionService.beginRegroup(session, { requestedBy: session.actor?.fetchId?.() });
    if (!result.ok) return;
    const answered = new Set(session.partyRegroupDirective?.memberIds || []);
    let slot = 0;
    companionSessions(session)
        .filter((memberSession) => answered.has(Number(memberSession.actor.fetchId())))
        .forEach((memberSession) => {
            if (summonNear(session, memberSession, 60 + (slot * 20))) slot += 1;
        });
}

function handleMemberCommand(session, subCommand, botName) {
    const targetSession = findCompanion(session, botName);
    if (!targetSession) return;

    if (subCommand === 'follow') {
        if (isAssignedPuller(targetSession)) clearAssignedPuller(session);
        followLeader(targetSession);
        BotManager.botSay(targetSession, botText("Following you again!"));
    } else if (subCommand === 'stay') {
        if (invoke('GameServer/Bot/AI/BotSupplyErrand').ownsCompanion(targetSession)) return;
        if (isAssignedPuller(targetSession)) clearAssignedPuller(session);
        if (stayHere(targetSession)) BotManager.botSay(targetSession, botText("Holding this position."));
    } else if (subCommand === 'summon') {
        if (summonNear(session, targetSession)) {
            PartyCompanionService.endTownErrand(targetSession);
            BotManager.botSay(targetSession, botText("Summoned to your side!"));
        }
    } else if (subCommand === 'dismiss') {
        PartyCompanionService.detach(session, targetSession, {
            event: 'party_kicked',
            source: 'panel',
            message: botText("Leaving the party. Good luck out there!")
        });
    }
}

function compactText(value, fallback = 'idle') {
    return String(value || fallback)
        .replace(/_/g, ' ')
        .replace(/\s+/g, ' ')
        .slice(0, 32);
}

function actionRow(items, options = {}) {
    const columns = options.columns || items.length;
    const width = Math.floor(Html.WIDTH / columns);
    const cells = [];
    for (let i = 0; i < columns; i++) {
        const item = items[i];
        if (!item) {
            cells.push(Html.cell('', { width, align: 'center' }));
            continue;
        }
        cells.push(Html.cell(Html.link(item.label, item.command, {
            color: item.active ? Html.COLOR.title : (item.color || Html.COLOR.link)
        }), { width, align: 'center' }));
    }
    return Html.table([Html.row(cells)]);
}

function pageNavigation(command, page, totalPages, label) {
    if (totalPages <= 1) return '';

    return Html.columns([
        Html.cell(
            page > 0 ? Html.link('Prev', `${command} ${page - 1}`, { color: Html.COLOR.link }) : '',
            { width: 80, align: 'left' }
        ),
        Html.cell(Html.font(`${label} ${page + 1}/${totalPages}`, Html.COLOR.muted), { width: 110, align: 'center' }),
        Html.cell(
            page + 1 < totalPages ? Html.link('Next', `${command} ${page + 1}`, { color: Html.COLOR.link }) : '',
            { width: 80, align: 'right' }
        )
    ]) + '<br1>';
}

function renderModePanel(settings, count) {
    const title = `${Html.font('Party Control', Html.COLOR.title)} ${Html.font(`${count} active`, Html.COLOR.ok)}`;
    const summary = [
        `Combat ${settings.combatMode}`,
        `Move ${settings.movementMode === 'hold' ? 'hold' : 'follow'}`,
        `Pull ${({ auto: 'auto', bot: 'bot', leader: 'player', off: 'off' })[settings.pullMode] || 'auto'}`
    ].join(' / ');

    return [
        Html.table([
            Html.row([
                Html.cell(title, { width: Html.WIDTH, align: 'center' })
            ]),
            Html.row([
                Html.cell(Html.font(summary, Html.COLOR.muted), { width: Html.WIDTH, align: 'center' })
            ])
        ]),
        actionRow([
            { label: 'Refresh', command: 'companion-control refresh', color: Html.COLOR.muted }
        ], { columns: 1 }),
        Html.font('Combat', Html.COLOR.muted),
        actionRow([
            { label: 'Assist', active: settings.combatMode === 'assist', command: 'companion-control combat assist' },
            { label: 'Protect', active: settings.combatMode === 'protect', command: 'companion-control combat protect' },
            { label: 'Passive', active: settings.combatMode === 'passive', command: 'companion-control combat passive' }
        ]),
        Html.font('Move', Html.COLOR.muted),
        actionRow([
            { label: 'Follow', active: settings.movementMode !== 'hold', command: 'companion-control movement follow' },
            { label: 'Hold', active: settings.movementMode === 'hold', command: 'companion-control movement hold' },
            { label: 'Regroup', command: 'companion-control regroup', color: Html.COLOR.ok }
        ]),
        Html.font('Pull', Html.COLOR.muted),
        actionRow([
            { label: 'Auto', active: settings.pullMode === 'auto', command: 'companion-control pull auto' },
            { label: 'Player', active: settings.pullMode === 'leader', command: 'companion-control pull leader' },
            { label: 'Off', active: settings.pullMode === 'off', command: 'companion-control pull off' }
        ], { columns: 3 }),
        Html.font('Loot', Html.COLOR.muted),
        actionRow([
            { label: 'On', active: settings.lootPickupEnabled !== false, command: 'companion-control loot on' },
            { label: 'Off', active: settings.lootPickupEnabled === false, command: 'companion-control loot off' }
        ]),
        '<br1>'
    ].join('');
}

function companionView(companionSession, settings) {
    const bot = companionSession.actor;
    const isPuller = isAssignedPuller(companionSession, settings);
    const stayActive = companionSession.botStay === true;
    const status = BotManager.getBotStatus(companionSession);
    const profession = BotRoles.presentation(bot);
    const role = profession.role;
    const stance = isPuller ? 'pulling' : (stayActive ? 'hold' : 'follow');
    const intent = compactText(status?.intent || companionSession.plan, 'idle');
    const tacticalDecision = status?.decisions?.pvp
        ? BotStatus.decisionSummary(status.decisions.pvp, 'pvp')
        : status?.decisions?.combat
            ? BotStatus.decisionSummary(status.decisions.combat, 'combat')
            : null;
    const roleDecision = status?.roleDecision
        ? compactText(`${status.roleDecision.action}/${status.roleDecision.reason}`)
        : compactText(tacticalDecision, intent);
    const target = status?.target
        ? compactText(status.target.name || status.target.id, 'target')
        : null;
    const blocker = status?.blockers?.[0]
        ? compactText(status.blockers[0])
        : null;
    const buffWarning = status?.buffs?.needsRefresh ? 'buffs low' : null;
    const debuff = status?.debuffs?.[0]?.key ? `debuff ${status.debuffs[0].key}` : null;
    const targetEvaluation = status?.decisions?.target
        ? compactText(BotStatus.decisionSummary(status.decisions.target, 'target'))
        : null;
    const note = blocker || debuff || buffWarning || targetEvaluation || target || 'ready';
    const noteColor = blocker || debuff ? Html.COLOR.warn : Html.COLOR.muted;
    const canPull = ['tank', 'dagger', 'dps'].includes(role);
    return {
        id: bot.fetchId(), name: bot.fetchName(), level: bot.fetchLevel(),
        classId: profession.classId, className: profession.className || 'Unknown profession', role, stance,
        order: roleDecision, note, canPull, isPuller, stayActive, noteColor
    };
}

function renderCompanionCard(companionSession, settings) {
    const bot = companionSession.actor;
    const view = companionView(companionSession, settings);
    const { isPuller, stayActive, role, stance, note, noteColor, canPull } = view;
    const roleDecision = view.order;
    const profession = { className: view.className };
    const primaryAction = stayActive
        ? { label: 'Follow', command: `companion-control follow ${bot.fetchName()}`, color: Html.COLOR.ok }
        : { label: 'Hold', command: `companion-control stay ${bot.fetchName()}` };

    const summary = Html.table([
        Html.row([
            Html.cell(`${Html.link(bot.fetchName(), `bot-status ${bot.fetchName()}`, { color: Html.COLOR.ok })}<br1>${Html.font(`Lv ${bot.fetchLevel()} ${profession.className || 'Unknown profession'}`, Html.COLOR.muted)} ${Html.font(role, Html.COLOR.link)}`, { width: 186 }),
            Html.cell(Html.font(stance, stance === 'follow' ? Html.COLOR.ok : Html.COLOR.warn), { width: 84, align: 'right' })
        ]),
        Html.row([
            Html.cell(Html.font('Order', Html.COLOR.muted), { width: 54 }),
            Html.cell(Html.font(roleDecision, Html.COLOR.title), { width: 216, align: 'left' })
        ]),
        Html.row([
            Html.cell(Html.font('State', Html.COLOR.muted), { width: 54 }),
            Html.cell(Html.font(note, noteColor), { width: 216, align: 'left' })
        ])
    ]);

    const actions = actionRow([
        primaryAction,
        canPull
            ? (isPuller
                ? { label: 'Stop Pull', command: `companion-control member-pull off ${bot.fetchName()}`, color: Html.COLOR.warn }
                : { label: 'Pull', command: `companion-control member-pull on ${bot.fetchName()}`, color: Html.COLOR.ok })
            : null,
        { label: 'Call', command: `companion-control summon ${bot.fetchName()}` }
    ].filter(Boolean));

    return `${Html.line(Html.TEXTURE.line, Html.WIDTH, 1)}${summary}${actions}<br1>`;
}

function companionControl(session, parts) {
    const actor = session.actor;
    if (!actor || actor.isDead()) return;

    const subCommand = parts[1];
    const value = parts[2];
    const requestedPage = subCommand === 'page' ? Number(value) : 0;

    if (subCommand === 'movement') {
        setMovementMode(session, value === 'hold' ? 'hold' : 'follow');
    } else if (subCommand === 'combat') {
        setCombatMode(session, value);
    } else if (subCommand === 'pull') {
        setPullMode(session, value);
    } else if (subCommand === 'loot' && ['on', 'off'].includes(value)) {
        PartyCompanionService.updateSettings(session, { lootPickupEnabled: value === 'on' });
    } else if (subCommand === 'member-pull') {
        const targetSession = findCompanion(session, parts[3]);
        if (value === 'on' && targetSession) {
            setMemberPuller(session, targetSession);
        } else if (value === 'off' && targetSession && isAssignedPuller(targetSession)) {
            // "Stop Pull" must disable autonomous pulling rather than
            // silently falling back to the automatic tank puller.
            clearAssignedPuller(session, { nextPullMode: 'off' });
            BotManager.botSay(targetSession, botText("Stopping pull duty and staying with the party."));
        }
    } else if (subCommand === 'regroup') {
        regroup(session);
    } else if (subCommand && subCommand !== 'refresh') {
        handleMemberCommand(session, subCommand, value);
    }

    renderCompanionPanel(session, requestedPage);
}

function renderCompanionPanel(session, requestedPage = 0, options = {}) {
    const actor = session.actor;
    if (!actor) return;
    if (session.nativePartyHubVersion) {
        const Hub = invoke('GameServer/World/Generics/NpcBypasses/NativePartyHub');
        if (options.open) return Hub.open(session, 'party');
        return Hub.render(session);
    }

    const myCompanions = orderedCompanionSessions(session);
    const settings = PartyCompanionService.getSettings(session);

    if ([1, 2, 3].includes(session.nativePartyUiVersion)) {
        if (options.open === true) session.nativePartyUiOpen = true;
        if (!session.nativePartyUiOpen) return;
        const Protocol = invoke('GameServer/World/Generics/NativePartyProtocol');
        const payload = Protocol.encode(settings, myCompanions.map((member) => companionView(member, settings)), {
            ...options, version: session.nativePartyUiVersion
        });
        session.dataSendToMe(ServerResponse.npcHtml(actor.fetchId(), payload));
        return;
    }

    if (myCompanions.length === 0) {
        const html = Html.page(
            Html.emptyState(
                'Party Control',
                'No companions are currently in this party.'
            ),
            { title: 'Party Control' }
        );
        session.dataSendToMe(ServerResponse.npcHtml(actor.fetchId(), html));
        return;
    }

    const totalPages = Math.max(1, Math.ceil(myCompanions.length / COMPANIONS_PER_PAGE));
    const page = Math.min(totalPages - 1, Math.max(0, Number.isFinite(Number(requestedPage)) ? Math.floor(Number(requestedPage)) : 0));
    const first = page * COMPANIONS_PER_PAGE;
    const visibleCompanions = myCompanions.slice(first, first + COMPANIONS_PER_PAGE);

    let body = renderModePanel(settings, myCompanions.length);
    body += Html.spacer(5);

    visibleCompanions.forEach((companionSession) => {
        body += renderCompanionCard(companionSession, settings);
        body += Html.spacer(4);
    });

    body += pageNavigation('companion-control page', page, totalPages, 'Members');

    body += Html.actionFooter([
        { label: 'Close Panel', command: 'html 7000', color: Html.COLOR.muted }
    ]);

    const html = Html.page(body, { title: 'Party Control' });
    session.dataSendToMe(ServerResponse.npcHtml(actor.fetchId(), html));
}

companionControl.render = renderCompanionPanel;
companionControl.views = (session) => orderedCompanionSessions(session)
    .map((member) => companionView(member, PartyCompanionService.getSettings(session)));

module.exports = companionControl;
