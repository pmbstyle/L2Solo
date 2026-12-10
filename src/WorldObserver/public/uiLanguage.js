(function initWorldObserverUiLanguage(root, factory) {
    const api = factory(typeof module === 'object' && module.exports ? require('./i18n').text : root.observerText);
    if (typeof module === 'object' && module.exports) module.exports = api;
    if (root) root.WorldObserverUiLanguage = api;
})(typeof window !== 'undefined' ? window : globalThis, (observerText) => {
    const LABELS = Object.freeze({
        status: Object.freeze({
            active: observerText('Active'),
            blocked: observerText('Blocked'),
            cancelled: observerText('Cancelled'),
            complete: observerText('Completed'),
            completed: observerText('Completed'),
            executing: observerText('In progress'),
            failed: observerText('Blocked'),
            idle: observerText('Idle'),
            pending: observerText('Queued'),
            paused: observerText('Paused'),
            preparing: observerText('Preparing'),
            running: observerText('Running'),
            succeeded: observerText('Completed')
        }),
        type: Object.freeze({
            adena: 'Adena',
            equipment: observerText('Equipment'),
            item: observerText('Item'),
            operation: observerText('Operation')
        }),
        plan: Object.freeze({
            contribution: observerText('Contribution'),
            craft: observerText('Crafting'),
            farm: observerText('Farming'),
            goal_plan: observerText('Goal planning'),
            market: observerText('Market'),
            party: observerText('Party operation'),
            prepare: observerText('Party preparation'),
            warehouse: observerText('Warehouse')
        }),
        reason: Object.freeze({
            clan_craft_crafter_unavailable: observerText('Waiting for a clan crafter'),
            clan_craft_recipe_unavailable: observerText('No crafting recipe'),
            clan_craft_material_source_unavailable: observerText('Missing materials have no suitable drop source'),
            clan_craft_collecting_materials: observerText('Gathering crafting materials'),
            clan_craft_component_ready: observerText('Crafting components'),
            clan_craft_ready: observerText('Ready to craft'),
            clan_craft_success: observerText('Craft succeeded'),
            clan_craft_failure: observerText('Craft failed; inputs consumed'),
            clan_equipment_craft: observerText('Crafting clan gear'),
            clan_equipment_farm: observerText('Farming clan gear'),
            clan_equipment_market: observerText('Buying clan gear'),
            clan_equipment_prepare: observerText('Preparing a clan party'),
            clan_order_delivered: observerText('Delivered to member'),
            farm_source_selected: observerText('Drop source selected'),
            goal_completed: observerText('Goal completed'),
            item_source_unavailable: observerText('No known drop source'),
            item_level_up: observerText('Member level increased'),
            market_demand_open: observerText('Market request opened'),
            market_no_offer: observerText('No suitable offer'),
            market_offer_available: observerText('Offer available'),
            market_offer_unavailable: observerText('Waiting for an offer'),
            no_equipment_beneficiary: observerText('No compatible upgrade found'),
            party_not_ready: observerText('Party not ready'),
            party_operation_started: observerText('Clan party deployed'),
            party_operation_succeeded: observerText('Clan operation completed'),
            party_ready: observerText('Party ready'),
            player_managed_sync: observerText('Player clan synced'),
            player_order_edit: observerText('Goal updated'),
            player_order_cancel: observerText('Order cancelled'),
            player_order_pause: observerText('Order paused'),
            player_order_replan: observerText('Order replanned'),
            player_order_resume: observerText('Order resumed'),
            stale_snapshot: observerText('World state changed'),
            terminal_level: observerText('Maximum clan level reached'),
            warehouse_delivery_pending: observerText('Waiting to deliver'),
            warehouse_progress: observerText('Warehouse progress')
        }),
        event: Object.freeze({
            player_order_crafted: observerText('Order item crafted'),
            player_order_craft_failed: observerText('Craft attempt failed'),
            player_order_pause: observerText('Goal paused'),
            player_order_resume: observerText('Goal resumed'),
            player_order_cancel: observerText('Goal cancelled'),
            player_order_replan: observerText('Plan recalculated'),
            action_failed: observerText('Action blocked'),
            action_succeeded: observerText('Action completed'),
            equipment_goal_advanced: observerText('Gear goal advanced'),
            equipment_goal_created: observerText('Gear goal created'),
            equipment_goal_updated: observerText('Gear goal updated'),
            goal_completed: observerText('Goal completed'),
            goal_created: observerText('Goal created'),
            goal_plan_selected: observerText('Plan selected'),
            goal_progress: observerText('Goal progress'),
            party_operation_started: observerText('Operation started'),
            party_operation_succeeded: observerText('Operation completed'),
            party_roster_refreshed: observerText('Party roster refreshed'),
            player_order_cancelled: observerText('Order cancelled'),
            player_order_completed: observerText('Order completed'),
            player_order_edit: observerText('Goal updated'),
            player_order_created: observerText('Order created'),
            player_order_paused: observerText('Order paused'),
            player_order_progress: observerText('Order progress'),
            player_order_replanned: observerText('Order replanned'),
            player_order_resumed: observerText('Order resumed')
        }),
        strategy: Object.freeze({
            craft: observerText('Crafting'),
            direct_drop: observerText('Direct drop'),
            farm: observerText('Farming'),
            market: observerText('Market')
        })
    });

    function humanize(value, fallback = '—') {
        if (value === null || value === undefined || value === '') return fallback;
        const raw = String(value).trim();
        const looksLikeCode = /[_-]/.test(raw) || /[a-z0-9][A-Z]/.test(raw) || !/\s/.test(raw);
        if (!looksLikeCode || /^[A-Z0-9.]+$/.test(raw)) return raw || fallback;
        const words = raw
            .replace(/([a-z0-9])([A-Z])/g, '$1 $2')
            .replaceAll('_', ' ')
            .replaceAll('-', ' ')
            .replace(/\s+/g, ' ')
            .trim()
            .toLowerCase()
            .replace(/\bone handed\b/g, 'one-handed');
        return words ? observerText(words.charAt(0).toUpperCase() + words.slice(1)) : fallback;
    }

    function label(group, value, fallback = '—') {
        if (value === null || value === undefined || value === '') return fallback;
        return LABELS[group]?.[String(value)] || humanize(value, fallback);
    }

    return { LABELS, humanize, label };
});
