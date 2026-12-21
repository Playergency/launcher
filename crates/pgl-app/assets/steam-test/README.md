# The test build's Steam library artwork

The five pictures of „Playergency Launcher Test” (the side-by-side test build, `PGL_IDENTITY=test`): exactly
production's (`../steam/README.md`), only the Playergency mark in the test violet `#9368F8` (theme.rs `TEST_MARK`: the
brand red's lightness, CIE L* 54.9 against 55.0, hue 258°). The strip, the wordmark, LAUNCHER and the scene are
production's. Generated with the brand-test mark (`../brand-test/logo-mark.svg`, the brand file with its red fill
replaced) by

```
scripts/make-test-art.sh      # brand-test/logo-mark.svg, these five, ../windows/playergency-test.ico
```

never edited by hand. Look at each at full size after a run.

### Tool versions

- `rsvg-convert` 2.63.4
- `magick` 7.1.2-36
- `oxipng` 10.2.1
