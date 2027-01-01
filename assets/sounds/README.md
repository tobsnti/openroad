# The client's own cues

Short sounds for what the original leaves silent (`audio.own_cues`, played by
`client/src/plugins/cues.rs`). They are **not** SRO game data and hold no
recording: `scripts/make_cues.py` computes them from sines, and every run writes
the same bytes. They are the project's own work, under its licence (GPL-3.0).

| File | When |
|---|---|
| `whisper.wav` | somebody whispers to the player |
| `no_way.wav` | a click on ground where nobody can stand |
| `picture.wav` | Print Screen has the picture |

To change one, change the script and run it. All notes are of A major pentatonic,
so that cues heard together agree.
