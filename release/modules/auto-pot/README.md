# AutoPOT

Drinks HP and MP potions for you when you run low.

## How to use it

Open **Mod settings** in My Mods. There you choose your potions, and at how much HP or MP each one is used.

## Commands

| Type this | What it does |
| --- | --- |
| `/8 pot` | Opens a menu in the game |
| `/8 pot hp` | Turns HP potions on or off |
| `/8 pot mp` | Turns MP potions on or off |
| `/8 pot slaying` | Turns slaying mode on or off. It keeps your HP lower, and only works in combat |
| `/8 pot notice` | Turns the message about how many potions are left on or off |
| `/8 pot id [item link]` | Shows the number of a potion, for the settings page |
| `/8 pot status` | Shows how things stand |
| `/8 pot reload hp` | Reads your HP potions again after you edit `hp.json`. Also `mp` and `config` |

You can also type `autopot` instead of `pot`.

## Good to know

- To get an item link, hold Shift and left-click the item while you type.
- It doesn't use potions on a mount or while a trade or similar window is open.
- Potions for battlegrounds have their own switch in the settings.

Made by Fukki. Rebuilt in Rust for Rust Toolbox.
