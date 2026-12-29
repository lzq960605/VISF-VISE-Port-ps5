# Credits

This is a fork. Most of the code is not ours.

## Code

| Project | What is used | License |
|---|---|---|
| [VISF](https://github.com/fxceless/VISF) by fxceless, `v0.1.25-wip` | The whole base: `src`, `payload`, `loader`, `mods/intimacy`, and the two Strangers textures in `mods/intimacy/assets/strangers` | GPL-3.0-or-later |
| Strangers, by kob-apps, fxceless/VISF PR 33 | Saving the people Jason meets (`strangers.rs`), and the BC1 encoder and the layout of the photo slots (`strangers_photo.rs`). Adapted here. | Contributed to VISF, which is GPL-3.0-or-later |
| [VISF](https://github.com/fxceless/VISF) by fxceless, `v0.1.28-wip` (`c2c6958`) | Fitting the bodies in the three positions of `threesome_mmf` (`guest_fit.rs`, `skeleton.rs`). Adapted here. | GPL-3.0-or-later |
| [VISF-port-vise](https://github.com/QQxiaoming/VISF-port-vise) by QQxiaoming, commit `da99937c13d9810d1874ef208f3b5ddf27536767` | How the phone apps register with VISE (`vise_phone.rs`), showing pictures through VISE (`photos.rs`), direct orders for people met on the street (`street_follow.rs`), holding reactions during a talk (`flirt.rs`). Written again here, following its code. | GPL-3.0-or-later |
| [Hot CofVIe](https://git.gtahub.st/Oselot/Hot-CofVIe) 1.4.0 | The tests of the adults-only check (`adult.rs`, after `plugin/core_engine.inl`) and what holding the focus needs (`focus.rs`, after `plugin/core_select.inl`) | GPL-3.0-or-later |
| [mod-appearance-menu](https://github.com/viper-mods/mod-appearance-menu) by viper-mods | The adult-model test, by way of Hot CofVIe | GPL-3.0-or-later |
| [Custom Radio](https://github.com/kunaiss/GTA-6-Custom-Radio-Station) 1.9.2 by kunaiss, `third_party/radio-native` | How the press of the pause-menu button is caught and where the button goes (`src/pause_entries.rs`) | GPL-3.0-or-later for that folder. We found no license for the rest of the repository, and use nothing from it. |
| [VODKA](https://github.com/skuza-oss/vodka) by skuza-oss | How BCPack is unpacked (`bcpack.rs`, cut down to BC1). Its notes credit @wish131400 (larpcity/larp#1855) and @SergeAx (skuza-oss/vodka#470). Its table is not here: it is read from the program that runs the game. | GPL-3.0 |
| [VISE](https://github.com/letilav0/VISE) by letilav0 and the VISE contributors | The layout of its game UI table (`game_ui.hpp`), and facts about the game from `game_ui.cpp` and its documentation. No file is copied. | MIT, Copyright (c) 2026 letilav0 |
| Rust crates (`tracing`, `windows`, `windows-sys`, `miniz_oxide` and what they need) | Built into the DLL; versions in `payload/Cargo.lock` | MIT, or MIT / Apache-2.0 |

The texts of the MIT licenses are in [release/THIRD-PARTY-LICENSES.txt](release/THIRD-PARTY-LICENSES.txt).

## Pictures

| Files | Author and source | License |
|---|---|---|
| `release/intimacy/pester/*.png`, 49 portraits | Taken from QQxiaoming/VISF-port-vise, commit `da99937c`. Made for VISF by fxceless, whose README calls them AI portraits. The tool is not named. | No explicit license found; shared publicly by the modding community; will be removed at the author's request. |
| `release/intimacy/apps/pester.png` and `fappages.png` | Same source | No explicit license found; shared publicly by the modding community; will be removed at the author's request. |

These pictures are not ours, and the GPL of this repository's code is not a statement about them. The date text inside each PNG was removed; the pixels are unchanged.

The logo and the banner in `docs/images` were made for this project. The screenshots there show the game, whose rights belong to their owners.

## Animations

According to the maintainer of this fork, all the animation packs are free to use. There is no written license in the files. Anything will be corrected or removed at its author's request.

| Files | Author and source | License |
|---|---|---|
| 15 packs of `release/intimacy/packs`: 15 `pack.json` and 142 `.panim` | From VISF `v0.1.25-wip`, by fxceless. Unchanged, except for small settings of three positions in `public_wall/pack.json`. They do not name their source clips: source not recorded. Some names in them may point to other people's work; see below. | Used with the permission of fxceless, who told the maintainer of this fork that they are free to use. This says nothing about who animated the clips that have no name. Will be corrected or removed at the author's request. |
| 10 packs added in 1.1.0: 10 `pack.json` and 54 `.panim` | Converted from the source clips named in each `pack.json`; see below. Seven of the packs (`foot_furniture`, `foot_pleasure`, `foot_worship`, `pair_ff`, `threesome_fff`, `threesome_mff`, `threesome_mmf`) were prepared from VISF `v0.1.26-wip`, by fxceless. `threesome_mff` had 5 of its 23 positions then. Some of their files changed here since. | The clips with an author's name below are used with the permission of their authors, who told the maintainer of this fork that they are free to use. For the other 20 positions: source not recorded. Will be corrected or removed at the author's request. |

### Names in the source clips of the 10 new packs

Each position has the name of its source clip in the `source` field of its `pack.json`. It points to the author below, written as it is in the file. The clips of Anubs, Billyy, FlufyfoxOstim, Drago and Ace are used with the permission of their authors, who told the maintainer of this fork that they are free to use. This was agreed in conversation.

| Name in the clip | Positions |
|---|---|
| Anubs | `foot_balance` 01, 09; `foot_edge` 01; `foot_tandem` 01; `foot_worship` 01, 02; `threesome_mff` 01, 02, 04, 05 |
| Billyy | `foot_balance` 03, 04, 05, 10; `foot_pleasure` 03; `threesome_fff` 02, 03; `threesome_mff` 03, 06; `threesome_mmf` 03 |
| FlufyfoxOstim | `foot_balance` 02; `pair_ff` 01, 02; `threesome_fff` 01; `threesome_mmf` 01, 02 |
| Drago | `foot_balance` 11, 12; `foot_pleasure` 01, 02; `foot_worship` 03 |
| Ace | `foot_balance` 06, 08; `threesome_mff` 08 |
| No name we recognize: source not recorded | `foot_balance` 07, 13, 14; `foot_furniture` 01; `threesome_mff` 07 and 09 to 23 |

### Names in the 15 packs of VISF

These packs have no `source` field. The only names are in their titles and labels:

- **Billyy:** in the names of `billyy_extended` and `mandy_bedroom_core`.
- **Anub:** in the id of position 10 of `crib_chair`. It may be the same author as Anubs above.
- **Z1G3D:** in the label of position 01 of `sfm_pov_pack`.

We have not confirmed who made any of them.

The GPL of this repository's code is not a statement about the animations. If one of these clips is yours, open an issue and we will correct the credit or remove it.

## Not included

- Files of the game. None are here. The photos of the men (`intimacy.pester_men_photos`) and some of the faces in the phone notices (`intimacy.phone_notices`) are read from the player's own copy while the game runs.

This project has no relation with Rockstar Games, Take-Two or the authors above. Names and trademarks belong to their owners. If something of yours is here and you want it changed or removed, open an issue.
