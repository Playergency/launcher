# Contributing

Thank you for your interest in Playergency Launcher.

## Issues are welcome, pull requests are not accepted for now

The project does not take outside code at the start. A pull request will be closed without a review; this is a
matter of time, not of the quality of your work. Maybe later, with a Developer Certificate of Origin sign-off
(`git commit -s`) and no other agreement; this file will say so when it changes.

What helps:

- **Bug reports:** open an issue with the bug template: what you did, what you expected, what happened, the launcher
  version, your system, the log. The log never contains sign-in tokens, but look through it before posting.
- **Feature ideas:** open an issue with the feature template and describe the situation you are in before the
  solution.
- **Security problems:** not as an issue; see `SECURITY.md`.

Everyone taking part follows the `CODE_OF_CONDUCT.md`.

## Building

See "Building" in `README.md`. `scripts/ci-public.sh` runs the checks the CI runs (pad mod jars, fmt, clippy, tests,
cargo-deny, cargo-audit, third-party notices) and is the way to try a change in your own fork.

## What the launcher will not do

These rules decide what ideas fit:

- No way to start the game without a verified sign-in (no offline or cracked mode).
- HTTPS only, certificate checks always on; the launcher talks to a fixed list of official hosts (Microsoft and Xbox
  sign-in, Mojang, the mod loaders' own servers, Modrinth, the modpack sources a player chooses, its update host),
  each pinned in the code. Every downloaded file is checked against its published hash. A new host is a decision,
  not a detail of a pull request.
- Sign-in tokens never appear in logs, crash reports or instance folders. No telemetry.

## Licence

The launcher is GPL-3.0-or-later with the additional terms in `LICENSE`; the Minecraft mods in `mod/` are
LGPL-3.0-or-later (`mod/LICENSE`). A fork you distribute needs its own name and logo (`TRADEMARKS.md`).
