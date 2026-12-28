# Recording the launcher for a film

The launcher can record itself. It writes every frame as a PNG, so a film
of the game can begin on the launcher. Nothing is taken from the screen:
iced reads back the picture it drew itself.

```bash
OPENROAD_FILM=/tmp/film/launcher \
NEWS_JSON_URL=/path/to/film-news/ \
cargo run -p launcher
```

- `OPENROAD_FILM=<dir>` turns on film mode. The launcher creates `<dir>` if
  it is missing and writes `frame_00000.png`, `frame_00001.png`, … at 30
  frames per second. A frame's number is its place in the film: frame `n`
  belongs at `n / 30` seconds.
- A fixed script stands in for the player (`launcher/src/film.rs`, `script()`):
  - at 3 s it opens the second notice,
  - at 6.5 s the pointer goes onto Start,
  - at 7.5 s Start is pressed,
  - at 8 s Start is released, and the launcher closes. In film mode Start
    does not start the client.

  The film then goes on with the client's own recorder.
- Take the notices from a local folder (or from our local server), never from
  the internet. `NEWS_JSON_URL` may be a folder path. The folder holds
  `news.json` and the Markdown files it names:

  ```json
  [
    {"timestamp": "2026-12-28", "title": "Welcome", "md": "posts/welcome.md"},
    {"timestamp": "2026-12-27", "title": "Server open", "md": "posts/open.md"}
  ]
  ```

  The script opens the second notice, so give it at least two. The newest
  notice is listed first.
- To make a video from the frames:
  `ffmpeg -framerate 30 -i <dir>/frame_%05d.png -c:v libx264 -pix_fmt yuv420p launcher.mp4`

The frames are the window's size in physical pixels: 755 × 469 at scale
factor 1, twice that on a Retina display.
