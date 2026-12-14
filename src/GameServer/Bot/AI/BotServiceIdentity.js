const MerchantStoreConfigs = invoke('GameServer/Bot/MerchantStoreConfigs');
const addon = require('../../../NativeAddon').createRequiredLoader(['botAiDialogueServiceIdentityCreate'])();

const CONFIGURED_MERCHANT_NAMES = Object.freeze(Object.keys(MerchantStoreConfigs));
const engine = addon.botAiDialogueServiceIdentityCreate(CONFIGURED_MERCHANT_NAMES);
const subjectName = (s = {}) => {
    const c = s || {};
    const direct = c.merchantConfigName || c.name || c.characterName || c.botName;
    return direct ? String(direct) : (c.actor?.fetchName ? String(c.actor.fetchName()) : '');
};
const hasCraftMarker = (s = {}) => Boolean(s?.manufactureShop
    || [s?.stats, s?.coldCraftState?.stats, s?.coldLifeState?.stats].some((st) => st?.craftStationId || st?.craftShop || st?.stationTrader));

module.exports = {
    configuredMerchantNames: () => [...CONFIGURED_MERCHANT_NAMES],
    isConfiguredMerchant: (subject = {}) => engine.isConfiguredMerchant(subjectName(subject)),
    isStaticService: (subject = {}) => engine.isStaticService(
        subject?.staticService === true, subjectName(subject), hasCraftMarker(subject),
        subject?.plan == null ? undefined : String(subject.plan),
        Boolean(subject?.coldMarketState), Boolean(subject?.coldCraftState), Boolean(subject?.coldLifeState)
    )
};
