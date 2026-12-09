# Parties and hunting

[Player Guide](README.md) · [Friends](friends.md) · [Raids and additional parties](raids.md)

- [Recruit companions](#recruit-companions)
- [Lead a bot party you meet](#lead-a-bot-party-you-meet)
- [Control your party](#control-your-party)
- [Loot, supplies, and recovery](#loot-supplies-and-recovery)

## Recruit companions

Use `.bp` to look for a bot by level, role, or name. The finder shows whether a bot is available. You can also invite by name with `.invite Name` or `/invite Name`, or use the normal party-invite action on a nearby bot. Distant recruits can catch up after joining.

The main party holds **you and up to eight companions**. You can recruit bots from outside your clan. If an ordinary invitation is refused, try a bot closer to your level, check whether it is already grouped, or choose a bot you are on better terms with. Ordinary invitations allow a level gap of up to 12. Clan leaders inviting their own clanmates and players forming their [const party](friends.md#build-a-regular-party) have separate invitation rules. XP and SP still follow the game's level and party rules, so choose companions close to your level when leveling together.

| Role | What to expect on a hunt |
| --- | --- |
| Tank | Draws attacks, protects vulnerable teammates, and can pull monsters when the party allows it. |
| Damage dealer | Attacks priority targets. Archers and mages try to fight at range, while melee fighters close in. Summoners can fight with their servitors. |
| Healer | Heals injured allies and can resurrect fallen members if it knows the spell and can reach them. |
| Support | Uses the buffs, dances, songs, or MP restoration its class has learned. Some support classes can also heal or control extra monsters. |
| Spoiler | Uses Spoil and Sweeper where applicable to collect extra materials, recipes, or other loot. |

## Lead a bot party you meet

If you are hunting alone and see a group you want to join, type `.joinparty Name` with the name of one of its members. Type `.joinparty` without a name to ask the nearest eligible group. If it agrees, you take the lead and its members become your companions for the outing.

Start with an empty main party. The group needs room for you, and its members need to be available to change leaders. A group in the middle of a raid or another special operation can decline. Level differences and bad relations can also matter. When you leave, the bots can resume their own group and hunt.

## Control your party

Open `.b` for the orders below. **Movement**, **Combat**, and **Pull** control different decisions, so check all three when you change how you want to fight.

| Control | What it does |
| --- | --- |
| **Follow** | Companions travel with you and return to formation. |
| **Hold** | Companions stay around their current position. Their combat mode still applies. |
| **Regroup** | Calls companions back together near you. Use it when the group spreads out or before the next pull. |
| **Assist** | Companions help fight your target and respond to threats to the party. |
| **Protect** | Companions focus on defending the party. If pull is set to **Player**, they can still respond to your chosen pull target. |
| **Passive** | Companions avoid joining ordinary fights on their own. They may still defend themselves if attacked. |
| Pull **Auto** | An eligible tank can choose and bring in a suitable monster. |
| Pull **Player** | You control which monster to pull. |
| Pull **Off** | Turns off automatic pulling. |
| A member's **Pull** or **Stop Pull** | Assigns or releases one eligible melee companion as the puller. |
| A member's **Hold**, **Follow**, or **Call** | Changes one companion's movement or calls it back to your side. |

For a simple hunt, use **Follow**, **Assist**, and pull **Player**. If you need the group to wait while you move ahead, use **Hold**, **Protect**, and pull **Off**. Switch back to **Follow** when you are ready to travel. If a companion seems idle, check its stance and whether it is resting, low on MP, or away on a supply trip.

## Loot, supplies, and recovery

- **Loot.** Set the distribution you want in the normal party UI. With bot pickup on, companions collect eligible drops under your party's rules. If you want to collect the drops yourself, switch bot pickup off in `.b`.
- **Supplies.** Bots spend their own Adena and use the shots, potions, and gear they have. A companion may take a short town trip to shop or restock. A town break also gives the group a chance to replenish supplies before a harder camp.
- **Injuries and deaths.** Give healers time and room to cast. A surviving healer with Resurrection can help a fallen party member. The group may wait, recover, or retreat when the fight turns against it.
- **Changing the lineup.** Use `.kick Name` to release one companion. `.leave` or the normal Leave Party action releases the main party and any additional parties under your command.
