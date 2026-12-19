# On-screen keyboard (shared spec)

One keyboard for a pad, used by the Playergency Pad mod in Minecraft (Task 10 of the gamepad plan) and later by the
launcher (GPUI). This document is engine-neutral: it says what the keyboard is and does, not how a game draws it.
The model lives in `mod/core/src/main/java/gg/playergency/pad/core/osk/` (pure Java 8, unit tested); the launcher
either ports it or follows this text. The controls are also a column of `mod/layout.md` ("On the keyboard"), which
`LayoutTest` keeps equal to the code.

Sources: the measured Bedrock menu repeat (playergency, Part 3 P5).
Bedrock on PC shows no keyboard (Part 3 P4) and the console keyboards are the platforms' own, so the layout and the
controls are our own design. Nothing here comes from any Legacy Console Edition code.

## Layout

A grid of 10 columns and 6 rows; two pages. Rows 0 to 4 hold one character per cell; row 5 is the function row,
the same on both pages.

Letters page (the Polish programmer's layout is QWERTY, so is this):

| Row | Keys                              |
| --- | --------------------------------- |
| 0   | `1 2 3 4 5 6 7 8 9 0`             |
| 1   | `q w e r t y u i o p`             |
| 2   | `a s d f g h j k l -`             |
| 3   | `z x c v b n m , . ?`             |
| 4   | `ą ć ę ł ń ó ś ź ż !` (Polish row) |
| 5   | Shift (2) · Page (2) · `/` (1) · Space (2) · Backspace (1) · Enter (2) |

Symbols page:

| Row | Keys                     |
| --- | ------------------------ |
| 0   | `1 2 3 4 5 6 7 8 9 0`    |
| 1   | `@ # $ % & * / \`    |
| 2   | `- _ = + [ ] { } ; :`    |
| 3   | `' " < > ^ ~ \` \| , .`  |
| 4   | `€ ° „ ” « » – … ! ?`    |
| 5   | as on the letters page   |

The numbers in brackets are the cells a function key spans. The `/` of the function row (both pages) is there for
commands: one step right of the page key instead of a hunt on the symbols page (see "Change log"). `§` is left out on purpose (Minecraft's chat refuses
it). The focus starts on `q` (row 1, column 0) each time the keyboard opens.

Polish letters come two ways, both always available:

- **the Polish row** (row 4): visible, no gesture to learn;
- **RT held** ("AltGr"): while held, a letter with a Polish form types it, as AltGr on the Polish programmer's
  layout: a ą, c ć, e ę, l ł, n ń, o ó, s ś, x ź, z ż. The keys show the Polish forms while RT is held.

Shift makes letters upper case (Polish ones too: Ą … Ż); digits and symbols do not change.

## Controls

| Control            | On the keyboard                                                     |
| ------------------ | ------------------------------------------------------------------- |
| D-pad, left stick  | move the focus between keys; every edge wraps (row and column)      |
| A                  | press the focused key                                               |
| B                  | backspace (held: repeats)                                           |
| X                  | space                                                               |
| Y                  | shift: off → one letter → caps lock → off                           |
| LB / RB            | caret left / right (held: repeats)                                  |
| LT                 | letters ↔ symbols page                                              |
| RT (hold)          | Polish forms of the letters                                         |
| Start (Menu)       | done: the host finishes the field (see "Done"), the keyboard closes |
| Select (View)      | hide the keyboard; the text stays, the field keeps its focus        |
| L3, R3, right stick | nothing                                                            |

Timings: the D-pad moves once on press, then every **225 ms** while held (Bedrock, measured). The left stick moves
at deflection ≥ 0.5 and lets go under 0.35; held at ≥ 0.85 it repeats after 256 ms, 160 ms, then every 80 ms
(Bedrock, measured); only the dominant axis counts. B and LB/RB repeat like a held PC key: after 400 ms, then every
80 ms. Keys type on press, never on release: no long-press gestures, so typing has no delay.

Focus movement: up and down keep a remembered column, so passing the wide space bar comes back to the same column;
left and right step by key (a wide key is one step) and set the remembered column to the new key's first cell. A
direction held when the keyboard opens moves nothing until it is let go.

## Operations

Every control gives the host at most one operation (`Op`): `TYPE(c)`, `BACKSPACE`, `LEFT`, `RIGHT`, `ENTER`,
`DONE`, `HIDE`, and in the game `COMPLETE` (Tab, "Commands" below); Shift and Page change only the keyboard. `TextEdit` is the reference meaning on a text with a caret
and a selection: typing replaces a selection, backspace deletes it or the character before the caret, LEFT/RIGHT
collapse a selection to its end or move one character (code points, never half a surrogate pair), ENTER breaks a
line only in a multi-line field, a field's length limit refuses a character that does not fit.

A host with its own text widget (Minecraft) sends the operations as the events a real keyboard would (character
events, Backspace, arrow keys, Enter), so the widget's own rules apply (allowed characters, length, filtering).

### Enter and Done

- **Enter** (the grid key) is the field's own Enter: a line break in a sign or a book, "send" in the chat, nothing
  where the field ignores it.
- **Done** (Start) finishes: the chat sends; a sign is finished (its screen closes and the text is saved); a
  one-line field elsewhere (anvil name, search, world name, server address, command) keeps its text and the keyboard
  closes, so the pad goes on with the screen; a book page closes the keyboard only (the book's own buttons sign or
  close it).

## Behaviour

- **Opening.** On a screen whose purpose is the text (chat, a sign, a book page) the keyboard opens with the screen.
  Elsewhere it opens when the pad presses A on a focused text field (a field among other widgets, or the inventory
  cursor over one: anvil name, creative search). Landing on a field (a tab, a focus move) only focuses it, so paging
  past it stays fast.
- **Placement.** The panel is centred and docked at the bottom unless that would cover the field; then at the top;
  when both would (a tall field), the side that leaves more of the field visible. Keys are 20 × 14 px with 2 px
  between (narrower on a narrow screen), 4 px padding and a 12 px hint strip under the grid: 226 × 114 GUI px, so it
  fits 1280×800 at scale 2 (640×400) and the Deck at scale 3 (426×266). Unit test: `PlacementTest`.
- **Hints.** The strip shows the pad's glyphs for A, B, X, Y, LB/RB, LT, Start and Select with short words (Polish
  first, English in the English game).
- **The pad leads.** The keyboard exists only while the pad leads. The first real key press, typed character, mouse
  motion or click hides it at once and the screen is plain PC again (no pad focus ring, no cursor); the pad's next
  use gives the pad back, and A on the field brings the keyboard back. A keyboard or mouse player never sees it. A
  system keyboard (Steam's) types through the same real events, so it simply takes over the same way; both never
  type at once.
- **Closing.** Done, Select, the field's screen closing, or the field losing focus (a click elsewhere) close it.

## Commands (game)

Minecraft only (the launcher has no commands); `core.osk.Commands`, unit-tested in `CommandsTest`.

- **The chat button held** (D-pad right in the default layout, D-pad up in the classic one; `mod/layout.md`) opens
  the chat with `/` typed, as a PC's `/` key does. A tap still opens the chat at once; nothing waits for the
  release. When the hold reaches 500 ms (the long-press time, as drop's whole stack) and the chat field is still
  empty, the keyboard types `/` once. The held D-pad moves no key (the carried-press rule).
- **`/` on the function row** (Layout above), for a `/` in the middle of the text or a chat opened by a tap.
- **Tab is RB at the end.** While the field completes (the chat's text starts with `/`, or a command block's
  command), RB with the caret at the end of the text sends Tab: vanilla's command suggestions take the selected
  suggestion (the grey text right of the caret, so "right" takes it, as a shell's autosuggestion), and the next RB
  cycles to the next one. Inside the text RB moves the caret as ever; a held RB's repeats never complete (one
  suggestion per press, holding RB to reach the end does not insert one); LB is never Tab. Other fields get no Tab,
  which would move their screen's focus. While RB completes, the hint strip shows it second (after A), so it is
  found. Vanilla suggests full ids (`/time set d` becomes `/time set minecraft:day`).
- **A press that closes a screen stays on the screen.** A control that is down while a screen or the keyboard is
  open does nothing in game until it is released (`core.buttons.ScreenLatch`, every button and trigger): the A on
  Enter and the Start that send the chat, Start on a sign, A on the pause menu's "Back to Game", B or Y closing an
  inventory. Before this the A that sent the chat jumped once (vanilla's tick read it still down).

## Open decisions

1. B = backspace, X = space, Y = shift. The plan's Task 10 line said X backspace, Y space,
   B cancel; that is one column of `mod/layout.md` to swap.
2. Select hides the keyboard (B is backspace, so another button had to leave it); in the chat B then closes it.
3. LT = symbols page, RT held = Polish forms; a visible Polish row as well.
4. No long-press on keys (typing on press, no delay).
5. Shift: one tap one letter, a second tap caps lock, a third off.
6. Focus starts on `q` each time.

## Launcher

What the launcher's keyboard (Rust, GPUI; `crates/pgl-app/src/osk/`, drawn by `crates/pgl-app/src/shell/osk_ui.rs`)
does beyond or differently from the text above. Everything above holds unless this section says otherwise.

- **The model is a port.** `osk::keyboard` (grid, focus, shift, page, Polish), `osk::edit` (`Op`, `TextEdit`) and
  `osk::timing` (the D-pad, stick and held-key repeat; `StickNav` as in the mod) follow the Java model and its test
  cases. `TextEdit` counts its length limit in characters (Unicode scalar values), not UTF-16 units; positions are
  byte offsets on character boundaries.
- **One table for the controls.** `osk::controls::CONTROLS` maps each pad control to its action; the pad thread
  (what a press sends, what repeats) and the hint strip (which glyph names an action) both read it, and the test
  `the_table_is_the_doc` keeps it equal to the Controls table above, word for word. A change of the controls is
  that table and the table above, and the "On the keyboard" column of the mod's `mod/layout.md`. Menu input that
  reaches the open keyboard (below) goes through the same table: A, B, LB, RB and Start mean what their row says.
- **The pad thread switches.** While the keyboard is open the shell sets a flag and the gilrs thread sends the
  keyboard's controls (`PadEvent::Osk`) with the timings above instead of menu navigation (400/120 ms there).
  Whatever is held when the keyboard opens or closes does nothing more until let go (a held B does not go back
  from the page after Select). A menu input that still arrives while it is open (the thread had not switched yet,
  the test rig's pipe) means the same button on the keyboard: A types, B deletes, LB/RB move the caret, Start is
  Done.
- **Fields.** Mody's search (Przeglądaj tab) and the server form (Serwery: „Dodaj serwer” or A on a server; name,
  address, „Zapisz”). A on a focused field opens the keyboard; landing on a field only focuses it.
- **Enter and Done in the launcher.** The grid's Enter is the field's own Enter: the search runs; on the server
  name it goes on to the address with the keyboard still open; on the address it saves the form. Done (Start)
  closes the keyboard and keeps the text; on the search it also runs the search.
- **Placement.** The panel is docked at the bottom across the window and carries the field's own line with its
  caret, so the text typed is always in view; the launcher's fields sit in the upper part of their pages, and a
  test (`the_on_screen_keyboard_fits_every_window_and_leaves_its_field_in_view`) checks at the Deck's size, the
  TVs, the Deck's desktop and the smallest desktop window that the field's row stays above the panel. Sizes are
  in rem (`osk::size`): every window is at least 80×45 rem, so the keyboard scales with the window. There is no
  top placement (no launcher field sits low).
- **Mouse and touch.** A click (a tap on the Deck) on a key focuses and presses it; the keyboard stays open. This
  differs from the game, where a click hides the keyboard. A click on another item closes it; a hover does not
  (the pointer crosses the page on its way to the keys, and on the page a hover would move the focus). A click on a field
  on the desktop only focuses it (type on the keyboard); in gaming mode a tap opens the keyboard.
- **A physical keyboard.** Every key that types or edits hides the keyboard at once and does its work in the field;
  Esc only hides it. In a focused field the keys Q, E, Space, Backspace, Left and Right belong to the field (no tab
  switch on Q/E, no going back on Backspace); Up/Down still move between rows, Enter is the field's Enter (without
  opening the keyboard: a keyboard player never sees it), Esc goes back, Page Up/Page Down switch tabs. Text comes
  as the platform composed it (AltGr's Polish letters, shifted ones); keys with Ctrl or Super are not text.
- **Hints.** The strip under the keys follows the last used input as the hint bar does: the pad's glyphs and
  words („Wpisz, Usuń, Spacja, Wielkie, Kursor, Symbole/Litery, Polskie, Gotowe, Ukryj”) after the pad; after the
  keyboard or the mouse one line, „Pisz na klawiaturze albo klikaj klawisze”. The screen's own hint bar is hidden
  while the panel is open.

## Change log

- ** keyboard UX fixes** (reports): the function row gained `/` between Page and Space, Space
  is two cells instead of three (both pages); the game's "Commands" section (the chat button held types `/`, RB at a
  command's end is Tab, the press-origin rule). **The launcher copies the `/` key later** (`osk::keyboard`'s grid and
  its tests, `osk_ui`'s drawing); its Controls table above is unchanged, because the launcher has no commands, and
  it already lets a held control do nothing more after the keyboard opens or closes ("The pad thread switches").
