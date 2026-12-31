# NGSP

Makes your skills feel faster when your ping is high. It plays them on your screen at once instead of waiting for the server. Use it or Ping Remover, not both.

## Commands

| Type this | What it does |
| --- | --- |
| `/8 ngsp ui` | Opens the settings |
| `/8 ngsp` | Turns it on or off. Also `/8 ngsp on` and `/8 ngsp off` |
| `/8 ngsp status` | Shows if it is on |
| `/8 ngsp ping` or `/8 ngping` | Shows your ping |
| `/8 ngsp debug` | Starts or stops a recording, to find a mistake |
| `/8 ngsp save name` | Saves the recording under that name |

## Turn off single skills

Open the settings, pick a class under **Skills for Each Class**, and switch off any skill that acts up. That skill then waits for the server, as if NGSP was off. The other skills stay fast. All skills are on at first.

## For Warriors

These do nothing for other classes.

| Type this | What it does |
| --- | --- |
| `/8 wch on` | **Only Chained Skills:** holds back Rain of Blows, Traverse Cut, Blade Draw, Scythe and Blade Frenzy when they would come out slow. It is off at first |
| `/8 wch` | Shows how many skills were held back |
| `/8 wbr off` | **Single Blade Draw in Deadly Gamble:** sends the fast Blade Draw to the server once, not again and again. It is on at first |
| `/8 ngpot on` | **Potions Wait for Your Chain:** a potion used in Blade Waltz or right after a parry waits until the chain is over. It is off at first |
| `/8 ngpot cancel on` | Doesn't use the potion at all at such a moment |
| `/8 ngpot wait bw 1100` | The longest wait in Blade Waltz, in milliseconds |
| `/8 ngpot wait parry 2200` | The longest wait after a parry |

Type `off` instead of `on` to turn one off, and the other way around.

**Careful with `ngpot`:** your HP potions wait too. It counts for the best HP and MP potions, both elixirs and the Federation Supplies draught.

## Something feels wrong?

1. Type `/8 ngdiag on`. It writes down what happens in fights.
2. When it happens, type `/8 ngdiag mark` and a few words about it.
3. Type `/8 ngdiag path` to see where the files are. Your chat isn't in them.
4. Type `/8 ngdiag off` when you are done.
