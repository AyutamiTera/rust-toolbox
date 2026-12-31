# Camera Control

Lets you zoom out further, change your field of view and turn off camera shaking.

## Commands

| Type this | What it does |
| --- | --- |
| `/8 cc ui` or `/8 camera` | Opens the settings |
| `/8 camera distance 500` | How far you can zoom out |
| `/8 camera distance disable` | Back to the game's own distance |
| `/8 camera fov 90` | How wide you see, in degrees |
| `/8 camera fov disable` | Back to the game's own view |
| `/8 camera shake off` | No more camera shaking |
| `/8 camera shake on` | Camera shaking as usual |
| `/8 camera shake on 0.1 1` | Weak shaking: 10% as strong, at normal speed |

## Good to know

- Your settings count for all your characters.
- After `disable`, the game's own distance or view comes back the next time you start TERA.

Made by Caali. Rebuilt in Rust for Rust Toolbox.
