# film_font

**Openroad Caravan**, the title face of the OpenRoad films. Every letter is drawn by a small
function in `openroad_caravan.py`. No outline is traced from the original game or from another
font: the face takes up the feeling of the game's headings, wide small capitals with short sharp
serifs, and nothing else.

## Build

```bash
python3 tools/film_font/openroad_caravan.py [folder]
```

It needs `fonttools` and `numpy`, takes a few seconds and writes `OpenroadCaravan-Regular.ttf`,
by default next to the script. A second run gives the same bytes, so a change of the font is
always a change of the script: commit both together.

## What it has

- A to Z, and small capitals on a to z.
- 0 to 9 and `. , : ; … · ! ? ' " ‘ ’ “ ” - – — / ( ) & + × = < > % #`. No accents.
- Swung K, Q, R and S for the beginning of a word: the OpenType feature `swsh`, or the characters
  U+E04B, U+E051, U+E052 and U+E053 in programs that cannot switch features.
- Kerning, as `GPOS` and as the old `kern` table.

## Setting titles with it

- Use it from 24 px on. It has no lower case, so whole sentences read better in a text face.
- On pictures of the game, pale gold (255, 243, 210 at the head of the letters to 232, 198, 132 at
  the foot) with a soft dark shadow stays readable on snow, sand and night.

## Changing it

- **Weight and size:** the cuts `CAPITALS`, `SMALL` and `FIGURES` hold height, stem, hairline and
  serif.
- **Spacing:** `GAP` is the white between two upright stems, `SPACE` the word space. The rest is
  measured: `fit` makes the white between every two letters look equal.
- **A new sign:** a function `g_<name>` that returns its parts, and an entry in `SIGNS` or `COUNTS`.

Licence: GPL-3.0-or-later, like the rest of the repository.
