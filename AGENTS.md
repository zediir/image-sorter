# Image Sorter

A Windows desktop app for ranking images by repeatedly asking "which of these two is better", built
with egui. You register **folders** by path, anywhere on disk; every vote and ranking is scoped per
folder.

Two independent rankings come from the same votes, and the UI toggles between them:
- **Strict order** (`src/ranking/strict.rs`): exact and deterministic, built from direct
  comparisons by binary insertion. Drives which pair is asked next.
- **Rating order** (`src/ranking/estimate.rs`): each image's most likely position, given all votes.
  Tolerates contradictory votes and always gives a complete ranking.

## Commands

```
cargo run -- test.sqlite    # without a path it opens the user's real votes: don't test on those
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt
.\install.ps1               # build, then install or update for the current user
```

To release a version, set it in `Cargo.toml`, commit, and push a matching tag (`v1.0.0`).
`.github/workflows/release.yml` builds the download, including the licenses of all libraries
(`about.toml`, `about.hbs`). A library with a license that isn't listed there fails the release.

## Structure

egui redraws everything from the current state each frame, so there is nothing to keep in sync.

- `app.rs`: draws the windows, and turns clicks and keys into `Action`s, which `App::act` applies.
- `dialogs.rs`: the same for the dialogs. The voting keys are off while one is open.
- `session.rs`: one open folder, with its votes, rankings, and current pair.
- `store.rs`: the SQLite database.
- `ranking/`: the algorithms, as pure functions over filenames and votes.
- `import.rs`, `image_matching.rs`: taking over another folder's order.
- `images.rs`, `thumbnails.rs`: loading images on background threads.
- `view.rs`: the zoom and pan both images share.
- `monitors.rs`: which monitors can show a pair. Pure, so any setup can be tested.
- `slideshow.rs`: which images go on the monitors next, as pure functions, and starting the tray application.
- `tray.rs`, `wallpaper.rs`: the tray application that shows a slideshow, and its Windows calls.
- `goal.rs`, `export.rs`: rating goals, and copying the best images.

## Things to know

- **Preloading**: `Session::possible_next_pairs` works out the pair that would follow each answer, so
  both are loaded before the user votes. A vote is ignored until both images are on screen.
- **Image sizes**: a `Picture` keeps halved copies, and the one nearest to its size on screen is
  drawn, because graphics cards shrink large images badly.
- **Thumbnails** are saved in `%LOCALAPPDATA%\Image Sorter\thumbnails`, named after a hash of the
  image's path, size, and modification time. Only the visible ones are loaded.
- **Monitors** are counted from the left, not by the system's numbers. `Coverage::change_to` always
  leaves full screen before moving to another monitor, or Windows forgets the window's normal size.
  The window size isn't persisted for the same reason.
- **The slideshow** is the same program started with `--slideshow`, as a process of its own, so that
  no images stay loaded for it. The two only share the database: the tray application checks it every
  second for a new slideshow or a stopped one. It replaces Windows' own slideshow, which is reported to
  repeat some images and never show others in large folders.
- **Wallpapers**: `SetWallpaper` returns before Windows has read the image, so it can't report a bad one.
  Windows then goes back to the wallpaper before. Files too large for it get a smaller copy.
- **Folder contents** are read when a folder is opened and again when the window gets focus.

## Data

`%APPDATA%\Image Sorter\data\votes.sqlite`. `store.rs` creates missing tables on start. Changing an
existing table needs a migration, like `add_vote_kinds`.

- `image_folders`: canonical `path` (compared case-insensitively on Windows) and `label`.
- `image_folder_files`: its auto-increment id records discovery order. Rows of deleted files stay,
  and are filtered out.
- `sort_orders`: the votes. `is_greater` means "filename1 is better". Unique per folder and direction.
  `Store::record_vote` deletes and then inserts, so that a revised vote gets the newest id: undo
  deletes the highest one. `is_imported` votes are never undone. `is_recheck` votes double-check a placement.
  `is_replacement` votes place `filename1` again, and are always `is_recheck` too.
- `imported_ranks`: the orders imported from other folders.
- `goals`: a folder's rating goal. It counts the folder's own votes, or for a total
  (`is_total`) the strict order's comparisons, like the bar at the top. `baseline` is that count when the
  goal was set. The kind last chosen is remembered in eframe's storage.
  The row is deleted once the goal is reached.
- `slideshow`: the one slideshow, in a single row. It stays when stopped, so that the dialog can offer
  the same settings again. `id` goes up with every start, and `next` is the position in the deck to continue from.
- `slideshow_images`: its deck, in the order shown. Rewritten when a random one is reshuffled.

## Ranking algorithms (`src/ranking/`)

- `strict::sort(files, votes)` binary-inserts each file, **in the order given**, into a
  settled list, resolving each step from stored votes in either direction. The first step
  with no vote stops the pass and becomes `pending`. Files not reached are appended in
  processing order, so the result is reproducible. **It does no sorting of its own**:
  `Store::discovery_order` supplies the order. That order keeps every previously seen
  file in place and appends new files (alphabetized among themselves), so a new image is
  binary-searched against the whole settled list in `ceil(log2(n+1))` comparisons. Change
  processing order there, never in `strict`. `current_best_case` = attempted comparisons
  plus `ceil(log2(size+1))` for each file not yet started (computed by integer doubling).
  `placed()` returns everything before the pending candidate, or everything once done. The
  first file counts as placed even with zero votes.
- `recheck::correct` runs after every insertion pass. A file whose last 6 or more answers are the same,
  right after the opposite one, may be stuck against that pivot. It's compared with files 4, 16, 64...
  places beyond, and moves only if it passes the first two. Unanswered checks are asked before the next
  insertion, and their files count as placed. Pivots still come from the **uncorrected** order, so a
  move never makes the user vote on later files again. Check votes have `is_recheck` set, and the
  insertion ignores them. Imported and implied answers never cause a check.
- `estimate::estimate` keeps, per file, how likely each of 120 positions is. It starts from the strict
  order, then repeatedly works each file out from its votes and its opponents' likelihoods. `BLUR` and
  `SLIP` describe how consistent the user is; `BLUR` was fitted to held-out votes of a real folder.
  Much less consistent votes make `far_off` too optimistic. The order of the votes doesn't matter.
- `Estimate::questions` pairs the files most likely to be far off with the nearest one they haven't met.
  Each list is long enough to last until the next estimate.
- `placement` places one image again: 10 questions, each near the middle of where it can still be. Once a
  round is finished, `placement::current` leaves out the image's older votes, and only the estimate uses
  that. Nothing is deleted, since the strict order needs those votes. An unfinished round counts as
  ordinary votes, and is continued the next time.
- `Session::update_estimate` recalculates on a background thread, every 1 to 50 votes depending on how
  many there are, so the rating order can be a few votes behind. The pair on screen is never replaced.

## Importing an order from another folder

- **Matching** (`image_matching.rs`) is by content only: size, then BLAKE3 hash. A shared filename
  proves nothing, since cameras reuse names, and "Copy the best" renames its copies. Filenames only
  pair up identical copies; copies that still can't be told apart are skipped as `ambiguous`.
  `different` counts shared filenames whose content differs. Hashes are remembered in memory until a
  file changes.
- **Planning** (`transfer::plan`): the target's placed files keep their place at the front of the
  discovery order, then come the other shared files in the source's discovery order, then the rest.
  A lone first file is "placed" without a vote, so it isn't kept in front. Source votes are copied
  unless the target already answers that pair, directly or by implication, and pairs only the
  source's order answers are written as votes too.
- **Sorting afterwards** (`transfer::sort`): the source's order is also kept in `imported_ranks`,
  because later insertions ask pairs that couldn't be foreseen at import time. A step is answered by,
  in order: the folder's own votes, what those imply through the settled order, imported votes, then
  imported orders (oldest first). These answers are derived each time and never stored, so undoing a
  vote undoes what followed from it.
- **Merging**: a target that has votes is left untouched until the user agrees. Its votes always win.

## Testing

- `egui_kittest` runs the real interface without a window: see the tests in `app.rs`. It fails on
  characters that egui's own font lacks, so avoid symbols and emoji in labels.
- It has no monitors either: set `app.monitors` to pretend. Real two-monitor behavior has to be tried
  on real monitors.
- Starting a slideshow with `Store::in_memory()` launches nothing, so tests never touch the wallpaper.
- Folder tests use real temporary directories (`tempfile`) and `Store::in_memory()`.

## Known limitations

- Listings are flat: subfolders aren't included.
- Renaming or deleting an image orphans its votes silently.
- Color profiles are ignored, so wide-gamut photos look slightly different than in a browser.

## Conventions

- Write direct, idiomatic Rust: clear domain names, short functions, shallow structure. Comment only
  a non-obvious *why*.
- Match the patterns in the files next to the one being changed.
- Test behavior, not the framework.
