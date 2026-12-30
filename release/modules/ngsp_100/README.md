# NGSP

Makes your skills feel faster when your ping is high. It plays them on your screen at once instead of waiting for the server. Use it or Ping Remover, not both.

Turn it on in My Mods. Type these commands in the Toolbox chat channel:

- `ngsp on` and `ngsp off`: turn it on or off.
- `ngsp ui`: open its settings.
- `ngping`: show your ping.

## Turn off single skills

Open the settings with `ngsp ui`, pick a class under **Skills for Each Class**, and switch off any skill that acts up. That skill then waits for the server, as if NGSP was off. The other skills stay fast. All skills are on at first.

## For Warriors

These do nothing for other classes.

- **Only Chained Skills** (`wch on`, `wch off`): holds back Rain of Blows, Traverse Cut, Blade Draw, Scythe and Blade Frenzy when they would come out slow, without their chain. It is off at first. `wch` shows how many were held back.
- **Single Blade Draw in Deadly Gamble** (`wbr on`, `wbr off`): sends the fast Blade Draw to the server once, not again and again. It is on at first.
- **Potions Wait for Your Chain** (`ngpot on`, `ngpot off`): a potion used in Blade Waltz or right after a parry waits until the chain is over. It is off at first. This counts for the best HP and MP potions, both elixirs and the Federation Supplies draught. The longest wait is 1.1 seconds in Blade Waltz and 2.2 seconds after a parry, **also for an HP potion**. Change it in the settings, or with `ngpot wait bw 1100` and `ngpot wait parry 2200`.
- `ngpot cancel on`: doesn't use the potion at all at such a moment. `ngpot cancel off` lets it wait again.

## Something feels wrong?

1. Type `ngdiag on`. It writes down what happens in fights.
2. When it happens, type `ngdiag mark` and a few words about it.
3. Type `ngdiag path` to see where the files are. Your chat isn't in them.
4. Type `ngdiag off` when you are done.
