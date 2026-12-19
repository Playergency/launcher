# Steam fixtures

`shortcuts-3.vdf` is synthetic: `make.py` writes it byte by byte. It holds no real user's
shortcuts or paths. It has three entries: Steam-style lowercase keys with a non-UTF-8 byte
(0xE9) in `StartDir`; `AppName` + `FlatpakAppID` + a two-tag `tags` map; an `F32` and an `I64` field.
Never commit a real `shortcuts.vdf` here.
