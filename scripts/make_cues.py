#!/usr/bin/env python3
"""Makes the client's own cues: assets/sounds/*.wav (audio.own_cues).

Each is a few struck notes of one scale, A major pentatonic, computed here from
sines and from nothing else: no recording and no sound of the original goes in.
So they are the project's own work, under its licence, and every run writes the
same bytes.

Run: `python3 scripts/make_cues.py` (`--check` compares with the files instead)
"""

import math
import struct
import sys
import wave
from io import BytesIO
from pathlib import Path

FOLDER = Path(__file__).resolve().parent.parent / "assets" / "sounds"
RATE = 44_100

A3, A4, E5, A5, CIS6, E6 = 220.0, 440.0, 659.26, 880.0, 1108.73, 1318.51

# name -> (level of the loudest sample, seconds, notes); a note is
# (when it is struck, its pitch, seconds until a third of it is left)
CUES = {
    # two notes up, like a question: somebody speaks to you
    "whisper": (0.40, 0.50, [(0.0, E5, 0.09), (0.11, A5, 0.12)]),
    # one low knock: not there
    "no_way": (0.30, 0.16, [(0.0, A3, 0.035), (0.0, A4, 0.015)]),
    # two short high ticks, the shutter
    "picture": (0.22, 0.22, [(0.0, E6, 0.02), (0.07, CIS6, 0.03)]),
}

ATTACK = 0.004  # shorter clicks
RELEASE = 0.02  # to silence at the end of the file


def struck(pitch: float, decay: float, t: float) -> float:
    """A soft bar: the note, and its octave, which is gone sooner."""
    if t < 0.0:
        return 0.0
    tone = math.sin(math.tau * pitch * t) * math.exp(-t / decay)
    octave = 0.3 * math.sin(math.tau * 2 * pitch * t) * math.exp(-2 * t / decay)
    return min(t / ATTACK, 1.0) * (tone + octave)


def render(level: float, seconds: float, notes: list) -> bytes:
    count = round(seconds * RATE)
    samples = []
    for i in range(count):
        t = i / RATE
        end = min((count - 1 - i) / (RELEASE * RATE), 1.0)
        samples.append(end * sum(struck(pitch, decay, t - at) for at, pitch, decay in notes))
    loudest = max(map(abs, samples))
    whole = [round(sample / loudest * level * 32767) for sample in samples]
    file = BytesIO()
    with wave.open(file, "wb") as out:
        out.setnchannels(1)
        out.setsampwidth(2)
        out.setframerate(RATE)
        out.writeframes(struct.pack(f"<{count}h", *whole))
    return file.getvalue()


def main() -> int:
    check = "--check" in sys.argv[1:]
    stale = []
    FOLDER.mkdir(parents=True, exist_ok=True)
    for name, cue in CUES.items():
        path = FOLDER / f"{name}.wav"
        data = render(*cue)
        if not check:
            path.write_bytes(data)
            print(f"{path.name}: {len(data)} bytes")
        elif not path.is_file() or path.read_bytes() != data:
            stale.append(path.name)
    if stale:
        print(f"not what the script makes: {', '.join(stale)}", file=sys.stderr)
    return bool(stale)


if __name__ == "__main__":
    sys.exit(main())
