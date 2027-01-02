# The small life in the world

Pictures of what flies and drifts around the player (`graphics.ambient_life`, drawn by
`client/src/plugins/environment/critters.rs`). They are **not** SRO game data:
`scripts/make_critters.py` computes them, and every run writes the same bytes. They are
the project's own work, under its licence (GPL-3.0).

| File | What |
|---|---|
| `wing.png` | the right wings of a butterfly; the left ones are its mirror |
| `glow.png` | a firefly |
| `dust.png` | a wisp of dust |
| `leaf.png` | a leaf |

To change one, change the script and run it. They are pale, because the client tints them.
