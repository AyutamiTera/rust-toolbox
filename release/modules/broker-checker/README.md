# Broker Checker

Finds weapons and armor with the support options you want in a broker search. It only looks: it never buys anything.

## How to use it

1. Open the broker in the game and search for weapons or armor.
2. Type `/8 bc`, then press **Scan all pages**. Leave the broker open while it reads.
3. Pick an effect and up to two stats. You can set the least each stat should have.
4. Press a listing's page number to show that page at the broker. Check the item there before you buy it, because listings can move or sell.

## Commands

| Type this | What it does |
| --- | --- |
| `/8 bc` | Opens its window, or brings it to the front |
| `/8 bc ui` | Opens the settings |
| `/8 bc scan` | Reads all pages |
| `/8 bc stop` | Stops reading or recording |
| `/8 bc clear` | Empties the list |
| `/8 bc start` | Records what the broker sends, to find a mistake |

You can also type `brokercheck` instead of `bc`.

## Good to know

- The scan stops if you search again, open a broker page yourself, or close the broker or the window.
- Weapons, chest, hands and feet each keep their own choices.
- It knows the Russian names of items and options only. With another game language, some filters stay empty.

Rebuilt in Rust for Rust Toolbox from Broker Checker 0.4.
