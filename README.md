> **You can try audium in your browser:** [takashialpha.com/audium](https://takashialpha.com/audium). Nothing to install, a few songs to start with, and any you add stay in your browser.

<div align="center">

<pre>
                          mm     ##                       
                          ##     ""                       
 m#####m  ##    ##   m###m##   ####     ##    ##  ####m##m
 " mmm##  ##    ##  ##"  "##     ##     ##    ##  ## ## ##
m##"""##  ##    ##  ##    ##     ##     ##    ##  ## ## ##
##mmm###  ##mmm###  "##mm###  mmm##mmm  ##mmm###  ## ## ##
 """" ""   """" ""    """ ""  """"""""   """" ""  "" "" ""
</pre>

**A terminal music app.**

[![crates.io](https://img.shields.io/crates/v/audium?style=flat-square&color=64b4ff&labelColor=161616)](https://crates.io/crates/audium)
[![License](https://img.shields.io/crates/l/audium?style=flat-square&color=2E8B57&label=license&labelColor=161616&v=2)](LICENSE)
[![Built With Ratatui](https://img.shields.io/badge/Built_With_Ratatui-000?logo=ratatui&logoColor=fff)](https://ratatui.rs/)

[Features](#features) | [Installation](#installation) | [Usage](#usage) | [Building](#building-from-source) | [In a browser](#in-a-browser) | [Library layout](#library-layout) | [Why audium?](#why-audium) | [TODO](#todo) | [Contributing](#contributing)

</div>

<!--
  Demo video - see issue #6 for context on why this is set up the way it is.

  GitHub strips autoplay/loop from <video> tags unless the src points to a
  GitHub-hosted asset (uploaded via the issue/PR editor). A repo-relative path
  like ./audium-demo.mp4 renders as a plain download link on GitHub.com and
  does not play inline at all. Animated WebP is not rendered by GitHub either.
  GIF works everywhere but tends to be larger for equivalent quality.

  Solution: the src below points to a GitHub CDN asset (autoplay + loop on
  GitHub.com). audium-demo.mp4 is kept in the repo root as a fallback for
  local/offline viewers who clone the repo.
-->
<video src="https://github.com/user-attachments/assets/47378664-1c18-427f-8b80-ec59f9238b11" autoplay loop muted playsinline></video>

## Features

- **Keyboard-driven:** built to be driven entirely from the keyboard, for people who live in the terminal and never reach for the mouse. Press `?` in-app for grouped help covering every keybinding.
- **Library & metadata:** import through the built-in file picker; title, artist, album and track length are read from the files' own tags, and edits are written straight back to them.
- **Lyrics:** store plain text or LRC synced lyrics per track. An overlay auto-scrolls synced lyrics to the current line, with a built-in editor; to sync a song, play it and tap `Tab` in the editor as each line starts.
- **It's your library:** all metadata lives in the files' own tags, edits included, so it travels with them and any other player can read it. `$XDG_DATA_HOME/audium/audium.json` is a small plain-JSON index that only records which files exist and your playlists; delete it and audium rebuilds it from the tags. audium never phones home.
- **Themes:** 15 built-in truecolor themes plus 2 console themes (nord, gruvbox, catppuccin, rose pine, dracula, tokyo night, and more). Switch live with instant preview. Optional background transparency for composited terminals.
- **Adapts to your terminal:** detects truecolor support and, on a bare Linux console (tty) or any terminal without it, automatically falls back to a 16-color theme with ASCII-only glyphs so the UI stays readable everywhere. Two console themes are built from named ANSI colors, one for a dark background and one for a light one, and each color mode remembers its own theme. The settings menu shows what it detected and lets you override it if the guess is wrong.
- **Playlists:** your whole collection and your playlists are separate things, in their own panels. Create, rename and delete playlists, queue or shuffle either one, and pick a loop mode.
- **Playback control:** tracks are listed as a table of title, artist, album and length; filter it in real time, adjust playback speed and seek freely.
- **Resumes where you left off:** the queue, current track, position and playback modes are restored on the next launch, paused, so nothing plays until you press Space.
- **Threaded audio:** playback runs on its own thread; the UI never stutters your music.
- **System audio output:** audium plays through your default system output. Change the output device in your OS and audium follows, no in-app device switching, no surprises.
- **Wide format support:** MP1, MP2, MP3, FLAC, Ogg Vorbis, WAV, AAC, M4A, M4B and AIFF via [Symphonia](https://github.com/pdeljanov/Symphonia). No FFmpeg required.
- **Tiny binary:** ~5 MB stripped release build.
- **100% safe Rust:** zero `unsafe` blocks in the codebase; it's forbidden.

---

## Installation

> **Linux only:** the `audium` command is developed and tested exclusively on Linux. It may work on macOS or other POSIX-compatible systems, but support for those platforms is not provided.

### Cargo

```sh
cargo install audium --locked
```

Installs the `audium` binary to `~/.cargo/bin/`. Build with the latest stable Rust: audium tracks the stable channel rather than supporting a minimum version, and uses new language features as they land. If cargo reports your toolchain is too old, run `rustup update stable`.

Audio goes through ALSA, the standard on Linux, and its development headers are needed to build. See [Building from source](#building-from-source) for the package names on your distro.

---

## Usage

```sh
# Launch audium
audium

# Open a specific file immediately (imports it to your library, plays it)
audium path/to/song.flac
```

One instance runs at a time: a second launch exits with a message rather than
risk two copies overwriting each other's playlists and session.

---

## Building from source

```sh
git clone https://github.com/takashialpha/audium
cd audium
just build
# binary is at ./target/release/audium
```

`just build` is a thin wrapper over `cargo build --release`, the same recipe the
release workflow uses; plain cargo works too if you do not have
[just](https://github.com/casey/just). Run `just` to list the other recipes.

Uses ALSA, the standard Linux audio API. Install its development headers:

```sh
# Debian / Ubuntu
sudo apt install alsa-base alsa-utils libasound2-dev

# Arch
sudo pacman -S alsa-utils alsa-lib

# Fedora
sudo dnf install alsa-utils alsa-lib-devel
```

---

## In a browser

audium is also a library, and built for `wasm32-wasip1` it runs inside a web page: the same app, drawn on a grid of characters in 16 colors. It is for people embedding it. There is no page in this repository, and the `audium` command does not need any of this.

It runs on [takashialpha.com/audium](https://takashialpha.com/audium). The page's side of it, from the player to the storage, is in [webpages](https://github.com/takashialpha/webpages), starting at `bin/audium`.

The page implements the `Host` trait (a screen, a player, somewhere to keep things), creates an `Audium`, and calls `frame` on every animation frame. [`examples/web.rs`](examples/web.rs) is the least that takes:

```sh
rustup target add wasm32-wasip1
cargo build --release --example web --target wasm32-wasip1
```

No ALSA is needed for this build, and it should be a release one: a debug build asks for more than audium uses. Besides whatever your `Host` calls, the page has to answer the few WASI calls audium makes, all from `wasi_snapshot_preview1`: `clock_time_get`, `environ_get`, `environ_sizes_get`, `fd_write`, `proc_exit`, `random_get` and `sched_yield`. The environment can be empty, and there are no files.

A few things differ from the terminal:

- **Sound:** the browser plays the songs, so which formats work is up to the browser. A file it cannot decode is reported when played, not when imported.
- **Importing:** goes through the browser's own file dialog. A file with the name of a song already in the library is taken to be that song.
- **Edits:** titles, artists, albums and lyrics are kept beside the index instead of being written into the song.
- **Storage:** the page keeps the songs, the index and the settings, and decides where.

---

## Library layout

```
$XDG_DATA_HOME/audium/     # typically ~/.local/share/audium/
  audium.json              # index: track filenames and playlists
  audium.lock              # held while audium runs, so only one instance opens the library
  music/                   # copies of all imported audio files

$XDG_CONFIG_HOME/audium/   # typically ~/.config/audium/
  settings.json            # user preferences (volume, seek step, theme, transparency, color mode, resume)
                           # reads from $XDG_CONFIG_DIRS too, so the system can ship defaults

$XDG_STATE_HOME/audium/    # typically ~/.local/state/audium/
  state.json               # last session: queue, position, loop/speed/volume (safe to delete)
```

`music/` holds audium's own copies of your imported files, so importing never moves or renames your originals and removing a track deletes only audium's copy. Track metadata is read from the files' tags on every launch.

The index lists tracks and playlist entries by filename, so it is genuinely hand-editable (add a song to a playlist by typing its filename) and identical across machines. audium re-validates it on the next launch, so feel free to reorganise playlists in a text editor.

`audium.json` carries a `version` field, and audium **never migrates an index it cannot read**. Anything unrecognised is renamed to `audium.v<n>.json`, or `audium.v<n>-1.json` and so on if that is taken, and left in place; the collection is then rebuilt by re-scanning `music/`. Nothing is ever deleted.

Every file audium writes, index and tags alike, is written to a temporary file and renamed into place, so a crash or a power cut leaves the previous version intact rather than a half-written one.

### Upgrading

This works from any version to any other, older ones included: save your songs, erase what audium left behind, and set it up again inside the app.

1. **Save your songs.** Quit audium and copy its `music/` folder somewhere else. It may hold the only copy you have, and step 2 erases it. Use the line for the folder you have; early versions used the first:

   ```sh
   cp -r ~/.audium/music ~/audium-songs
   cp -r ~/.local/share/audium/music ~/audium-songs
   ```

   To rebuild your playlists by hand later, copy `audium.json` or `library.json` from beside `music/` too: they are plain JSON, and list what each playlist held.

2. **Erase the old paths.** Check that `~/audium-songs` has your songs first. Not every version made all of these, and if you set the `XDG_*` variables, look there instead:

   ```sh
   rm -rf ~/.audium ~/.local/share/audium ~/.config/audium ~/.local/state/audium
   ```

3. **Set it up again.** Install the version you want and start it. Press `f` to import your songs, `c` to create a playlist, `p` to add a track to one, and `m` for the settings. The file picker takes one song at a time; for a whole collection, quit audium, copy the songs into `~/.local/share/audium/music/` and start it again.

Titles, artists, albums and lyrics come back with the songs, from their own tags. The exception is anything edited in a version before 2.0.0, which kept edits in `library.json` and not in the song: those have to be typed again.

From 2.0.0 on you can also just install the new version over the old one: the library, playlists and settings carry over.

---

## Why audium?

Alternatives like termusic and cmus are solid, but they come with tradeoffs: heavy dependency trees, FFmpeg requirements, daemon processes, or configuration formats that take longer to learn than the app itself. audium is different in a few concrete ways:

- **No FFmpeg, no daemon:** one binary, zero background processes.
- **Smaller and faster to build:** fewer dependencies means shorter compile times and a ~5 MB release binary.
- **Cleaner UI:** built on ratatui with a layout designed for actual daily use, not just feature completeness.
- **More modern codebase:** written in current Rust with edition 2024, Symphonia for decoding, and rodio for playback.
- **Plain JSON library:** your data is always readable, portable, and yours.

## TODO

- MPRIS, so desktop media keys and status bars can see and drive playback
- Pitch-preserving speed control (time-stretch DSP), so faster playback does not raise the pitch

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md).
