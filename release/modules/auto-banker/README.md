# Auto Banker

Puts items in your bank for you if the bank already has some of them.

## How to use it

Turn it on in My Mods, then open your bank. Your items go in by themselves.

Do you only want it now and then? Turn the automatic part off with `/8 banker`. Then open your bank and type `/8 ab` when you need it.

## Commands

| Type this | What it does |
| --- | --- |
| `/8 ab` | Banks your items once, right now. Open your bank first. It also works while the automatic part is off |
| `/8 ab bl [item link]` | Never banks this item |
| `/8 ab unbl [item link]` | Banks this item again |
| `/8 ab list` | Shows the items it never banks, with their numbers |
| `/8 banker` | Turns the automatic part on or off |
| `/8 banker delay 150` | How long it waits between two items, in milliseconds. It is 150 at first |
| `/8 banker bl add [item link]` | The same as `/8 ab bl` |
| `/8 banker bl remove [item link]` | The same as `/8 ab unbl` |

## Good to know

- To get an item link, hold Shift and left-click the item while you type. You can also type the item number, and give more than one item at once.
- It goes through all pages of the bank.

Made by Snug, Prav and Seraph. Rebuilt in Rust for Rust Toolbox.
