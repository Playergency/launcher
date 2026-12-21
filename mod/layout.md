# Playergency Pad – layouts

The single source of the pad's layouts. `core` test `LayoutTest` reads both tables below, every cell of both
columns, and fails when `Layout.defaults` or `Layout.classic` differs; change the table and the code together.
One control per row; a cell holds one action's words exactly as `Action`'s label, or `–` for none.

The default follows in game after Bedrock Edition, in menus after
Legacy Console Edition. The classic layout is the first M1 layout (the plan's appendix "Default layout"),
kept selectable for the settings screen. The menus and inventories columns are the same in both.
"In inventories" is every container screen (survival and creative inventory, crafting table, furnaces, chests):
Bedrock's free cursor on the left stick. Drop is on LT there for now,
because the D-pad steps one slot in all four directions.
"On the keyboard" is the on-screen keyboard while it is open over a text field, on any screen (`docs/on-screen-keyboard.md`); it takes every control first.

## Default

| Control       | In game                                               | In menus                                  | In inventories                        | On the keyboard                                          |
| ------------- | ----------------------------------------------------- | ----------------------------------------- | ------------------------------------- | -------------------------------------------------------- |
| Left stick    | move (analog)                                         | move focus (with repeat)                  | move the cursor                       | move between keys (with repeat)                          |
| L3            | sprint                                                | –                                         | –                                     | –                                                        |
| Right stick   | look                                                  | scroll; virtual cursor on unknown screens | scroll; page the recipe book          | –                                                        |
| R3            | sneak toggle                                          | –                                         | –                                     | –                                                        |
| A             | jump                                                  | activate / pick up, place all             | take all, place all (hold: spread)    | type the key                                             |
| B             | sneak (hold)                                          | back / close                              | close                                 | backspace (hold: repeat)                                 |
| X             | swap hands                                            | split, place one                          | take half, place one (hold: one each) | space                                                    |
| Y             | inventory / crafting                                  | quick move                                | quick move (shift-click)              | shift (again: caps lock)                                 |
| RT            | attack, mine                                          | –                                         | recipe book                           | Polish letters (hold)                                    |
| LT            | use, place                                            | –                                         | drop (hold: whole stack)              | symbols / letters                                        |
| RB            | next hotbar slot                                      | next tab or region                        | next tab                              | caret right (hold: repeat); at a command's end: complete |
| LB            | previous hotbar slot                                  | previous tab or region                    | previous tab                          | caret left (hold: repeat)                                |
| D-pad up      | change perspective (hold: radial menu)                | focus up                                  | one slot up                           | key up                                                   |
| D-pad down    | drop item (hold: whole stack)                         | focus down                                | one slot down                         | key down                                                 |
| D-pad left    | pick block (hold: talk, with Simple Voice Chat)       | focus left                                | one slot left                         | key left                                                 |
| D-pad right   | chat (hold: a command, /)                             | focus right                               | one slot right                        | key right                                                |
| Start (Menu)  | pause menu                                            | close (submit in the keyboard)            | close, as B                           | done (send, finish)                                      |
| Select (View) | world map, with Xaero's World Map (hold: controls)    | –                                         | –                                     | hide the keyboard                                        |

## Classic

| Control       | In game                                               | In menus                                  | In inventories                        | On the keyboard                                          |
| ------------- | ----------------------------------------------------- | ----------------------------------------- | ------------------------------------- | -------------------------------------------------------- |
| Left stick    | move (analog)                                         | move focus (with repeat)                  | move the cursor                       | move between keys (with repeat)                          |
| L3            | sprint                                                | –                                         | –                                     | –                                                        |
| Right stick   | look                                                  | scroll; virtual cursor on unknown screens | scroll; page the recipe book          | –                                                        |
| R3            | sneak toggle                                          | –                                         | –                                     | –                                                        |
| A             | jump                                                  | activate / pick up, place all             | take all, place all (hold: spread)    | type the key                                             |
| B             | –                                                     | back / close                              | close                                 | backspace (hold: repeat)                                 |
| X             | inventory / crafting                                  | split, place one                          | take half, place one (hold: one each) | space                                                    |
| Y             | swap hands                                            | quick move                                | quick move (shift-click)              | shift (again: caps lock)                                 |
| RT            | attack, mine                                          | –                                         | recipe book                           | Polish letters (hold)                                    |
| LT            | use, place                                            | –                                         | drop (hold: whole stack)              | symbols / letters                                        |
| RB            | next hotbar slot                                      | next tab or region                        | next tab                              | caret right (hold: repeat); at a command's end: complete |
| LB            | previous hotbar slot                                  | previous tab or region                    | previous tab                          | caret left (hold: repeat)                                |
| D-pad up      | chat (hold: a command, /)                             | focus up                                  | one slot up                           | key up                                                   |
| D-pad down    | drop item (hold: whole stack)                         | focus down                                | one slot down                         | key down                                                 |
| D-pad left    | pick block (hold: talk, with Simple Voice Chat)       | focus left                                | one slot left                         | key left                                                 |
| D-pad right   | change perspective (hold: radial menu)                | focus right                               | one slot right                        | key right                                                |
| Start (Menu)  | pause menu                                            | close (submit in the keyboard)            | close, as B                           | done (send, finish)                                      |
| Select (View) | world map, with Xaero's World Map (hold: controls)    | –                                         | –                                     | hide the keyboard                                        |

Unbound by default: "pause the gyro (hold)" (gyro aiming, below). Both tables give it no control (every button
already does something); the player puts it on one in „Przypisz przyciski”, where it swaps with that button's action.

Notes: in menus B and Start both close a screen (Start resumes the game from the pause menu, as on consoles); from
Task 10 Start is "done" on the on-screen keyboard instead. B held in game sneaks only from a press seen in game, so the B
that closes a screen does not crouch. Chat: D-pad right opens it with the on-screen keyboard; Start sends; Select
hides the keyboard, and then A on the field brings it back and B closes the chat.

Voice chat: with Simple Voice Chat loaded, D-pad left held in game is push-to-talk in
both layouts. A tap (released before 250 ms) picks the block, on release; from 250 ms on the pad talks for as long as
the button is held, and a hold never picks the block. A screen opening or the pad going ends the talk at once. Without
Simple Voice Chat D-pad left picks the block on press, as before. Keyboard: SVC's own keys (Caps Lock held talks, M
mutes). The launcher sets SVC up so it never asks its first-start questions (push-to-talk, the default).

Commands (report): the chat button held (D-pad right in the default, D-pad up in the classic
layout) opens the chat with `/` already typed, as a PC's `/` key does: a tap opens it at once as before, and the `/`
is typed when the hold reaches 500 ms (the long-press time of drop) while the field is still empty. The keyboard's
function row has a `/` key next to the page key. While the chat text is a command, RB with the caret at the end of
the text is the PC's Tab: it takes vanilla's suggestion (the grey text right of the caret) and, pressed again, the
next one; a held RB's repeats never complete. Inside the text RB is the caret as ever, and LB is never Tab.

Hint strip in inventories (idea approved; `core.hints.InventoryHints`, branch
`inv-hints`): while the pad leads (not after a key or the mouse), every container screen shows at its bottom, below
the panel and never over a slot, the creative tabs or the recipe book, what the buttons do at the cursor, with the
pad's own glyphs. Hand empty over a stack: A take all, X take half, Y quick move, LT drop (hold: whole stack).
Holding, over an empty slot: A place all (hold: spread), X place one (hold: one each); over another item: A swap
(vanilla swaps on X too, so X is not "place one" there); over the same item: A add all, X add one; a slot that does
not take the held stack gets no slot hint. A crafting result: A craft, Y craft all; any other output: A take, Y quick
move. The creative list: A take a stack, X take one; holding, A add one / delete and X remove one; the bin: A delete;
the hotbar below a list tab: Y delete (vanilla's shift-click empties it there).
Always B close, then LB/RB tabs (creative, or an open recipe book), RT recipe book (screens with one), LT drop while
holding. Both layouts give the same strip (their inventory columns are equal). Where the room is short (a split tile,
a forced large GUI scale) the strip uses two rows, then the words without "(hold: …)", then leaves out the lowest
hints (drop, book, tabs) whole; with no room for one row there is no strip. On/off: the one hints switch („Podpowiedzi” in
Ustawienia pada, Wygląd i wibracje; file key `inventoryHints`), which also hides the strips of the world and server lists,
Sodium, Iris and Xaero's map and the join line of the controls sheet (below); the on-screen keyboard keeps its own.

Controls sheet (one overlay; `core.hints.ControlsSheet`, `core.buttons.MapButton`, `game.ControlsOverlay`): in play there is no permanent hint
strip. **Select (View) held** from 250 ms shows, for as long as it is held, the controls sheet in the middle of the screen:
the title „Sterowanie” and one row per in-game action the version has, with the pad's glyph of the control the layout
gives it (a rebind or the classic layout moves the glyph; an action without a control has no row), in this table's order
of the controls – move, sprint, look, sneak, jump, swap hands, inventory, attack, use, the hotbar, perspective (with the
radial menu: „(przytrzymaj: menu kołowe)”), drop, pick block (with Simple Voice Chat: „(przytrzymaj: mów)”), chat, pause
menu, the world map (only where one opens) and the gyro pause (only with the gyro on and the action on a button). Actions
the version lacks are not listed (no sprint before Beta 1.8, no off hand before 1.9). A short screen (a large GUI
scale) puts the rows in two columns, then uses the short words, then leaves out the lowest rows (gyro, map, pick block,
perspective first). In multiplayer (a server, or a LAN world with a guest) a second panel beside it lists the players
(„Gracze (N)”, names in alphabetical order, „i N więcej” when they do not fit); vanilla's player list is not pressed any
more (its server header, footer and scores are not shown; Tab on the keyboard still shows it). **A tap of Select** opens
Xaero's World Map as before, or without the map says „Ta paczka nie ma mapy świata”. **Start** is the pause menu, on
press. After joining a world (one entry from the title screen, not a respawn) one line at the screen's left above the
chat shows for six seconds: Select's glyph and „przytrzymaj: sterowanie”, while the pad leads and the hints switch is
on. No context hints („learn by use” was dropped). Each split player's game has its own.

Every button and trigger follows one press-origin rule (`core.buttons.ScreenLatch`): a control that is down while a
screen or the keyboard is open does nothing in game until it is released. The A that sends the chat from the
keyboard's Enter, the Start that sends it, the A on the pause menu's "Back to Game", the B or Y that closes an
inventory: none jumps, sneaks or acts in game. The drop and sneak latches above are this rule for one button each.

Sodium and Iris: Sodium's video settings open on the first option; the D-pad or left
stick moves between options, Left/Right change the focused one (a slider's step, a cycling option's next or previous
value, a tick box), A activates, LB/RB switch Sodium's pages (the focus goes to the page's first option), X presses
Apply, Y undoes the pending changes (Sodium's Undo), B goes back, the right stick scrolls the list. On Iris's shader
pack list the D-pad walks the packs and the buttons, A picks a pack or presses a button, B goes back. Both screens
show a hint strip for A, B (and LB/RB, X, Y).

Xaero's World Map, both layouts: with Xaero's World Map loaded, Select tapped in game
(released before 250 ms) opens the map through the map's own key mapping, whatever key it has; Select held from 250
ms shows the controls sheet (above) for as long as it is held. Select is never silently nothing (`core.buttons.MapButton`): without the map a tap puts „Ta paczka nie ma mapy świata” / "This pack has no
world map" on the action bar (each player's own game in split screen). Sterowanie's picture then names Select
„sterowanie (trzymaj)” instead of the map. Every ready pack has Xaero's World Map.
On the map the left stick pans (faster the further it is pushed), the right stick or LT/RT zoom about the map's
centre, A makes a waypoint at the centre (Xaero's own edit screen, which opens with the on-screen keyboard on the
name; Start finishes), Y opens Xaero's Minimap's waypoint list, B or Select closes. On the waypoint list the D-pad
or left stick moves between waypoints, A teleports when Xaero allows it and otherwise edits, X deletes it for good
after a question („Usunąć ten punkt na zawsze?”: gone from the list, the map and the world at once – Xaero's own
Delete only marks a waypoint „temporary” until the world is left, and none of its buttons, Done included, finishes
that), on a waypoint already marked so (with the mouse, or one of Xaero's temporary waypoints) X restores it and the
hint strip says „przywróć”, Y hides or shows it (Xaero's Disable/Enable), B goes back (it keeps every change: Xaero
saves each one at once). Waypoints need Xaero's Minimap. Both screens show a hint strip. In game the waypoint list has no control of its
own (no button is free); it is one Y away on the map.

Advancements (`core.focus.TreePan`, `game.AdvancementsNav`; the 26.x-source jars, 1.14 on): vanilla's
advancements screen („Postępy”) is a cursor screen, whatever widgets it has (from 1.20.5 its Done button made it a
focus screen where nothing but Done could be reached). The left stick or the D-pad pans the tree (240 GUI pixels a
second at full deflection, vanilla's own drag limits), the right stick moves the cursor, which starts in the window's
middle, so panning alone brings each advancement under it; the advancement under the cursor shows vanilla's tooltip. LB/RB
go to the previous or next tab, wrapping (vanilla's own click on that tab); A clicks at the cursor (a tab, Done), B or
Start closes. A hint strip below the window names them (pan, cursor, tab, select, close), with the one hints switch.
Statistics („Statystyki”) needs nothing of its own: its lists take the focus and the right stick scrolls them (seen on
26.4 and 1.20.1); its tabs are ordinary widgets (a tab bar from 1.20.5, three buttons before), not yet seen changed
with the pad (a fresh world has them switched off).


Radial menu (pad batch A; `core.radial.Radial`, `RadialMenu`; pad batch C:
`core.radial.ServerCommands`). The setting „Menu kołowe” in Ustawienia pada → Przyciski (per pad profile, key
`radialMode`) is **Auto** (the default), Wł. or Wył.: Auto turns the ring on on a multiplayer server (where it has the
server's commands) and leaves it off in a single-player world and on a LAN world (the earlier decision: no use
there yet). A batch A file's `radialMenu: true` reads as Wł.; its `radialMenu: false` (which every saved file holds,
chosen or not) reads as Auto. Off: the change-perspective button changes the view on press, with no hold detection and
no ring, and the „Koło” choices in „Klawisze innych modów...” are greyed out (only with Wył.). On: the
change-perspective button held (D-pad up in the default layout, D-pad right in the classic one; wherever the player
has put "change perspective") opens a ring of up to eight slots over the HUD: on a server its commands first, then the
player's keybinds; a tap (released before 250 ms, `TapOrHold`) still changes the perspective, on release. While the
ring is open the right stick points at a slot (slot 0 at the top, clockwise; past half a push) and the view stays
still; the pick stays when the stick springs back, and letting the button go fires it: a command is sent as if typed
into the chat and sent (`ChatScreen.handleChatInput`'s path: the chat history, `sendCommand` for a `/` line, else
`sendChat`), a keybind gets a click and a 120 ms press of its key, exactly what the keyboard would send. Nothing picked
fires nothing. Commands are kept per server address (its host, with the port unless 25565) at the top of
`config/playergency-pad.json` (`servers`, for every pad profile alike) and edited in Ustawienia pada → Przyciski →
„Polecenia na kole...” (one row per command, A opens the keyboard; „Usuń”, „Dodaj polecenie”, „Domyślne”); outside a
server that screen edits the list every server without its own uses. Built in: on Playergency's hosts
(playergency.com and its subdomains) /spawn, /dom, /noc tak, /warp, /glosuj, /pomoc, /powrot, /lobby in a Polish game, the English names (/home, /night yes, /vote, /help, /back) in any other language, as the server gives each player his language's names; on any other
server /spawn, /home, /help. The ring's keybinds are chosen in „Klawisze innych modów...” („Koło”); eight commands
leave no room for a keybind. No other control was free in the default layout (every button is spoken for), so the
radial shares perspective's button the way pick block shares D-pad left with push-to-talk. Each split player's game
has its own ring.

Chat action prompt (pad batch C; `core.chat.ChatPrompt`, `core.buttons.BumperChord`, `ChatActions`): a
server's chat message with a clickable command (Playergency's night vote „Tak, pomiń” → `/noc tak`, a teleport
request's [Akceptuj]) shows a prompt above the hotbar and the action bar for 15 s: LB + RB glyphs and the clickable
words. **LB and RB pressed together** (within 100 ms; in both layouts, wherever the player put the hotbar buttons) run
it exactly as a mouse click on those words in the chat: a `run_command` through vanilla's own path
(`sendUnattendedCommand`, with vanilla's confirmation screen for a command that needs permissions, a signature or does
not parse), a `suggest_command` by opening the chat with the command typed (never sent). Every control is spoken for
in game in the default layout, so the prompt takes a chord nobody presses by accident (one press may accept a
teleport): while a prompt shows, a lone LB or RB steps the hotbar up to 100 ms late (it waits for its partner), the
chord steps nothing; without a prompt both step at once as before. Which part of a message: its first `run_command`
(a message with two, as [Akceptuj] [Odrzuć], offers the first; the other is in the chat screen), else its first
`suggest_command` whose hover does not show an entity (vanilla's player names carry `/tell <name>`: a name is not an
action). A newer `run_command` replaces an older offer; a suggestion never replaces a showing `run_command`.
`open_url` and every other click never come to the prompt (the chat screen, below, with vanilla's confirmation). No
prompt while a screen or the ring is open (the offer's 15 s keep running); another world or server clears it; a layout
without both hotbar buttons shows none. Each split player's game has its own.

Clickable chat (pad batch C): on the chat screen with the on-screen keyboard hidden (Select), D-pad up walks the
clickable words of the visible messages from the newest up (D-pad down goes back; past the newest the focus is the
field again), the focused words are ringed with their hover text, and A clicks there as the mouse would (vanilla's
click: a command runs, a suggestion is typed, a link asks vanilla's confirmation). B with words focused goes back to
the field; the next B closes the chat. While words are to be clicked and none is focused, the top right corner shows
the D-pad up glyph with „wybierz akcję w czacie”. With the keyboard open its D-pad moves keys as before, except D-pad
up from the keyboard's top row (the digits): when the chat has clickable words, the keyboard hides and the newest
words take the focus; without any, it wraps to the bottom row as before.

Settings and rebinding (pad batch A, gamepad plan Task 12; `core.settings`, `PadSettingsScreen`, `PadBindingsScreen`,
`PadKeysScreen`): Sterowanie's „Ustawienia pada...” (beside Back, where the inventory hints switch was) opens three
tabs – Kamera (sensitivity across and up/down 10–400 %, the curve with a live graph, the inner and outer deadzone with
a live view of both sticks and „Wyznacz martwą strefę” at rest, turn acceleration, invert Y), Przyciski (the layout,
toggle or hold for sprint, the sneak toggle's button and use, hotbar wrap, the button and keybind lists) and Wygląd i
wibracje (button icons, inventory hints, rumble and its strength). Left/Right step a slider or cycle a value; one line
under the tabs explains the focused option. „Przypisz przyciski...” rebinds the in-game column of the chosen layout
(press-to-bind: A, then the button; Start cancels, as does 6 s without a press): an action put on a button that
already does something swaps with it, the line says which; pause and the sticks never move. „Klawisze innych modów...”
lists every key mapping (vanilla's and other mods') to put on a pad button (that button then does only that in game)
or on the ring. The tables above stay the defaults; the menus, inventories and keyboard columns are never rebound.
Settings are per pad profile in the game folder's `config/playergency-pad.json` (version 2), so each pad keeps its own.

Gyro aiming (gamepad plan Task 14, branch `gyro`; `core.gyro`, `input.evdev.EvdevMotion`): **off by default**.
Ustawienia pada → Żyroskop (a fourth tab; the camera tab has no room for four more rows at 1280×800): „Celowanie
żyroskopem” Wł./Wył., „Czułość żyroskopu” 25–800 % (default 200 %; 100 % is one to one: the pad turned 10° turns the
view 10°), „Odwróć w poziomie”, „Odwróć w pionie”, „Kalibruj żyroskop” (the pad lying still 1.5 s; the bias it reads
is taken off from then on, per pad profile, kept by „Przywróć domyślne”) and „Wstrzymanie żyroskopu” (the button
holding "pause the gyro (hold)", which opens „Przypisz przyciski”). The right side says what the bound pad's gyro is
and shows its live turn rates. The pad's own gyro is read where the kernel gives it a motion-sensor node beside the
pad's (same `uniq`, else `phys`: DualSense, DualShock 4, Switch Pro, a Deck without Steam), on its own thread with
the pad's clock, through a rate integrator by the stick integrator's rules: turning the pad left or right turns the
view left or right, tilting its far edge up looks up, roll does nothing; slow rates under 1°/s are softened so a
resting hand does not drift the view. Rotation only, added to the stick's turn and sent through the same
`Entity.turn` as the mouse's, nothing else (Hypixel-safe). Only in game: nothing turns while a screen or the radial
ring is open or while the pause button is held. Not "activity" for AFK or for the menus' lead. The Steam Deck and
the Steam Controller under Steam give the game no sensor node (Steam holds the controller): their gyro is Steam's
own „Gyro to Mouse” in the Steam Input layout, which turns the view like a mouse; the tab then greys its rows and
says so. Beside a Steam pad that mouse never takes the menus from the pad in game, and on a screen only after the
pointer travelled 32 px since the pad last acted (`core.focus.SteamMouseGuard`), so a hand's drift does not hide the
focus ring or close the on-screen keyboard. In split screen each pad player's sandbox binds the pad's motion node with
it (`pgl_core::split::with_motion`).

Rumble (gamepad plan Task 13; `core.rumble.Rumble`, `EvdevRumble`): damage (by the health lost), a block broken, an
item broken, an explosion within 16 blocks (by distance) and a fish biting rumble the bound pad through the kernel's
force feedback, at the settings' strength (default 70 %, off in Wygląd i wibracje). Each event has its own switch there
(Obrażenia, Wybuchy, Kopanie bloków, Zepsuty przedmiot, Branie ryby): all on by default except mining
blocks, which rumbles on every block and starts off; a settings file without the keys gets these defaults. A weaker effect never cuts a
stronger one short. Client-side only, with or without window focus; in split screen each game rumbles its own pad.
