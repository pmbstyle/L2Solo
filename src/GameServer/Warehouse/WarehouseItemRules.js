function canDeposit(item) {
    return !item.fetchEquipped?.() && !item.fetchPetLocked?.() && !require('../Siege/CastleServices').isRegalia(item.fetchSelfId?.())
        && item.fetchKind?.() !== 'Other.Quest'
        && Number(item.fetchClass2?.()) !== 3;
}

module.exports = { canDeposit };
