# Skill Direction Warrior

Turns three Warrior skills to where you hold W, A, S or D. Hold the keys before you use the skill. Two keys together go diagonal.

- **Leaping Strike:** goes where you hold. It can also go backwards when you hold nothing.
- **Cross Parry:** goes where you hold.
- **Evasive Roll:** goes backwards when you hold nothing. With a key, the game already rolls that way.

## Commands

| Type this | What it does |
| --- | --- |
| `/8 sdw ui` | Opens the settings |
| `/8 sdw on` | Turns it on |
| `/8 sdw off` | Turns it off |
| `/8 sdw status` | Shows your settings |
| `/8 sdw leap wasd on` | Leaping Strike follows your keys |
| `/8 sdw leap default_back on` | Leaping Strike goes backwards without a key |
| `/8 sdw parry wasd on` | Cross Parry follows your keys |
| `/8 sdw roll default_back on` | Evasive Roll goes backwards without a key |
| `/8 sdw keys` | Shows for 7 seconds which keys it sees |
| `/8 sdw input physical` | Counts only keys pressed on your keyboard |
| `/8 sdw input remote` | Counts all keys, also from other programs |

Type `off` instead of `on` to turn one off.

## Good to know

- Your camera doesn't turn, and range, speed and cooldowns stay the same.
- You don't need AutoHotkey for it.

Rebuilt in Rust for Rust Toolbox from Skill Direction Warrior 2.0.1.
