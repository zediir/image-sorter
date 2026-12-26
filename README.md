# Image Sorter

Rank a folder of images by answering one question over and over: **which of these two is
better?**

Point the app at any folder on your computer and it shows you two images at a time. Pick a
winner with a click or a key press, and your answers become a full ranking from best to worst.
It works out which pair to ask about next, so you never compare every image with every other
one.

![Two landscapes side by side, with the ranking so far in a list on the right](docs/screenshots/main.jpg)

It's a native Windows app written in Rust. Your images are only read, never moved, changed, or
uploaded. There's also a [web version](#web-version) that runs in your browser.

## Install

You need [Rust](https://rustup.rs) 1.99 or newer. Download or clone this repository, open
PowerShell in it, and run:

```
.\native\install.ps1
```

This builds the app and adds **Image Sorter** to your Start menu. The first build takes a few
minutes. Run it again to update after getting a newer version, or with `-Uninstall` to remove the
app. Your votes are kept either way, in `%APPDATA%\Image Sorter`.

If Windows says that running scripts is disabled, use
`powershell -ExecutionPolicy Bypass -File native\install.ps1`.

The app is only tested on Windows, but nothing in it should stop `cargo run --release` in `native/`
from working on macOS or Linux.

## Features

### Fast comparisons

Press `1` or `2` to choose, and the next pair is already there: both possible next pairs are loaded
while you decide. New images are placed by binary search, so each one takes only a handful of
questions: about 60 in total for 20 images, and at most 10 for one more image in a folder of 1,000.
Stop whenever you like and carry on later, and take back a mistake with `Backspace`.

### A closer look

Zoom with the mouse wheel and drag to move around. Both images follow, so you always compare the
same spot. `Space` flips between the two in place, which makes small differences easy to see.

![Both images zoomed in on the same spot](docs/screenshots/zoom.jpg)

### One monitor or several

`F11` fills the screen with just the images. With two or more monitors, `F` puts one image on each,
and the keys work from either screen. `S` changes which monitors are used, and which image goes
where.

![Two monitors, each filled with one image of the pair](docs/screenshots/dual-monitor.jpg)

### Two rankings from the same votes

- **Strict order** is exact. It's built only from your answers, and it shows which images have a
  confirmed position (green) and which are still waiting (amber).
- **Rating order** is an Elo rating, like in chess. It ranks every image from the first vote on,
  and copes with the odd contradictory answer.

Click a name in either one to browse the images in that order. Once everything is placed, **Keep
refining ratings** offers the closest-rated pairs you haven't compared yet.

### Reuse an order

Already sorted some of these images in another folder? Import that order instead of starting
again. It works for a smaller selection, a bigger collection, or a half-sorted folder, and you're
only asked what the other folder can't already answer.

Images are matched by content, so renamed copies are recognised, and different pictures that
share a filename aren't mixed up. If the folder already has votes, you're asked before merging,
and your existing votes always win.

![The import dialog: 14 of this folder's 15 images match, 2 under a different filename](docs/screenshots/import.png)

### Goals

Set yourself a number of ratings to do. Progress shows in every view, full screen included, and
you get a small celebration when you make it.

![A "Goal reached: 25 ratings!" banner above the comparison](docs/screenshots/goal.jpg)

### Copy the best

Copy a folder's best images somewhere else, with their rank in front of the filename.

## Keyboard shortcuts

| Key | Action |
|---|---|
| `1` / `2` | Choose the first or second image |
| `Backspace` | Undo the last choice |
| `Space` | Flip between the two images |
| `F` | Use two monitors, or full screen if there's only one |
| `S` | Change which monitors show which image |
| `F11` | Full screen on one monitor |
| `←` / `→` | Previous or next image, when browsing a ranking |
| `Esc` | Back to side by side, then out of full screen |

JPEG, PNG, GIF, WebP, and BMP files directly inside the folder are included; subfolders aren't.

## Web version

The original version runs as a local web server, and has the same rankings, goals, importing, and
two-monitor mode in the browser. It keeps its own votes, which the native app copies the first time
it starts.

![The web version, with two landscapes side by side](docs/screenshots/web.jpg)

It also needs [Node.js](https://nodejs.org) 22.22 or newer:

```
cp .env.example .env
npm install
npm run build
cargo run --release -- key:generate
cargo run --release -- migrate
cargo run --release
```

Open <http://127.0.0.1:8000> and paste the path of a folder.

> [!WARNING]
> There are no user accounts, and the web version can show images from any folder it can read. Run
> it on your own computer, and don't expose it to a network.

It has two commands as well. Copy a folder's best images, or apply one folder's order to another:

```
cargo run --release -- images:copy-top 50 "C:\Pictures\Landscapes" "C:\Pictures\Best"
cargo run --release -- images:apply-order "C:\Pictures\Landscapes" "C:\Pictures\Wallpapers"
```

## Development

The native app is in `native/`, a separate Cargo project built with [egui](https://www.egui.rs).
The web version is everything else: [Laravel for Rust](https://laravel.com/rust/docs), SQLite, Vue 3,
and Tailwind CSS. Both use the same ranking code.

```
cargo test      # in native/ for the native app, or here for the web version
npm test        # the web version's frontend tests
npm run dev     # the web version, reloading on changes
```

`cargo run` in `native/` opens the same votes as the installed app. Give it another database to
leave those alone: `cargo run -- test.sqlite`.

[AGENTS.md](AGENTS.md) explains how it all works inside.

## License

[MIT](LICENSE.md)
