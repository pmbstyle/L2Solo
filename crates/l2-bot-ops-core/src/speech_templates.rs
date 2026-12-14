//! Static player-facing English speech catalog, voice variants, conditional
//! template selection, and `{placeholder}` substitution.
//!
//! Pure-safe Rust (`#![forbid(unsafe_code)]`), zero external dependencies.

use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TemplateEntry {
    Plain(&'static str),
    Conditional {
        when: &'static str,
        yes: &'static str,
        no: &'static str,
    },
}

pub static CATALOG: &[(&str, &[TemplateEntry])] = &[
    ("town.equipment-market-selected", &[
        TemplateEntry::Plain("Might be worth checking {seller} for {item}."),
        TemplateEntry::Plain("{seller}'s price for {item} looks better. I'll take a look."),
        TemplateEntry::Plain("Going to have a look at {seller}'s {item}."),
    ]),
    ("town.warehouse-not-in-town", &[
        TemplateEntry::Plain("Can't find a warehouse here. I'll hang on to the good stuff."),
        TemplateEntry::Plain("No luck with storage. The valuables are staying with me."),
    ]),
    ("town.warehouse-selected", &[
        TemplateEntry::Plain("Dropping a few things off with {merchant} before I shop."),
        TemplateEntry::Plain("I'll leave the good stuff with {merchant}, then clear out my bag."),
    ]),
    ("town.shopping-cancelled", &[
        TemplateEntry::Plain("Shopping can wait. Staying with the party."),
        TemplateEntry::Plain("I'll leave the shopping for later and stick with you."),
        TemplateEntry::Plain("Never mind the shops \u{2014} staying with the group."),
        TemplateEntry::Plain("I'll handle the errands next time we're in town."),
    ]),
    ("town.buyer-selected", &[
        TemplateEntry::Plain("Taking this loot to {merchant} in {town}."),
        TemplateEntry::Plain("{merchant} is buying, so I'll sell there."),
        TemplateEntry::Plain("Found a player buyer in {town}: {merchant}."),
    ]),
    ("town.buyer-selected.player", &[
        TemplateEntry::Plain("Taking this loot to {merchant} in {town}."),
        TemplateEntry::Plain("{merchant} is buying, so I'll sell there."),
        TemplateEntry::Plain("Found a buyer in {town}: {merchant}."),
        TemplateEntry::Plain("I'll see what {merchant} offers for this haul."),
    ]),
    ("town.npc-seller-unavailable", &[
        TemplateEntry::Plain("Can't find anyone to sell this lot to. I'll try again later."),
        TemplateEntry::Plain("No luck with the shops. Guess I'm carrying this a little longer."),
    ]),
    ("town.npc-seller-selected", &[
        TemplateEntry::Plain("I'll see what {merchant} in {town} will give me for this lot."),
        TemplateEntry::Plain("No luck finding a buyer. Off to {merchant}'s shop in {town}."),
    ]),
    ("town.alternate-warehouse", &[
        TemplateEntry::Plain("Can't get to {merchant}. I'll try {alternate}."),
        TemplateEntry::Plain("I'll leave this with {alternate} instead, if I can get through."),
    ]),
    ("town.warehouse-unreachable", &[
        TemplateEntry::Plain("Can't get to the warehouse. I'll keep the valuables on me."),
        TemplateEntry::Plain("I'll sort out storage another time. Keeping the good stuff."),
    ]),
    ("town.alternate-equipment-shop", &[
        TemplateEntry::Plain("Can't get to {merchant}. Trying {alternate} instead."),
        TemplateEntry::Plain("I'll have a look at {alternate}; no luck getting through here."),
    ]),
    ("town.alternate-town-shop", &[
        TemplateEntry::Plain("Can't reach {merchant}. I'll try {alternate}."),
        TemplateEntry::Plain("That way's blocked. Let's see if I can get to {alternate}."),
    ]),
    ("town.shop-unreachable", &[
        TemplateEntry::Plain("I couldn't reach the shop. I'll retry later."),
        TemplateEntry::Plain("Can't get through to the merchant. I'll retry later."),
    ]),
    ("town.warehouse-deposit", &[
        TemplateEntry::Plain("Left {items} with {merchant}. A bit more room in my bag now."),
        TemplateEntry::Plain("{merchant} is looking after {items} for me."),
    ]),
    ("town.warehouse-unavailable", &[
        TemplateEntry::Plain("Couldn't leave this with {merchant}. I'll hang on to it."),
        TemplateEntry::Plain("No luck putting this away. I'll try again later."),
    ]),
    ("town.supply-purchased", &[
        TemplateEntry::Plain("Got your {item} \u{2014} {count} of them. Heading back."),
        TemplateEntry::Plain("Got the {item}. On my way back to you."),
        TemplateEntry::Plain("All right, {count} {item} in the bag. Coming back."),
    ]),
    ("town.supply-purchase-failed.short-adena", &[
        TemplateEntry::Plain("I'm short on Adena for those supplies. Can you spare some?"),
        TemplateEntry::Plain("Couldn't afford the full order. I'll need a little more Adena."),
    ]),
    ("town.supply-purchase-failed.unavailable", &[
        TemplateEntry::Plain("Couldn't get those supplies. I'm heading back."),
        TemplateEntry::Plain("No luck with the purchase. Coming back empty-handed."),
    ]),
    ("town.market-gear-purchased", &[
        TemplateEntry::Plain("Got myself {item}. That should help."),
        TemplateEntry::Plain("{seller} had {item}, so I picked it up."),
        TemplateEntry::Plain("Well, there goes some Adena. Got {item}, though."),
        TemplateEntry::Plain("Picked up {item} from {seller}. Looking forward to trying it."),
    ]),
    ("town.market-offer-gone", &[
        TemplateEntry::Plain("Couldn't get that offer. I'll keep looking."),
        TemplateEntry::Plain("No luck buying that one. I'll check again later."),
    ]),
    ("town.npc-gear-purchased", &[
        TemplateEntry::Plain("Got myself {item}. That should help."),
        TemplateEntry::Plain("Found {item} at {seller}'s shop. Couldn't pass it up."),
        TemplateEntry::Plain("All right, got {item}. Let's see how it does."),
        TemplateEntry::Plain("Picked up {item} from {seller}. Worth the trip."),
    ]),
    ("town.npc-gear-purchase-failed.short-adena", &[
        TemplateEntry::Plain("That gear's a bit beyond my budget. For now."),
        TemplateEntry::Plain("Found something I like, but I can't afford it yet."),
        TemplateEntry::Plain("A little more Adena and I can think about that upgrade."),
    ]),
    ("town.npc-gear-purchase-failed.unavailable", &[
        TemplateEntry::Plain("Couldn't buy that one. I'll try again later."),
        TemplateEntry::Plain("No luck getting the gear this time."),
    ]),
    ("town.loot-sold", &[
        TemplateEntry::Plain("{buyer} took {items} off my hands. Made {adena} Adena."),
        TemplateEntry::Plain("Got {adena} Adena for {items}. Thanks, {buyer}."),
    ]),
    ("town.shots-too-expensive", &[
        TemplateEntry::Plain("Can't afford more {item} yet."),
        TemplateEntry::Plain("{item} would cost {cost} Adena. I've only got {adena}."),
        TemplateEntry::Plain("A bit short for {item}. I'll have to make do for now."),
    ]),
    ("town.shots-restocked", &[
        TemplateEntry::Plain("Got another {count} {item}. That should last a bit."),
        TemplateEntry::Plain("Picked up some {item}. There goes {cost} Adena."),
        TemplateEntry::Plain("Got the shots. Ready for another run."),
    ]),
    ("town.shots-already-stocked", &[
        TemplateEntry::Plain("Still got plenty of {item}."),
        TemplateEntry::Plain("No need for more shots just yet."),
    ]),
    ("town.healing-potions-restocked", &[
        TemplateEntry::Plain("Got {count} {item}, just in case."),
        TemplateEntry::Plain("Picked up some {item}. Better to have them and not need them."),
    ]),
    ("town.shopping-to-rebuff", &[
        TemplateEntry::Plain("Done shopping. Quick stop at the Newbie Guide before I go."),
        TemplateEntry::Plain("Got what I need. Just getting fresh buffs."),
    ]),
    ("town.return-to-party", &[
        TemplateEntry::Plain("All set. On my way back."),
        TemplateEntry::Plain("Done in town. Coming back to you."),
        TemplateEntry::Plain("That's the errands out of the way. Heading back."),
    ]),
    ("town.supply-return.ready", &[
        TemplateEntry::Plain("Back with your supplies. I'll trade them over when it's safe."),
        TemplateEntry::Plain("Got the goods here. Let's wait for a quiet moment to trade."),
    ]),
    ("town.supply-return.empty", &[
        TemplateEntry::Plain("I'm back. Sorry, couldn't get the supplies."),
        TemplateEntry::Plain("Back, but empty-handed this time."),
    ]),
    ("town.newbie-guide-unreachable", &[
        TemplateEntry::Plain("Can't get to the Newbie Guide. I'll retry later."),
        TemplateEntry::Plain("No luck reaching the guide. I'll retry later."),
    ]),
    ("town.newbie-blessing-complete.party", &[
        TemplateEntry::Plain("Got my buffs. Heading back to you."),
        TemplateEntry::Plain("All buffed up. On my way back."),
    ]),
    ("town.newbie-blessing-complete.solo", &[
        TemplateEntry::Plain("Fresh buffs. Let's give it another go."),
        TemplateEntry::Plain("All right, ready to head out."),
    ]),
    ("town.shopping-deferred", &[
        TemplateEntry::Plain("Staying with the party. I can sell the loot later."),
        TemplateEntry::Plain("The bag can wait; I'm not leaving the group for shopping."),
        TemplateEntry::Plain("Skipping the town run for now and keeping up with the party."),
        TemplateEntry::Plain("I'll handle the loot on our next town stop."),
    ]),
    ("town.town-to-farm", &[
        TemplateEntry::Plain("Done in town. Off to {place}."),
        TemplateEntry::Plain("Got what I need. Heading for {place}."),
    ]),
    ("town.farm-relocation", &[
        TemplateEntry::Plain("Going to try {place} for a bit."),
        TemplateEntry::Plain("Let's see how things are around {place}."),
        TemplateEntry::Plain("Off to {place}."),
    ]),
    ("town.heading-to-newbie-guide.in-town", &[
        TemplateEntry::Plain("Might as well get fresh buffs while I'm here."),
        TemplateEntry::Plain("Quick stop at the Newbie Guide, then I'm off."),
    ]),
    ("town.heading-to-newbie-guide.expired", &[
        TemplateEntry::Plain("Buffs wore off. Time to find the Newbie Guide."),
        TemplateEntry::Plain("Could use fresh buffs before the next run."),
    ]),
    ("town.town-trip-start", &[
        TemplateEntry::Plain("Quick trip to {town}. A few things to take care of."),
        TemplateEntry::Plain("Heading into {town} for supplies. Back after that."),
        TemplateEntry::Plain("Off to {town} for a bit."),
    ]),
    ("combat.foundTarget", &[
        TemplateEntry::Plain("Let's try that {target}."),
        TemplateEntry::Plain("That {target} looks manageable."),
        TemplateEntry::Plain("All right, {target}. Your turn."),
        TemplateEntry::Plain("Maybe just one more {target}."),
    ]),
    ("combat.victory", &[
        TemplateEntry::Plain("That will do."),
        TemplateEntry::Plain("Getting the hang of this."),
        TemplateEntry::Plain("One less thing trying to kill me."),
        TemplateEntry::Plain("Right. Next?"),
    ]),
    ("combat.hurt", &[
        TemplateEntry::Plain("Ouch! That {target} hits hard!"),
        TemplateEntry::Plain("Could use a heal!"),
        TemplateEntry::Plain("Getting a bit low here."),
        TemplateEntry::Plain("Heal me, please!"),
    ]),
    ("combat.revived", &[
        TemplateEntry::Plain("Right. Trying that again."),
        TemplateEntry::Plain("Maybe a little more carefully this time."),
        TemplateEntry::Plain("That was an expensive lesson."),
        TemplateEntry::Plain("Still here. Mostly."),
    ]),
    ("combat.death", &[
        TemplateEntry::Plain("Well, that went badly."),
    ]),
    ("combat.rest", &[
        TemplateEntry::Plain("Need a breather."),
    ]),
    ("combat.rested", &[
        TemplateEntry::Plain("Right, one more try."),
    ]),
    ("dialogue.rest.1", &[
        TemplateEntry::Plain("You heading out again soon?"),
        TemplateEntry::Conditional { when: "cautious", yes: "In a bit. No point going back half ready.", no: "Trying to convince myself to get up." },
        TemplateEntry::Plain("Yeah, this is how a quick break turns into an evening."),
    ]),
    ("dialogue.rest.2", &[
        TemplateEntry::Plain("Taking a break around {place} too?"),
        TemplateEntry::Plain("Yep. Giving my legs a chance to forgive me."),
        TemplateEntry::Plain("Let me know if that works."),
    ]),
    ("dialogue.roads.1", &[
        TemplateEntry::Plain("Why does the walk back always feel twice as long?"),
        TemplateEntry::Plain("You can see the shops at the end of it. That makes it worse."),
        TemplateEntry::Plain("Fair point. I should stop looking at prices."),
    ]),
    ("dialogue.roads.2", &[
        TemplateEntry::Plain("I swear I spend half my time walking."),
        TemplateEntry::Plain("The other half is deciding where to walk."),
        TemplateEntry::Plain("Do not remind me."),
    ]),
    ("dialogue.gear.1", &[
        TemplateEntry::Plain("Saving for a weapon or armor first?"),
        TemplateEntry::Conditional { when: "cautious", yes: "Armor. I like making it back in one piece.", no: "Weapon. I am getting impatient." },
        TemplateEntry::Conditional { when: "cautious", yes: "Sensible. I keep talking myself out of the sensible option.", no: "Yeah, shiny weapons are hard to argue with." },
    ]),
    ("dialogue.gear.2", &[
        TemplateEntry::Plain("Every upgrade makes the next one look more expensive."),
        TemplateEntry::Plain("Best not to look at the next one yet."),
        TemplateEntry::Plain("A bit late for that advice."),
    ]),
    ("dialogue.company.1", &[
        TemplateEntry::Plain("Mind if I sit here a while?"),
        TemplateEntry::Conditional { when: "social", yes: "Please do. Beats staring at the road alone.", no: "Go ahead. I am not moving for a bit." },
        TemplateEntry::Plain("Good. Neither am I."),
    ]),
    ("dialogue.company.2", &[
        TemplateEntry::Plain("Ever say \"one more run\" and actually mean it?"),
        TemplateEntry::Conditional { when: "social", yes: "Only when someone drags me back to town.", no: "I prefer not to count." },
        TemplateEntry::Plain("That sounds suspiciously familiar."),
    ]),
    ("dialogue.hunting.1", &[
        TemplateEntry::Plain("Easy mobs or a bit of a challenge?"),
        TemplateEntry::Conditional { when: "cautious", yes: "Easy. A boring run still pays.", no: "A challenge. Within reason." },
        TemplateEntry::Conditional { when: "cautious", yes: "Hard to argue with a run you actually survive.", no: "\"Within reason\" does a lot of work there." },
    ]),
    ("dialogue.hunting.2", &[
        TemplateEntry::Plain("How long before you get tired of the same hunting spot?"),
        TemplateEntry::Conditional { when: "social", yes: "Depends who is there. Good company helps.", no: "Usually right before it finally gets good." },
        TemplateEntry::Plain("So it is not just me, then."),
    ]),
    ("dialogue.party.1", &[
        TemplateEntry::Plain("What keeps you busy in a group?"),
        TemplateEntry::Plain("{reply}"),
        TemplateEntry::Plain("Sounds like you have your hands full."),
    ]),
    ("dialogue.trade.1", &[
        TemplateEntry::Plain("Next town trip, remind me not to stare at every shop."),
        TemplateEntry::Plain("That is a lot of responsibility to put on someone doing the same thing."),
        TemplateEntry::Plain("Fine. We are both hopeless."),
    ]),
    ("dialogue.recovery.1", &[
        TemplateEntry::Plain("Still waiting on mana?"),
        TemplateEntry::Plain("Yeah. It is taking its time."),
        TemplateEntry::Plain("No rush. I could use a minute too."),
    ]),
    ("dialogue.role.healer", &[
        TemplateEntry::Plain("When people stop watching their health, I have to watch it for them."),
    ]),
    ("dialogue.role.buffer", &[
        TemplateEntry::Plain("Everyone remembers buffs about two steps after leaving town."),
    ]),
    ("dialogue.role.tank", &[
        TemplateEntry::Plain("Mostly trying to keep the mobs looking at me."),
    ]),
    ("dialogue.role.archer", &[
        TemplateEntry::Plain("Keeping my distance. Ideally more than the mobs would like."),
    ]),
    ("dialogue.role.dagger", &[
        TemplateEntry::Plain("Getting behind things. Easier said than done."),
    ]),
    ("global.death", &[
        TemplateEntry::Plain("Well, that pull was a mistake."),
        TemplateEntry::Plain("Back to town the hard way. Should have backed off."),
        TemplateEntry::Plain("So much for \"just one more mob\"."),
        TemplateEntry::Plain("Anyone else getting a little too brave today? I just paid for it."),
        TemplateEntry::Plain("That went badly. Taking a breather before round two."),
    ]),
    ("global.break", &[
        TemplateEntry::Plain("Anyone else on a town break?"),
        TemplateEntry::Plain("One more run, then a break. Probably."),
        TemplateEntry::Plain("How often do you lot take a breather?"),
        TemplateEntry::Plain("I keep saying five more minutes. You know how that goes."),
        TemplateEntry::Plain("Tempted to call it a day. Also tempted to do one more run."),
        TemplateEntry::Plain("A slow run still counts as a run, right?"),
    ]),
    ("global.roads", &[
        TemplateEntry::Plain("Anyone actually enjoy the walk back to town?"),
        TemplateEntry::Plain("The trip back always feels longer, somehow."),
        TemplateEntry::Plain("Do you save on gatekeepers or pay to skip the walk?"),
        TemplateEntry::Plain("All this walking had better be good for something."),
        TemplateEntry::Plain("I swear the road gets longer when your bags are full."),
        TemplateEntry::Plain("The gatekeeper prices make walking sound much more appealing."),
    ]),
    ("global.patience", &[
        TemplateEntry::Plain("How do you lot stop yourselves checking every shop?"),
        TemplateEntry::Plain("Saving for gear is testing my patience."),
        TemplateEntry::Plain("Anyone else spend longer choosing gear than actually using it?"),
        TemplateEntry::Plain("Every upgrade I want seems to cost just a bit more than I have."),
        TemplateEntry::Plain("Trying to save adena. The shops are not helping."),
        TemplateEntry::Plain("At what point do you stop browsing and just buy the damn thing?"),
    ]),
    ("global.company", &[
        TemplateEntry::Plain("Quiet out here. How is everyone doing?"),
        TemplateEntry::Plain("What is everyone working towards today?"),
        TemplateEntry::Plain("How are the runs going today?"),
        TemplateEntry::Plain("Anyone making progress, or are we all just wandering around?"),
        TemplateEntry::Plain("What keeps you going: the next level or the next bit of gear?"),
        TemplateEntry::Plain("Still out there, everyone?"),
    ]),
    ("reaction.global.death", &[
        TemplateEntry::Plain("One of those runs, {name}?"),
        TemplateEntry::Plain("Let's call it a learning experience."),
    ]),
    ("reaction.global.break", &[
        TemplateEntry::Plain("Taking it easy for a bit myself, {name}."),
        TemplateEntry::Plain("Can't argue with that. No rush."),
    ]),
    ("reaction.global.roads", &[
        TemplateEntry::Plain("{name}, the trick is not to think about how far you still have to walk."),
        TemplateEntry::Plain("Too late. I have been thinking about nothing else."),
    ]),
    ("reaction.global.patience", &[
        TemplateEntry::Conditional { when: "cautious", yes: "{name}, I try not to look at anything I cannot afford.", no: "{name}, I keep telling myself the next run will pay for it." },
        TemplateEntry::Plain("Sounds familiar. Let me know when that starts working."),
    ]),
    ("reaction.global.company", &[
        TemplateEntry::Conditional { when: "social", yes: "Still around, {name}. Trying to make the next gear upgrade hurt less.", no: "Just saving up for gear, {name}. Slowly." },
        TemplateEntry::Plain("Yeah, those prices keep me busy too."),
    ]),
    ("reaction.local.gear", &[
        TemplateEntry::Plain("Nice find, {name}. Going to try it out?"),
        TemplateEntry::Plain("Of course. Hopefully before I start looking at the next one."),
    ]),
    ("reaction.local.price", &[
        TemplateEntry::Plain("{name}, shopping is a dangerous hobby."),
        TemplateEntry::Plain("My purse certainly thinks so."),
    ]),
    ("reaction.local.rest", &[
        TemplateEntry::Plain("Rough run, {name}?"),
        TemplateEntry::Plain("Just need a minute. I will be fine."),
    ]),
    ("reaction.local.rested", &[
        TemplateEntry::Conditional { when: "cautious", yes: "Take it steady this time, {name}.", no: "Good luck out there, {name}." },
        TemplateEntry::Plain("Thanks. I will try to make it back in one piece."),
    ]),
    ("reaction.local.victory", &[
        TemplateEntry::Plain("Save some enthusiasm for the next one, {name}."),
        TemplateEntry::Plain("No promises."),
    ]),
    ("reaction.local.revived", &[
        TemplateEntry::Plain("Welcome back, {name}."),
        TemplateEntry::Plain("Thanks. Hoping to stay upright a bit longer this time."),
    ]),
    ("reaction.global.death.2", &[
        TemplateEntry::Plain("Ouch, {name}. Time for a less ambitious run?"),
        TemplateEntry::Plain("Maybe. My sense of ambition could use a rest."),
    ]),
    ("reaction.global.break.2", &[
        TemplateEntry::Plain("You say that now, {name}. Then the next run starts looking tempting."),
        TemplateEntry::Plain("I know. I am a terrible judge of when to stop."),
    ]),
    ("reaction.global.roads.2", &[
        TemplateEntry::Plain("{name}, at least the walk gives your purse time to recover."),
        TemplateEntry::Plain("Mine needs a much longer walk, apparently."),
    ]),
    ("reaction.global.patience.2", &[
        TemplateEntry::Plain("I know that feeling, {name}. There is always something just out of reach."),
        TemplateEntry::Plain("Exactly. Every time I save up, I spot something else."),
    ]),
    ("reaction.global.company.2", &[
        TemplateEntry::Plain("Hanging in there, {name}. Taking things one run at a time."),
        TemplateEntry::Plain("That sounds like a decent plan."),
    ]),
    ("reaction.local.gear.2", &[
        TemplateEntry::Plain("That should keep you happy for a while, {name}."),
        TemplateEntry::Plain("Until I see the next shiny thing, anyway."),
    ]),
    ("reaction.local.gear.3", &[
        TemplateEntry::Plain("{name}, save some Adena for the shots too."),
        TemplateEntry::Plain("Good point. This shopping habit is getting expensive."),
    ]),
    ("reaction.local.price.2", &[
        TemplateEntry::Plain("I try not to look at my purse after shopping, {name}."),
        TemplateEntry::Plain("Hard to ignore when there is so little in it."),
    ]),
    ("reaction.local.rest.2", &[
        TemplateEntry::Plain("Take your time, {name}. The mobs can wait."),
        TemplateEntry::Plain("Thanks, {responder}. They have had enough of me for a moment."),
    ]),
    ("reaction.local.rested.2", &[
        TemplateEntry::Plain("Back for another round, {name}?"),
        TemplateEntry::Plain("Apparently I never learn."),
    ]),
    ("reaction.local.victory.2", &[
        TemplateEntry::Plain("Getting confident there, {name}."),
        TemplateEntry::Plain("Only a little. Probably."),
    ]),
    ("reaction.local.revived.2", &[
        TemplateEntry::Plain("Still in one piece, {name}?"),
        TemplateEntry::Plain("Close enough. Thanks for asking."),
    ]),
];

static GLOBAL_DEATH_VOICES: &[(&str, &str)] = &[
    ("calm", "Bad pull. It happens."),
    ("weary", "Ugh. All that running, and I still ended up dead."),
    ("careful", "Should have left myself a way out of that pull."),
    ("daring", "That was one mob too many. Nearly had it, though."),
    ("direct", "Fine. That pull was my fault."),
    ("social", "Anyone else finding out their limits the painful way? I just did."),
    ("reserved", "Dead. Not my best run."),
    ("driven", "Lost that round. Still want to get it right."),
];

pub static VOICES: &[(&str, &[(&str, &str)])] = &[
    ("party.raid.health", &[
        ("calm", "Boss is at {hp}%. We are getting there."),
        ("driven", "{hp}% left. Keep the pressure on!"),
        ("social", "Down to {hp}%! Nice pace, everyone."),
        ("careful", "Still {hp}% to go. Keep it steady."),
    ]),
    ("party.raid.finish", &[
        ("driven", "Only {hp}% left! A little more!"),
        ("social", "{hp}%! Come on, we are almost there!"),
        ("careful", "{hp}% left. Stay sharp until it is down."),
        ("calm", "Almost done. Just {hp}% to go."),
    ]),
    ("party.raid.last-push", &[
        ("driven", "Just {hp}%! Give it everything!"),
        ("social", "{hp}%! One last push, everyone!"),
        ("careful", "Only {hp}%. No mistakes now."),
        ("calm", "{hp}% left. Nearly there."),
    ]),
    ("party.raid.tank", &[
        ("direct", "I have the boss. Push harder, everyone!"),
        ("loyal", "Holding it here. Keep hitting!"),
        ("calm", "Boss is on me. Keep going."),
        ("social", "I have its attention. Your turn, folks!"),
    ]),
    ("party.raid.mana-ok", &[
        ("warm", "Mana is looking good. I have the heals."),
        ("calm", "Still plenty of mana. Keep it steady."),
        ("careful", "Enough mana for now. We are doing fine."),
        ("social", "Mana is fine over here. Keep going, everyone!"),
    ]),
    ("party.raid.mana-low", &[
        ("careful", "Mana is getting low. Keep the damage on us down."),
        ("direct", "Running low on mana. Watch your footing."),
        ("warm", "Not much mana left. Be careful, everyone."),
        ("calm", "Mana is low. Making these heals count."),
    ]),
    ("party.raid.victory", &[
        ("social", "Yes! Boss down! Nice work, everyone!"),
        ("driven", "There it goes! We did it!"),
        ("warm", "Boss is down. Well fought, everyone!"),
        ("calm", "That is the boss down. Good work."),
    ]),
    ("party.raid.victory-reply", &[
        ("social", "That was a good fight!"),
        ("warm", "Nice teamwork. Glad we stuck together."),
        ("driven", "Ha! Worth every hit."),
        ("calm", "Now I can breathe again."),
    ]),
    ("trade.sell", &[
        ("social", "WTS {goods}. Come find me in {town}!"),
        ("thrifty", "WTS {goods}. Have a look in {town}."),
        ("driven", "WTS {goods}. Selling in {town}."),
        ("warm", "WTS {goods}. If you need some, I am in {town}."),
        ("calm", "WTS {goods}. My shop is in {town}."),
        ("reserved", "WTS {goods}. {town}."),
    ]),
    ("trade.buy", &[
        ("social", "WTB {goods}. Bring them over to {town}!"),
        ("thrifty", "WTB {goods}. Buying in {town}."),
        ("driven", "WTB {goods}. Find my buy shop in {town}."),
        ("warm", "WTB {goods}. Got any spare? I am in {town}."),
        ("calm", "WTB {goods}. My buy shop is in {town}."),
        ("reserved", "WTB {goods}. {town}."),
    ]),
    ("clan.joined", &[
        ("social", "Hey everyone! Thanks for having me. How is the clan doing?"),
        ("warm", "Hi clan! Good to be here. Looking forward to playing with you all."),
        ("driven", "Hey clan, thanks for the invite. Ready to get some levels with you."),
        ("thrifty", "Hi everyone! Thanks for the invite. Hope we find some good loot together."),
        ("calm", "Hello everyone. Glad to have found a clan to call home."),
        ("reserved", "Hi clan. Thanks for letting me join."),
    ]),
    ("clan.welcome", &[
        ("social", "Hey {name}, welcome! Make yourself at home."),
        ("social", "Welcome aboard, {name}! What are you working on?"),
        ("warm", "Hi {name}! Glad to have you with us."),
        ("warm", "Welcome, {name}. Give us a shout if you need a hand."),
        ("driven", "Welcome, {name}! Hope we get a good run together soon."),
        ("thrifty", "Hey {name}, welcome. May your bags always be full."),
        ("calm", "Good to see you here, {name}. Settle in."),
        ("reserved", "Welcome, {name}."),
    ]),
    ("clan.goal_gear", &[
        ("social", "Hey clan, I am looking for {item}. Let me know if you spot one."),
        ("thrifty", "Looking for a decent deal on {item}. Any leads?"),
        ("driven", "{item} is my next upgrade. Going to work towards it."),
        ("careful", "Planning to get {item}. Keeping an eye out for a sensible price."),
        ("warm", "If anyone comes across {item}, I would appreciate a heads-up."),
        ("reserved", "Looking for {item}, if anyone sees one."),
    ]),
    ("clan.goal_material", &[
        ("social", "Hey, I am looking to buy {item}. Anyone know a good seller?"),
        ("thrifty", "Shopping around for {item}. Trying to find a good price."),
        ("driven", "Need {item}. Going to look for some."),
        ("careful", "Looking for {item}. Comparing prices before I buy."),
        ("warm", "Could use a lead on where to buy {item}, if anyone knows."),
        ("reserved", "Looking to buy {item}."),
    ]),
    ("clan.goal_level", &[
        ("social", "Working towards level {level}. Anyone else heading out to level?"),
        ("driven", "Level {level} is the next target. Back to work."),
        ("careful", "Going to work towards level {level}, one safe run at a time."),
        ("calm", "Taking my time getting to level {level}."),
        ("warm", "Aiming for level {level}. Good luck with your runs too."),
        ("reserved", "Working on level {level}."),
    ]),
    ("clan.goal_adena", &[
        ("social", "Time to earn some adena. Anyone else saving up?"),
        ("thrifty", "Building the purse back up. Need to keep more of what I earn."),
        ("driven", "Going to focus on earning adena for a while."),
        ("careful", "Working on an adena reserve before spending more."),
        ("calm", "A few steady runs for the purse. No hurry."),
        ("reserved", "Saving up some adena."),
    ]),
    ("clan.struggling_solo", &[
        ("warm", "Died a few times lately. Could someone take me along for some leveling?"),
        ("social", "Anyone got room in a leveling party? My solo runs keep ending badly."),
        ("careful", "Too many deaths lately. I could use a safer run with a party."),
        ("driven", "Not making much progress with all these deaths. Anyone need another for leveling?"),
        ("weary", "Getting tired of dying. Could really use a leveling party."),
        ("reserved", "Rough time leveling. Died a few times. Any room in a party?"),
    ]),
    ("clan.task_hunt", &[
        ("warm", "Clan hunt for {item}: heading out with {name}."),
        ("driven", "Gathering {item} for the clan with {name}."),
        ("calm", "Off to collect {item} for the clan with {name}."),
    ]),
    ("clan.task_spoil", &[
        ("warm", "Clan spoil run for {item}: heading out with {name}."),
        ("driven", "Going to spoil {item} for the clan with {name}."),
        ("calm", "Spoiling {item} for our clan craft with {name}."),
    ]),
    ("clan.party_help", &[
        ("warm", "Of course, {name}. Come along, we have room for you."),
        ("social", "{name}, come join us. Let us level together."),
        ("careful", "Come along, {name}. We will take it steady together."),
        ("driven", "{name}, you are with us now. Let us get some leveling done."),
        ("calm", "Sure, {name}. Come along for a few runs together."),
        ("reserved", "{name}, join us. There is room for you."),
    ]),
    ("clan.struggling_group", &[
        ("warm", "I keep dying on these runs. Could someone help us out?"),
        ("social", "Having a rough time even in a group. Anyone able to lend a hand?"),
        ("careful", "Too many deaths on these runs. Could use some help making them safer."),
        ("driven", "Losing too much time to deaths. Anyone able to help our group level?"),
        ("weary", "Down again. These runs are wearing me out. Could someone give us a hand?"),
        ("reserved", "Dying too often in these runs. Our group could use a hand."),
    ]),
    ("clan.warehouse", &[
        ("warm", "Took {item} from the clan warehouse. Thanks for putting it there."),
        ("social", "Found {item} in the clan warehouse and took it. Thanks, clan!"),
        ("thrifty", "Picked up {item} from the clan warehouse. Saved me a shopping trip."),
        ("driven", "Took {item} from the clan warehouse. Looking forward to using it."),
        ("calm", "Collected {item} from the clan warehouse. That will come in handy."),
        ("reserved", "Took {item} from the clan warehouse."),
    ]),
    ("town.gear", &[
        ("thrifty", "Bought {item} from {seller}. Now it needs to earn its price."),
        ("driven", "Finally bought {item} from {seller}. Looking forward to trying it."),
        ("careful", "Picked up {item} from {seller}. Hope I chose well."),
        ("social", "Could not resist {item} at {seller}'s shop."),
        ("calm", "Got {item} from {seller}. That will do for now."),
        ("reserved", "Bought {item}. Found it at {seller}'s."),
    ]),
    ("town.price", &[
        ("thrifty", "Not paying that much for {item}."),
        ("direct", "{item} at that price? No thanks."),
        ("careful", "Need a better price on {item}. I want something left in reserve."),
        ("weary", "Even {item} is too expensive today."),
        ("calm", "I can wait for a better deal on {item}."),
        ("reserved", "{item} costs too much here."),
    ]),
    ("global.hunting", &[
        ("careful", "I would rather have a boring run than a messy one."),
        ("daring", "Ever get tempted to try a much harder hunting spot?"),
        ("driven", "I keep wondering if there is a faster way to the next level."),
        ("thrifty", "A good hunting spot has to pay for the supplies."),
        ("social", "What makes a spot worth staying at for you?"),
        ("calm", "A familiar spot suits me. I can settle into the run."),
    ]),
    ("reaction.global.hunting.reply", &[
        ("careful", "I like knowing I can get out if a pull goes wrong, {name}."),
        ("daring", "A little risk keeps it interesting, {name}."),
        ("driven", "I want to see that level moving, {name}."),
        ("thrifty", "It is the supply bill I watch, {name}."),
        ("loyal", "Depends who is there with you, {name}."),
        ("reserved", "Something I can manage alone, {name}."),
    ]),
    ("reaction.global.hunting.close", &[
        ("careful", "I would still rather leave a little room for mistakes."),
        ("daring", "I get restless when every pull feels the same."),
        ("driven", "Always feels like I could be making more progress."),
        ("thrifty", "No sense hunting all day just to pay for the shots."),
        ("social", "Good company makes even a familiar spot feel different."),
        ("calm", "As long as the run is going somewhere, I am happy."),
    ]),
    ("local.rest", &[
        ("careful", "Not risking another pull without a breather."),
        ("driven", "Quick break. Still plenty I want to get done."),
        ("calm", "Good time to sit down for a bit."),
        ("weary", "That took more out of me than I expected."),
        ("social", "Anyone else need a minute?"),
        ("reserved", "Need a breather."),
    ]),
    ("local.rested", &[
        ("careful", "Ready. Keeping the next pulls manageable."),
        ("driven", "Right. Back to making progress."),
        ("calm", "That helped. Ready for another run."),
        ("daring", "All right, let us see what I can take."),
        ("social", "Back at it. See you around!"),
        ("reserved", "Ready again."),
    ]),
    ("local.victory", &[
        ("careful", "Good. Still keeping an eye on the next pull."),
        ("driven", "That is the pace I wanted."),
        ("calm", "Happy with that one."),
        ("daring", "Could probably handle a bit more."),
        ("social", "There we go!"),
        ("reserved", "Done."),
    ]),
    ("local.revived", &[
        ("careful", "Back. Getting properly ready before I head out."),
        ("driven", "Still have a level to chase."),
        ("calm", "Fresh start. No point dwelling on it."),
        ("weary", "Really do not want to do that again."),
        ("social", "Still here, somehow."),
        ("reserved", "Back on my feet."),
    ]),
    ("global.death", GLOBAL_DEATH_VOICES),
    ("global.break", &[
        ("social", "Anyone else taking it slow today?"),
        ("reserved", "Some days a quiet run is enough."),
        ("careful", "A short break beats making a stupid mistake."),
        ("driven", "I never know when to stop. There is always another level to chase."),
        ("calm", "No hurry today. The mobs will still be there."),
        ("weary", "How do people keep going for hours?"),
        ("daring", "Taking it easy sounds good until the next pull."),
        ("warm", "Hope you lot are remembering to take a breather."),
    ]),
    ("global.roads", &[
        ("thrifty", "Gatekeeper or walking? My purse always votes walking."),
        ("driven", "Wish the walk back counted towards the next level."),
        ("calm", "I do not mind the roads. Gives me time to think."),
        ("weary", "The road back to town never seems to end."),
        ("social", "What do you lot do to make the long walks less boring?"),
        ("reserved", "Long walks. At least they are quiet."),
        ("careful", "A familiar road beats an exciting shortcut."),
        ("daring", "Half the fun of a shortcut is finding out if it was a terrible idea."),
    ]),
    ("global.patience", &[
        ("thrifty", "The trick to saving adena is apparently never looking at shops."),
        ("driven", "Every upgrade just makes me want the next one."),
        ("careful", "I spend more time comparing gear than buying it."),
        ("social", "Anyone else have a shopping list longer than their purse can handle?"),
        ("reserved", "Good gear. Bad prices."),
        ("weary", "Everything worth buying seems just out of reach."),
        ("calm", "A little closer to decent gear each run. That will do."),
        ("direct", "Cheap is only a bargain if you actually use it."),
    ]),
    ("global.company", &[
        ("social", "How is everyone doing out there?"),
        ("warm", "Hope the runs are treating you lot well today."),
        ("loyal", "A good regular party is worth more than a perfect hunting spot."),
        ("reserved", "Still people out there?"),
        ("driven", "What are you all chasing next: a level or new gear?"),
        ("thrifty", "Anyone else measuring progress by the adena left after supplies?"),
        ("calm", "Some days just making a little progress is enough."),
        ("direct", "Good company makes even a slow run worthwhile."),
    ]),
    ("reaction.global.death.reply", &[
        ("warm", "Ouch, {name}. Happens to everyone."),
        ("careful", "{name}, leave yourself an escape route next time."),
        ("direct", "Smaller pulls, {name}. You cannot spend adena while dead."),
        ("calm", "One bad run, {name}. You will get it back."),
        ("daring", "At least you found the limit, {name}."),
        ("reserved", "Rough one, {name}."),
    ]),
    ("reaction.global.death.close", &[
        ("calm", "Yeah. One bad run is not the end of it."),
        ("weary", "I know. Just annoyed with myself."),
        ("careful", "Going to give those pulls a little more room."),
        ("driven", "Still want another go. With a better plan."),
        ("warm", "Thanks, {responder}. Needed to hear another voice."),
        ("reserved", "Yeah. Lesson learned."),
    ]),
    ("reaction.global.break.reply", &[
        ("social", "Same problem here, {name}. Always one more thing to do."),
        ("warm", "Go at your own pace, {name}."),
        ("driven", "{name}, the next level is a pretty good reason to keep going."),
        ("calm", "Nothing wrong with a slow day, {name}."),
        ("careful", "Tired runs get expensive, {name}."),
        ("reserved", "No rush, {name}."),
    ]),
    ("reaction.global.break.close", &[
        ("driven", "That next level is hard to put out of my head."),
        ("calm", "I will see how I feel. No need to force it."),
        ("weary", "My enthusiasm could use a refill."),
        ("social", "Glad I am not the only one thinking about this."),
        ("careful", "Better to stop before the stupid mistakes start."),
        ("reserved", "We will see."),
    ]),
    ("reaction.global.roads.reply", &[
        ("thrifty", "{name}, I just think about the adena I am saving."),
        ("social", "Talking makes the road shorter, {name}. Well, almost."),
        ("calm", "I like a bit of quiet between runs, {name}."),
        ("direct", "Time is worth something too, {name}."),
        ("careful", "Getting there in one piece is good enough for me, {name}."),
        ("reserved", "Plenty of time to think, {name}."),
    ]),
    ("reaction.global.roads.close", &[
        ("thrifty", "Still cannot talk myself into paying for every trip."),
        ("driven", "I would rather spend that time hunting."),
        ("social", "At least the chat keeps the road interesting."),
        ("calm", "Could be worse. There is no rush."),
        ("weary", "Still feels like I spend half my life on the road."),
        ("careful", "I will take a dull trip over a nasty surprise."),
    ]),
    ("reaction.global.patience.reply", &[
        ("thrifty", "{name}, I compare the price with how many runs it will cost me."),
        ("driven", "The upgrade is the point, {name}. Something to work for."),
        ("warm", "You will get there, {name}. Bit by bit."),
        ("careful", "Keep enough for supplies, {name}. Shiny gear can wait."),
        ("calm", "No need to buy it all today, {name}."),
        ("direct", "Buy what makes the next run better, {name}. Ignore the rest."),
    ]),
    ("reaction.global.patience.close", &[
        ("thrifty", "I want to like the price as much as the item."),
        ("driven", "Once I get this upgrade, the next one will start bothering me."),
        ("careful", "I should probably leave myself a supply budget."),
        ("calm", "I can wait. It gives me something to aim for."),
        ("weary", "Would be nice to afford something without doing the sums first."),
        ("social", "Good to know I am not the only one counting every adena."),
    ]),
    ("reaction.global.company.reply", &[
        ("social", "Still here, {name}. Always glad of a bit of chat."),
        ("reserved", "Still going, {name}."),
        ("warm", "Hope your runs go well too, {name}."),
        ("driven", "Another level is the plan, {name}. Then probably another."),
        ("thrifty", "Trying to finish richer than I started, {name}."),
        ("loyal", "Good people make the runs worth it, {name}."),
    ]),
    ("reaction.global.company.close", &[
        ("social", "Good to hear from someone out there."),
        ("reserved", "Good luck with it."),
        ("warm", "Hope it goes your way, {responder}."),
        ("driven", "Back to making some progress, then."),
        ("calm", "One run at a time. That works for me."),
        ("loyal", "People you can rely on make a difference."),
    ]),
    ("reaction.local.gear.reply", &[
        ("warm", "Nice find, {name}. Hope it serves you well."),
        ("thrifty", "{name}, did you leave anything in the purse for supplies?"),
        ("driven", "Now put it to work, {name}."),
        ("careful", "Try it on something manageable first, {name}."),
        ("social", "All right, {name}! Nothing like a new bit of gear."),
        ("reserved", "Looks useful, {name}."),
    ]),
    ("reaction.local.gear.close", &[
        ("thrifty", "Going to make it earn its price."),
        ("driven", "Looking forward to putting it through a few runs."),
        ("careful", "I will get a feel for it before trying anything ambitious."),
        ("social", "Probably going to stare at it for another minute first."),
        ("warm", "Thanks, {responder}. Hope it was a good choice."),
        ("reserved", "We will see how it does."),
    ]),
    ("reaction.local.price.reply", &[
        ("thrifty", "Walk away, {name}. There will be another seller."),
        ("careful", "Keep a little in reserve, {name}."),
        ("warm", "Yeah, {name}. Supplies can really eat into a run."),
        ("direct", "A bad price is a bad price, {name}."),
        ("calm", "No hurry to buy, {name}."),
        ("reserved", "Not worth it, {name}."),
    ]),
    ("reaction.local.price.close", &[
        ("thrifty", "Going to compare a few more prices."),
        ("driven", "I want to get back to hunting, but not at any price."),
        ("careful", "I would rather keep a reserve than empty my purse."),
        ("weary", "Feels like every seller has the same idea today."),
        ("calm", "I can wait for a better deal."),
        ("reserved", "I will look elsewhere."),
    ]),
    ("reaction.local.rest.reply", &[
        ("warm", "Take your time, {name}. No need to rush."),
        ("careful", "Better a break than another trip back dead, {name}."),
        ("driven", "Catch your breath, {name}. Plenty left to do."),
        ("calm", "The mobs can wait, {name}."),
        ("social", "Even the quiet part of a run is better with company, {name}."),
        ("reserved", "Rough run, {name}?"),
    ]),
    ("reaction.local.rest.close", &[
        ("warm", "Thanks, {responder}. A minute should help."),
        ("careful", "Not going back half ready."),
        ("driven", "Just catching my breath. I still have work to do."),
        ("calm", "Quite happy to sit here for a bit."),
        ("weary", "Might need more than a minute, honestly."),
        ("reserved", "I will be fine."),
    ]),
    ("reaction.local.rested.reply", &[
        ("warm", "Good luck out there, {name}."),
        ("careful", "Take it steady, {name}."),
        ("driven", "Make the next run count, {name}."),
        ("daring", "Go give them something to worry about, {name}."),
        ("social", "See you around, {name}!"),
        ("reserved", "Safe travels, {name}."),
    ]),
    ("reaction.local.rested.close", &[
        ("warm", "Thanks. You too, {responder}."),
        ("careful", "Keeping an eye on the way out this time."),
        ("driven", "Time to get something done."),
        ("daring", "No promises about taking it easy."),
        ("calm", "We will see what the next run brings."),
        ("reserved", "Thanks."),
    ]),
    ("reaction.local.victory.reply", &[
        ("warm", "Nicely done, {name}."),
        ("careful", "Do not let it go to your head, {name}."),
        ("driven", "Keep that up, {name}."),
        ("daring", "Bet you could handle a bit more, {name}."),
        ("social", "There you go, {name}!"),
        ("reserved", "Clean work, {name}."),
    ]),
    ("reaction.local.victory.close", &[
        ("warm", "Thanks, {responder}."),
        ("careful", "One good fight. Still watching the next pull."),
        ("driven", "That is more like it."),
        ("daring", "Starting to wonder what else I can take."),
        ("calm", "Happy with that one."),
        ("reserved", "Worked out."),
    ]),
    ("reaction.local.revived.reply", &[
        ("warm", "Good to see you upright, {name}."),
        ("careful", "Give yourself a moment before heading out, {name}."),
        ("calm", "Fresh start, {name}."),
        ("direct", "Try a different pull this time, {name}."),
        ("social", "Welcome back, {name}!"),
        ("reserved", "Back with us, {name}."),
    ]),
    ("reaction.local.revived.close", &[
        ("warm", "Thanks, {responder}. Glad to be back."),
        ("careful", "Taking a moment to get ready first."),
        ("calm", "No point dwelling on it."),
        ("driven", "Still have a level to work towards."),
        ("weary", "Would really like to avoid doing that again."),
        ("reserved", "Still here."),
    ]),
    ("local.death", GLOBAL_DEATH_VOICES),
];

#[must_use]
pub fn find_catalog(key: &str) -> Option<&'static [TemplateEntry]> {
    CATALOG
        .iter()
        .find(|(k, _)| *k == key)
        .map(|(_, entries)| *entries)
}

#[must_use]
pub fn find_voice(key: &str) -> Option<&'static [(&'static str, &'static str)]> {
    VOICES
        .iter()
        .find(|(k, _)| *k == key)
        .map(|(_, entries)| *entries)
}

#[must_use]
pub fn select_templates(key: &str, flags: &HashMap<String, bool>) -> Vec<&'static str> {
    let Some(entries) = find_catalog(key) else {
        return Vec::new();
    };
    entries
        .iter()
        .map(|entry| match entry {
            TemplateEntry::Plain(text) => *text,
            TemplateEntry::Conditional { when, yes, no } => {
                if flags.get(*when).copied().unwrap_or(false) {
                    *yes
                } else {
                    *no
                }
            }
        })
        .collect()
}

/// Replaces `{name}` placeholders (matching JS `/\{(\w+)\}/g`) using `values`,
/// collapsing whitespace runs (`\s+`) to a single space and trimming ends.
/// Returns `None` if any placeholder is missing or empty (`""`), or if the
/// resulting rendered line is empty.
#[must_use]
pub fn substitute_placeholders(
    template: &str,
    values: &HashMap<String, String>,
) -> Option<String> {
    let bytes = template.as_bytes();
    let len = bytes.len();
    let mut out = String::with_capacity(len);
    let mut i = 0;

    while i < len {
        if bytes[i] == b'{' {
            let mut j = i + 1;
            while j < len && (bytes[j].is_ascii_alphanumeric() || bytes[j] == b'_') {
                j += 1;
            }
            if j > i + 1 && j < len && bytes[j] == b'}' {
                let name = &template[i + 1..j];
                let raw = values.get(name)?;
                if raw.is_empty() {
                    return None;
                }
                let mut first = true;
                for word in raw.split_whitespace() {
                    if !first {
                        out.push(' ');
                    }
                    out.push_str(word);
                    first = false;
                }
                i = j + 1;
                continue;
            }
            out.push('{');
            i += 1;
        } else {
            let rest = &template[i..];
            let next_brace = rest.find('{').unwrap_or(rest.len());
            out.push_str(&rest[..next_brace]);
            i += next_brace;
        }
    }

    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

#[must_use]
pub fn render_templates<S: AsRef<str>>(
    templates: &[S],
    values: &HashMap<String, String>,
) -> Vec<String> {
    let mut out = Vec::with_capacity(templates.len());
    for tpl in templates {
        if let Some(rendered) = substitute_placeholders(tpl.as_ref(), values) {
            out.push(rendered);
        }
    }
    out
}

#[must_use]
pub fn lines(
    key: &str,
    values: &HashMap<String, String>,
    flags: &HashMap<String, bool>,
) -> Vec<String> {
    let selected = select_templates(key, flags);
    render_templates(&selected, values)
}

#[must_use]
pub fn line(
    key: &str,
    values: &HashMap<String, String>,
    flags: &HashMap<String, bool>,
    roll: f64,
) -> String {
    let variants = lines(key, values, flags);
    if variants.is_empty() || !roll.is_finite() || roll < 0.0 || roll >= 1.0 {
        return String::new();
    }
    let idx = (roll * (variants.len() as f64)).floor() as usize;
    variants.into_iter().nth(idx).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn map_str(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect()
    }

    fn map_bool(pairs: &[(&str, bool)]) -> HashMap<String, bool> {
        pairs.iter().map(|(k, v)| ((*k).to_string(), *v)).collect()
    }

    #[test]
    fn catalog_and_voices_invariants() {
        assert_eq!(CATALOG.len(), 94);
        assert_eq!(VOICES.len(), 59);

        let mut cat_keys = HashSet::new();
        let mut total_cat_entries = 0;
        let mut conditional_entries = 0;
        for (key, entries) in CATALOG {
            assert!(cat_keys.insert(*key), "duplicate catalog key: {key}");
            assert!(!entries.is_empty(), "empty catalog key: {key}");
            total_cat_entries += entries.len();
            for entry in *entries {
                if matches!(entry, TemplateEntry::Conditional { .. }) {
                    conditional_entries += 1;
                }
            }
        }
        assert_eq!(total_cat_entries, 239);
        assert_eq!(conditional_entries, 11);

        let mut voice_keys = HashSet::new();
        let mut total_voice_entries = 0;
        for (key, entries) in VOICES {
            assert!(voice_keys.insert(*key), "duplicate voice key: {key}");
            assert!(!entries.is_empty(), "empty voice key: {key}");
            total_voice_entries += entries.len();
        }
        assert_eq!(total_voice_entries, 346);
        assert_eq!(find_voice("local.death"), find_voice("global.death"));
    }

    #[test]
    fn lines_substitution_and_missing_values() {
        let values = map_str(&[
            ("item", "Sword of Revolution"),
            ("seller", "Graham"),
            ("count", "0"),
        ]);
        let empty = HashMap::new();
        let flags = HashMap::new();

        let purchased = lines("town.npc-gear-purchased", &values, &flags);
        assert_eq!(purchased.len(), 4);
        assert!(purchased.iter().all(|s| s.contains("Sword of Revolution")));

        let supply = lines("town.supply-purchased", &values, &flags);
        assert_eq!(supply.len(), 3);
        assert!(supply.iter().any(|s| s.contains('0')));
        assert!(supply[0].contains('\u{2014}'));

        assert!(lines("town.npc-gear-purchased", &empty, &flags).is_empty());
        assert!(lines("missing-key", &values, &flags).is_empty());
        assert!(lines("__proto__", &values, &flags).is_empty());
        assert!(lines("constructor", &values, &flags).is_empty());
    }

    #[test]
    fn conditional_variants_respect_flags() {
        let values = HashMap::new();
        let cautious_true = map_bool(&[("cautious", true)]);
        let cautious_false = map_bool(&[("cautious", false)]);
        let empty_flags = HashMap::new();

        let yes_lines = lines("dialogue.rest.1", &values, &cautious_true);
        let no_lines = lines("dialogue.rest.1", &values, &cautious_false);
        let default_lines = lines("dialogue.rest.1", &values, &empty_flags);

        assert_eq!(
            yes_lines[1],
            "In a bit. No point going back half ready."
        );
        assert_eq!(no_lines[1], "Trying to convince myself to get up.");
        assert_eq!(no_lines, default_lines);
    }

    #[test]
    fn placeholder_edge_cases() {
        let values = map_str(&[
            ("seller", "  Trader\t\n$&  "),
            ("item", "  Sword   of   Revolution "),
            ("blank", "   \t\n "),
            ("empty", ""),
            ("bar", "OK"),
        ]);

        assert_eq!(
            substitute_placeholders("Check {seller} for {item}.", &values).as_deref(),
            Some("Check Trader $& for Sword of Revolution.")
        );
        assert_eq!(substitute_placeholders("{empty}", &values), None);
        assert_eq!(substitute_placeholders("{blank}", &values), None);
        assert_eq!(
            substitute_placeholders("Keep {blank} here.", &values).as_deref(),
            Some("Keep  here.")
        );
        assert_eq!(
            substitute_placeholders("{} {foo-bar} {unclosed {foo{bar}", &values).as_deref(),
            Some("{} {foo-bar} {unclosed {fooOK")
        );
        assert_eq!(
            substitute_placeholders("\u{2014} {bar} \u{2014}", &values).as_deref(),
            Some("\u{2014} OK \u{2014}")
        );
    }

    #[test]
    fn line_roll_bounds_and_selection() {
        let values = map_str(&[("target", "Keltir")]);
        let flags = HashMap::new();

        assert_eq!(
            line("combat.foundTarget", &values, &flags, 0.0),
            "Let's try that Keltir."
        );
        assert_eq!(
            line("combat.foundTarget", &values, &flags, -0.0),
            "Let's try that Keltir."
        );
        assert_eq!(
            line("combat.foundTarget", &values, &flags, 0.999),
            "Maybe just one more Keltir."
        );
        assert_eq!(line("combat.foundTarget", &values, &flags, 1.0), "");
        assert_eq!(line("combat.foundTarget", &values, &flags, -0.1), "");
        assert_eq!(line("combat.foundTarget", &values, &flags, f64::NAN), "");
        assert_eq!(
            line("combat.foundTarget", &values, &flags, f64::INFINITY),
            ""
        );
        assert_eq!(line("missing", &values, &flags, 0.5), "");
    }

    #[test]
    fn render_translated_templates() {
        let values = map_str(&[("seller", "Trader $&"), ("item", "Sword of Revolution")]);
        let translated = [
            "Vale a pena conferir {item} com {seller}.",
            "Falta {missing} aqui.",
        ];
        let rendered = render_templates(&translated, &values);
        assert_eq!(
            rendered,
            vec!["Vale a pena conferir Sword of Revolution com Trader $&."]
        );
    }
}
