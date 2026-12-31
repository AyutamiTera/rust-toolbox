# Ping Remover

Makes your skills feel like you have low ping. It plays them on your screen at once instead of waiting for the server. Use it or NGSP, not both.

## Commands

| Type this | What it does |
| --- | --- |
| `/8 pr ui` | Opens the settings |
| `/8 pr` | Turns it on or off. Also `/8 pr on` and `/8 pr off` |
| `/8 ping` | Shows your ping and how much it changes (jitter) |
| `/8 pr block` | Turns smooth block on or off |
| `/8 pr jaunt` | Turns smooth jaunt on or off |
| `/8 pr pb 300` | Gunner: the speed of Point Blank, from 210 to 420 milliseconds |

## If something feels off

| Type this | What it does |
| --- | --- |
| `/8 pr tracker` | Shows jitter and delay |
| `/8 pr delay 10` | Adds a delay to your skills, in milliseconds. `0` is none |
| `/8 pr dash 50` | Sets the delay of dashes, in milliseconds. It is 25 at first |
| `/8 pr desync 2` | How far your position may be off before it is corrected |
| `/8 pr debug` | Starts or stops writing down what happens |
| `/8 pr save name` | Saves the last 90 seconds under that name, so you can send it to someone |

## Good to know

- Your settings page has more switches, also for single classes.
- To make a report: type `/8 pr debug`, play until it happens, then type `/8 pr save` and a name. The file is in `logs` in this mod's folder.
