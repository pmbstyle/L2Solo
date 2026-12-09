# Trading, crafting, and buffs

[Player Guide](README.md) · [Clans and shared goals](clans.md)

- [Find goods, buyers, and crafters](#find-goods-buyers-and-crafters)
- [Complete a market meeting](#complete-a-market-meeting)
- [Trade directly or make an offer](#trade-directly-or-make-an-offer)
- [Send a companion to buy supplies](#send-a-companion-to-buy-supplies)
- [Commission a craft](#commission-a-craft)
- [Buy buffs in town](#buy-buffs-in-town)
- [Open your own AFK shop](#open-your-own-afk-shop)

## Find goods, buyers, and crafters

Press **Alt+B** in game to open the **Market Board**. Pick **Buy items** for things sellers have, **Sell items** for things buyers want, or **Craft** for workshop offers. Search by item name, then select the item to compare prices and quantities. Search **All towns** if your current town has no offer.

Use **Location** to mark the seller, buyer, crafter, or meeting point on your radar. For a private shop, go to the marked shop and open its store. For an advertisement that asks you to contact the merchant, use a whisper.

Bot stock and prices change as characters shop, craft, and sell their loot. If an offer disappears, run the search again. You can also use `.items Item Name` to look up the monsters that drop or can be Spoiled for an item. For example, try `.items Blue Wolf Breastplate` if you want to look for a hunting source as well as check the market.

## Complete a market meeting

Some offers come from a bot that needs to travel to town.

1. Select the offer and go to its marked meeting point. Use **Try again** when you are there.
2. Set the quantity and check the total Adena. Choose **Agree and wait** to reserve the goods and payment.
3. Stay at the meeting point until the bot arrives and the trade completes. The board can show when the bot is still with its party or on the way. Use **Cancel trade** if you need to leave. Moving away also cancels the agreement.

## Trade directly or make an offer

Target a nearby bot and use the normal Trade action or type `.trade`. Put the items or Adena you want to offer into the trade window. A bot can add payment for something it needs, reject the deal, or accept it. Review both sides before confirming. A bot's equipped gear is separate from its shop listings.

Some bot shops also take offers by whisper. Name the listed item, include the quantity, and give a **total** price in Adena. For example, if a merchant lists Varnish, try `offer 2200 Adena for Varnish x22`. The bot may decline or make a counteroffer. Use `accept` if you want the current quote, then follow its trade instructions.

## Send a companion to buy supplies

With open-ended bot dialogue enabled, you can ask a companion in your party to shop for you. Address it by name and give the exact item and quantity. For example, say `Mira, buy 10 of "Scroll of Escape" in town and bring them to me`, using your companion's name.

Wait for the bot to confirm that it can get the item. It needs a shop with sufficient stock, enough Adena to pay, and a chance to leave safely. If it runs short of Adena, you can fund the purchase through direct trade and ask again. A successful errand ends with the companion returning to you and opening a trade with the purchased items.

## Commission a craft

Use **Craft** on the Market Board to find a recipe on offer. Go to the crafter, then review the required materials, fee, and success chance before confirming. Bring the materials and Adena yourself. A failed craft can consume both and produce no item. Dwarves can offer gear, components, and shots according to their skills and recipes.

## Buy buffs in town

1. Move close to a buffer offering services, select it, and type `.buff`.
2. Read the list of buffs and the quote. The bot opens a trade window for payment.
3. Put **exactly the quoted Adena** in the window with no other items. Confirm within two minutes and stay near the buffer while it casts.

Useful buffs depend on what the bot knows and what you already have. Party support is handled by your [companions](parties.md#recruit-companions).

## Open your own AFK shop

In town, use `.afksell` to set up a shop with your own goods, or `.afkbuy` to post buy orders. Set the items, amounts, and prices in the usual private-store window and confirm. The shop stays at that location and can trade with bots while you are away. A sell shop reserves your listed items. A buy shop reserves the Adena needed for the order. Use `.afkstop` from anywhere to close it and recover the remaining reserved items or Adena.
