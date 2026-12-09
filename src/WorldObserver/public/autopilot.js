(() => {
    const el = id => document.getElementById(id);
    const choices = new Map();
    const lootNotes = {
        bot: observerText('Keep supplies and planned upgrades. Sell or store surplus, including items in a full starting bag. Carry a Scroll of Escape for blocked unloading trips and buy a replacement in town.'),
        warehouse: observerText('New drops go straight to your personal warehouse.'),
        keep: observerText('New drops stay in the character’s inventory.')
    };
    let state, selectedId, editingId, working = false, refreshing = false;
    let farmLoot, progressionLoot;
    let requestId = 0, searchId = 0, searchTimer;
    const selected = () => state?.characters.find(row => row.id === selectedId);

    async function api(op, body) {
        const init = body === undefined ? {} : {
            method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(body)
        };
        const response = await fetch('/observer/api/autopilot/' + op, init);
        const result = await response.json();
        if (!response.ok) throw new Error(WorldObserverI18n.serverMessage(result.error) || observerText('Request failed.'));
        return result;
    }
    function statusOf(row) {
        if (row.active) return ['active', observerText('On autopilot')];
        if (row.accountOnline) return ['online', observerText('Account in game')];
        if (row.otherActive) return ['busy', observerText('Account busy')];
        if (row.activity === 'Goal reached') return ['complete', observerText('Goal reached')];
        if (row.activity === 'Character died') return ['interrupted', observerText('Run interrupted')];
        if (row.activity && row.activity !== 'Offline') return ['stopped', observerText('Stopped')];
        return ['idle', observerText('Offline')];
    }
    function setStatus(node, row) {
        const [status, label] = statusOf(row);
        node.dataset.state = status;
        if (node.textContent !== label) node.textContent = label;
    }
    function makeChoice(row) {
        const label = document.createElement('label');
        label.className = 'pilot-choice';
        const radio = document.createElement('input');
        radio.type = 'radio';
        radio.name = 'character';
        radio.value = row.id;
        radio.onchange = () => {
            selectedId = row.id;
            el('problem').textContent = '';
            draw();
        };
        const name = document.createElement('strong'), level = document.createElement('small');
        const status = document.createElement('span');
        status.className = 'pilot-status';
        label.append(radio, name, level, status);
        return { label, radio, name, level, status };
    }
    function renderRoster(rows) {
        const reordered = rows.length !== choices.size || rows.some((row, i) => choices.get(row.id)?.label !== el('roster').children[i]);
        if (reordered) {
            const previous = new Map(choices);
            choices.clear();
            for (const row of rows) choices.set(row.id, previous.get(row.id) || makeChoice(row));
            el('roster').replaceChildren(...Array.from(choices.values(), choice => choice.label));
        }
        for (const row of rows) {
            const { name, level, status } = choices.get(row.id);
            if (name.textContent !== row.name) name.textContent = row.name;
            const caption = observerText('Lv') + ' ' + row.level;
            if (level.textContent !== caption) level.textContent = caption;
            setStatus(status, row);
        }
        el('rosterCount').textContent = rows.length;
        el('rosterMessage').hidden = rows.length > 0;
        if (!rows.length) el('rosterMessage').textContent = observerText('Create a character in the game to start farming.');
    }
    function goalFields() {
        const policy = el('lootPolicy').value;
        el('unloadHelp').hidden = policy !== 'unload';
        el('lootHelp').hidden = policy === 'unload';
        el('lootHelp').textContent = lootNotes[policy] || '';
        const item = el('kind').value === 'item';
        const progression = el('kind').value === 'progression';
        el('botLootOption').disabled = el('botLootOption').hidden = !progression || !state.botLoot;
        el('quantityHelp').hidden = !item;
        el('amountField').hidden = progression;
        el('amount').disabled = progression;
        el('progressionHelp').hidden = !progression;
        el('permissions').hidden = !progression;
        el('recruitClan').disabled = el('recruitClanField').hidden = !selected().clanLeader;
        el('itemLabel').hidden = !item;
        el('item').required = item;
        el('amountLabel').textContent = item ? observerText('Quantity to collect') : observerText('Target level');
        el('amount').min = item ? 1 : selected().level + 1;
        el('amount').max = item ? 2147483647 : state.maxLevel;
    }
    function loadGoal(row) {
        ++searchId;
        clearTimeout(searchTimer);
        el('items').replaceChildren();
        const goal = row.goal;
        el('joinClan').checked = goal?.permissions?.joinClan ?? false;
        el('joinParty').checked = goal?.permissions?.joinParty ?? false;
        el('recruitClan').checked = goal?.permissions?.recruitClan ?? false;
        el('changeEquipment').checked = goal?.permissions?.changeEquipment ?? true;
        el('marketTrade').checked = goal?.permissions?.marketTrade ?? true;
        const kind = goal?.kind === 'progression' ? 'progression' : row.level >= state.maxLevel ? 'item' : goal?.kind || 'level';
        el('kind').value = kind;
        el('amount').value = kind === 'level' ? Math.max(row.level + 1, goal?.amount || 0)
            : goal?.kind === 'item' ? goal.amount : 1;
        el('item').value = goal?.itemId ? goal.itemId + ' · ' + goal.itemName : '';
        const saved = goal?.lootPolicy ?? (goal?.warehouse ? 'warehouse' : 'keep');
        farmLoot = goal && goal.kind !== 'progression' ? saved : 'unload';
        progressionLoot = goal?.kind === 'progression' ? saved : state.botLoot ? 'bot' : 'unload';
        el('lootPolicy').value = kind === 'progression' ? progressionLoot : farmLoot;
    }
    function showReport(row) {
        const { goal, activity } = row;
        el('report').hidden = !row.active && (!activity || activity === 'Offline') && !goal;
        el('activityLabel').textContent = row.active ? observerText('Current activity') : observerText('Last result');
        const activityText = WorldObserverI18n.serverMessage(activity) || observerText('Offline');
        if (el('activity').textContent !== activityText) el('activity').textContent = activityText;
        el('activity').dataset.result = activity === 'Character died' ? 'failure' : activity === 'Goal reached' ? 'success' : '';
        el('goalReport').hidden = !goal;
        if (!goal) return;
        el('goalLabel').textContent = row.active ? observerText('Current goal') : observerText('Last goal');
        const item = goal.kind === 'item';
        el('itemProgress').hidden = !item;
        if (goal.kind === 'progression') {
            el('goalName').textContent = row.equipmentTarget ? observerText('Working toward {0}', row.equipmentTarget) : observerText('Free progression');
            const allowed = goal.permissions || { changeEquipment: true, marketTrade: true };
            el('goalProgress').textContent = [['changeEquipment', observerText('Equipment upgrades')], ['marketTrade', observerText('Market trading')],
                ['joinClan', observerText('Clan invitations')], ['joinParty', observerText('Bot parties')], ['recruitClan', observerText('Clan recruitment')]]
                .filter(([key]) => allowed[key]).map(([, name]) => name).join(' · ') || observerText('Hunting only');
            return;
        }
        if (item) {
            const collected = row.collected || 0;
            el('goalName').textContent = goal.itemName || observerText('Item {0}', goal.itemId);
            el('goalProgress').textContent = observerText('{0} / {1} collected',
                collected.toLocaleString(WorldObserverI18n.locale), goal.amount.toLocaleString(WorldObserverI18n.locale));
            el('itemProgress').max = goal.amount;
            el('itemProgress').value = collected;
        } else {
            const remaining = Math.max(0, goal.amount - row.level);
            el('goalName').textContent = observerText('Reach level {0}', goal.amount);
            el('goalProgress').textContent = remaining
                ? observerText(remaining === 1 ? '{0} level to go' : '{0} levels to go', remaining)
                : observerText('Target level reached');
        }
    }
    function draw() {
        const row = selected();
        for (const [id, choice] of choices) {
            choice.radio.checked = id === selectedId;
            choice.radio.disabled = working;
        }
        el('farm').hidden = !row;
        if (!row) { editingId = null; return; }
        setStatus(el('status'), row);
        el('characterName').textContent = row.name;
        el('characterLevel').textContent = observerText('Level') + ' ' + row.level;
        el('profile').href = '/observer/actors/player/' + row.id;
        showReport(row);
        el('settings').hidden = row.active;
        el('settings').disabled = row.active || working;
        el('runLoot').hidden = !row.active;
        if (row.active) {
            const goal = row.goal;
            const policy = goal?.lootPolicy ?? (goal?.warehouse ? 'warehouse' : 'keep');
            el('runLootName').textContent = { bot: observerText('Use bot loot rules'), unload: observerText('Unload in town when overloaded'), warehouse: observerText('Send to personal warehouse'), keep: observerText('Keep in backpack') }[policy];
        } else {
            if (editingId !== row.id) loadGoal(row);
            el('levelOption').disabled = row.level >= state.maxLevel;
            goalFields();
        }
        editingId = row.active ? null : row.id;
        el('availability').textContent = row.accountOnline ? observerText('Sign out of the game to start autopilot.')
            : row.otherActive ? observerText('Another character on this account is on autopilot.') : '';
        el('start').hidden = row.active;
        el('start').disabled = row.accountOnline || row.otherActive || working;
        el('stop').hidden = !row.active;
        el('stop').disabled = working;
    }
    function update(next) {
        state = next;
        el('progressionOption').disabled = el('progressionOption').hidden = !next.freeProgression;
        if (!selected()) selectedId = (next.characters.find(row => row.active) || next.characters[0])?.id;
        renderRoster(next.characters);
        draw();
    }
    async function refresh() {
        if (refreshing) return;
        refreshing = true;
        const id = ++requestId;
        try {
            const next = await api('status');
            if (id === requestId) {
                update(next);
                window.WorldObserverShell.connection(true);
            }
        } catch (error) {
            if (id !== requestId) return;
            window.WorldObserverShell.connection(false);
            el('rosterMessage').hidden = false;
            el('rosterMessage').textContent = observerText('Could not refresh characters.') + ' ' + error.message;
        } finally { refreshing = false; }
    }
    async function itemSuggestions(query) {
        const response = await fetch('/observer/api/knowledge/items?limit=12&q=' + encodeURIComponent(query));
        if (!response.ok) throw new Error(observerText('Item search failed.'));
        return (await response.json()).items;
    }
    async function action(op, body, itemName) {
        if (working) return;
        working = true;
        ++requestId;
        el('problem').textContent = '';
        draw();
        try {
            if (itemName) {
                const matches = (await itemSuggestions(itemName)).filter(item => item.name.toLowerCase() === itemName.toLowerCase());
                if (matches.length !== 1) throw new Error(observerText('Choose an item from the suggestions or enter its ID.'));
                body.goal.itemId = matches[0].id;
            }
            update(await api(op, body));
        }
        catch (error) { el('problem').textContent = error.message; }
        finally { working = false; draw(); }
    }
    el('lootPolicy').onchange = () => {
        if (el('kind').value === 'progression') progressionLoot = el('lootPolicy').value;
        else farmLoot = el('lootPolicy').value;
        goalFields();
    };
    el('kind').onchange = () => {
        el('amount').value = el('kind').value === 'item' ? 1 : selected().level + 1;
        el('lootPolicy').value = el('kind').value === 'progression' ? progressionLoot : farmLoot;
        goalFields();
    };
    el('item').oninput = () => {
        clearTimeout(searchTimer);
        const id = ++searchId, q = el('item').value.trim();
        el('items').replaceChildren();
        if (q.length < 2) return;
        searchTimer = setTimeout(async () => {
            try {
                const items = await itemSuggestions(q);
                if (id === searchId) el('items').replaceChildren(...items.map(item => new Option(item.name, item.id + ' · ' + item.name)));
            } catch { /* Direct entry by item ID remains available. */ }
        }, 200);
    };
    el('farm').onsubmit = event => {
        event.preventDefault();
        const row = selected();
        if (!row || row.active || row.accountOnline || row.otherActive || working) return;
        const kind = el('kind').value, query = el('item').value.trim();
        const match = /^(\d+)(?:\s*·.*)?$/.exec(query);
        if (kind === 'item' && !query) { el('problem').textContent = observerText('Enter an item name or ID.'); return; }
        const goal = { kind, lootPolicy: el('lootPolicy').value };
        if (kind !== 'progression') goal.amount = Number(el('amount').value);
        else goal.permissions = { joinClan: el('joinClan').checked, changeEquipment: el('changeEquipment').checked,
            marketTrade: el('marketTrade').checked, joinParty: el('joinParty').checked,
            recruitClan: !!row.clanLeader && el('recruitClan').checked };
        if (kind === 'item' && match) goal.itemId = Number(match[1]);
        action('start', { characterId: row.id, goal }, kind === 'item' && !match ? query : null);
    };
    el('stop').onclick = () => {
        const row = selected();
        if (row?.active) action('stop', { characterId: row.id });
    };
    refresh();
    setInterval(() => { if (!document.hidden && !working) refresh(); }, 4000);
})();
