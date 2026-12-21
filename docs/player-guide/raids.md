# Raids and additional parties

[Player Guide](README.md) · [Parties and hunting](parties.md) · [Castle sieges](pvp-and-sieges.md#lead-a-castle-assault)

- [Lead a raid](#lead-a-raid)
- [Lead additional parties](#lead-additional-parties)
- [Save and restore your lineup](#save-and-restore-your-lineup)

## Lead a raid

Bot groups can go after raid bosses on their own. To choose your own fight, open **Raid bosses** in World Observer to see which bosses are in the world and where to look for them.

1. Take a main party with a tank, healing, and damage suited to the boss. Bring buffs, shots, and resurrection support. If you add another party, give it its own healer and support.
2. Gather near the boss with a clear approach. Set your main party to **Assist** with pulling enabled if you want an eligible bot tank to open. Select the boss and let the group finish its preparation. If you are the tank, open the fight yourself.
3. Let the tank establish aggro. Other bots can wait for the tank, restore MP, or deal with minions before committing damage. Keep the group within healing range and give a healer time to resurrect casualties when possible.
4. If the main tank falls and nobody takes over, the groups can retreat together. Give them room to break contact and recover before trying again. If you teleport away, companions can pull out and follow you.

For ordinary raids, a character more than eight levels above the boss can trigger Raid Curse. **Queen Ant, Core, and Orfen** are exceptions to the usual curse threshold, though normal level-based loot penalties can still apply. These bosses retain their encounter mechanics and can drop epic jewelry. Bring companions appropriate for the fight even if your own character can enter it at a higher level.

## Lead additional parties

As a clan leader, first assemble a **main party** with at least one companion. You can then create additional parties from **your own clan's bots**, each with up to nine members including its designated leader. Each member can be in one party at a time.

In the updated **Party** window, open `.b`, choose **New party**, and select its leader from your clan. Switch between **Main**, the numbered parties, and **All parties** to see their members or give movement orders. Use the chat commands below on any client. Replace `p1` with the number of the party you want.

| Command | What it does |
| --- | --- |
| `.createparty Name` | Create an additional party with that clan bot as leader. |
| `.invite-p1 Name` | Invite a clanmate into the numbered party. |
| `.kick-p1 Name` | Release one member. |
| `.leader-p1 Name` | Promote an existing member to party leader. |
| `.dismiss-p1` | Release the entire numbered party. |
| `.parties` | List the active additional parties and their members. |
| `.p1 hold`, `.p1 follow`, `.p1 regroup` | Move one additional party. Regroup gathers the party, then it resumes its previous movement order. |
| `.main hold`, `.main follow`, `.main regroup` | Give the movement order to the main party. |
| `.all hold`, `.all follow`, `.all regroup` | Give the movement order to every party you lead. |

The parties coordinate targets and threats. Additional parties wait for the main party to open a raid. Each party handles its own buffs, healing, MP restoration, and resurrection. The main party's loot mode and pickup toggle apply to all, and each party distributes the loot it collects within its roster. XP and SP from a kill go to the eligible members of the party credited with that kill.

Leaving or losing your main party, or logging out, releases your additional parties.

## Save and restore your lineup

As clan leader, type `.partysave` or open the **Saved** tab and save. You get one saved lineup per character, including the main party, the additional parties, and their designated leaders. The save includes manual buffs, healing and Recharge assignments and exclusions from **Support** for the main party. Automatic choices are recalculated. Saving again replaces the lineup and its support settings. It survives logout and server restarts.

Use `.partyrestore` or **Restore** to recall it, even when you start out alone. It assembles the main party first and reports any missing members in chat. If a bot is in the wrong party, move or release it before retrying. Run restore again to retry unavailable members and their assignments. Settings follow character IDs and use the currently learned skill level. To save a fully automatic plan, select **Reset to auto** in **Support**, then save the lineup again.
