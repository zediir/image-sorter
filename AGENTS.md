# image-sorter

A personal app for ranking images by repeatedly asking "which of these two is better".
There are two versions: the **native app** in `native/` (egui, Windows) is the main one, and the
original **web version** is the rest of this repository, built with Laravel for Rust
(`laravel-rust` 0.6.x, beta) and a Vue 3 frontend. Except for "Native app", everything below
describes the web version; the ranking and import rules are the same in both.

You register one or more **folders** by absolute filesystem path, anywhere on disk. Every
comparison, vote, and ranking is scoped per folder. Single-user, no auth: a local tool (see
"Known limitations").

Two independent rankings come from the same vote history, and the UI toggles between them:
- **Strict order** (`src/ranking/strict.rs`): exact and deterministic, built from direct
  comparisons by binary insertion. Drives which pair is asked next.
- **Rating order** (`src/ranking/elo.rs`): Elo, replaying every vote. Tolerates
  contradictory votes and always gives a complete ranking.

## Stack

Laravel for Rust (Axum/Tokio underneath) with SQLite (`database-sqlite` feature,
`storage/app/database.sqlite`), MiniJinja views (`resources/views/*.html`), Vue 3 +
Tailwind v4 built by Vite with `laravel-vite-plugin` (the Rust `vite()` template helper
reads the same `public/build/manifest.json` / `public/hot`), axios for the JSON calls,
Vitest + `@vue/test-utils` for frontend tests. No Inertia: two server-rendered shells,
each mounting one Vue root.

Sessions use the `cookie` driver, the cache the `memory` store, the queue `sync`, so the
database holds only the app's own four tables.

## Development

```
laravel migrate                 # or: cargo run -- migrate
npm run dev                     # cargo run (nodemon-restarted) + Vite dev server
cargo run                       # server only, at http://127.0.0.1:8000
npm run build                   # writes public/build/, needed when Vite isn't running
cargo test                      # Rust tests
npm test                        # Vitest
laravel images:copy-top {count} {from} {to} [--order=rating|strict]
laravel images:apply-order {from} {to} [--order=strict|rating] [--merge]
```

## Routes (`src/routes/web.rs`)

| Method | URI | Handler |
|---|---|---|
| GET | `/` | `folders::index`: folder picker |
| POST | `/folders` | `folders::store`: register a folder |
| GET | `/folders/{image_folder}` | `folders::show`: comparison UI |
| POST | `/folders/{image_folder}/sort-order` | `votes::store`: record a vote |
| POST | `/folders/{image_folder}/refine-order` | `refinement_votes::store`: optional Elo-refinement vote |
| POST | `/folders/{image_folder}/cancel` | `vote_cancellations::store`: undo the last vote |
| GET | `/folders/{image_folder}/order-imports` | `order_imports::index`: folders to import from |
| GET | `/folders/{image_folder}/order-imports/{source}` | `order_imports::show`: match counts for one of them |
| GET | `/folders/{image_folder}/order-imports/{source}/progress` | `order_import_progress::show`: how far that comparison is |
| POST | `/folders/{image_folder}/order-imports` | `order_imports::store`: import its order |
| GET | `/folders/{image_folder}/image/{filename}` | `images::show`: stream a file |

`{image_folder}` is route model binding to `ImageFolder` (the parameter must be named after
the model in snake case). All
routes are in the `web` group, so POSTs need CSRF. Both views render
`<meta name="csrf-token" content="{{ csrf_token() }}">`, and `resources/js/bootstrap.js`
sends it as `X-CSRF-TOKEN`. Axios's default `Accept` header makes validation failures come
back as `422` JSON (`{message, errors: {field: [..]}}`), which `FolderPicker.vue` reads.

Image URLs are built by `actions::folder_state::image_url` as relative paths with the
filename percent-encoded. `ImageFolder::image_path` resolves the filename against the
folder's canonical path and returns 404 unless the result is an existing image file
*directly* inside it (this guards against `..`, encoded separators, and symlinks).

## Pages and data flow

The `folders.index` and `sort` views each embed base64 JSON in a `data-*` attribute
(`folders::embed`), which `resources/js/app.js` decodes with `JSON.parse(atob(...))`. After
mount, every action goes through axios, and each response replaces the Vue state.

`actions::folder_state::current(&ImageFolder)` is the single source of truth for the state
JSON (`FolderState`, serialized as camelCase). It lists the folder's images, re-orders them
with `ImageFolder::discovery_order`, fetches the votes once, and runs `transfer::sort`
(`strict::sort` plus any imported order),
`elo::ratings`, and `elo::rank`. Once nothing is pending, it also runs
`elo::next_refinement_pair`. `totalSorted` is a diagnostic: the common-prefix length against
the previous call, cached under `lastSort:{id}`. It is deliberately not shown in the UI.

Fields: `file1`, `file2`, `file1Url`, `file2Url`, `exitSorting` (true = a comparison is
pending), `totalSorted`, `comparisons`, `currentBestCase`, `remaining`, `sorted`,
`sortedUrls`, `eloRanked`, `eloRankedUrls`, `placedFilenames`, `refinementFile1/2`,
`refinementFile1Url/2Url`, `voteCount` (votes cast in this folder, leaving out imported ones).

Votes are guarded: the submitted pair must equal the currently pending pair (or the
suggested refinement pair). Otherwise the fresh state comes back with `409`, which the
frontend applies silently. `ImageFolder::record_vote` deletes and then creates (it never
upserts) so a revised vote gets the newest id. This matters because the Elo replay runs in
id order and cancel deletes the highest id.

## Core algorithms (`src/ranking/`)

These are pure functions over `&[String]` files and `&[Vote]`, unit-tested without the app.

- `strict::sort(files, votes)` binary-inserts each file, **in the order given**, into a
  settled list, resolving each step from stored votes in either direction. The first step
  with no vote stops the pass and becomes `pending`. Files not reached are appended in
  processing order, so the result is reproducible. **It does no sorting of its own**:
  `ImageFolder::discovery_order` supplies the order. That order keeps every previously seen
  file in place and appends new files (alphabetized among themselves), so a new image is
  binary-searched against the whole settled list in `ceil(log2(n+1))` comparisons. Change
  processing order there, never in `strict`. `current_best_case` = attempted comparisons
  plus `ceil(log2(size+1))` for each file not yet started (computed by integer doubling).
  `placed()` returns everything before the pending candidate, or everything once done. The
  first file counts as placed even with zero votes.
- `elo::ratings` starts every file at 1500 and replays the votes (K = 32). Votes naming
  missing files are skipped. `elo::rank` sorts by rating, descending, breaking ties on
  filename.
- `elo::next_refinement_pair` returns the adjacent-by-rank pair with the smallest rating gap
  that hasn't been voted on directly in either direction. It keeps scanning past voted pairs
  to find the true smallest remaining gap. It returns `None` once every neighbor pair has
  been voted on.

## Importing an order from another folder

`actions::order_import::run(target, source, order, merge)` gives a folder what another folder
knows about the images they share. The console command and `order_imports::store` both call it.

- **Matching** (`actions::image_matching`): by content only (size, then BLAKE3 hash). A shared
  filename proves nothing, since cameras reuse names, and `images:copy-top` renames its copies.
  Filenames only pair up identical copies; copies that still can't be told apart are skipped
  and counted as `ambiguous`. `different` counts shared filenames whose content differs, so an
  image edited or re-saved in one folder doesn't match. Hashes are remembered in memory until a
  file's size or modification time changes, so the import doesn't re-read what its preview read.
- **Progress**: `order_import` lists each running comparison in memory, counted in bytes.
  `OrderImport.vue` polls `GET .../order-imports/{source}/progress` (`{percent}`, `null` when
  nothing is running or the total isn't known yet), and the console command shows a bar. The
  comparing routes opt out of the framework's 30-second request limit (`Timeout::none()`).
- **Planning** (`ranking::transfer::plan`, pure): the target's placed files keep their place at
  the front of the discovery order, then come the other shared files in the source's discovery
  order, then the rest. A lone first file is "placed" without a vote, so it isn't kept in front.
  Source votes are copied unless the target already answers that pair, directly or by
  implication, and pairs only the source's order answers are written as votes too.
- **Sorting afterwards** (`ranking::transfer::sort`): the source's order is also kept in
  `imported_ranks`, because once the target has files of its own, later insertions ask pairs
  that couldn't be foreseen at import time. A step is answered by, in order: the folder's own
  votes, what those imply through the settled order, imported votes, then imported orders
  (oldest first). These answers are derived on every request and never stored, so cancelling a
  vote undoes what followed from it. A folder without imports runs plain `strict::sort`.
- **Merging**: without `merge`, a target that has votes is left untouched and the endpoint
  answers `409 {needsMerge: true, preview}`. Unlike the vote routes' `409`, that body isn't a
  `FolderState`; `OrderImport.vue` turns it into a question. Existing votes always win.
- A successful import answers with the `FolderState` plus an `import` summary.

## Data model (`src/models/`, `database/migrations/`)

- `image_folders`: `path` and `label`. `path` is unique and canonicalized with
  `dunce::canonicalize`, so `C:\foo`, `C:/foo`, and `C:\foo\` all match, and the `\\?\`
  prefix is dropped. `label` is the last path component. `ImageFolder::find_by_path`
  compares paths case-insensitively on Windows. The model also owns `IMAGE_EXTENSIONS`
  (jpg, jpeg, png, gif, webp, bmp), `list_image_filenames` (flat and sorted),
  `discovery_order`, and the vote helpers.
- `image_folder_files`: bookkeeping only. Its auto-increment id records discovery order.
  Rows for deleted files stay in the table and are filtered out.
- `sort_orders`: `image_folder_id` (cascade on delete), `filename1`, `filename2`, and
  `is_greater` ("filename1 is better"), unique per folder and direction. The same pair may
  exist in different folders. Rows aren't normalized across direction, because the strict
  sort only asks about a pair once, in a fixed direction. `is_imported` marks votes that came
  from another folder: `ImageFolder::votes` returns them first, so Elo replays them before the
  folder's own votes, and `cancel_last_vote` skips them.
- `imported_ranks`: the orders imported from other folders (`import_number`, `filename`,
  `rank`), cascade on delete.

Migrations are forward-only and compiled into the binary.

## Testing notes

- Folder listings read the real filesystem, so feature tests use `tests/support::TempDir`
  (a real temp directory, removed on drop) rather than a storage fake.
- `tests/support::page_state` reads the state the way the browser does: it fetches the sort
  page and decodes `data-initial-state`, un-escaping MiniJinja's `&#x2f;`.
- Each test runs in a rolled-back transaction on its own copy of the database, so never
  assert fixed ids. The `memory` cache is per test app, so `lastSort` can't leak between
  tests.

**Components with a `document`-level listener must be unmounted between tests.**
`SortApp.vue` and `RankingSlideshow.vue` each add a `keydown` listener to `document`
in `onMounted`. `@vue/test-utils` does not
auto-unmount between tests, so a still-mounted instance from an earlier test also
reacts to a `keydown` dispatched by a later one. `SortApp.test.js` and
`RankingSlideshow.test.js` both track the last-mounted wrapper in a module-level
variable and call `.unmount()` on it in `afterEach` — copy this pattern for any new
component that binds to `document`/`window` rather than its own root element.

**`localStorage`, `sessionStorage` and `BroadcastChannel` are also shared jsdom globals across the
whole test file**, the same category of gotcha as the `document` listener one above.
`SortApp.test.js`'s dual-monitor mode tests clear `sessionStorage` in `afterEach` so
one test's persisted dual-mode state can't leak into the next test's fresh mount.
Separately, `channelTick()` (a 10ms real `setTimeout`, not a bare `setTimeout(resolve,
0)`) is used for every BroadcastChannel round-trip wait in that file — delivery isn't
tied to the Promise microtask queue, so a 0ms wait was observed to occasionally
resolve before a message had actually arrived under system load, causing rare
flaky failures.

**jsdom doesn't define `Element.prototype.requestFullscreen` at all**, so
`enterFullscreen()`'s `typeof document.documentElement.requestFullscreen !==
'function'` guard is normally what makes it a no-op under test. `SortApp.test.js`'s
fullscreen tests assign `document.documentElement.requestFullscreen =
vi.fn().mockResolvedValue(undefined)` directly (a plain method assignment works here,
unlike `document.fullscreenElement` which is a getter-only property jsdom doesn't
define at all) before dispatching the `f`/`F` keydown, and `delete` it again
afterward since it's a real property on a shared jsdom node that would otherwise leak
into later tests.

## Native app (`native/`)

A desktop app built with egui, as its own Cargo workspace: run cargo from inside `native/`. CI tests
it on Windows; the root `cargo test` doesn't cover it.

- **Shared code**: `main.rs` compiles the web version's `src/ranking/` and
  `src/actions/image_matching.rs` directly (`#[path]`), so keep both free of Laravel types.
  `store.rs` repeats the `ImageFolder` and import rules on the same tables with rusqlite; a change to
  those rules, or a migration, has to be made in both. `goals` is its own table.
- **Data**: `%APPDATA%\Image Sorter\data\votes.sqlite`, which starts as a copy of the web version's
  `storage/app/database.sqlite` if there is one. Votes aren't synced between the two. `cargo run` uses
  the same file as the installed app; give another database path as the first argument when testing.
- **`native/install.ps1`** builds it and installs it for the current user, or updates it.
- **Structure**: egui redraws everything from the current state each frame. `app.rs` draws the
  windows and turns clicks and keys into `Action`s, which `App::act` applies; `dialogs.rs` does the
  same for the dialogs, during which the voting keys are off. `session.rs` is one open folder,
  `images.rs` loads images on threads, `view.rs` is the zoom and pan both images share.
- **Preloading**: `Session::possible_next_pairs` works out the pair that would follow each answer, so
  both are loaded before the user votes.
- **Image sizes**: each image is kept with halved copies (`images::Decoded`), and the one nearest to
  its size on screen is drawn, because graphics cards shrink large images badly.
- **Monitors** (`monitors.rs`, pure): monitors are counted from the left, not by the system's numbers.
  `Coverage::change_to` always leaves full screen before moving to another monitor, or Windows
  forgets the window's normal size. The window size isn't persisted for the same reason.
- **Testing**: `egui_kittest` runs the real interface without a window, and fails on characters that
  egui's own font lacks, so avoid symbols and emoji in labels. It has no monitors: set
  `app.monitors` to pretend.

## Known limitations (current, not bugs to "fix" reflexively)

- No auth or rate limiting. `POST /folders` registers, and the image route streams from,
  **any directory the server process can read**.
- Listings are flat and non-recursive.
- Renaming or deleting an image orphans its votes silently. The Elo ranking skips them.
- Registering an empty folder gives a page that permanently says "Sorting done".
- Deleting an `image_folders` row (there's no UI for it) cascades to its votes and files.
- Laravel for Rust is a 0.x beta, and releases before 1.0 may break APIs.

## Frontend components (`resources/js/components/`) and composables (`resources/js/composables/`)

Most of `SortApp.vue`'s non-template logic is split into composables it calls from
its own `<script setup>` — plain functions that own state/behavior rather than
markup, called once per `SortApp.vue` instance so their `onMounted`/`onUnmounted`
hooks share that instance's lifecycle:

- **`useFullscreen.js`** — a thin wrapper around the browser's real Fullscreen API
  (`isFullscreen`, `setFullscreen()`, `toggleFullscreen()`); no app-specific
  knowledge, used by both the controller and display window.
- **`useDualMonitor.js`** — the whole BroadcastChannel protocol described under
  "Dual-monitor mode" below: controller/display-window roles, `sessionStorage`
  persistence across a refresh, the ping/pong liveness check, and relaying
  votes/state/fullscreen requests between the two windows.
- **`useRatingGoal.js`** — the per-folder rating goal: progress is `state.voteCount` minus the
  count when the goal was set. `localStorage` (`image-sorter-goal-{folder.id}`) keeps
  `{target, baseline, reached}` until the goal is cleared. `applyState()` calls
  `updateGoal()`, which re-reads storage (another tab may have changed the goal), lowers the
  baseline if older votes were cancelled, and celebrates at most once per goal: `reached` is
  saved first and never unset. A page load never lowers the baseline, because a page restored
  from the browser cache can carry an outdated `voteCount`.
- **`useComparisonPreview.js`** — the Strict/Rating ranking toggle, the full-ranking
  slideshow, and the comparison-preview overlay, including the "slot 1 must look
  different" swap logic described below.

Each composable's return values are destructured into `SortApp.vue`'s `<script
setup>` and used in its template exactly as if they were local refs/functions — the
behavioral descriptions throughout this section still apply verbatim; only *where
the code lives* has moved. `SortApp.vue` itself keeps the core voting state machine
(`state`, `choose()`, `applyState()`, `withRequest()`, the per-image load-gating
flags) and the handful of things that genuinely need to reach into more than one
composable (`handleKeydown`, `requestBothFullscreen`).

- **`FolderPicker.vue`** — the `/` page. Lists folders as plain links (full page
  nav, no client router to hand off to); the add-folder form POSTs to `/folders` and
  does `window.location.href` on success, or shows the server's validation message
  inline on failure.
- **`SortApp.vue`** — the `/folders/{folder}` page. Owns the reactive `state`
  (initialized from the embedded JSON, then replaced wholesale by
  `Object.assign(state, data)` after every API response), plus `loading` and
  `error`. `previewIndex` (`null | 0 | 1`, see below), `rankingMode`
  (`'deterministic' | 'elo'`), and `slideshowOpen` live in `useComparisonPreview.js`
  (see above) and are destructured into this component's scope. A 409 response from
  `saveOrder` (stale pending pair — e.g. two tabs) is treated as success: the
  returned fresh state is applied silently, not shown as an error, since it's a
  benign self-healing race — `applyState()` is the one place both the success and
  409 paths funnel through; it also calls `useComparisonPreview.js`'s
  `notifyVoteApplied()`, which closes the comparison preview if the response says
  nothing's pending anymore (`!state.exitSorting`), so the preview never gets stuck
  showing null images.
  Keyboard shortcuts: `1`/`2` choose file1/file2 — this **still works while the
  comparison preview is open** (see `RankingSlideshow` below for why), but not while
  browsing the full ranking slideshow (arbitrary images, not a pair) or while
  `event.target` is an `INPUT`/`TEXTAREA`/`SELECT`. Renders, top to bottom: a progress bar
  (`comparisons / currentBestCase`, 100% when `currentBestCase` is 0 to avoid
  divide-by-zero), the header (folder label, back link, a "Placed: {{
  placedFilenames.size }} / {{ state.sorted.length }}" stat, "Cancel last choice"), the
  two `ImageCompareCard`s (or "Sorting done" plus the refinement UI below), a
  Strict/Rating toggle, a "View slideshow" button, a placed/not-placed color legend,
  then the ranking `<ol>` itself (`max-h-96 overflow-y-auto`). Each ranking link is
  colored via one computed `placedFilenames` `Set` built from `state.placedFilenames`
  — the same set colors both the Strict and Rating lists, since placement is a file
  property, not a view property. The header stat reuses this same `Set` (`.size`)
  rather than `state.totalSorted` — the latter measures something else entirely (see
  its entry in the state JSON shape above) and was previously shown here as "Sorted:
  N", which read as "N images done" but didn't mean that.
  **"Keep refining ratings"**: once `!state.exitSorting`, a `refiningRatings` ref
  (default `false`) gates a second, independent pair of `ImageCompareCard`s bound to
  `state.refinementFile1/2` (not `file1/2`) whose `@select` calls `chooseRefinement()`,
  posting to `/folders/{folder}/refine-order` instead of `/sort-order` — see
  `elo::next_refinement_pair` above for how that pair is chosen. Reuses
  `withRequest()`/`applyState()` exactly like a normal vote (so a 409 self-heals the
  same way, and dual-monitor mode's `broadcastState()` fires the same way, though
  nothing currently consumes refinement fields on the display side). The `1`/`2`
  hotkeys route to `chooseRefinement()` instead of `choose()`/`voteOrBroadcast()`
  whenever `!state.exitSorting && refiningRatings.value` — `handleKeydown` checks
  `state.exitSorting` first specifically so the two modes' hotkeys can never fire
  simultaneously. The "Keep refining ratings" button is disabled (with an explanatory
  line below it) whenever `state.refinementFile1` is null; if it goes null *while
  already refining* (every close pair got exhausted mid-session), the compare cards
  are replaced with that same explanatory message rather than disappearing outright.
- **`OrderImport.vue`** — the "Import order from another folder…" control on the sort page,
  available whether or not the folder has votes. Lists the other folders, shows the match
  counts for the chosen one, and imports; a `409` with `needsMerge` becomes the merge
  question. Emits `imported` (the new state, passed to `applyState()`) and `busy` (which
  drives `SortApp`'s `loading`, so no vote is cast mid-import).
- **`GoalControl.vue`** — set, change, or clear the rating goal on the sort page. "Change"
  keeps the progress; "Another N" and "New goal" (once reached) count from now. Its field
  blurs on submit, since the `1`/`2` hotkeys are ignored while an input has focus.
- **`GoalOverlay.vue`** — the "Goal reached" banner in every view, plus a dim progress label
  in the full-screen ones (comparison preview, controller fullscreen, display window).
  `SortApp` renders it beside those views, above their `z-50`, so it survives the preview's
  remount after each vote. It must stay `pointer-events-none`, with nothing focusable and no
  key listener, so it never gets in the way of voting.
- **`ImageCompareCard.vue`** — one image (click emits `preview`) + a "This one is
  better" button (emits `select`; shows a `(1)`/`(2)` hint if a `hotkey` prop is
  passed — purely a label, the actual key handling lives in `SortApp`). Image capped
  at `max-h-[75vh]` (viewport-relative, scales on large/4K screens).
- **`RankingSlideshow.vue`** — a full-screen, navigable image browser used in **two**
  places in `SortApp.vue` (both are just different `images` arrays passed to the same
  component — there's no separate single-image lightbox anymore):
  1. Opened by "View slideshow": browses the whole currently-toggled ranking.
  2. Opened by clicking either comparison image (`openPreview(0)`/`openPreview(1)`):
     browses just that pair, with `selectable` and `:disabled="loading"` set. This is
     the **comparison preview** — voting from inside it works three ways, all
     ultimately calling `choose()` in `SortApp`: the `1`/`2` app-level hotkeys
     (always vote for the actual file1/file2, regardless of which is currently
     displayed — position-based, matching the hints on the compact cards); the
     component's own Space bar or "Choose this image" button, which vote for
     *whichever file is currently displayed* — `select` emits the *display* index
     (0 or 1), and `SortApp.chooseFromPreview()` looks up `previewImages.value[i]`'s
     filename and compares it to `state.file1` to decide `isGreater`, rather than
     assuming index 0 means file1 (see the swap behavior below for why that
     assumption would be wrong).

     **Auto-advance and the "slot 1 must look different" rule.** After a vote,
     `SortApp` doesn't just leave the preview showing whatever it already was:
     the strict sort's in-progress candidate (the next file1) commonly persists
     unchanged across a request — it just gets compared against a new pivot —
     regardless of which side of the vote it was on. Left alone, slot 0 ("image 1")
     could easily end up showing the *exact same file* the user just looked at and
     chose, making it look like the click didn't register. `SortApp.applyState()`
     checks for exactly this: if the new `state.file1` equals `lastChosenFilename`
     (captured in `choose()` right before the request fires, from the *old*
     `state.file1`/`file2`), it sets `previewSwapped = true`, which makes the
     `previewImages` computed return `[file2, file1]` instead of `[file1, file2]` —
     so slot 0 always ends up holding whichever file is *guaranteed different* from
     what was just chosen, i.e. "image 1" means "the fresh one", never a specific
     backend field. `previewIndex` is also forced back to `0` and a `previewGeneration`
     counter is bumped, passed as RankingSlideshow's `:key` — **this forces a full
     remount**, which is necessary because `RankingSlideshow`'s internal `index` ref
     only reads `startIndex` once at mount and otherwise tracks the user's own
     arrow-key/click navigation; without the remount, re-setting `previewIndex` to a
     value it already held (e.g. the user had wandered to index 1 via arrow keys,
     while the parent's own `previewIndex` was still sitting at its initial `0`)
     wouldn't actually move the displayed slide. If the vote finishes the sort
     instead, `applyState()` closes the preview rather than showing null images.
     `openPreview()`/`closePreview()` reset `previewSwapped` to `false` so a freshly
     opened preview always starts in the natural file1/file2 order.

  Props: `images` (`[{url, filename}]`), `startIndex` (default `0`), `selectable`
  (default `false` — shows the "Choose this image" button and enables Space; the
  full-ranking use leaves this off, since there's no single "the pair" to vote on),
  `disabled` (default `false` — disables the choose button/Space while a request is
  in flight). Emits `close` and, only when `selectable`, `select` (current index).
  Navigation: two invisible buttons each cover half the overlay's width
  (`aria-label="Previous/Next image"`); the image itself has `pointer-events-none` so
  clicks pass through to whichever half is underneath — meaning clicking anywhere on
  the left/right side of the image works, not just beside it. `‹`/`›` hint glyphs
  (hidden at the ends — no wraparound). `ArrowLeft`/`ArrowRight` mirror the two
  buttons; `Escape`/× always closes. Position shown top-center as
  `{index+1} / {total}` (the "sort number" from the original ask); filename (and the
  choose button, when selectable) shown below the image. Custom CSS overlay
  (`position: fixed`), not the browser Fullscreen API — that needs a user gesture per
  call and isn't testable under jsdom.

### Dual-monitor mode

Lets a two-monitor setup show file1 in one window and file2 in another, synced via
the browser's `BroadcastChannel` API (`image-sorter-folder-{id}`) — same-origin,
same-browser only, no server/websocket component, since both windows are always the
same local machine. Entirely client-side: no route, controller, or backend change.
Implemented in `useDualMonitor.js` (the BroadcastChannel protocol, session-storage
persistence, and ping/pong) and `useFullscreen.js` (the raw Fullscreen API wrapper
behind the fullscreen bits below) — see "Frontend components ... and composables"
above; `SortApp.vue` calls both and wires their return values into its own
voting/preview/keydown handling.

- **Controller window** — the normal `/folders/{folder}` page, unchanged mechanically
  (it still owns `state` and is the only one that ever calls `axios`). `SortApp.vue`'s
  `applyState()` calls `broadcastState()` at the top, unconditionally, posting a
  `{ type: 'state', file1, file2, file1Url, file2Url, exitSorting }` message every time
  state changes — cheap to always send, and it's the only way a display window (which
  may attach after the fact) finds out about a vote.
- **Display window** — opened by the "Open second-monitor display" button
  (`openDisplayWindow()`), which does `window.open` on the same route with `?monitor=2`
  appended, using a fixed window name (`image-sorter-display-{id}`) so re-clicking
  refocuses the existing window instead of spawning duplicates. `isDisplayWindow`
  (`new URLSearchParams(window.location.search).get('monitor') === '2'`, read once at
  setup — not reactive, a window doesn't change role mid-life) switches the whole
  template to a bare fullscreen `<img>` of `state.file2Url` (or a "Waiting for the next
  pair…" message once nothing's pending) — no header, no ranking list, no controls.
  Both windows mount from the *same* server-embedded initial state, so a display window
  opened fresh already shows roughly the right thing; on `mount` it additionally posts
  `{ type: 'request-state' }` so the controller replies with its authoritative current
  pair in case a vote happened between the two page loads.
- **Voting from either window**: both keep the same `1`/`2` `document` keydown
  listener, routed through `voteOrBroadcast()` instead of calling `choose()` directly —
  the controller still calls `choose()` as before; the display window instead posts
  `{ type: 'choose', isGreater }`, which only the controller acts on (`handleChannelMessage`),
  voting exactly as if `1`/`2` had been pressed there. This is why hotkeys are
  positional rather than "which image is this" — `1` always means file1 (shown on the
  controller), `2` always means file2 (shown on the display window), regardless of
  which of the two windows currently has OS focus.
- **The rating goal** travels in its own message, `{ type: 'goal', goal: {target, done,
  reached} | null, celebrate }`, sent after every applied state or goal change and in reply to
  `request-state`/`pong`. The display window only shows it and never reads the stored goal.
  `celebrate` is true only as the goal is reached, so a display window opened later doesn't
  replay the banner.
- **`dualModeActive`** (controller-only) flips to `true` the moment a `request-state`
  or `choose` message arrives (i.e., some display window is known to exist), which
  hides the controller's own redundant file2 card in favor of a single enlarged file1
  card — the point of the feature is one image per monitor, not one monitor showing
  both. `exitDualMode()` flips it back without needing to close the actual display
  window (which keeps mirroring file2 harmlessly either way).
- **`displayWindowConnected`** is a separate controller-only flag from `dualModeActive`
  — it's set alongside it on `request-state`/`choose`, but `exitDualMode()` deliberately
  leaves it `true` (only `dualModeActive` goes back to `false`). Together the two flags
  drive a single three-way header button, in priority order: **`dualModeActive`** →
  "Exit dual-monitor mode" (`exitDualMode()`); else **`displayWindowConnected`** →
  "Resume dual-monitor mode" (`resumeDualMode()`, which only flips `dualModeActive`
  back on — **no** `window.open()` call); else → "Open second-monitor display"
  (`openDisplayWindow()`). The middle case exists specifically so re-entering dual mode
  after exiting doesn't needlessly refocus/reload the already-open display window via
  `window.open()`. The display window's own `beforeunload` handler
  (`notifyDisplayClosing()`) posts `{ type: 'display-closed' }` so the controller can
  reset both flags and fall back to the third case ("Open second-monitor display")
  once it actually closes — necessary because this app has no client router, so closing
  that tab never runs Vue's `onUnmounted` on it; `beforeunload` is the only "I'm going
  away" signal available.
- **Surviving a controller page refresh.** `dualModeActive`/`displayWindowConnected`
  are plain in-memory refs, so a full reload of the controller tab (this app has no
  client router — any navigation is a real page load) would otherwise reset both to
  `false` even though the display window is still sitting there on the other monitor.
  A `watch([dualModeActive, displayWindowConnected], saveDualModeState)`
  (controller-only) mirrors both flags into `sessionStorage` under
  `image-sorter-dual-mode-{folder.id}` — `sessionStorage`, not `localStorage`,
  specifically because it should survive a refresh of *this tab* but not linger into
  some unrelated later browsing session where the display window is definitely gone.
  On mount, if a saved `{connected: true}` is found, the controller restores both
  flags optimistically (so the layout doesn't flicker back to two cards while waiting)
  and immediately sends `{ type: 'ping' }`; only the display window is listening for
  that type, and replies `{ type: 'pong' }`. A `pong` (or, equally, an ordinary
  `request-state`/`choose` arriving from a totally unrelated cause) clears a
  `pingTimeout`, confirming the restore was correct. If nothing replies within 1.5s,
  both flags are forced back to `false` — the display window was actually closed (or
  never existed) and the restore was wrong to assume otherwise. Note `pong` handling
  deliberately does **not** force `dualModeActive` to `true` the way `request-state`
  does: a `pong` only *confirms* whatever was restored from storage (which already
  encodes whether the user had exited dual mode before refreshing), whereas
  `request-state` means a display window is mounting for the first time, which should
  always enter dual mode.
- **Fullscreening file1 on the controller does *not* reuse the comparison preview.**
  Clicking the single visible card while `dualModeActive` calls
  `openControllerFullscreen()`, a separate bare overlay bound directly to
  `state.file1Url` (`controllerFullscreen` ref, closed by clicking it or Escape) — not
  `openPreview()`/`RankingSlideshow`. This is deliberate, not just a style choice: the
  comparison preview's auto-advance logic (see `RankingSlideshow.vue` above) swaps
  which file shows in slot 0 specifically *because* file1 commonly persists unchanged
  across a vote — exactly wrong here, since the whole point of dual-monitor mode is
  file1 always on this monitor and file2 always on the other. Reusing that preview
  would, after such a vote, swap the controller's fullscreen to show file2 — the same
  image the separate display window is already showing. The bare overlay also has no
  filename caption or "Choose this image" button, matching the display window's own
  minimal presentation (same `h-full w-full object-contain` sizing — fills the
  fixed-`inset-0` container and lets `object-contain` scale the image, up or down as
  needed, to the largest size that fits without cropping or distorting its aspect
  ratio; `max-h-screen max-w-full` alone, used earlier, only capped the size and never
  grew an image smaller than the viewport).
- **The "f" shortcut toggles real OS-level fullscreen (hiding the browser
  chrome/address bar, unlike the CSS-only overlays above) — deliberately not F11.**
  F11 is the browser's own native window-chrome fullscreen: it never goes through the
  page's Fullscreen API at all, so no `fullscreenchange` event fires and
  `document.fullscreenElement` never changes — there is no way for any web page to
  detect that F11 was pressed. `toggleFullscreen()` instead calls
  `document.documentElement.requestFullscreen()` (or `document.exitFullscreen()` if
  already fullscreen) directly, which looks the same to the user (hides the tab/
  address bar in Chrome) but is something the app's own JS triggers and therefore
  controls. `requestBothFullscreen()` (bound to `f`/`F`, active once `dualModeActive`
  on the controller, or unconditionally on the display window) calls it locally —
  capturing whether this window *was* fullscreen first, so it only switches the
  controller to `controllerFullscreen` when *entering* (pointless to be fullscreen
  around the small compact card) and deliberately leaves that view alone on exit — then
  broadcasts `{ type: 'fullscreen' }` so the *other* window toggles too. That broadcast
  is a best-effort nudge, not a guarantee: entering fullscreen requires a direct user
  gesture in the specific window the Fullscreen API is called from, so only the window
  the key was actually pressed in is certain to succeed there (exiting has no such
  restriction and should always work) — there's no way for a keypress in one window to
  force *entering* fullscreen on the other. Pressing `f`/`F` in *either* window is the
  reliable way to cover both monitors.
- **Clicking the fullscreen overlay only closes it when not genuinely fullscreen.**
  `isFullscreen` (controller-only) mirrors `document.fullscreenElement`, kept in sync
  via a `fullscreenchange` listener — this reacts to any change to the real fullscreen
  state, not just our own `toggleFullscreen()` calls but also e.g. the browser's native
  Escape-exits-fullscreen behavior. `handleControllerFullscreenClick()` (the overlay's
  `@click`) only calls `closeControllerFullscreen()` when `!isFullscreen` — while
  genuinely fullscreen, an incidental click on the image shouldn't "minimize" it back
  to the small card while leaving the browser sitting fullscreen around it; the `f`
  shortcut (which exits) or Escape are the ways out in that case. The overlay's cursor
  (`cursor-zoom-out` vs `cursor-default`) reflects this too.
- Testing note: jsdom only has one `document`, so two mounted `SortApp` instances in
  the same test would both react to one dispatched `keydown` — unlike two real browser
  windows, which each have their own. `SortApp.test.js`'s dual-monitor tests avoid this
  by mounting only one `SortApp` at a time and using a second, raw `BroadcastChannel`
  opened directly in the test to stand in for "the other window."

## Commands

- Run tests: `cargo test` (filter by name, e.g. `cargo test posts`)
- Run app commands: `laravel <command>` (e.g. `laravel route:list`, `laravel list`, `laravel migrate`), or `cargo run -- <command>` if the `laravel` CLI is not installed
- Lint Rust: `cargo clippy --all-targets`
- Format Rust: `cargo fmt`
- Build frontend assets: `npm run build` (or `npm run build:ssr` for SSR)

## Conventions

- Check the installed framework docs first. Never guess Laravel for Rust APIs from Laravel PHP or other Rust frameworks—use the `writing-laravel-rust-apps` skill to locate and read the exact Markdown docs for the installed `laravel-rust` version.
- Check sibling files before adding new code and match the application's existing patterns. Be disciplined about creating new folders—organize cleanly by domain, keep a model's factory and policy in the same file as the model, and group small sets of events or listeners together rather than splitting every type into its own file.
- Keep handlers lean and resource-oriented, using standard CRUD actions (`index`, `show`, `create`, `store`, `edit`, `update`, `destroy`). When an operation doesn't fit those verbs, create a focused sub-resource handler module rather than adding custom verb functions to an existing resource.
- Write expressive, direct, idiomatic Rust. Favor clear domain names, short cohesive functions, and shallow structure over layers of indirection (no speculative repositories or abstract wrappers). Use comments sparingly—only for a non-obvious *why*, never to narrate what the code does.
- Keep tests straightforward and focused on app behavior. Write HTTP feature tests (`app.get`, `app.post`, etc.) with subsystem fakes (`queue::fake`, `mail::fake`, etc.), and test jobs, listeners, and scheduled logic directly in their own test files. Verify changes with real tests rather than throwaway scripts, and do not test framework behavior itself.

## Skills

Load the relevant skill under `.agents/skills/` when working on these areas:

- `writing-laravel-rust-apps` — Locating version-matched framework docs, application structure, resource handlers, action functions, and Rust style.
- `database-and-models` — Models, typed queries, relationships, forward-only migrations, schema builder, and factories.
- `validation-and-input` — Typed request bodies (`Valid<T>`), query structs (`Query<T>`), authorization hooks, and custom rules.
- `queues-and-workflows` — Queued jobs, durable workflows, events, listeners, and scheduled tasks.
- `testing-laravel-rust-apps` — Writing feature tests, database/factory/seeder setup, faking subsystems, and testing jobs and scheduled code directly.
