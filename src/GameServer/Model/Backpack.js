const EnchantRules = invoke('GameServer/Items/C4EnchantRules');

function armorStat(item, method, fallback) {
    if (!item) return fallback;
    return (Number(item[method]?.() || 0) || 0) + EnchantRules.statBonus(item, method === 'fetchPDef' ? 'pDef' : 'mDef');
}

class BackpackModel {
    constructor(data) {
        this.items = [];
        this.paperdoll = data;
    }

    // Enum
    equipment = {
     underwear:  0,
          earr:  1,
          earl:  2,
          neck:  3,
            fr:  4,
            fl:  5,
          head:  6,
        weapon:  7,
        shield:  8,
         hands:  9,
         chest: 10,
         pants: 11,
          feet: 12,
         cloak: 13,
          dual: 14,
         armor: 15,
    }

    // Set

    equipmentChanged() {
        this.equipmentRevision = Number(this.equipmentRevision || 0) + 1;
    }

    equipPaperdoll(slot, id, selfId) {
        const equip = this.equipment;

        if (slot === equip.armor) { // FB Armor, stupid implementation
            this.paperdoll[equip.chest] = { id: id, selfId: selfId };
        }

        this.paperdoll[slot] = { id: id, selfId: selfId };
        this.equipmentChanged();
        this.visibleLook = null; // Social/VisibleStrength
    }

    unequipPaperdoll(slot) {
        const equip = this.equipment;

        if (slot === equip.armor) { // FB Armor, stupid implementation
            this.paperdoll[equip.chest] = {};
        }

        this.paperdoll[slot] = {};
        this.equipmentChanged();
        this.visibleLook = null; // Social/VisibleStrength
    }

    // Get

    fetchItems() {
        return this.items;
    }

    fetchItem(id, success) {
        const item = this.fetchItems().find((ob) => ob.fetchId() === id);
        item ? success(item) : null;
    }

    fetchItemRaw(id) {
        return this.fetchItems().find((ob) => ob.fetchId() === id);
    }

    fetchItemFromSelfId(selfId) {
        return this.fetchItems().find((ob) => ob.fetchSelfId() === selfId);
    }

    fetchPaperdollId(slot) {
        return this.paperdoll[slot]?.id;
    }

    fetchPaperdollSelfId(slot) {
        return this.paperdoll[slot]?.selfId;
    }

    // Abstract

    fetchEquippedArmor(slot) {
        return this.fetchItems().find(ob => ob.isArmor () && ob.fetchEquipped() && ob.fetchSlot() === slot);
    }

    fetchEquippedArmors() {
        return this.fetchItems().filter(ob => ob.isArmor() && ob.fetchEquipped());
    }

    fetchEquippedWeapon() {
        return this.fetchItems().find(ob => ob.isWeapon() && ob.fetchEquipped());
    }

    fetchTotalArmorPDef(spellcaster) {
        const equip = this.equipment;
        const fullBody = this.fetchEquippedArmor(equip.armor);
        const torsoPDef = fullBody
            ? armorStat(fullBody, 'fetchPDef', 0)
            : (
                armorStat(this.fetchEquippedArmor(equip.chest), 'fetchPDef', spellcaster ? 15 : 31) +
                armorStat(this.fetchEquippedArmor(equip.pants), 'fetchPDef', spellcaster ? 8 : 18)
            );

        return (
            armorStat(this.fetchEquippedArmor(equip.underwear), 'fetchPDef', 0) +
            armorStat(this.fetchEquippedArmor(equip.head), 'fetchPDef', 12) +
            torsoPDef +
            armorStat(this.fetchEquippedArmor(equip.hands), 'fetchPDef', 8) +
            armorStat(this.fetchEquippedArmor(equip.feet), 'fetchPDef', 7) +
            armorStat(this.fetchEquippedArmor(equip.cloak), 'fetchPDef', 0)
        );
    }

    fetchTotalShieldPDef() {
        return armorStat(this.fetchEquippedArmor(this.equipment.shield), 'fetchPDef', 0);
    }

    fetchTotalShieldRate() {
        const shield = this.fetchEquippedArmor(this.equipment.shield);
        if (!shield) return 0;
        return shield.fetchShieldRate?.() || 20;
    }

    fetchTotalArmorMDef() {
        const equip = this.equipment;

        return (
            armorStat(this.fetchEquippedArmor(equip.neck), 'fetchMDef', 13) +
            armorStat(this.fetchEquippedArmor(equip.earr), 'fetchMDef', 9) +
            armorStat(this.fetchEquippedArmor(equip.earl), 'fetchMDef', 9) +
            armorStat(this.fetchEquippedArmor(equip.fr), 'fetchMDef', 5) +
            armorStat(this.fetchEquippedArmor(equip.fl), 'fetchMDef', 5)
        );
    }

    fetchTotalArmorEvasion() {
        let values = this.fetchEquippedArmors().map((ob) => ob.fetchEvasion() ?? 0) ?? [];
        return values.reduce((acc, value) => acc + value, 0);
    }

    fetchTotalArmorBonusMp() {
        let values = this.fetchEquippedArmors().map((ob) => ob.fetchBonusMp() ?? 0) ?? [];
        return values.reduce((acc, value) => acc + value, 0);
    }

    fetchTotalWeaponPAtk() {
        const weapon = this.fetchEquippedWeapon();
        return weapon ? weapon.fetchPAtk() + EnchantRules.statBonus(weapon, 'pAtk') : undefined;
    }

    fetchTotalWeaponPAtkRnd() {
        return this.fetchEquippedWeapon()?.fetchPAtkRnd();
    }

    fetchTotalWeaponMAtk() {
        const weapon = this.fetchEquippedWeapon();
        return weapon ? weapon.fetchMAtk() + EnchantRules.statBonus(weapon, 'mAtk') : undefined;
    }

    fetchTotalWeaponAtkSpd() {
        return this.fetchEquippedWeapon()?.fetchAtkSpd();
    }

    fetchTotalWeaponCritical() {
        return this.fetchEquippedWeapon()?.fetchCritical();
    }

    fetchTotalWeaponAccur() {
        return this.fetchEquippedWeapon()?.fetchAccur();
    }

    fetchTotalWeaponKind() {
        return this.fetchEquippedWeapon()?.fetchKind();
    }

    fetchTotalWeaponSoulshot() {
        return this.fetchEquippedWeapon()?.fetchSoulshot() ?? 1;
    }

    fetchTotalWeaponSpiritshot() {
        return this.fetchEquippedWeapon()?.fetchSpiritshot() ?? 1;
    }

    fetchTotalLoad() {
        return this.fetchItems().reduce((load, item) =>
            load + item.fetchMass() * item.fetchAmount(), 0);
    }

    fetchTotalAdena() {
        return this.fetchItemFromSelfId(57)?.fetchAmount() ?? 0;
    }

    stackableExists(selfId) {
        return new Promise((success, fail) => {
            let item = this.fetchItems().find((ob) => ob.fetchSelfId() === selfId && ob.fetchStackable());
            return item ? success(item) : fail();
        });
    }
}

module.exports = BackpackModel;
