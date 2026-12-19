# Brand files

Copied as they are. Nothing here is edited by hand: the launcher derives what it
needs from these files at run time (`src/ui/brand.rs`).

| File | Source | Source commit |
|---|---|---|
| `logo-mark.svg` | playergency repo, `apps/web/public/img/logo-mark.svg` | `b2a29a1d` |
| `logo-text.svg` | playergency repo, `apps/web/public/img/logo-text.svg` | `b2a29a1d` |
| `bwitek-mark.svg` | bwitek repo (`~/Projects/bwitek`), `public/favicon.svg` | `0bfdd1d` |
| `hero-wide.png` | playergency repo, `apps/web/public/img/hero-wide.png` (1536×256) | `0eb78d45` |
| `pad-icon.svg` | written by `mod/build.sh art` from `mod/art/pad.svg` (the pad drawing) | – |
| `pad-support-icon.svg`, `split-icon.svg`, `lan-icon.svg` | the three support icons (pad, split screen, LAN: the Library's switches and the version lists), drawn for the launcher on one 20-unit grid | – |
| `vr-icon.svg` | the VR icon (Ustawienia's „Wsparcie VR”, the Library's VR section), drawn for the launcher on the same grid | – |
| `status-icon.svg` | the status icon (Ustawienia's „Status na Discordzie”: a speech bubble, not Discord's mark), drawn for the launcher on the same grid | – |

The Playergency logo belongs to Playergency; the BWitek.dev mark belongs to the author
(Bogusław Witek, bwitek.dev). Both are his own work.

GPUI's `svg` element paints an SVG as a one-colour mask at the element's exact size, so the
marks stay sharp from the Deck to 4K. The two-colour marks are therefore drawn as two layers,
each cut from the file by `brand.rs` (the red and the white paths of `logo-mark.svg`; the
rounded square and the letter of `bwitek-mark.svg`), in the colours the file itself names.
When a source file changes, copy it again; the tests in `brand.rs` fail if its structure no
longer matches.

A game's default icon is the mark in a colour: a rounded tile
of one of the ten colours of `theme::ICON_COLOURS`, with only the mark's red paths drawn on it
in white (its white outline is left out, so the tile shows through the links' inner details;
`brand::icon_tile`). Drawn live, never a PNG; the same size and rounding as an uploaded or a
Modrinth icon.

`hero-wide.png` is the pixel-art night scene of the playergency.com home page (a castle with
red banners, a cabin and a crystal cave under a starry sky). `scripts/make-steam-art.sh`
composes the Steam library pictures in `../steam/` from it and the two logo files, and the
launcher's Home shows its right end, the castle (`brand::castle`: enlarged by a whole number
only, like the Steam pictures, so its pixels stay square and sharp). The playergency repo records that the picture was made for the site
("pixel art as the brand
layer") but not who drew it or with what; it is by Bogusław Witek
before a public release (`../steam/README.md`). No Minecraft or Mojang logo, character or texture
was seen in it (checked by eye).

Not used on purpose: `mc-art-*.webp` of the same folder is Mojang's own key art (playergency
commit `f6ec355c` says so), and `og.jpg` / `hero.png` are cuts of `hero-wide.png`.


The artwork is approved, and the castle picture (hero-wide.png) is by Bogusław Witek.
