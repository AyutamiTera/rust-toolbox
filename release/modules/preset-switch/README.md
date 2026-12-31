# Preset Switch

Saves your gear, costumes, servant, cards, talents, glyphs and advancements as presets, and puts them all back with one click.

## How to use it

1. Set everything up in the game, then type `/8 preset gui`.
2. Type a name, such as `tank`, and press **Save current**.
3. Switch with the buttons over the game, a hotkey, or in chat: `/8 preset tank`.

## Commands

| Type this | What it does |
| --- | --- |
| `/8 preset` | Shows all commands |
| `/8 preset tank` | Switches to the preset called tank |
| `/8 preset save tank` | Saves what you have now as tank |
| `/8 preset copy tank dps` | Copies tank to a new preset called dps |
| `/8 preset del tank` | Deletes a preset |
| `/8 preset list` | Shows your presets |
| `/8 preset show tank` | Shows what is in a preset |
| `/8 preset status` | Shows how things stand |
| `/8 preset gui` | Opens the window |
| `/8 preset bar` | Shows or hides the button bar |
| `/8 preset lock` | Lets you move the button bar, or locks it |
| `/8 preset on` | Turns it on. `/8 preset off` turns it off |
| `/8 preset lang en` | The language: `en` or `ru` |

## Choose what a preset changes

Type `/8 preset part tank cards off` to leave your cards alone. Type `on` to change them again. The parts are `equip`, `costume`, `servant`, `cards`, `talents`, `crests` and `polish`. You can also do this in the window.

## Save and share

| Type this | What it does |
| --- | --- |
| `/8 preset backup` | Makes a copy of all your presets |
| `/8 preset export tank` | Saves one preset to a file |
| `/8 preset import file` | Reads a preset from a file |

The files are in `backups` in this mod's folder.

## Good to know

- Only what is different is changed, and nothing is changed in combat.
- To find problems: `/8 preset forget`, `debug`, `bardebug`, `bartest` and `barreset`.

Made by omk-education. Rebuilt in Rust for Rust Toolbox.
