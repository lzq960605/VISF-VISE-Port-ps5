# Changes from the original

Version **1.2.7**, 2026-12-28.

This is a modified version of VISF `v0.1.25-wip` (commit `0cc2b84e7786a29900968e08cdf11bfa5c71e434`, 2026-12-21). The changes of 1.0.0 were made on **2026-12-22** and those of 1.1.0 between **2026-12-23** and **2026-12-25**. In the code, comments that start with "Fork:" mark them.

# 1.2.7

Played in the game on one PC, and it worked: the club, the controller, her clothes, twerking again for the same client, the key that can be changed, how long clients take to come, the client who stands still while he waits, a whole deal with its payment, and sending him away. Not seen in the game, only checked by the automatic tests: a client who is let go because he runs away or gets back in his car, and the whole 90 s of waiting.

- While a question of the mod is open, the three options of the club, the dances and the street clients are not asked for, whoever asked the question. They have the same places in the list as its answers, and the game kept changing the order of the ones that tie. The code that took them away never ran, because the club and the street job stop early while a question is open, and in the frame that opened it the options were asked for again. After it, what belongs to the moment is asked for. (`strip_club.rs`, `escort.rs`)
- The sentence of the job is taken away too while a question is open, and comes back after it. Until now only clocking in did that. (`strip_club.rs`, `escort.rs`)
- One press is for one option. When one of those three options changes, comes back or has another owner, it does not answer until its key or button has been seen up, on the keyboard or controller itself and not only in what the game says of it. The game's own mark for "pressed" can fall while the key is still down, and one reading of that was enough for the same press to count again for the next option. All the keys of the button in `bindings.ini` are looked at. (`prompt.rs`, `keybinds.rs`)
- Five sentences no longer name a key ("[Y/E]", "[X/G]"), in the six languages. (`strip_club.rs`, `escort.rs`, `lang/`)
- With the keyboard, "Stop Dancing" and "Stop Twerking" are a small box with the key, T unless it is changed, above the game's list, instead of an option with R. T already stopped those dances, but the game has no icon for it, and it draws no option without one. The option goes only once the game has the picture of the box, and the box is drawn only once the option is gone. If VISE is not there, the picture fails or the box is not drawn for half a second, the option is back and R works; without its option R stops nothing. With a controller there is only the option, with B. There is no box with a question open, in a scene, with the game paused or with the phone out. The private dance of the club and the show for a client keep their option. (`stop_box.rs`, new; `escort.rs`, `prompt.rs`, `notices.rs`, `sent_bubble.rs`, `sprite.rs`, `scene_panel.rs`, `vise_phone.rs`, `lib.rs`)
- Stopping a dance by hand, with the key, its button or the option, no longer touches her clothes: on the pole or in the twerk, with a client or without one, on a shift or not. Until now the key always dressed her outside a shift, and the option did without a client. In the next dance "Strip Top", "Strip Naked" and "Put Outfit Back On" go on from what is really off, which is read when the dance begins, as a scene or the end of a shift may have dressed her. Only "Finish Show", the twerk for a client who has paid, still dresses her. (`escort.rs`, `undress.rs`)
- She can twerk again while the client of the street is on his way or waits, with the key or the "Twerk" row. He is the same one, in the same phase, and his time goes on. "Twerk" is not in the list if one of his options has its button. The pole is as it was: not with a client there. (`escort.rs`, `twerk_row.rs`, `pole_row.rs`)
- When the client leaves by himself while she twerks in the street, after 90 s of waiting, more than 50 m away, dead or gone, the wait for the next one begins. Until now nobody else came until she stopped and began again. It is the same as when he is sent away, and as when he is lost on his way. With street clients off nobody else comes. Without a twerk, and after a deal, it is as it was. (`escort.rs`)
- T and LB + D-pad down are now the action "Twerk / Stop Dancing", `twerk` and `pad_twerk` in `intimacy-keys.ini`. They are the same in every preset, and a file without those lines stays as it is. The box, the small line and the help show the key that is set. Without a key, or with one that the other options of the dance are on, the option with R is there and there is no box. A key that is also used by something else read at the same time is marked with "ALSO". (`keybinds.rs`, `lib.rs`, `menu_layout.rs`, `stop_box.rs`, `notices.rs`, `lang/`)
- No client of the street before 20 s of twerk with 5 or more people around, 35 s with 1 to 4 and 50 s with nobody, or if they cannot be counted. It is the same for one who drives by and for one made in a parked car, who still takes 2 s more. People are those alive and on foot within 25 m, without her, her company, the clients of the mod and animals. They are counted once a second at most, and only while a client is still to come. The wait follows them while she dances, and what she has danced counts. It does not run while the game is paused. It begins again with each twerk and after each client who goes, but not for a new step or for clothes. Until it is over no car is looked at and nothing is loaded. After it the search is the one from before. The log says how long she danced and how many people there were. (`escort.rs`)
- Dancing with the client of the street waiting within 4.8 m, how to stop is on the screen too, with "Negotiate with Client" and "Wave Client Off": the box with T, or the option. Until now T and LB + D-pad down worked there, but nothing said so, and the option was neither shown nor read. He goes on waiting, and she stays as she is. (`escort.rs`)
- The box is above as many options as the game says it draws, its own and those of other mods, which are counted in each frame. The game also says so of some without text that are not seen, so the box is usually higher than the list, with a gap. It leaves room for the line of whoever is aimed at. The heights are measured on screenshots with the usual size of the interface. Without room below the small lines of the mod, the option is back. (`stop_box.rs`, `prompt.rs`)
- When the options cannot be counted, or the list that is read has none of the mod's in it, the box is over as many as the mod itself asks for, two at least. An option of the game's own can be under it then. The log says what was counted, or what could not be read, and where the box is. (`stop_box.rs`, `prompt.rs`)
- The client of the street who waits at her side, or for her answer, is told to stand still after he has turned to her. Until now he was only told to turn, which is over at once by the game's word, and in the game some of them went back to their car by themselves with their mark and "Talk to the client" still there. He turns again when she walks round him, and is stopped if he walks off. If the function of the game is not the expected one, or standing still does not last with him, it is as it was. After the deal and when he is sent away he goes to his car as before. (`client_wait.rs`, new; `escort.rs`, `street_follow.rs`)
- One who came on foot and sits in his car again for a second, without her in it, has left: he is let go as when he is sent away. Not one who never got out. (`escort.rs`)
- Blocking a client's reactions is tried up to 6 times in 3 s instead of once. If it never works he is let go while he is on his way, with the usual rest for his car. One who walks or drives away from her after getting out is let go once he is 15 m farther than he was at his nearest and has gone on like that for 4 s, not only at 85 m. Where she goes does not count. (`client_wait.rs`, `escort.rs`)
- The 90 s a client waits for her are without the pause and the time a question is open. The time with the game in the background can count, if the game goes on running. (`escort.rs`)
- Not solved: sometimes, when the client arrives, the game does not draw "Negotiate with Client", as another option has its button. The small line with the keys is written then. It was seen twice, and the cause is not known.
- The log says once a second how the client waits, each order he is given, and which options the game draws when one of his has lost its button. All of it has a limit of lines. (`escort.rs`, `prompt.rs`, `notices.rs`)
- The box of the car and this one share their code. The one of the car is as it was. (`small_box.rs`, new; `car_box.rs`)
- The help of the scene panel only says that it needs VISE, which is required since 1.2.6. (`lib.rs`, `lang/`)

# 1.2.6

- VISE is now required. Until now it was only recommended. The README and INSTALL say so; the code does not check it.
- The camera of the pole dance no longer tells the game that each of its frames is a cut, only the first one and when what it looks at jumps. By the game's code, a cut makes what is built up over several frames begin again; that this was the grain in the picture during the dance is very probable: with the change it was gone in the game, on the one PC where it was tried. Only those two bits of the camera are written, and nothing at all if the game's code or the camera is not the expected one. Where the camera is and how it moves is as before, in a flat, in the club and with clients. The log says whether it works and how many cuts each dance had. (`pole_cam.rs`, new; `escort.rs`, `lib.rs`)
- That camera is looked for again after the game has put it in its place. If it is not the same one, or what was there could not be read, nothing is written. Played outside the club, with the picture clean; not confirmed in the club or with clients. (`pole_cam.rs`)
- T and LB + D-pad down start the twerk only with empty hands and with nothing else going on: no mission, scene, question, phone or pause, and not on a shift or in a private dance at the club. Until now they started it with a weapon in the hand and during a mission too. If it cannot be told whether she is armed, she does not start. Stopping a dance with them is as it was, and so is the private show for a paying client. (`twerk_row.rs`, `escort.rs`, `lib.rs`)
- The hands are looked at after the press, not before, also for the "Twerk" row: a weapon taken out while the row is there stops it. The dance begins one frame later than it did.
- "Dance on Pole" is no longer there for only walking up to a pole, where one press of its key was enough to start by accident. Playing as a woman on your own, hold aim next to one with empty hands: it is in the list with "Twerk", above it with the usual keys, on the key of the second option: C, or the right stick click. It has the conditions of "Twerk". It goes before any other option on its key, as the options on whoever you focus: the game's own "Inspect" is on C too, and is back as soon as the row goes. "Twerk" still takes no button from anybody. While it is there, what its key does in the game is held back. The log says what was taken for a pole, its size and how far it is. The club and a paying client have their own option for the pole, as before. (`pole_row.rs`, new; `escort.rs`, `prompt.rs`, `focus.rs`, `twerk_row.rs`, `mandy_sink.rs`, `lib.rs`, `menu_layout.rs`)
- With a controller, "Dance on Pole" starts only when its button is pressed with the option there. Letting go of LB or RB with the button already down does not start it: the button has to go up and down again. The keyboard is as it was. Starting the dance with the keyboard and with a controller was played and it worked; letting go of LB or RB with the button already down was only checked by the automatic tests. (`pole_row.rs`, `focus.rs`, `lib.rs`)
- The options inside a car, for the seats and the bed of a truck, come hidden. The new key "Hide / Show Car Options" shows them, and hides them again. Hidden, they are not drawn and their keys do nothing. Numpad `.`, with Num Lock on (N in the presets without a Numpad), or LB + D-pad down (RB + D-pad down with the controller buttons swapped); None is in the list. It can have the same key as "Hide / Show Controls", which is only for scenes. (`car_hide.rs`, new; `car_rows.rs`, `focus.rs`, `keybinds.rs`, `menu_layout.rs`, `lib.rs`)
- They stay as you leave them, in another car and after a restart: `intimacy.car_options` in `mods.ini`. Without that line they are hidden; a 0 or a 1 that is there always counts. A small line says what the key did, and while there would be options a small box at the bottom right, "Show options" with its key or button, as the folded panel of the scenes. The box needs VISE. (`car_box.rs`, new; `scene_panel.rs`, `bootycall.rs`, `sprite.rs`, `vise_phone.rs`) Without a key on the device in use nothing is hidden. The prompts with a street client and the options outside a car are not touched.
- While they are there, "Hide" is the last line of the list, with the icon of its key. It never takes a button from another option. With a key the game has no icon for, as Numpad `.`, there is no line: by its code, the game does not draw one without an icon. (`car_hide.rs`, `prompt.rs`)
- An `intimacy-keys.ini` of before is not changed: the new keys, `car_options` and `pad_car_options`, are written when you change them.

# 1.2.5

- The positions you set during a scene are saved by themselves, about a second after the last step, and are there again the next time that animation plays, also after a restart. A small line says "Position saved". (`positions.rs`, new; `lib.rs`, `skeleton.rs`)
- They are kept for each animation, by its pack and its own name, and for each part in it: the man and the woman, whoever they are and whoever you play, or the place in the animation with two of the same sex or three people. Only what you moved is saved. The male angle is saved too.
- The whole scene, moved with everybody in it, is saved from the way the place faces, so it also works in another place. It is put there in short steps: it stops at walls and furniture and keeps the limits of the keys, unless Free Scene Movement is on. An animation without a saved one stays where the scene is.
- Each person starts an animation in their own place unless something is saved for it. Until now what you moved, and the male angle, went on to the next animation, and the angle also to the next scene.
- "Reset Position" also deletes what was saved for whoever is chosen, in that animation. For a man, the angle goes back too. Its help text in Keybinds says so.
- "Reset Position" can be changed for the controller too: **Keybinds > Show > Controller > Move the Scene**. It is still RB + L3 unless you change it, and the line `pad_reset_pos` of `intimacy-keys.ini` is the same as before. (`keybinds.rs`, `lib.rs`, `menu_layout.rs`)
- After moving the scene in a car and changing the animation, "Reset Position" left it beside the seat. It is on the seat now.
- The file is `intimacy-positions.ini`, next to `vodka.exe`. Only the lines that changed are written, never over the file that is there, and a save that fails is tried again. A line that is wrong, or for a pack that is not installed, is left alone. What is not written yet when the game closes is written then. (`positions.rs`, `payload/src/self_bootstrap.rs`)
- The texts of the mod are in English, Spanish, Italian, Brazilian Portuguese, Russian and Simplified Chinese: **Pause > VISF Settings > General > Language**, or `intimacy.language` in `mods.ini`. Without it, the language of Windows, and English for the ones that are not there. (`lang.rs` and `lang/`, new)
- The code still writes, compares and logs in English. A text is translated when it goes to the screen, so keys, payments, files and logs are the same in every language, and what is seen in English is what it was. (`native_screen.rs`, `pause_entries.rs`, `switches.rs`, `prompt.rs`, `rva.rs`, `phone.rs`, `notices.rs`, `talk_ui.rs`, `sent_bubble.rs`, `scene_panel.rs`, `cadence.rs`, `fappages_screen.rs`)
- The ads of Fappages and the names of the packs and positions stay in English; they are listed in `lang/english_only.txt`. No native speaker has checked the translations.
- `intimacy.language_game_font = 0`, only in `mods.ini`: in Russian and Chinese, what is shown in the game's own letters stays in English, in case the game does not have them. On the only PC where it was tried, with the game in another language, Russian was shown and Chinese was not.
- A help text of the menu can have 511 bytes, from 255. Russian and Chinese need more bytes for each letter. (`native_screen.rs`)

# 1.2.1

- Added Rhythm Minigame, a 60-second challenge with six stages, adaptive animation speed and two automatic Fluid Effect bursts at 75% accuracy.
- Added a separate controller binding for Fluid Effect, with Triangle/Y as the default.

# 1.2.0

- "Fluid Effect (WIP)" is now called "Fluid Effect" and is on by default. A saved `intimacy.climax_fluid_probe` is kept, also with 0. The sentence "Expect crashes if you use this." is gone from the menu. The effect and its key are the same. (`climax_fluid_probe.rs`, `lib.rs`, `menu_layout.rs`)

# 1.1.1

- Lowered peak speed to 3.2 m/s and added fading pulses, tip runoff and residual dripping. Reduced puddle size and reflection, and improved character occlusion for droplets and ground layers.

- Replaced both experimental fluid modes with a single VISE effect. Hold U or the saved Fluid Effect key. Select another shortcut in VISF Settings.
- Each supported male actor emits along the final Head-to-Tip direction. A missing tip suspends emission.
- Adapted the stream, impact splashes and puddles from vaca_lechera.luau. Surface probes use VISF's world and prop collision queries. Puddles merge, grow and fade. A missing ground result uses the scene floor estimate.
- Requires VISE for the effect. The standalone Luau script is not required.

# 1.1.0

What is different from 1.0.0. Files without a folder are in `mods/intimacy/src`.

## Talking to people
- New look for every question of the mod. The box with a title is gone. The sentence is at the bottom of the screen, also with the game's subtitles off, and the answers float next to the person. There is no switch for it. (`talk_ui.rs`, `sprite.rs`, new; `native_ui.rs`, `prompt.rs`)
- The answers are in the game's list at the bottom right when there is nobody in front of you, in a car, with the phone out, or when they do not fit next to her. If the game does not draw that list, the mod draws it.
- E, C and R (or Backspace), or A, X and B, choose an answer. The third one always leaves without choosing. The keys on screen change when you change between keyboard and controller. While the answers are there, those keys do nothing else in the game.
- In the flirt chat, four hearts over her head show her interest. (`flirt.rs`)
- If a question cannot be shown at all, it closes by itself. In the flirt that is not a no, and you can talk to her again at once.
- New setting "Text Size", `intimacy.talk_text_size`, for the sentences at the bottom.
- Mandy: the question at the end of her mission Pipework is gone, with its option `intimacy.mandy_sink`, so the mission goes as the game made it. Once it is done, look at her as Jason to see the options. There is no flirt first, and she is not added to Strangers, as she is in the phone already. (`focus.rs`, `mandy_sink.rs`, `bootycall.rs`)
- Mandy now counts as a companion like any other: she takes one of the places, and in her house her options appear also with one person with you, not with two. The row "Mandy Phone Contact" is gone (a saved `intimacy.mandy_bootycall` is ignored). (`roles.rs`, `bootycall.rs`, `focus.rs`, `lib.rs`)
- The key "Choice Dialog" (F7, F5 or your own, and its button) is gone. Whoever you can ask has the options when you look at them. A line `open_modal` or `intimacy.mandy_sink` in your files does nothing. (`keybinds.rs`)
- New row "Twerk" at the bottom right when you play as a woman and hold aim with empty hands, also with nobody there: E, or D-pad right. It does what T and LB + D-pad down do, and follows `intimacy.escort_dance`. (`twerk_row.rs`, new; `focus.rs`, `escort.rs`)
- When you aim at Lucia or Jason from close by, on foot, their options appear, also when somebody else follows you, but not during a mission or with a client who pays. With just the two of you, they are also there in a parked car. For a scene for three, ask them to hang out first, in the game, and have somebody follow you. (`bootycall.rs`, `focus.rs`, `lib.rs`)

## Companions and three-person scenes
- New option `intimacy.enable_trio`, "Three-Person Scenes (Experimental)", off by default. With it on, two companions can be with you at once, and with both close there are scenes for three on clear ground or on a bed. Only for Jason with two women or Lucia with two men, and never in a car. The check for adults is made for all three. With it off, one companion follows, as in 1.0.0. (`roles.rs`, `guest_fit.rs`, new; `bootycall.rs`, `focus.rs`, `camera.rs`, `lib.rs`)
- With two companions there are no options for the seats of a car. (`car_rows.rs`)

## Animations
- Ten new packs with 54 positions: `foot_balance`, `foot_edge`, `foot_furniture`, `foot_pleasure`, `foot_tandem`, `foot_worship`, `pair_ff`, `threesome_fff`, `threesome_mff` and `threesome_mmf`. With the 15 of 1.0.0 there are 25 packs and 196 positions. (`release/intimacy/packs`)
- `threesome_mff` and `threesome_mmf` need `intimacy.enable_trio`. `foot_tandem`, `pair_ff` and `threesome_fff` are included, but this version has no way to choose them.
- In `public_wall`, small settings of three positions changed. The other 14 packs of 1.0.0 are the same.
- New option `intimacy.climax_fluid_probe`, "Fluid Effect (WIP)", off by default: a visual effect during scenes, on its own key, F11. "Expect crashes if you use this." A saved value is kept. (`climax_fluid_probe.rs` and its folder, new; `lib.rs`, `menu_layout.rs`)
- New option `intimacy.climax_fluid_3d`, "3D Fluid (WIP)", off by default, which does nothing unless "Fluid Effect (WIP)" is on: the effect uses the game's own particles, which bodies can hide. If they fail, or with 0, the mod draws it. "Expect crashes if you use this." (`climax_fluid_probe/ptfx3d.rs`, new)

## Strangers
- Strangers is in the game's Contacts, with Jason: a "Strangers" row with everybody, the last three he met, and whoever writes to him. Choosing one opens her chat, where it says where and when they met. This takes the place of the Strangers app; the contacts and photos are the same. It works with Pester off. (`stranger_list.rs`, `row_faces.rs`, new; `phone.rs`, `strangers.rs`, `pester.rs`)
- `intimacy.strangers` is on by default, also in the included `mods.ini`. With `intimacy.strangers = 0` nobody is added and the saved ones are hidden, not deleted.
- "Remove" is in the game's list of buttons when you are on her row in Contacts: Y, or the key VODKA draws for Y (F as it comes), or Delete, with two presses. (`remove_prompt.rs`, new; `prompt.rs`)
- New row "Delete All Strangers Contacts" in VISF Settings. It asks before it deletes. (`strangers.rs`)
- No portrait is taken if she, or anyone else in the picture, is not dressed. The messages after a yes wait until it is taken, so they are not in it. (`strangers_photo.rs`)
- Portraits in which the face is too dark to be seen are lighter. A new one is made lighter before it is saved; for one saved before, only what is shown changes, not its file. (`photo_light.rs`, new)

## Phone and messages
- Nothing of the mod uses the game's big message at the top any more. What happens is one small line at the right of the screen, one after the other, with shorter texts. Names are pink and errors are amber. Payments and tips come first, each with its exact amount. Without VISE these messages are only in the log. (`notices.rs`, new)
- These lines wait while the game is paused, during a scene, a question, a portrait or a mission, and while the phone is out. What only makes sense at that moment does not wait.
- New option `intimacy.phone_notices`, on by default: what Lucia's clients and Jason's dates say is a notice of the phone, with their name and a round picture. Needs VISE; with 0.9.8 it is the game's own light balloon, with 0.9.7 the dark notice. (`round_faces.rs`, `bcpack.rs`, new)
- What you send from a chat of the mod is a light blue balloon at the bottom right once the phone is away. The mod draws it: nothing is saved in the game. (`sent_bubble.rs`, new)
- While a message of the mod is on the screen, the button that takes the phone out opens the chat of who wrote it. After a message of the game or of another mod, the phone opens as always. (`notice_chat.rs`, new; `phone.rs`)
- Contacts who write to you, `intimacy.contact_texts`, on by default: every one or two days of the game, one of them asks if you are free, with a notice, a red dot and three answers in the chat. Only "On my way." is an invitation. Not seen in the game yet: that nobody writes during a chase. (`contact_texts.rs`, new)
- New option `intimacy.pester_men_photos`, on by default: the twelve men Lucia sees in Pester have larger, sharper photos, and five of them have the same face as clients in Fappages. They are read from the player's own copy of the game, never written, and none comes with the mod. Needs VISE and `intimacy.pester_photos`. (`men_photos.rs`, `blocks.rs`, new)
- The second Lucia in Jason's phone, and the second Jason in Lucia's, are gone from Contacts and WhatUp!. The game's own ones, with their calls and messages, are the same, and so are VISF's options with them. (`phone.rs`)
- The picture of a notice is kept until the game has finished drawing it. Letting go of it too early could close the game. The same goes for the scene panel, the questions, the Fappages page and the photos of the phone: none is given back or replaced until 300 ms after it was last drawn. (`notices.rs`, `scene_panel.rs`, `talk_ui.rs`, `fappages_screen.rs`, `round_faces.rs`, `row_faces.rs`, `photos.rs`)

## Jobs
- New page for Fappages, on by default, with a photo and the price of each person. Accepting a row marks it, and accepting it again opens the same chat as "Text to Book". It needs VISE; without it, or if anything fails, Fappages is the same as always. `intimacy.fappages_page = 0`, only in `mods.ini` and read when the game starts, turns it off. A line `intimacy.fappages_screen_test` does nothing any more. A sketch of the page is in `docs/design/fappages`. (`fappages_screen.rs`, new; `fappages.rs`)
- Playing as Lucia, clients on Fappages write twice in a day of the game, at two times drawn each day between 17:00 and midnight. One that comes at a bad moment waits for a better one, until midnight at most. (`client_notice.rs`, new; `fappages.rs`)
- After a scene in the seats of a street client's own car, both sit in them again, dressed, and Lucia gets out with the game's own animation. If it cannot be done, they stand beside the car as in 1.0.0, and the log says why. In her own car, and with the clients of Fappages, they stand beside it as always. It follows `intimacy.focus_direct`. (`after_scene.rs`, `escort.rs`)
- With a controller there is a new row at the bottom right, "Move (hold RB + sticks)", on the pole and in a lap dance. (`move_row.rs`, new)

## Payments
Prices, odds and what Lucia earns are the same.
- "Dismiss All Followers" costs the same as "Send Home" for somebody hired on Fappages who is already with you and has not been paid: once. In 1.0.0 it was free. (`bootycall.rs`)
- During a mission "Dismiss All Followers" is free, if `intimacy.mission_dismiss` is on. "Send Home" costs the same as ever. **Not seen in the game yet**: whoever was hired leaves on their own, unpaid, about two seconds after the mission begins, and that was seen. (`bootycall.rs`, `mission.rs`)
- If the game cannot be asked for a payment at that moment, it is asked again, for half a minute at most, and only if no money has moved. What Lucia earned never goes to Jason, nor to another save. (`cash.rs`, new)

## Missions
- During a mission nobody can be invited from the phone: "Not during a mission." is shown. (`mission.rs`, new; `phone.rs`, `bootycall.rs`)
- New option `intimacy.mission_dismiss`, on by default and only in `mods.ini`: whoever you invited or met leaves when a mission begins, with nothing to pay. The game's own Lucia and Jason are left alone. A street client or a shift at the club is not cut short.

## Clothes
- New option `intimacy.clothes_guard`, "Clothes Safe From Other Mods", on by default: with a mod that dresses people, such as Protagonist Swap with "Lucia's wardrobe" off, what VISF takes off or gives back goes straight to the game's own function. After a scene she wears what she wore when it began, and nobody else can dress her until that is done, 20 seconds at most. The other mods are not changed. With 0 it is off. It was tested in the game with Protagonist Swap, in the twerk and in one scene with a partner: both wore all their clothes again. (`clothes_guard.rs`, new; `undress.rs`)
- Clothes that another mod or the game puts on again each time do not flash for ever: VISF asks a few times in a row, then stops and says so in the log, and tries again when you choose an outfit. (`undress.rs`)
- A change of clothes that waits for its turn is not done to somebody else whom the game has put in the same place in its memory. (`undress.rs`)

## Settings
- VISF Settings has six tabs: General, Dates, Jobs, Phone, Scenes and Keybinds, with titles inside each one. Many rows have a shorter name. The rows are in the order they were written; the game showed them upside down. (`menu_layout.rs`, new; `src/native_screen.rs`, `src/switches.rs`)
- "Rejection Chance", "Fappages", "Vibration", "DualSense HD Haptics" and "Show" are kept in `mods.ini` and are the same after a restart (reported by a user). The place in the list is read too, as in `intimacy.flirt_difficulty = 3`. (`src/switches.rs`)
- "Show" (before, "Show Keybinds") now works: only the keys of the keyboard and mouse, or only those of the controller, are in the list. (`src/native_screen.rs`)
- The help of the options that have a key names the one set now. (`src/switches.rs`)
- F12 is in the list for Quick Start. The default is still F8. (`keybinds.rs`)
- One press too many when VISF Settings opens no longer changes a row, such as turning the whole mod off: during the first second only moving, changing tabs and leaving work. (`src/native_screen.rs`)
- A setting that cannot be saved at once is tried again for some seconds. `intimacy-keys.ini` is never written over in place: if the new file cannot take its place, the old one stays. (`src/switches.rs`, `keybinds.rs`)

## Fixes
- Scenes in the open, at a wall, a table or a counter no longer float about a metre over the ground when the measuring of the floor hits the player himself. (`rva.rs`, `furniture.rs`)
- The subtitles of Lucia's jobs go away with what they are about. Texts of the game or of other mods are never taken away. (`rva.rs`, `escort.rs`, `strip_club.rs`)
- With the mod or its phone switched off while money of Lucia's was waiting, it cleaned up in every frame and filled the log: now it does it once, and the money still comes when it is on again. "Dismiss All Followers" also cancels whoever was about to come. (`bootycall.rs`)
- No message with the list of keys at the top when a scene starts. The short ones for the stage, camera, speed, outfit and position are small lines, with `intimacy.scene_toasts`. (`lib.rs`)

## For development
Off by default and only in `mods.ini`. They change nothing in the game.
- `intimacy.contacts_log`: writes in the log how the game's Contacts app is made. (`contacts_log.rs`, new)
- `intimacy.mandy_log`: writes in the log what the game does with Mandy near her house. (`mandy_log.rs`, new)
- New crates `miniz_oxide` 0.8.9 and `adler2` 2.0.1, to unpack the game's photos. (`mods/intimacy/Cargo.toml`, `payload/Cargo.lock`)

# 1.0.0

What was different from the original. The switches are off by default unless it says otherwise. What 1.1.0 changed later is above.

## Starting next to other mods
- VISF starts when another mod, such as Custom Radio, has already hooked the game's text function. It only stops if another copy of VISF is loaded. (`payload/src/double_load.rs`, new; `payload/src/self_bootstrap.rs`)
- The log starts when the DLL is loaded and says each step. (`payload/src/lib.rs`)
- With VISE, Pester, Fappages and Strangers are registered in its phone pages. Without VISE they work as before. (`vise_phone.rs`, new)
- `intimacy.pause_menu`: the settings page works even if other mods use the same menu. The page and its row are now called "VISF Settings". (`src/pause_entries.rs`, `src/native_screen.rs`, `src/host.rs`)
- Saving the settings only changes the lines you changed; comments, order and unknown keys stay. (`src/switches.rs`, `keybinds.rs`)
- A ready-to-use `mods.ini` is included in `release`. It turns VISF and the new options on.

## Animations
- The 15 animation packs of VISF `v0.1.25-wip` are included without changes, in `release/intimacy/packs`.

## Adults only (no switch)
- One check, closed by default, before every partner, flirt, undress and scene. (`adult.rs`, new)
- The one Pester profile whose model the game marks as a child's is never shown. In this repository its texts, outfit, body data and picture are also removed.

## Fixes (no switch)
- Clothes, hair and head come back after a scene. (`undress.rs`)
- The right stick turns the camera in Game Camera too. (`stick_look.rs`, new)

## New options
- `intimacy.focus_prompts` and `intimacy.focus_direct`: options on the person you focus, by keyboard and controller, and in a parked car. While an option is on screen, what its key or button does in the game is held back. After a scene in the seats both sit in them again. (`focus.rs`, `car_rows.rs`, `after_scene.rs`, new; `prompt.rs`)
- `intimacy.flirt_hold`: the person stands still during the talk. (`flirt.rs`)
- `intimacy.street_follow`: direct orders for people met on the street. (`street_follow.rs`, new)
- `intimacy.scene_prompts` and `intimacy.scene_panel`: the controls on screen during a scene, with your own keys or buttons. (`scene_prompts.rs`, `scene_panel.rs`, new)
- `intimacy.modal_names`: the person's name in the partner dialog. (`native_ui.rs`)
- `intimacy.pester_photos`: pictures and icons through VISE, without changing game files. (`photos.rs`, new)
- `intimacy.scene_refill`: health and special ability after a scene. (`after_scene.rs`)
- New keys, all of which can be changed: E, C and Shift on a focused person, Numpad `.` to fold the panel, and three controller buttons. (`keybinds.rs`, `gamepad.rs`)

## Tests
- A simulated game in memory and a simulated pause menu. (`sim.rs`, `payload/src/pause_menu_tests.rs`, new)

Smaller edits to connect all this are in `lib.rs`, `rva.rs`, `mandy_sink.rs`, `bootycall.rs`, `escort.rs`, `strip_club.rs`, `furniture.rs`, `fappages.rs`, `pester.rs`, `phone.rs`, `dualsense.rs`, `Cargo.toml` (all in `mods/intimacy`) and `payload/src/larp_loader.rs`. `loader` is unchanged.

Files without a folder above are in `mods/intimacy/src`. Prices and odds are the original's.
