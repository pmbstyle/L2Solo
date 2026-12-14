const addon = require('../../../NativeAddon').createRequiredLoader([
    'botAiPlanSocialLocationCleanName',
    'botAiPlanSocialLocationLandmarkDir',
    'botAiPlanSocialLocationParseCell'
])();
const { speech: botText } = require('./BotSpeechLanguage');
const Areas = invoke('GameServer/World/WorldAreaCatalog');
const TownRespawn = invoke('GameServer/World/TownRespawn');
const { SPOT_CELL_SIZE } = invoke('GameServer/World/WorldConstants');

function readableName(value) {
    const raw = String(value || '').replace(/\s+/g, ' ').trim();
    const area = Areas.AREAS.find((candidate) => candidate.id === raw);
    if (area) return area.name;
    if (TownRespawn.towns[raw]) return TownRespawn.towns[raw].name;
    return addon.botAiPlanSocialLocationCleanName(raw || undefined);
}

function location(value) {
    if (!value || value.locX == null || value.locY == null) return null;
    const locX = Number(value.locX), locY = Number(value.locY);
    if (!Number.isFinite(locX) || !Number.isFinite(locY)) return null;
    const locZ = value.locZ == null ? undefined : Number(value.locZ);
    return { locX, locY, ...(Number.isFinite(locZ) ? { locZ } : {}) };
}

function landmark(loc) {
    const town = TownRespawn.towns[TownRespawn.getRegionGroup(loc.locX, loc.locY, loc.locZ)];
    if (!town) return '';
    const direction = addon.botAiPlanSocialLocationLandmarkDir(loc.locX - town.locX, loc.locY - town.locY);
    return direction ? botText("the area {0} of {1}", botText(direction), town.name) : town.name;
}

function describe({ spot = null, spotId = null, loc = null, region = null } = {}) {
    const current = location(loc);
    if (current) return Areas.resolve(current)?.name || landmark(current) || readableName(region) || botText("my hunting spot");
    const indexed = spot || (spotId ? invoke('GameServer/Bot/AI/SpotService').findById(spotId) : null);
    const center = location(indexed?.center);
    const name = readableName(indexed?.area?.name || (center && Areas.resolve(center)?.name)) || readableName(indexed?.name);
    if (name) return name;
    if (center) return landmark(center) || readableName(region) || botText("my hunting spot");
    const partitionId = String(spotId || indexed?.id || '').split(':')[1];
    const partition = Areas.AREAS.find((candidate) => candidate.id === partitionId);
    if (partition) return partition.name;
    const cell = addon.botAiPlanSocialLocationParseCell(String(spotId || indexed?.id || ''), SPOT_CELL_SIZE);
    if (cell) {
        const town = TownRespawn.towns[TownRespawn.getRegionGroup(cell.locX, cell.locY)];
        if (town) return botText("the {0} area", town.name);
    }
    return readableName(region) || botText("my hunting spot");
}

module.exports = { describe, forState: (state) => describe({ loc: state?.loc, spotId: state?.spotId, region: state?.currentRegion }) };
