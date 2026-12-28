# Broker Checker

Finds weapons and armor with the support options you want in a broker search. It has its own window over the game. It only looks: it never buys anything.

1. Open the broker in the game and search for weapons or armor.
2. Type `bc` in the Toolbox chat channel, then press "Scan all pages". Leave the broker open while it reads.
3. Pick an effect and up to two stats. You can set the least each stat should have.
4. Press a listing's page number to show that page at the broker. Check the item there before you buy it, because listings can move or sell.

If you search again, open the broker page yourself or close the broker or the window, the scan stops. Weapons, chest, hands and feet each keep their own choices.

It knows the Russian names of items and options only. With another game language, some of the filters stay empty.

It is off at first. Turn it on in My Mods.

Commands in the Toolbox chat channel:

- `bc`: open the window, or bring it to the front.
- `bc ui`: open the settings.
- `bc scan`, `bc stop` and `bc clear`: read all pages, stop, or empty the list.
- `bc start`: record what the broker sends, to find a mistake. `bc stop` ends it.

Rebuilt in Rust for Rust Toolbox from Broker Checker 0.4.
