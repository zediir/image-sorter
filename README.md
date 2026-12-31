# Image Sorter

Rank a folder of images by answering one question over and over: **which of these two is
better?**

Point the app at any folder on your computer and it shows you two images at a time. Pick a
winner with a click or a key press, and your answers become a full ranking from best to worst.
It works out which pair to ask about next, so you never compare every image with every other
one.

![Two landscapes side by side, with thumbnails of the ranking so far on the right](docs/screenshots/main.jpg)

It's a small Windows app written in Rust. Your images are only read, never moved, changed, or
uploaded.

## Install

Download `Image-Sorter-Windows.zip` from the
[latest release](https://github.com/zediir/image-sorter/releases/latest), unpack it, and open
**Image Sorter**. Windows may warn that it's from an unknown publisher, because the app isn't signed:
choose **More info**, then **Run anyway**.

Add a folder, or drop one on the window, and start choosing. Your votes are saved as you go, in
`%APPDATA%\Image Sorter`.

To build it yourself instead, see [Development](#development).

## Features

### Fast comparisons

Press `1` or `2` to choose, and the next pair is already there: both possible next pairs are loaded
while you decide. New images are placed by binary search, so each one takes only a handful of
questions: about 60 in total for 20 images, and usually 10 for one more image in a folder of 1,000.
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

**Strict order** follows your answers one by one, and decides which pair to ask about next. It shows
which images have a place (green) and which are still waiting (amber).

<table><tr><td>
<details>
<summary>How the strict order is calculated</summary><br>

It's a binary insertion sort, with you as the comparison:

- Images are placed one at a time, in the order the app first saw them. Images added later come after
  those, so they never disturb what's already placed.
- Each one is compared with the middle image of the sorted list, then with the middle of the half that
  remains, and so on until one spot is left. With *n* images placed, that takes at most
  ⌈log₂(*n* + 1)⌉ questions.
- Only your answers are saved, not the order. The order is worked out again from them after every
  vote, which is why undo always works.

The weakness is that no answer is ever questioned: after one mistaken loss, an image can't get above
the one it lost to. So there's a second step for images that look stuck:

- An image is checked if its last six or more answers were all the same, right after the opposite one. By
  chance, six in a row happens about once in 64 times.
- It's compared with the images 4, 16, 64, and so on places further along. It has to pass the first two to
  move at all, and a binary search then finds its exact place.
- New images are still compared with the list as it was before such moves. Otherwise, every move would
  change the questions for later images, and you'd have to answer those again.

</details>
</td></tr></table>

**Rating order** is an estimate from all your answers together, so one odd answer that doesn't fit the
others hardly matters. It's the better one for picking your best images. Images without votes come last.

<table><tr><td>
<details>
<summary>How the rating order is calculated</summary><br>

It's a statistical model, related to the Bradley-Terry model for ranking by pairs. For every image, it keeps
how likely each of 120 positions is, from the best (0) to the worst (1).

It assumes that you're surer about big differences than small ones, and that you sometimes slip. The
chance that you pick an image at position *a* over one at position *b* is:

```
0.03 + 0.94 / (1 + e^((a - b) / 0.05))
```

So two images 5% of the list apart are about a 72/28 choice, and even the clearest one goes the wrong
way 3% of the time. The 0.05 comes from testing which value best predicted real votes that the model
hadn't seen.

1. The strict order is the first guess.
2. Each image's likely positions are worked out again from all its answers, and from how likely each
   position is for the images it was compared with.
3. The positions are evened out, so that every part of the list holds equally many images.
4. Steps 2 and 3 are repeated 60 times, moving halfway to the new result each time.
5. Images are sorted by their average position.

It doesn't matter in which order you voted. The calculation runs in the background, every 1 to 50 votes
depending on how many there are, so the list can be a few votes behind.

- **Keep refining ratings** picks the images most likely to be more than 10%, 5%, or 3% of the list away from
  their place, with the largest errors weighing most. Each is compared with a nearby image it hasn't met.
- **Place this again** asks ten questions, each near the middle of where the image can still be. After the
  tenth, the model leaves out the image's older votes.

</details>
</td></tr></table>

Click a thumbnail in either one to browse the images in that order, and drag the edge of the ranking
to fit more of them side by side. Each order remembers which image you had open.

### Fixing mistakes

Nobody answers hundreds of questions without contradicting themselves, so the app looks for images that
ended up in the wrong place:

- **While you sort**, an image that loses one comparison and then wins all the others may be stuck too
  low. It's compared with a few images further up, and moves if it wins. The same goes for images
  that may be too high.
- **Once everything is placed**, **Keep refining ratings** asks about the images that may be furthest from
  their place in the rating order. It shows about how many of those are left, and when it's good enough
  to stop.

![Refining: "About 5 images may be far from their place" above the next pair](docs/screenshots/refining.jpg)

If you spot one yourself, open it from the ranking and click **Place this again**. Ten new questions then
replace its old votes in the rating order, and you're shown where it went. The strict order stays as it
is. This needs at least ten images that it hasn't been compared with yet.

![The northern lights open at place 19 of 20, with a "Place this again" button below](docs/screenshots/place-again.jpg)

### Reuse an order

Already sorted some of these images in another folder? Import that order instead of starting
again. It works for a smaller selection, a bigger collection, or a half-sorted folder, and you're
only asked what the other folder can't already answer.

Images are matched by content, so renamed copies are recognised, and different pictures that
share a filename aren't mixed up. If the folder already has votes, you're asked before merging,
and your existing votes always win.

![The import dialog: 14 of this folder's 15 images match, 2 under a different filename](docs/screenshots/import.png)

### Goals

Set yourself a number of ratings to do, or, until every image is placed, a total
for the comparisons bar to reach. Progress shows in every view, full screen included, and
you get a small celebration when you make it. The goal is then cleared, ready for a new one.

![A "Goal reached: 25 ratings!" banner above the comparison](docs/screenshots/goal.jpg)

### Copy the best

Copy a folder's best images somewhere else, with their rank in front of the filename.

### A slideshow of the best

Press **Set as wallpaper…** to show a folder's best images on your desktop, with a different one on
each monitor.

![The slideshow dialog: the 10 best images in random order, 60 seconds each, one monitor at a time](docs/screenshots/slideshow.png)

- **How many**, and by which ranking.
- **Seconds per image**, from 5 up.
- **In order** or **Random**. Random is a shuffled deck: every image has its turn before any comes
  back, however many there are.
- **All at once** or **One at a time**. When the monitors take turns, every image still stays for the
  full time, so with 60 seconds and two monitors, one of them changes every 30 seconds.

The dialog remembers what you chose last. The slideshow keeps going when you close the app, and starts
again with Windows. Right-click its icon next to the clock to skip ahead, pause, or stop it:

![The icon's menu: Next, Pause, Open Image Sorter, Start with Windows, and Stop slideshow](docs/screenshots/slideshow-menu.png)

Your images aren't copied, so the slideshow passes over any you move or delete. Only for files over
16 MB, which Windows can refuse, there's one smaller temporary copy per monitor. Votes you cast later
don't change the slideshow until you start it again.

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

## Development

You need [Rust](https://rustup.rs) 1.99 or newer. To build the app, add it to your Start menu, or
update it after a change:

```
.\install.ps1
```

`.\install.ps1 -Uninstall` removes it again, but keeps your votes. If Windows says that running
scripts is disabled, use `powershell -ExecutionPolicy Bypass -File install.ps1`.

```
cargo test
cargo run -- test.sqlite    # with a database of its own, leaving your votes alone
```

The app is only tested on Windows, but it's built with [egui](https://www.egui.rs), so `cargo run`
should work on macOS and Linux too. [AGENTS.md](AGENTS.md) explains how it works inside.

## License

[MIT](LICENSE.md)
