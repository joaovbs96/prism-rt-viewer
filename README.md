# PrismRT Viewer

A small desktop viewer for [PrismRT](https://github.com/joaovbs96/prism-rt), a physically based path tracer. Open a USD, pbrt, Mitsuba, MaterialX or `.mtl` file, move around in it, change render settings and save pictures. The viewer runs on Windows, Linux and macOS, and is written in Rust with the [Rune](https://github.com/anomalyco/rune) UI framework.

The viewer is a preview: it can change. Its version is that of the PrismRT release it belongs to.

## Get it

The viewer has a download of its own on PrismRT's release page, from PrismRT 1.1 on. Everything it needs is inside. [Download it](https://joaovbs96.github.io/prism-rt/viewer/#get-it) for your system:

- Windows: run the setup program, or extract the whole zip and start `PrismRT Viewer.exe`.
- macOS: open the disk image, drag `PrismRT Viewer` to Applications and start it there.
- Linux: extract the whole archive and start `prism_viewer.sh`.

The same page says what your computer needs, and what to do when the system refuses to start it.

On Linux, **Add to the application menu**, on the start page and in the About window (`F1`), puts the viewer in your desktop's menu and offers it for USD and MaterialX files. It writes only into your own data folder (`~/.local/share`) and needs no administrator. A double click on a USD, MaterialX or `.mtl` file then opens the viewer, unless another program is set for these files. You can change it in your file manager. The same button removes the entry again, or repairs it after you move the folder.

## Use it

**Open** a file, or drop one on the window. On macOS, **Open With** in the Finder and a drop on the app in the Dock work too, also while the viewer runs. Drag to orbit. Drag with the middle button, or with `Shift`, to pan. Drag with the right button, or turn the wheel, to zoom. A click selects an object.

**Save image** (`Ctrl+S`, `Cmd+S` on macOS) writes the picture without the outline of the selection. The ending of the file's name decides what it holds:

| Ending | What the file holds |
| --- | --- |
| `.png` | The picture as the window shows it, 8 bits per channel. A transparent background stays transparent |
| `.jpg`, `.jpeg` | The same, but a transparent background becomes black |
| `.exr` | The renderer's own values as 32-bit floats: linear, with the exposure, without the view transform. A transparent background stays transparent |

What the camera sees behind the scene decides whether the background is transparent:

- **A scene with a dome light** shows the dome light as its background. To make the background transparent, open **Render settings > All settings** and turn off **Dome light camera visibility**. The dome light still lights the scene.
- **A scene with other lights only** has a transparent background.
- **A scene without any light** gets a dome light from the viewer, so that you see something. Hide it in the same way. A material that glows counts as a light.
- **With the studio backdrop on** (**Backdrop** in the Render settings), the backdrop is the background.

This is about `color`, the output that a file opens with. A PNG of another one from the **AOV** list, such as `normal`, is always opaque.

The page [PrismRT Viewer](https://joaovbs96.github.io/prism-rt/viewer/) describes every control and setting.

## How it works

The viewer does not render. It starts a second program, the Hydra host (`hydra_viewport_host`), which draws the scene with PrismRT's Hydra render delegate and hands over the frames. When the renderer or a graphics driver fails, only the host ends, and the viewer starts it again.

The two programs share the frames on the graphics card. When that is not possible, for example because each of them uses another card, the frames go through memory. The picture is the same, but large ones take longer. The viewer changes to this way by itself. **Frames** in the About window (`F1`) says which way is in use, and the log has the reason for the way through memory.

The host belongs to a library of its own, [hydra-viewport-ipc](https://github.com/joaovbs96/hydra-viewport-ipc), which other apps can use too. The part of the viewer that starts the host and shows its frames comes from there as well.

## Build it

You need Rust 1.99 or newer. Cargo gets the libraries.

```sh
cargo build --release --locked
```

To render, your build needs a downloaded package of PrismRT Viewer. [Development](docs/development.md) says how to run it and how to test it, and what is where in the code.

## Problems

Report problems with the viewer in [PrismRT's issues](https://github.com/joaovbs96/prism-rt/issues): this repository takes no issues or pull requests. Report a security problem privately, on the **Security** tab of PrismRT's repository: its [security policy](https://github.com/joaovbs96/prism-rt/blob/main/SECURITY.md) says how. **Copy details** in the About window gives the versions for a report.

## Licence

Apache License 2.0, see [`LICENSE`](LICENSE). [`NOTICE`](NOTICE) names what comes from others: the UI framework and its fonts, the icons, and the sample pictures.
