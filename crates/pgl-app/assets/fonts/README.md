# Bricolage Grotesque (embedded UI font)

Static TrueType cuts from the upstream project, used as they are (no instancing needed:
upstream ships static TTFs).

- Source: https://github.com/ateliertriay/bricolage, commit `84745e5b96261ae5f8c6c856e262fe78d1d6efdd`
  ("Merge pull request #5 from emmamarichal/main"), folder `fonts/ttf/`.
- Licence: SIL Open Font License 1.1, `OFL.txt` (from the same commit).
- Downloaded with:

  ```
  C=84745e5b96261ae5f8c6c856e262fe78d1d6efdd
  for w in Regular SemiBold Bold; do
    curl -sfL -o BricolageGrotesque-$w.ttf \
      https://raw.githubusercontent.com/ateliertriay/bricolage/$C/fonts/ttf/BricolageGrotesque-$w.ttf
  done
  curl -sfL -o OFL.txt https://raw.githubusercontent.com/ateliertriay/bricolage/$C/OFL.txt
  sha256sum *.ttf OFL.txt
  ```

| File | sha256 | usWeightClass |
|---|---|---|
| BricolageGrotesque-Regular.ttf | `dcfe24ee4e7aa40aa13a91837acca9b170befd4dbbbcf9e084a0db1c1676e06f` | 400 |
| BricolageGrotesque-SemiBold.ttf | `25534ff95de6305903a3f74b237f07d9e32adefec13d0f0a0d99a4b820c6a8cf` | 600 |
| BricolageGrotesque-Bold.ttf | `f83cb3f1ddb91bdb02868eeddb4f817b326aef993f96fe6f8a3b40b0f31c689b` | 700 |
| OFL.txt | `4b5a7d8f37f5602621c8a8d7358a6a2e71317e6c231c661e15aef0275d3e07ba` | |

These are the plain cuts, not the `12pt`, `96pt` or `Condensed` optical-size and width variants. The SemiBold names its family
"Bricolage Grotesque SemiBold" in name ID 1 but "Bricolage Grotesque" in the typographic family
(ID 16), which is what GPUI's font database groups by; the test
`every_face_is_in_the_family_gpui_asks_for` checks that, and `fonts_cover_polish_and_have_three_weights`
checks the weights and the Polish letters.
