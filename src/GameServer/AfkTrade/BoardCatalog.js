'use strict';

const Index = require('../Item/ItemTemplateIndex');
const categories = new Map([
    ['weapons', 'Weapons'], ['armor', 'Armor'], ['jewelry', 'Jewelry'],
    ['materials', 'Materials'], ['recipes', 'Recipes'], ['shots', 'Ammunition'],
    ['consumables', 'Consumables'], ['books', 'Spellbooks'], ['other', 'Other']
]);
const grades = ['none', 'd', 'c', 'b', 'a', 's'];
function category(kind = '') {
    if (kind.startsWith('Weapon.')) return 'weapons';
    if (kind === 'Armor.Jewel') return 'jewelry';
    if (kind.startsWith('Armor.')) return 'armor';
    if (kind === 'Other.Material') return 'materials';
    if (kind === 'Other.Recipe') return 'recipes';
    if (/Shot|Arrow|Bolt/.test(kind)) return 'shots';
    if (/Potion|Scroll|Food|Elixir/.test(kind)) return 'consumables';
    if (/Book/i.test(kind)) return 'books';
    return 'other';
}

// One lot is one available line or workshop quote, regardless of stack size.
function page(counts, itemName, group, search, offset, compare, grade = '', items = invoke('GameServer/DataCache').items) {
    const groups = new Map();
    const products = [];
    const ranks = new Set();
    const query = search.toLowerCase();
    for (const [id, count] of counts) {
        const item = Index.find(items, id);
        const key = category(item?.template?.kind);
        const bucket = groups.get(key) || { id, lots: 0, types: 0 };
        bucket.lots += count;
        bucket.types++;
        groups.set(key, bucket);
        if (query || group === key) {
            const name = itemName(id);
            if (query && !name.toLowerCase().includes(query)) continue;
            const rank = item?.etc?.rank || 'none';
            ranks.add(rank);
            products.push({ id, name, count, rank });
        }
    }
    const lots = n => n + (n === 1 ? ' offer' : ' offers');
    if (!query && !group) {
        const rows = [];
        for (const [key, name] of categories) {
            const bucket = groups.get(key);
            if (bucket) rows.push({ itemId: bucket.id, name, quantity: lots(bucket.lots),
                mode: bucket.types + (bucket.types === 1 ? ' item' : ' items'),
                select: { command: 'board browse ' + key + ' 0', label: 'Browse' } });
        }
        return { screen: 'categories', title: 'Categories', rows, actions: [] };
    }
    const available = grades.filter(g => ranks.has(g));
    const selected = available.includes(grade) ? grade : '';
    const filtered = selected ? products.filter(p => p.rank === selected) : products;
    filtered.sort((a, b) => a.name.localeCompare(b.name) || a.id - b.id);
    const size = 10;
    const start = Math.min(offset, Math.max(0, Math.ceil(filtered.length / size) - 1) * size);
    const actions = [{ role: 'back', label: 'Categories', command: 'board browse home 0' }];
    if (available.some(g => g !== 'none')) {
        for (const g of ['', ...available]) {
            const label = !g ? 'All grades' : g === 'none' ? 'No-grade' : g.toUpperCase();
            actions.push({role: g === selected ? 'selected-grade' : 'grade', label, command: 'board grade ' + (g || 'all')});
        }
    }
    const browse = 'board browse ' + (query ? 'search' : group) + ' ';
    if (start) actions.push({ role: 'prev', label: 'Previous', command: browse + (start - size) });
    if (start + size < filtered.length) actions.push({ role: 'next', label: 'Next', command: browse + (start + size) });
    return { screen: 'products', title: query ? 'Search results' : categories.get(group), page: start / size + 1,
        rows: filtered.slice(start, start + size).map(p => ({ itemId: p.id, name: p.name, quantity: lots(p.count),
            select: { command: compare(p.id), label: 'Compare' } })), actions };
}
function profile(ownerId) {
    if (!ownerId) return [];
    const actor = invoke('GameServer/World/World').registeredActorById(Number(ownerId))?.session?.actor;
    const state = invoke('GameServer/Bot/Population/BotLifeState').cachedState(Number(ownerId));
    const classId = actor?.fetchClassId?.() ?? state?.stats?.classId;
    const clan = invoke('GameServer/Clan/ClanService').clanOfMember(ownerId);
    const rows = [];
    if (Number.isInteger(classId)) {
        const name = invoke('GameServer/Bot/AI/BotRoles').className(classId);
        if (name) rows.push(['Class ID', classId], ['Class', name]);
    }
    if (clan?.name) rows.push(['Clan', clan.name]);
    return rows;
}
module.exports = { grades, categories, category, page, profile };
