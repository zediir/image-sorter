# Image Sorter

Rank a folder of images by answering one question over and over: **which of these two is
better?**

Point the app at any folder on your computer and it shows you two images at a time. Pick a
winner with a click or a key press, and your answers become a full ranking from best to worst.
It works out which pair to ask about next, so you never compare every image with every other
one.

![Two landscapes side by side, each with a "This one is better" button](docs/screenshots/compare.jpg)

It runs locally in your browser. Your images are only read, never moved, changed, or uploaded,
and your votes are kept in a SQLite file next to the app.

## Features

### Fast comparisons

Press `1` or `2` to choose, and the next pair is already there. New images are placed by binary
search, so each one takes only a handful of questions: about 60 in total for 20 images, and at
most 10 for one more image in a folder of 1,000. Stop whenever you like and carry on later, and
take back a mistake with **Cancel last choice**.

Click an image to see it full screen, flip between the two with the arrow keys, and vote
without leaving.

![One image of the pair shown full screen, with a "Choose this image" button](docs/screenshots/preview.jpg)

### Two rankings from the same votes

- **Strict order** is exact. It's built only from your answers, and it shows which images have a
  confirmed position and which are still waiting.
- **Rating order** is an Elo rating, like in chess. It ranks every image from the first vote on,
  and copes with the odd contradictory answer.

Switch between them at any time, or browse either one as a slideshow. Once everything is placed,
**Keep refining ratings** offers the closest-rated pairs you haven't compared yet.

![The ranking list, with placed images in green and unplaced ones in amber](docs/screenshots/ranking.png)

### Two monitors

Show one image on each screen, at full size. **Open second-monitor display** opens a second
window to drag across, and `1` and `2` work from either one. Press `f` in each window for full
screen.

![Two monitors, each filled with one image of the pair](docs/screenshots/dual-monitor.jpg)

### Reuse an order

Already sorted some of these images in another folder? Import that order instead of starting
again. It works for a smaller selection, a bigger collection, or a half-sorted folder, and you're
only asked what the other folder can't already answer.

Images are matched by content, so renamed copies are recognised, and different pictures that
share a filename aren't mixed up. If the folder already has votes, you're asked before merging,
and your existing votes always win.

![The import panel: 14 of this folder's 15 images match, 2 under a different filename](docs/screenshots/import.png)

### Goals

Set yourself a number of ratings to do. Progress shows in every view, full screen included, and
you get a small celebration when you make it.

![A "Goal reached: 25 ratings!" banner above the comparison](docs/screenshots/goal.jpg)

## Getting started

You need [Rust](https://rustup.rs) 1.99 or newer and [Node.js](https://nodejs.org) 22.22 or newer.

```
cp .env.example .env
npm install
npm run build
cargo run --release -- key:generate
cargo run --release -- migrate
cargo run --release
```

Open <http://127.0.0.1:8000>, paste the path of a folder, and start choosing. The first build
takes a few minutes.

JPEG, PNG, GIF, WebP, and BMP files directly inside the folder are included; subfolders aren't.

> [!WARNING]
> There are no user accounts, and the app can show images from any folder it can read. Run it on
> your own computer, and don't expose it to a network.

## Keyboard shortcuts

| Key | Action |
|---|---|
| `1` / `2` | Choose the first or second image |
| `Space` | Choose the image you're looking at, in the full-screen comparison |
| `←` / `→` | Previous or next image, in the full-screen comparison and the slideshow |
| `f` | Browser full screen, in two-monitor mode |
| `Esc` | Close the full-screen view |

## Commands

Copy a folder's best images somewhere else, numbered by rank:

```
cargo run --release -- images:copy-top 50 "C:\Pictures\Landscapes" "C:\Pictures\Best"
```

Apply one folder's order to another, the same as importing in the app:

```
cargo run --release -- images:apply-order "C:\Pictures\Landscapes" "C:\Pictures\Wallpapers"
```

Add `--help` to either one to see its options.

## Development

Built with [Laravel for Rust](https://laravel.com/rust/docs), SQLite, Vue 3, and Tailwind CSS.

```
npm run dev     # server and Vite, both reloading on changes
cargo test      # Rust tests
npm test        # frontend tests
```

[AGENTS.md](AGENTS.md) explains how the app works inside.

## License

[MIT](LICENSE.md)
