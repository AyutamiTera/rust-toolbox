# Card Fusion

Fuses your spare cards for you, four at a time. For TERA Asura.

## How to use it

1. Close the game's own Random Fusion window.
2. Press **Ctrl+Alt+F6** in the game to open the menu, and click what you want.

## Commands

| Type this | What it does |
| --- | --- |
| `/8 cardfusion menu` | Opens the menu |
| `/8 fuse 1` | Fuses common cards |
| `/8 fuse 2` | Fuses uncommon cards |
| `/8 fuse 3` or `/8 fuse` | Fuses rare cards |
| `/8 fusestop` | Stops fusing |
| `/8 fuse collection` | Turns the collection check on or off |
| `/8 cardfusion register` | Registers your fragments, up to 20 for each card |
| `/8 cardfusion stop` | Stops fusing or registering |
| `/8 cardfusion bl add [item link]` | Never uses this card |
| `/8 cardfusion bl remove [item link]` | Uses this card again |
| `/8 cardfusion bl list` | Shows the cards that are never used |
| `/8 cardfusion hotkey Ctrl+Alt+F7` | Changes the key that opens the menu |
| `/8 cardfusion debug 3` | Shows why a card can or can't be used (`1`, `2` or `3` for the grade) |
| `/8 cardfusion debug gold` | Shows the gold it sees and what a fusion costs |

## What you need

- Four different cards of the same grade in your bag or pockets.
- Four free places in your bag.
- Gold for each fusion: 100 for common, 500 for uncommon and 5,000 for rare cards. It stops when you don't have enough.

## The collection check

**It is on at first, so cards you haven't finished collecting are safe.** Only cards that you have registered 20 times are used.

Type `/8 fuse collection` to turn it off. Then it can use up cards that you still collect. Type it again to turn it back on.

## Good to know

- It keeps going until fewer than four different cards are left, or something goes wrong.
- The menu is in Russian when your game or Windows is in Russian.

Made by Enndy1005: <https://github.com/Enndy1005/asura-auto-card-fuse>. Rebuilt in Rust for Rust Toolbox.
