# Fps Utils

Hides players, effects and other things to give you more FPS.

## How to use it

Type `/8 fps ui` to open its window. Everything below can be done there too.

## Quick modes

| Type this | What it does |
| --- | --- |
| `/8 0` | Hides nothing |
| `/8 1` | Hides flying skill effects and other players' hits |
| `/8 2` | Also hides buff effects |
| `/8 3` | Also hides other players |

## Hide people

| Type this | What it does |
| --- | --- |
| `/8 fps hide name` | Hides a player, class or role. Use a name, `archer` or `healer` for example |
| `/8 fps show name` | Shows them again |
| `/8 fps list` | Shows who is hidden |
| `/8 fps party` | Hides or shows everyone who isn't in your party |
| `/8 fps summons` | Hides or shows what others summon. `/8 fps summons me` is for your own |
| `/8 fps npc` | Hides or shows the NPCs on your list |

## Hide effects

| Type this | What it does |
| --- | --- |
| `/8 fps hit me` | Your own hit effects |
| `/8 fps hit other` | Hit effects of others |
| `/8 fps hit damage` | Damage numbers |
| `/8 fps hit all` | All of these |
| `/8 fps effects all` | All buff effects |
| `/8 fps effects blacklist` | Only the buff effects on your list |
| `/8 fps proj all` | All flying skill effects |
| `/8 fps proj blacklist` | Only the ones on your list |
| `/8 fps skills blacklist` | The skills on your list |

Type the same command again to undo it.

## By itself

| Type this | What it does |
| --- | --- |
| `/8 fps raid` | Changes the mode by itself in raids |
| `/8 fps guardian` | Changes the mode by itself in guardian missions |
| `/8 fps pvptraps` | Keeps traps of other players visible in PvP |

## Good to know

- `/8 fps old` opens the menu that the game draws itself.
- To add to a list by number, type `/8 fps effects blacklist add 123`. Use `remv` to take it off. It works for `proj` too.

Made by Saegusae, Pentagon, SerenTera, Kyoukaya, SaltyMonkey, Leyki and [Risenio](https://github.com/Risenio/fps-utils). Rebuilt in Rust for Rust Toolbox.
