# Auto Boss Cards

Picks the best card bonuses for the boss you are about to fight.

## How to use it

1. Type `/8 bcards` to open the settings.
2. Enter the magic resistance of your healer. Not sure? Leave it.
3. Leave both card bonuses on Automatic, or pick one yourself. Your pick stays for every boss.

The cards in your deck stay as they are, unless you turn on **Also change my deck**.

## How it chooses

- It compares whole sets of bonuses and takes the one with the most damage. A bonus for one boss type is only used when it really gives more.
- It counts normal hits and critical hits, with the usual critical hit rate of your class.
- A bonus that is only up some of the time counts for the time it is up.
- Healers get the most magic defense first.

## When it changes

- In a dungeon it works out the bosses ahead of time, so the change starts soon after a boss appears.
- In Exalted Dreadspire it gets ready for the next boss as soon as that boss is announced.
- It never changes anything in combat. It waits until the fight is over.
- If you change cards yourself, it leaves them alone until the next boss.

## Commands

| Type this | What it does |
| --- | --- |
| `/8 bcards` or `/8 bcards ui` | Opens the settings |
| `/8 bcards refresh` | Reads your cards again and shows how things stand |
| `/8 bcards mresist 5000` | Tells it the magic resistance of your healer |

You can also type `bosscards` instead of `bcards`.

Made by Vampic. Rebuilt in Rust for Rust Toolbox.
