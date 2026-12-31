# Box Opener

Opens a whole stack of boxes, or uses a stack of items, in one go.

## How to use it

1. Type `/8 box`.
2. Open your bag and right-click the box you want to open. The rest of that kind follows by itself.

Do you have many kinds of boxes? Type `/8 box on` instead. When one kind is finished, just right-click the next one.

## Commands

| Type this | What it does |
| --- | --- |
| `/8 box` | Opens one kind of box. Type it again to stop |
| `/8 box on` | Stays on, so you can go from one kind of box to the next |
| `/8 box off` | Stops it |
| `/8 pet box` | Opens all pet boxes in your bag and pockets. Type it again to stop |
| `/8 boxdelay 3000` | Waits at least 3 seconds between two boxes |
| `/8 boxdelay 0` | As fast as possible |
| `/8 boxdelay` | Shows the delay you have now |

## Good to know

- **Careful with `/8 box on`:** while it is on, every item you use is used up until none are left, potions too. Turn it off when you are done. It also turns off when you leave your character.
- Items that give you nothing, such as potions, are used every 5.5 seconds unless you set a delay.

Made by Owyn, from [box openers](https://github.com/spaacecats/mwa-box-opener) by others. Rebuilt in Rust for Rust Toolbox.
