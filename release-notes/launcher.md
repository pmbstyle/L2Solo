## Castle siege settings

- Open **Settings → Castle sieges** to turn sieges on or off and choose whether bot clans can launch assaults on NPC-held castles.
- Set the repeat interval and registration cutoff in hours and the siege duration in minutes. Set the cutoff to zero to keep registration open until the siege begins. The launcher checks that the schedule leaves time to register between sieges.
- Find these controls by searching for **Castle sieges** or by entering a field label such as **Registration cutoff**.

## Diagnostics and reliability

- **Test AI** now includes the clan topic in its simulated game queries.
- The launcher waits for server helpers to finish reporting results before handling geodata checks and world backup, restore or wipe operations. This prevents a successful helper run from being reported as a failure when its output arrives as it exits.
