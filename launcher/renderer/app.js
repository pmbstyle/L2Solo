'use strict';

const api = window.launcher;
document.body.dataset.platform = api?.platform || '';
const $ = id => document.getElementById(id);
let state = { installed: false, root: null, phase: 'stopped', busy: false, logs: [], progress: { percent: 0 } };
let sections = [], selectedSection = 'Quick setup', currentView = 'home', settingsRoot = null, actionPending = false, lastError = null;
const dirty = new Map();
let newsData, wipeResult;
let renderedBackups = '';
let renderedReleaseNotes;
let aiTestFormKey = null;
let aiTestPending = false;
const releaseMarkdown = window.markdownit({ html: false, linkify: false, maxNesting: 20 });
// Keep remote images from adding tracking requests or broken-image clutter.
releaseMarkdown.renderer.rules.image = (tokens, index) => releaseMarkdown.utils.escapeHtml(tokens[index].content);
const names = { General: 'Rates & gameplay', BotPopulation: 'Bot population', AI: 'AI',
    WorldObserver: 'World Observer', GameServer: 'Game server', AuthServer: 'Login server', Database: 'Database',
    ClanSimulation: 'Clan simulation', ClanWars: 'Clan wars', Sieges: 'Castle sieges', SevenSigns: 'Seven Signs', SeasonalEvents: 'Seasonal events', Enchant: 'Enchanting' };
const labels = { progressionPreset: 'Progression preset', expRate: 'Experience multiplier', spRate: 'Skill point multiplier',
    speechLanguage: 'Bot chat language',
    adenaRate: 'Adena multiplier', dropChanceRate: 'Drop multiplier', epicDropChanceRate: 'Epic jewelry drop multiplier',
    spoilRate: 'Spoil multiplier', maxLevel: 'Maximum level',
    maxPlayingPopulation: 'Maximum bot population', pvpAggression: 'PvP aggression', knowledgeErrorsEnabled: 'Bots learn from mistakes',
    apiUrl: 'API endpoint', apiKey: 'API key', model: 'Model',
    partyRouterModel: 'Party routing model', maxConcurrentRequests: 'Concurrent AI requests', advertisedHostname: 'Client connection address',
    hostname: 'Listen address', port: 'Port', maxOnline: 'Maximum players', pvp: 'PvP server', enabled: 'Enabled',
    path: 'World database path', reasoningEffort: 'Reasoning effort', completionLimitParam: 'Completion limit parameter' };
labels.llmGoalManagementEnabled = 'AI clan goals';
labels.llmTitleManagementEnabled = 'AI clan member titles';
labels.localCrestGenerationEnabled = 'Local clan crest generation';
const humanize = key => labels[key] || key.replace(/([A-Z])/g, ' $1').replace(/^./, char => char.toUpperCase());

function element(tag, className, text) {
    const node = document.createElement(tag);
    if (className) node.className = className;
    if (text !== undefined) node.textContent = text;
    return node;
}
const notificationTimers = new Map();
function dismissNotification(id) {
    clearTimeout(notificationTimers.get(id));
    notificationTimers.delete(id);
    $(id).hidden = true;
}
function showNotification(id) {
    dismissNotification(id);
    $(id).hidden = false;
    notificationTimers.set(id, setTimeout(() => dismissNotification(id), 5000));
}
let errorSources = [], toastSource, toastValues;
function localMessage(source) {
    if (!source || language === 'en' || Object.hasOwn(catalog.messages, source)) return t(source);
    for (const [pattern, translation] of messagePatterns) {
        const match = pattern.exec(source);
        if (!match) continue;
        const values = match.groups;
        if (values.key) {
            // Config validation can identify a field by its INI key, full path or display label.
            for (const section of sections) {
                const field = section.fields.find(field => field.key === values.key || field.label === values.key
                    || `${field.section}.${field.key}` === values.key);
                if (!field) continue;
                values.key = catalog.fields[`${field.section}.${field.key}`]?.label || field.label || humanize(field.key);
                break;
            }
        }
        if (values.choices) values.choices = values.choices.split(', ').map(choice => t(choice === 'default' ? 'Default (automatic)' : choice)).join(', ');
        return translation.replace(/\{(\w+)\}/g, (_, key) => values[key]);
    }
    return source;
}
function error(message) {
    errorSources = (Array.isArray(message) ? message : [message]).map(item =>
        String(item).replace(/^Error invoking remote method '[^']+': Error: /, ''));
    $('error-message').textContent = errorSources.map(localMessage).join(' ');
    showNotification('error-banner');
}
function toast(message, values) {
    toastSource = message;
    toastValues = values;
    $('toast').textContent = t(message, values);
    showNotification('toast');
}
async function run(work) {
    if (actionPending) return;
    actionPending = true;
    dismissNotification('error-banner');
    render();
    try { return await work(); }
    catch (cause) { error(cause.message); }
    finally { actionPending = false; render(); }
}
function render(next) {
    if (next) state = { ...state, ...next };
    if (state.error && state.error !== lastError) error(state.error);
    lastError = state.error;
    const running = state.phase !== 'stopped';
    const locked = state.busy || actionPending;
    const ready = state.installed && state.geodata?.valid;
    const percent = Math.max(0, Math.min(100, Math.floor(state.progress?.percent || 0)));
    $('status-pill').classList.toggle('online', state.phase === 'running');
    $('status-pill').classList.toggle('transitioning', ['starting', 'stopping'].includes(state.phase));
    document.querySelector('.server-panel').classList.toggle('running', state.phase === 'running');
    $('status-pill').lastElementChild.textContent = { stopped: t('Server offline'), starting: t('Starting server'), running: t('Server online'), stopping: t('Saving & stopping') }[state.phase];
    $('installation-path').textContent = state.root || t('No installation folder selected');
    $('installation-path').title = state.root || '';
    $('reveal-folder').hidden = !state.root;
    $('manage-folder').textContent = state.root ? t('Change folder') : t('Choose folder');
    $('manage-folder').disabled = locked || running;
    $('server-subtitle').textContent = state.updatePending ? t('Update installed · start to verify') : state.installed ? t('Local server · Chronicle 4') : state.root ? t('Ready to install the latest stable release.') : t('Select a server folder to get started.');
    $('server-version').textContent = state.version?.split(' ·')[0] || t('Not installed');
    $('server-version').title = localMessage(state.version) || '';
    $('geodata-status').textContent = state.geodata?.valid ? t('Verified · Chronicle 4') : state.installed ? t('Needs verification') : t('Not installed');
    $('geodata-status').style.color = state.geodata?.valid ? 'var(--green)' : '';
    $('server-status').textContent = state.busy ? { backup: t('Managing backup…'), wipe: t('Wiping data…'), settings: t('Saving settings…'), files: t('Preparing files…') }[state.operation] || t('Working…') : { starting: t('Starting…'), running: t('Online'), stopping: t('Saving world…'), stopped: ready ? t('Stopped · ready') : state.installed ? t('Setup required') : t('Waiting for setup') }[state.phase];
    $('primary-action').classList.toggle('stop', running);
    $('primary-action').classList.toggle('working', state.busy && state.operation === 'files' || ['starting', 'stopping'].includes(state.phase));
    $('primary-action').disabled = locked || state.phase === 'stopping';
    $('primary-action').firstElementChild.textContent = running ? '■' : '▶';
    $('primary-label').textContent = state.busy && state.operation === 'files' ? t('Preparing…') : running ? state.phase === 'stopping' ? t('Stopping…') : state.phase === 'starting' ? t('Starting…') : t('Stop server') : !state.root ? t('Set up server') : !state.installed ? t('Install server') : !ready ? t('Prepare server') : t('Start server');
    $('server-hint').textContent = state.connection ? t('Login server: {address}', { address: state.connection.address }) : t('Install or connect an existing server.');
    renderPopulation();
    $('progress-label').textContent = localMessage(state.progress?.label) || t('Choose a server folder');
    $('progress-percent').textContent = `${percent}%`;
    $('download-progress').value = percent;
    $('download-area').hidden = !state.busy || state.operation !== 'files';
    $('progress-indicator').classList.toggle('active', state.busy);
    $('download-detail').textContent = state.progress?.total ? `${formatBytes(state.progress.bytes)} / ${formatBytes(state.progress.total)}`
        : ready ? t('Server files and geodata verified.') : t('Preparing server files and geodata.');
    $('observer-button').disabled = state.phase !== 'running';
    $('updates-check').disabled = locked;
    $('repair-geodata').disabled = locked || running || !state.installed;
    const serverDownload = state.serverDownload?.tag === state.latest?.tag ? state.serverDownload : null;
    $('install-update').disabled = locked || !state.latest || state.latest.launcherUpdateRequired || state.updatePending
        || serverDownload?.status === 'downloading' || running && (!state.latest.updateAvailable || serverDownload?.status === 'ready');
    $('install-update').textContent = serverDownload?.status === 'downloading' ? t('Downloading… {percent}%', { percent: Math.floor(serverDownload.percent || 0) })
        : running && state.latest?.updateAvailable ? serverDownload?.status === 'ready' ? t('Stop server to apply') : t('Download server update')
            : state.latest?.updateAvailable && state.installed ? t('Update server') : state.installed ? t('Verify server files') : t('Install latest release');
    $('update-dot').hidden = !(state.latest?.updateAvailable && state.installed || ['available', 'downloaded'].includes(state.launcherUpdate?.status));
    renderLauncherUpdate(locked);
    $('channel-label').textContent = state.releaseChannel === 'preview' ? t('PREVIEW') : t('BETA');
    $('preview-notice').hidden = state.releaseChannel !== 'preview';
    $('server-release-label').textContent = state.releaseChannel === 'preview' ? t('SERVER · PREVIEW') : t('SERVER · STABLE');
    renderReleaseNotes();
    if (state.latest) {
        $('update-title').textContent = !state.installed ? t('{tag} is ready to install', { tag: state.latest.tag }) : state.latest.updateAvailable ? t('{tag} is available', { tag: state.latest.tag }) : t('The server is up to date.');
        $('update-description').textContent = !state.installed ? t('Choose a folder to install the server.') : state.latest.updateAvailable ? t('Installed: {version}. Your database and settings will be preserved.', { version: state.version?.split(' ·')[0] }) : t('Installed: {tag}. You can verify release files at any time.', { tag: state.latest.tag });
        if (state.latest.launcherUpdateRequired) $('update-description').textContent = t('Update the launcher above before installing this server release.');
        if (state.updatePending) $('update-description').textContent = t('Start the server to verify this update.');
        if (serverDownload?.status === 'downloading') $('update-description').textContent = t('{progress}… The running world is unaffected.', { progress: localMessage(serverDownload.label || 'Downloading server release') });
        if (serverDownload?.status === 'ready') $('update-description').textContent = t('{tag} is downloaded and verified. Stop the server to install it.', { tag: serverDownload.tag });
        if (serverDownload?.error) $('update-description').textContent = localMessage(serverDownload.error);
    } else {
        $('update-title').textContent = state.updateCheckStatus === 'checked' ? t('No updates available') : t('Server updates');
        $('update-description').textContent = state.updateCheckStatus === 'checked' ? t('The server is up to date.')
            : state.updateCheckStatus === 'checking' ? t('Checking for server updates…') : t('Check for server updates.');
    }
    if (state.updateCheckStatus === 'checking') $('update-description').textContent = t('Checking for server updates…');
    if (state.updateCheckError) {
        $('update-title').textContent = t('Unable to check for updates');
        $('update-description').textContent = localMessage(state.updateCheckError);
    }
    $('console-status').textContent = t(`SERVER ${state.phase.toUpperCase()}`);
    const output = state.logs.map(entry => `${logTimeFormat.format(entry.at)}  ${entry.line}`).join('\n');
    if (output && $('console-output').textContent !== output) {
        $('console-output').textContent = output;
        if ($('auto-scroll').checked) $('console-output').scrollTop = $('console-output').scrollHeight;
    }
    $('save-settings').disabled = !dirty.size || locked || running;
    $('settings-notice').textContent = running ? t('Stop your server before saving settings. Your edits are kept here until you save.') : dirty.size ? dirty.size === 1 ? t('1 unsaved change. Changes apply on the next server start.') : t('{count} unsaved changes. Changes apply on the next server start.', { count: dirty.size }) : t('Changes apply the next time you start the server.');
    renderWorld(locked, running);
    renderActivity();
    renderUptime();
    if (state.launcherVersion) $('launcher-version').textContent = state.launcherVersion;
    if (state.root !== settingsRoot && sections.length) { sections = []; dirty.clear(); settingsRoot = null; }
    renderAiTest();
}

function aiFormKey() {
    return JSON.stringify([state.root, sections.flatMap(section => section.fields.filter(field => field.section === 'AI'
        || field.section === 'ClanSimulation' && ['enabled', 'strategicManagementEnabled', 'llmGoalManagementEnabled', 'llmTitleManagementEnabled'].includes(field.key))
        .map(field => [field.section, field.key, dirty.get(`${field.section}.${field.key}`)?.value ?? field.value]))]);
}
function renderAiTest() {
    $('ai-test-panel').hidden = selectedSection !== 'AI' || !state.installed;
    const testing = state.aiTest?.phase === 'testing';
    $('test-ai').disabled = actionPending || aiTestPending || state.busy || testing || !state.installed;
    $('test-ai').textContent = testing || aiTestPending ? t('Testing…') : t('Test AI');
    const stale = aiTestFormKey !== null && aiTestFormKey !== aiFormKey();
    const result = stale || aiTestPending && !testing ? null : state.aiTest;
    $('ai-test-summary').textContent = stale ? t('Settings changed. Run the test again for these values.')
        : aiTestPending && !result ? t('Starting AI checks…')
            : result?.phase === 'testing' ? t('Testing… Results appear as each check finishes.') : localMessage(result?.message) || t('Ready to test.');
    $('ai-test-summary').dataset.status = result?.phase || 'idle';
    const target = $('ai-test-results');
    target.replaceChildren();
    for (const check of result?.checks || []) {
        const row = element('div', 'ai-test-result');
        row.dataset.status = check.status;
        const heading = element('div', 'ai-test-result-heading');
        heading.append(element('strong', '', t(check.label)), element('span', 'ai-test-status', {
            pending: t('Waiting'), testing: t('Testing…'), passed: t('Passed'), failed: check.required ? t('Failed') : t('Unavailable · optional'), skipped: t('Skipped')
        }[check.status]));
        row.append(heading, element('small', 'muted', `${check.model}${check.latencyMs === null ? '' : ` · ${(check.latencyMs / 1000).toFixed(2)} s`}`));
        if (check.message && check.status !== 'passed') row.append(element('p', '', localMessage(check.message)));
        if (check.reply) row.append(element('pre', 'ai-test-reply', check.reply));
        target.append(row);
    }
}
function renderLauncherUpdate(locked) {
    const update = state.launcherUpdate || { status: 'idle', currentVersion: state.launcherVersion };
    const busy = ['checking', 'downloading', 'installing'].includes(update.status);
    $('launcher-update-title').textContent = update.availableVersion && ['available', 'downloading', 'downloaded', 'installing'].includes(update.status)
        ? t(update.status === 'downloaded' ? 'Launcher {version} is ready' : 'Launcher {version} is available', { version: update.availableVersion }) : `${t('L2Solo Launcher')} ${update.currentVersion || ''}`;
    $('launcher-update-description').textContent = localMessage(update.error) || ({ idle: t('Check for launcher updates.'), checking: t('Checking for launcher updates…'),
        current: t('The launcher is up to date.'), available: update.supported ? t('Download in the background. The server can keep running.')
            : api?.platform === 'darwin' ? t('Download the DMG, then quit the launcher and replace the app. Your server folder and settings are kept.') : t('Download the installer from GitHub to update this build.'),
        downloading: t('Downloading… {percent}%', { percent: Math.floor(update.percent || 0) }), downloaded: t('Ready to install. Restarting the launcher will save and stop the server first.'),
        installing: t('Stopping the server and restarting the launcher…') }[update.status] || t('Check for updates to try again.'));
    $('launcher-update-action').textContent = update.status === 'downloaded' ? t('Update & restart') : ['available', 'downloading'].includes(update.status)
        ? update.supported ? update.status === 'downloading' ? t('Downloading…') : t('Download update') : api?.platform === 'darwin' ? t('Download DMG ↗') : t('Download installer ↗') : t('Check for updates');
    $('launcher-update-action').disabled = busy || locked;
    $('launcher-update-progress').hidden = update.status !== 'downloading';
    $('launcher-update-progress').value = update.percent || 0;
}
function releaseNotesSource() {
    if (state.latest?.notes) return state.latest;
    const update = state.launcherUpdate;
    if (update?.notes && update.availableVersion) return { ...update, tag: `launcher-v${update.availableVersion}` };
    return state.latest || null;
}
function renderReleaseNotes() {
    const release = releaseNotesSource();
    const notes = release ? release.notes || t('No release notes available.')
        : state.updateCheckStatus === 'checked' || state.launcherUpdate?.status === 'current' ? t('No new release notes.') : t('Check for updates to load release notes.');
    if (notes !== renderedReleaseNotes) {
        $('release-notes').innerHTML = releaseMarkdown.render(notes);
        renderedReleaseNotes = notes;
    }
    $('release-tag').textContent = release?.tag || '—';
    $('release-date').textContent = release?.publishedAt ? date(release.publishedAt) : '';
    $('release-link').hidden = !release?.url;
}
function formatBytes(bytes) {
    const gib = bytes >= 1024 ** 3;
    return (bytes / 1024 ** (gib ? 3 : 2)).toLocaleString(language, { style: 'unit',
        unit: gib ? 'gigabyte' : 'megabyte', minimumFractionDigits: 1, maximumFractionDigits: 1 });
}
function date(value) { const parsed = new Date(value); return Number.isNaN(parsed.getTime()) ? '' : parsed.toLocaleDateString(language, { month: 'short', day: 'numeric', year: 'numeric', timeZone: 'UTC' }); }
function renderUptime() {
    const seconds = state.startedAt ? Math.max(0, Math.floor((Date.now() - state.startedAt) / 1000)) : null;
    $('server-uptime').textContent = seconds === null ? '—' : `${Math.floor(seconds / 3600)}:${String(Math.floor(seconds / 60) % 60).padStart(2, '0')}:${String(seconds % 60).padStart(2, '0')}`;
}
function renderPopulation() {
    const population = state.population;
    $('population-area').hidden = state.phase !== 'running';
    const fresh = population && Date.now() - population.updatedAt < 10000;
    $('population-counts').textContent = fresh ? t('Bot population') : t('Waiting for population…');
    $('population-capacity').textContent = fresh ? `${population.bots.toLocaleString(language)} / ${population.capacity.toLocaleString(language)}` : '—';
    $('population-players').textContent = fresh ? t('Players online: {count}', { count: population.players.toLocaleString(language) }) : t('Players online: —');
    $('population-progress').max = fresh ? Math.max(1, population.capacity) : 1;
    $('population-progress').value = fresh ? population.bots : 0;
    $('population-progress').setAttribute('aria-valuetext', fresh ? t('{count} of {capacity} dynamic bots', { count: population.bots, capacity: population.capacity }) : t('Bot population unavailable'));
}
function settingValueHint(value, unit) {
    const n = Number(value);
    if (!String(value).trim() || !Number.isFinite(n) || n < 0) return '';
    const number = value => value.toLocaleString(language, { maximumFractionDigits: 2 });
    if (unit === 'bytes') {
        const scale = n >= 1024 ** 3 ? [1024 ** 3, 'GiB'] : n >= 1024 ** 2 ? [1024 ** 2, 'MiB'] : n >= 1024 ? [1024, 'KiB'] : [1, 'B'];
        return `${number(n / scale[0])} ${t(scale[1])} · ${t('bytes')}`;
    }
    if (unit === 'ms' || unit === 'seconds') {
        const seconds = unit === 'ms' ? n / 1000 : n;
        const scale = seconds >= 86400 ? [86400, 'days'] : seconds >= 3600 ? [3600, 'h'] : seconds >= 60 ? [60, 'min'] : seconds >= 1 ? [1, 's'] : [0.001, 'ms'];
        return `${number(seconds / scale[0])} ${t(scale[1])} · ${t(unit === 'ms' ? 'milliseconds' : 'seconds')}`;
    }
    return '';
}
function renderActivity() {
    const entries = (state.logs || []).slice(-4);
    $('recent-activity').replaceChildren();
    if (!entries.length) $('recent-activity').append(element('p', 'muted', t('No server activity yet.')));
    for (const entry of entries) {
        const row = element('div', 'activity-line');
        row.append(element('time', '', logTimeFormat.format(entry.at)), element('span', '', entry.line));
        $('recent-activity').append(row);
    }
}
function renderWorld(locked, running) {
    const world = state.world;
    const backups = world?.backups || [];
    const available = state.installed && world?.supported && !locked && !running && !state.updatePending;
    const canCreate = available && world.databaseExists;
    $('quick-backup').disabled = !canCreate;
    $('create-backup').disabled = !canCreate;
    $('quick-backup').lastChild.textContent = state.operation === 'backup' ? t('Working…') : t('Create backup');
    $('create-backup').lastChild.textContent = state.operation === 'backup' ? t('Working…') : t('Create backup');
    $('backup-name').disabled = !canCreate;
    $('backups-folder').disabled = !state.installed;
    $('refresh-backups').disabled = locked || !state.installed;
    $('backup-notice').textContent = !state.installed ? t('Select an installed server to manage its world data.')
        : world && !world.supported ? t('Update this server to enable backups and world management.')
            : running ? t('Stop the server before creating, restoring or deleting backups and wiping data.')
                : !world?.databaseExists ? t('No world database yet. Start and stop the server to create one, or restore a backup.')
                    : t('Backups include the world database and its history. Server settings are kept separately.');
    $('latest-backup').textContent = backups[0]?.name || t('No backups yet');
    $('backup-summary-detail').textContent = backups[0] ? t('{date} · {size} · {count} saved', { date: date(backups[0].createdAt), size: formatBytes(backups[0].sizeBytes), count: backups.length })
        : running ? t('Stop the server to create a world backup.') : t('Back up the world database and its history.');
    $('backup-count').textContent = backups.length;
    const key = JSON.stringify([language, state.root, backups]);
    if (renderedBackups !== key) {
        renderedBackups = key;
        $('backup-list').replaceChildren();
        if (!backups.length) $('backup-list').append(element('p', 'empty-state', t('No backups yet.')));
        for (const backup of backups) {
            const row = element('div', 'backup-row');
            const description = element('div');
            description.append(element('strong', '', backup.name), element('small', '', `${new Date(backup.createdAt).toLocaleString(language)} · ${formatBytes(backup.sizeBytes)}`));
            const actions = element('div', 'backup-actions');
            for (const action of ['load', 'delete']) {
                const button = element('button', action === 'load' ? 'quiet-button' : 'text-button', action === 'load' ? t('Restore') : t('Delete'));
                button.dataset.backupAction = action;
                button.setAttribute('aria-label', `${action === 'load' ? t('Restore') : t('Delete')} ${backup.name}`);
                button.addEventListener('click', () => run(async () => {
                    const restore = action === 'load';
                    if (!await confirmAction(restore ? t('Restore backup?') : t('Delete backup?'), restore
                        ? t('Restore “{name}”? This replaces the current world and its history. Create a backup first if you want to keep the current world.', { name: backup.name })
                        : t('Permanently delete “{name}”? The current world will stay unchanged.', { name: backup.name }), restore ? t('Restore backup') : t('Delete backup'))) return;
                    render(await api.backup(action, { id: backup.id, confirmed: true }));
                    toast(restore ? 'World restored from backup.' : 'Backup deleted.');
                }));
                actions.append(button);
            }
            row.append(description, actions);
            $('backup-list').append(row);
        }
    }
    for (const button of document.querySelectorAll('[data-backup-action]')) button.disabled = !available;
    const phrase = t(`WIPE ${$('wipe-scope').value.toUpperCase()}`);
    $('wipe-phrase').textContent = phrase;
    $('wipe-confirmation').placeholder = phrase;
    $('wipe-scope').disabled = !canCreate;
    $('wipe-confirmation').disabled = !canCreate;
    $('wipe-button').disabled = !canCreate || $('wipe-confirmation').value.trim() !== phrase;
    $('wipe-button').textContent = state.operation === 'wipe' ? t('Wiping…') : t('Wipe selected data');
}
function confirmAction(title, description, label) {
    const dialog = $('confirm-dialog');
    $('confirm-title').textContent = title;
    $('confirm-description').textContent = description;
    $('confirm-action').textContent = label;
    dialog.returnValue = 'cancel';
    return new Promise(resolve => {
        dialog.addEventListener('close', () => resolve(dialog.returnValue === 'confirm'), { once: true });
        dialog.showModal();
    });
}
async function createBackup(name) {
    render(await api.backup('create', { name }));
    $('backup-name').value = '';
    toast('World backup created.');
}

async function showView(view) {
    currentView = view;
    for (const node of document.querySelectorAll('.view')) node.hidden = node.id !== `view-${view}`;
    for (const node of document.querySelectorAll('.nav-item')) {
        node.classList.toggle('active', node.dataset.view === view);
        node.setAttribute('aria-current', node.dataset.view === view ? 'page' : 'false');
    }
    renderPageName();
    document.querySelector('main').scrollTop = 0;
    if (view === 'backups' && state.installed) render(await api.world());
    if (view === 'settings') {
        $('settings-empty').hidden = state.installed;
        $('settings-workspace').hidden = !state.installed;
        if (state.installed && (!sections.length || settingsRoot !== state.root)) await loadSettings();
    }
    if (view === 'console' && $('auto-scroll').checked) $('console-output').scrollTop = $('console-output').scrollHeight;
}
function renderPageName() {
    $('page-name').textContent = { home: t('Home'), backups: t('Backups & data'), settings: t('Server settings'), updates: t('Updates'), console: t('Console') }[currentView];
}
async function loadSettings() {
    sections = await api.settings();
    settingsRoot = state.root;
    dirty.clear();
    aiTestFormKey = state.aiTest ? aiFormKey() : null;
    renderSettingsNav();
    renderFields();
    render();
}
function renderSettingsNav() {
    $('settings-nav').replaceChildren();
    for (const section of ['Quick setup', ...sections.map(section => section.id)]) {
        const button = element('button', section === selectedSection ? 'active' : '', t(names[section] || section));
        button.addEventListener('click', () => { selectedSection = section; $('settings-search').value = ''; renderSettingsNav(); renderFields(); });
        $('settings-nav').append(button);
    }
}
function renderFields() {
    const search = $('settings-search').value.trim().toLowerCase();
    const target = $('settings-fields');
    target.replaceChildren();
    for (const section of sections) {
        const sectionName = t(names[section.id] || section.id);
        let fields = section.fields.map(field => {
            const translation = catalog.fields[`${field.section}.${field.key}`];
            return { ...field, group: t(field.group), label: translation?.label || field.label || humanize(field.key),
                description: translation?.description || t(field.description) };
        }).filter(field => {
            if (search) return [sectionName, section.id, field.key, field.group, field.label, field.description]
                .join(' ').toLowerCase().includes(search);
            if (selectedSection === 'Quick setup') return field.featured && ['General', 'BotPopulation', 'AI', 'WorldObserver'].includes(section.id);
            return section.id === selectedSection;
        });
        if (!fields.length) continue;
        fields = fields.slice().sort((a, b) => a.order - b.order || a.key.localeCompare(b.key));
        const group = element('div', 'settings-group');
        group.append(element('h3', '', sectionName));
        const showSubgroups = new Set(fields.map(field => field.group)).size > 1;
        let previousGroup = null;
        for (const field of fields) {
            if (showSubgroups && previousGroup !== field.group) group.append(element('h4', 'settings-subheading', field.group));
            previousGroup = field.group;
            const key = `${field.section}.${field.key}`;
            const value = dirty.get(key)?.value ?? field.value;
            const row = element('div', 'field-row');
            const text = element('div', 'field-label');
            const label = element('label', '', field.label);
            label.htmlFor = `setting-${key}`;
            text.append(label);
            const description = element('small', '', field.description);
            description.id = `help-${key}`;
            text.append(description);
            let input;
            if (field.type === 'select') {
                input = element('select');
                if (!field.options.includes(value)) {
                    const unknown = element('option', '', t('Unsupported value: {value}', { value: value || t('(empty)') }));
                    unknown.value = value;
                    unknown.disabled = true;
                    input.append(unknown);
                }
                for (const choice of field.options) {
                    const name = field.key === 'speechLanguage' ? { en: 'English', pt: 'Português', fr: 'Français', es: 'Español' }[choice] : null;
                    const option = element('option', '', name || t(choice || 'Default (automatic)'));
                    option.value = choice;
                    input.append(option);
                }
                input.value = value;
            } else {
                input = element('input');
                input.type = field.type === 'boolean' ? 'checkbox' : field.type === 'password' ? 'password' : 'text';
                input.autocomplete = 'off';
                input.spellcheck = false;
                if (field.type === 'boolean') input.checked = value === 'true';
                else input.value = value;
            }
            input.id = `setting-${key}`;
            input.setAttribute('aria-describedby', description.id);
            const hint = field.unit ? element('small', 'field-value-hint', settingValueHint(value, field.unit)) : null;
            input.addEventListener('input', () => {
                const next = field.type === 'boolean' ? String(input.checked) : input.value;
                if (hint) hint.textContent = settingValueHint(next, field.unit);
                if (next === field.value) dirty.delete(key);
                else dirty.set(key, { section: field.section, key: field.key, value: next });
                render();
            });
            if (hint) {
                const control = element('div', 'field-control');
                control.append(input, hint);
                row.append(text, control);
            } else row.append(text, input);
            group.append(row);
        }
        target.append(group);
    }
    if (!target.childElementCount) target.append(element('p', 'muted', t('No settings match your search.')));
    renderAiTest();
}
async function chooseFolder() {
    if (dirty.size && !await confirmAction(t('Unsaved settings'), t('Discard unsaved settings and choose another server folder?'), t('Discard changes'))) return;
    const before = state.root;
    const selected = await api.chooseFolder();
    if (selected.selectionCanceled) return;
    render(selected);
    if (before !== state.root) { sections = []; dirty.clear(); settingsRoot = null; }
    if (state.root && !state.installed) render(await api.install());
    else if (state.root && before !== state.root && !state.geodata?.valid) render(await api.repair());
}
async function checkUpdates() {
    dismissNotification('toast');
    render(await api.checkUpdates());
    const failures = [...new Set([state.updateCheckError, state.launcherUpdate?.error].filter(Boolean))];
    if (failures.length) { error(failures); return; }
    if (state.latest?.updateAvailable) toast('{tag} is available.', { tag: state.latest.tag });
    else if (['available', 'downloading', 'downloaded', 'installing'].includes(state.launcherUpdate?.status)) {
        toast('Launcher {version} is available.', { version: state.launcherUpdate.availableVersion });
    } else toast('Everything is up to date.');
}
async function primaryAction() {
    if (state.phase !== 'stopped') render(await api.stop());
    else if (!state.root) await chooseFolder();
    else if (!state.installed) render(await api.install());
    else if (!state.geodata?.valid) render(await api.repair());
    else render(await api.start());
}
function renderNews(data) {
    newsData = data;
    $('news-grid').replaceChildren();
    $('news-section').hidden = data.preview || !data.articles.length;
    if (data.preview) return;
    for (const article of data.articles.slice(0, 3)) {
        const card = element('button', 'news-card');
        card.append(element('span', 'news-category', article.category), element('h4', '', article.title), element('p', '', article.excerpt));
        const bottom = element('div', 'news-card-bottom');
        bottom.append(element('span', '', date(article.publishedAt)), element('span', '', '↗'));
        card.append(bottom);
        card.addEventListener('click', () => run(() => api.openLink(article.url)));
        $('news-grid').append(card);
    }
}
for (const node of document.querySelectorAll('[data-view]')) node.addEventListener('click', () => { showView(node.dataset.view).catch(cause => error(cause.message)); });
for (const node of document.querySelectorAll('[data-link]')) node.addEventListener('click', () => run(() => api.openLink(node.dataset.link)));
$('primary-action').addEventListener('click', () => run(primaryAction));
$('manage-folder').addEventListener('click', () => run(chooseFolder));
$('reveal-folder').addEventListener('click', () => run(() => api.openFolder()));
$('updates-folder').addEventListener('click', () => run(() => api.openFolder()));
$('updates-check').addEventListener('click', () => run(checkUpdates));
$('launcher-update-action').addEventListener('click', () => run(async () => {
    const update = state.launcherUpdate;
    if (update?.status === 'downloaded') {
        if (dirty.size && !await confirmAction(t('Unsaved settings'), t('Your unsaved settings will be discarded when the launcher restarts.'), t('Continue'))) return;
        if (!await confirmAction(t('Update launcher?'), t('Save and stop the server, then install the downloaded launcher update and restart the application?'), t('Update & restart'))) return;
        render(await api.installLauncherUpdate());
    } else if (update?.status === 'available') {
        if (update.supported) render(await api.downloadLauncherUpdate());
        else await api.openLauncherRelease();
    } else await checkUpdates();
}));
$('install-update').addEventListener('click', () => run(async () => {
    if (state.phase !== 'stopped') { render(await api.downloadServerUpdate()); return; }
    if (!state.root) await chooseFolder(); else render(await api.install());
    if (currentView === 'settings') await loadSettings();
}));
$('repair-geodata').addEventListener('click', () => run(async () => { render(await api.repair()); toast('Geodata verified. Your world is ready.'); }));
$('observer-button').addEventListener('click', () => run(() => api.openObserver()));
$('release-link').addEventListener('click', () => run(() => api.openLink(releaseNotesSource().url)));
$('release-notes').addEventListener('click', event => {
    const link = event.target.closest('a');
    if (!link) return;
    event.preventDefault();
    run(() => api.openLink(new URL(link.getAttribute('href'), releaseNotesSource()?.url).href));
});
$('settings-search').addEventListener('input', renderFields);
$('save-settings').addEventListener('click', () => run(async () => {
    sections = await api.saveSettings([...dirty.values()]);
    dirty.clear(); renderSettingsNav(); renderFields(); toast('Settings saved. They will apply on the next server start.');
}));
$('test-ai').addEventListener('click', async () => {
    if ($('test-ai').disabled) return;
    aiTestPending = true;
    const previousFormKey = aiTestFormKey;
    aiTestFormKey = aiFormKey();
    renderAiTest();
    try { render(await api.testAi([...dirty.values()])); }
    catch (cause) { aiTestFormKey = previousFormKey; error(cause.message); }
    finally { aiTestPending = false; renderAiTest(); }
});
$('dismiss-error').addEventListener('click', () => dismissNotification('error-banner'));
$('quick-backup').addEventListener('click', () => run(() => createBackup()));
$('backup-form').addEventListener('submit', event => { event.preventDefault(); if (!$('create-backup').disabled) run(() => createBackup($('backup-name').value)); });
$('refresh-backups').addEventListener('click', () => run(async () => { render(await api.world()); }));
$('backups-folder').addEventListener('click', () => run(() => api.openBackups()));
$('wipe-scope').addEventListener('change', () => { $('wipe-confirmation').value = ''; wipeResult = null; $('wipe-result').textContent = ''; render(); });
$('wipe-confirmation').addEventListener('input', () => render());
$('wipe-form').addEventListener('submit', event => {
    event.preventDefault();
    const scope = $('wipe-scope').value;
    const confirmation = `WIPE ${scope.toUpperCase()}`;
    if ($('wipe-button').disabled || $('wipe-confirmation').value.trim() !== t(confirmation)) return;
    run(async () => {
        if (!await confirmAction(t('Wipe world data?'), t({ all: 'Permanently remove the entire world? Your backups will be kept.', bots: 'Permanently remove all bots and their data? Your backups will be kept.', players: 'Permanently remove all players and their data? Your backups will be kept.' }[scope]), t('Wipe data'))) return;
        render(await api.wipe(scope, confirmation));
        $('wipe-confirmation').value = '';
        wipeResult = state.world.result;
        $('wipe-result').textContent = t('Removed {characters} characters and {accounts} accounts.', wipeResult);
        toast('Selected world data wiped.');
    });
});
async function changePreferences() {
    const theme = $('theme'), locale = $('language');
    theme.disabled = locale.disabled = true;
    try {
        const preferences = await api.setPreferences({ theme: theme.value, language: locale.value });
        if (language === preferences.language) return;
        applyPreferences(preferences);
        renderPageName();
        renderSettingsNav();
        renderFields();
        render();
        if (newsData) renderNews(newsData);
        if (wipeResult) $('wipe-result').textContent = t('Removed {characters} characters and {accounts} accounts.', wipeResult);
        if (!$('toast').hidden) $('toast').textContent = t(toastSource, toastValues);
        if (!$('error-banner').hidden) $('error-message').textContent = errorSources.map(localMessage).join(' ');
    } catch (cause) {
        const saved = await api.preferences();
        theme.value = saved.theme;
        locale.value = saved.language;
        error(cause.message);
    } finally { theme.disabled = locale.disabled = false; }
}
$('theme').addEventListener('change', changePreferences);
$('language').addEventListener('change', changePreferences);
setInterval(() => { renderUptime(); renderPopulation(); }, 1000);
if (api) {
    api.preferences().then(preferences => {
        applyPreferences(preferences);
        api.onState(render);
        api.state().then(render).catch(cause => error(cause.message));
        api.news().then(renderNews).catch(cause => error(cause.message));
    }).catch(cause => error(cause.message));
} else error(t('Open this interface through the L2Solo desktop launcher.'));
