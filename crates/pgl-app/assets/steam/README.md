# Steam library artwork

The five pictures the launcher writes beside its own non-Steam shortcut (`pgl_core::steam`,
embedded by `src/steam_art.rs`). They are generated, never edited by hand:

```
scripts/make-steam-art.sh                      # writes the five files here
scripts/steam-art-sheet.sh /tmp/sheet.png      # one review sheet: Steam mock-up + full size
```

The generator needs `rsvg-convert`, ImageMagick 7 (`magick`) and `oxipng`; a build needs none
of them, because the results are committed. With the same tool versions the same sources give the same bytes (no dates in
the files), so `git status` after a run shows whether anything changed. After every change,
look at each picture at full size and at the sheet before committing.

`scripts/check-steam-art.sh` (part of `scripts/check.sh`) makes the five files again in a temp
folder and fails when one differs from the committed file. It runs only with the tool versions
below, the ones the committed files were made with; with another version or a missing tool it
says so and skips. A new tool version that gives other bytes means making the pictures again,
looking at them and updating this list with them.

### Tool versions

- `rsvg-convert` 2.63.3
- `magick` 7.1.2-34
- `oxipng` 10.2.1

| File | Size | Steam's name for it | Written as | What it shows |
|---|---|---|---|---|
| `portrait.png` | 600×900, RGB | Library Capsule | `<appid>p.png` | red strip, the lockup, the whole castle below |
| `wide.png` | 920×430, RGB | Library Header | `<appid>.png` | red strip, the lockup at the left, the castle running off the right edge |
| `hero.png` | 3840×1240, RGB | Library Hero | `<appid>_hero.png` | the night scene alone, castle right of the middle and fading into the night at the right, no text |
| `logo.png` | 1280×720, RGBA | Library Logo | `<appid>_logo.png` | the lockup on transparent |
| `icon.png` | 256×256, RGBA | (shortcut `icon` field) | `<appid>_icon.png` | the logo mark on transparent, 16 px of air |

The lockup is the Playergency mark, the PLAYERGENCY wordmark and the word LAUNCHER in the
app's font (Bricolage Grotesque SemiBold, `MUTED`), widely spaced. The product's name is
"Playergency Launcher"; the word Minecraft and Mojang's marks appear nowhere (the design doc,
"Branding and author").

## Sources

Everything comes from `../brand/` (its README names each file's origin and commit) and
`../fonts/`. Colours are `theme.rs`'s `BG` `#0d0f19`, `BRAND` `#ef4444` and `MUTED` `#a9acbd`;
the 12 px red strip is the one on the community's Discord profile card. The pixel art is only
ever enlarged by a whole number with nearest-neighbour (×2 in the capsules, ×5 in the hero),
so its pixels stay square and sharp.

Open question for the origin of the castle picture is not recorded (see
`../brand/README.md`). It has been the playergency.com hero.

## Sizes

Checked against Steamworks, "Library Assets"
(https://partner.steamgames.com/doc/store/assets/libraryassets):

- Library Capsule 600×900; Steam makes its own 300×450 copy.
- Library Header 920×430.
- Library Hero 3840×1240, no text; Steam makes a 1920×620 copy. Only the middle 860×380 (of
  1920×620) is promised to stay visible in a narrow window. The source picture ends at the
  castle's right wall, so the castle is moved 480 px in from the right edge and fades out
  there; in the safe area alone its left half (flag, stairs, arches and banners) is still seen.
  The review sheet shows that case.
- Library Logo: 1280 wide and/or 720 high, transparent PNG; Steam places it over the hero
  (bottom left by default).
- The icon is not on that page: a non-Steam shortcut's `icon` field takes any image path, and
  256×256 is the plan's choice (Global Constraints), not a size Valve states.

`steam_art.rs`'s tests fail if a file here has another size or the wrong colour type.


The artwork is approved, and the castle picture (hero-wide.png) is by Bogusław Witek.
