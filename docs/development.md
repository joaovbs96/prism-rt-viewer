# Development

How to build, test and run the viewer from its sources. The [README](../README.md) is about its use.

## Build and test

You need Rust 1.99 or newer. Cargo gets the libraries.

```sh
cargo build --release --locked
cargo test --locked
```

Format your changes with `cargo fmt`; the tests on GitHub check it too.

Some tests start Python 3: `python3`, or `python` on Windows. Others need more than the sources and do nothing unless one of these variables names it:

| Variable | What it names |
| --- | --- |
| `PRISM_PKG_DIR` | The folder of a PrismRT package |
| `PRISM_SCENES_DIR` | The folder of PrismRT's sample scenes, when it is not the one in the package |

## Run your build

Your build needs a package of PrismRT Viewer of the same release. It takes PrismRT and the host from there:

```sh
target/release/prismrt-viewer --pkg <package> scene.usda
```

`<package>` is the extracted folder; on macOS it is `PrismRT Viewer.app/Contents/Resources`.

`prismrt-viewer --help` lists the options. These say where PrismRT is. An option goes before a variable, and a build before a package:

| Option | Variable | Meaning |
| --- | --- | --- |
| `--pkg <folder>` | `PRISM_PKG_DIR` | The PrismRT package. Default: the one the viewer sits in |
| `--prism-build <folder>` | `PRISM_BUILD_DIR` | A PrismRT build tree in place of a package: the folder with `hydra/plugin`, or a checkout with that folder in `build` |
| `--host <program>` | `PRISM_VIEWER_HOST` | The Hydra host. Default: beside the viewer, else in `bin` of the package. A debug build also looks in `deps` of the working folder |

PrismRT's `tools/build_viewer.py` builds both programs for the packages. It gives the viewer PrismRT's version (`PRISM_VERSION`) and collects the licences of the crates with `tools/third_party_notices.py`.

On Windows, a release build opens no console window. It prints to the terminal that starts it, but the terminal does not wait for it: use `start /wait` in `cmd`, or `Start-Process -Wait` in PowerShell.

## Scripted runs

Tests can run the viewer without a user. `--steps "<step>;<step>"` does what a user would do, `--shot <png>` then saves a picture, and the viewer ends. The exit code is 1 when a step fails.

```sh
prismrt-viewer scene.usda --steps "wait:converged;aov:normal;wait:converged" --shot normals.png
```

| Step | What it does |
| --- | --- |
| `open:<file>` | Opens a file and waits until it renders |
| `wait:frame`, `wait:refining`, `wait:converged` | Waits for a frame, for the first samples, or for the end of the render, at most 15 minutes |
| `wait:<n>` | Waits for `n` milliseconds |
| `camera:<prim>`, `camera:free` | Chooses a camera |
| `reset` | Goes back to the camera's own view |
| `drag:<dx>,<dy>[,<x>,<y>]` | Drags the view, from the middle or from `x,y` |
| `zoom:<dy>[,<x>,<y>]` | Turns the mouse wheel. A negative number moves in |
| `orbit:<png>` | Drags the view and saves a picture while it moves |
| `key:F`, `key:Home` | Presses a key. Windows also has `key:F11` |
| `click:<x>,<y>`, `sys:max`, `sys:restore` | Windows only: clicks at a pixel of the window, changes the window's size |
| `aov:<name>` | Chooses the AOV |
| `material:<name>` | Chooses the material of a MaterialX file |
| `device:cpu`, `device:gpu` | Chooses the render device and waits until it renders |
| `samples:<n>`, `denoise:on`, `denoise:off`, `preview:<mode>`, `minscale:<n>` | Changes a setting of the Render settings menu |
| `set:<key>=<value>` | Changes any render setting, for example `set:prism:paths:maxDepth=4` |
| `size:fill`, `size:fit`, `size:file`, `size:<W>x<H>` | Chooses the picture's size |
| `reset-settings` | Goes back to the settings that the file opened with |
| `dome:intensity=<n>`, `dome:exposure=<n>`, `dome:rotation=<n>`, `dome:file=<picture>` | Changes the dome light |
| `dome:add`, `dome:reset` | Adds a dome light, or takes the changes back |
| `about:open`, `about:licences`, `about:file=<part of a name>` | Opens the About window, or a licence text in it |
| `shot:<png>` | Saves the viewer's window on Windows, the newest frame elsewhere |
| `save:<picture>` | Saves the picture as **Save image** does |
| `info` | Prints the state |

`--shot-at` says when `--shot` saves: `converged` (the default), `refining`, `loading`, `empty`, `moving` (during a drag) or `ms:<n>`.

Except on Windows, the frames of a run with `--shot`, `shot:` or `orbit:` go through memory, as with `--cpu-frames`: the viewer cannot read a frame that stays on the graphics card. `save:` works with both ways.

`--check <file>` opens no window. The viewer looks for its package, asks the host for its renderers and reads the file, as it does before a render. Then it prints its log and ends, with the exit code 1 when a part of that failed.

## The code

| Files in `src/` | What is in them |
| --- | --- |
| `main.rs`, `options.rs`, `quit.rs` | The start of the program, its command line and its end |
| `state.rs`, `app.rs`, `open.rs`, `events.rs` | What the viewer knows, what it does on a command, how it opens a file, and what it does when the host reports something |
| `window.rs`, `input.rs` | The window's own state, the keys and the pointer |
| `ui.rs` with the folder `ui/`, `status.rs`, `theme.rs` | What the window shows |
| `app_menu.rs` | The button that adds the viewer to the application menu on Linux |
| `about.rs`, `plain_text.rs` | The About window and its licence texts |
| `scene.rs`, `orbit.rs`, `dome.rs`, `samples.rs` | What the viewer reads from a file: its cameras, its light, its materials; and the sample scenes |
| `settings.rs`, `aov.rs`, `views.rs`, `picture.rs` | The render settings, the AOVs, the colour views and the picture's size |
| `hydra.rs`, `package.rs` | The messages to the host, and PrismRT's environment |
| `host_process.rs` | What the viewer decides about the host's process: its log, and the words for its problems |
| `unixutil.rs`, `winutil.rs`, `capture.rs`, `glibc.rs` | The parts for one system |
| `helper.rs`, `folders.rs`, `logbuf.rs` | Helper programs, the viewer's own files, the log |
| `shots.rs` | The scripted runs |

The host's start, its frames and its end are in `surface/rune` of hydra-viewport-ipc.

The tests are at the end of each file, and `testing.rs` has what they share. `build.rs` gives the Windows program its icon and its version details. `packaging/linux` has the menu entry, the file types and the icon for Linux; PrismRT's package script puts them into the package.
