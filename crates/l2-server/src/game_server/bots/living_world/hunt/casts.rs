//! A checkpoint can fall between skill start and release. Keep the learned
//! rank and paid shot flags, never a second bill or a speculative reward.
use super::*;
use l2_hot_combat_core::shots::LoadedShots;

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub(in crate::game_server::bots::living_world) struct Paid {
    pub id: u32,
    pub rank: i32,
    /// Zero addresses this encounter only. A positive ID names the patient.
    pub recipient: i64,
    charges: u8,
}
impl Paid {
    pub fn new(id: u32, rank: i32, recipient: i64, s: LoadedShots) -> Self {
        Self {
            id,
            rank,
            recipient,
            charges: u8::from(s.soulshot)
                | (u8::from(s.spiritshot) << 1)
                | (u8::from(s.blessed_spiritshot) << 2),
        }
    }
    pub fn shots(self) -> LoadedShots {
        LoadedShots {
            soulshot: self.charges & 1 != 0,
            spiritshot: self.charges & 2 != 0,
            blessed_spiritshot: self.charges & 4 != 0,
        }
    }
}
fn caster_time(members: &[Fighter<'_>], index: usize, at: i64) -> u64 {
    members[index].epoch.saturating_add(at).max(0) as u64
}
pub(super) fn heal(
    members: &mut [Fighter<'_>],
    index: usize,
    at: i64,
    paid: Paid,
    world: &LoadedWorldData,
    combat: bool,
) {
    if members[index].clock.silenced > at
        || !l2_hot_combat_core::can_cast(&members[index].control(at), true)
    {
        return;
    }
    let Some(h) = members[index]
        .p
        .tactics
        .restores
        .iter()
        .find(|h| h.id == paid.id && h.level == paid.rank)
        .copied()
    else {
        return;
    };
    let shot = paid.shots();
    let caster_level = members[index].delta.level;
    let caster = members[index].bot;
    let epoch = caster_time(members, index, at);
    let pulse = h.pulse_effect(world, caster.id, epoch);
    let origin_clan = caster.clan_id;
    for (i, f) in members.iter_mut().enumerate() {
        if (!h.group && f.bot.id != paid.recipient)
            || (h.clan_only && i != index && (origin_clan == 0 || f.bot.clan_id != origin_clan))
            || (h.recharge && i == index)
            || f.delta.hp <= 0.
        {
            continue;
        }
        let d = &mut f.delta;
        if let Some(e) = &pulse {
            let book = d
                .fight
                .effects
                .get_or_insert_with(|| Box::new(f.bot.buffs.clone()));
            if !h.covered(&book.active, epoch) && book.receive(e.clone(), epoch) {
                d.fight.stats_changed |= e.has_stats();
            }
        }
        if h.periodic_only {
            continue;
        }
        let (value, cap) = if h.mana {
            (&mut d.mp, d.max_mp)
        } else {
            (&mut d.hp, d.max_hp)
        };
        let amount = if h.recharge {
            l2_hot_combat_core::mana_recharge_amount(h.power, 0., caster_level, d.level)
        } else if h.mana || h.fixed || h.percent {
            h.amount(cap)
        } else {
            hit::calc_heal_amount(h.power, shot.spiritshot, shot.blessed_spiritshot) * f.p.gain_hp
        };
        let before = *value;
        *value = (*value + amount).min(cap);
        if combat
            && !h.mana
            && i != index
            && crate::game_server::bots::aid::memory::meaningful(before, *value, cap)
            && !d.fight.credited.iter().any(|entry| entry.0 == caster.id)
        {
            d.fight.credited.push((caster.id, epoch as i64));
        }
    }
}
