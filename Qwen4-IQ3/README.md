# FOX SPACE 🦊

Duplicate finder & disk usage analyzer — pure Rust core with a console
report and a GTK3 graphical frontend.
**The core uses zero external crates** — only `std` (hand-rolled SHA-256,
CLI parser, JSON writer, thread-pool over `std::thread`).

**Status: v0.1.0 beta (Linux).** Free to use, modify and share under the MIT
license. Feedback and bug reports from other Linux users are welcome.
Run the analyzer as a regular user. This is a read-only analysis tool,
not an automatic file cleaner.

```
   /\_/\     FOX SPACE
  ( o.o )    v0.1.0 — duplicate finder & disk usage analyzer
   > ^ <     root: ~/Downloads

SUMMARY
───────
  1482 files in 203 dirs — 4.1 GB total, scanned in 41.20ms

TOP DIRECTORIES (under ~/Downloads)
─────────────────────────────────────
  ████████████████░░░░░░░░ 2.1 GB  51.2%  ~/Downloads/videos   87 files
  ...

DUPLICATE FILES
───────────────
  #1  293 KB  3 copies, 586 KB wasted
    ├─ /home/user/Downloads/photo.jpg
    ├─ /home/user/Downloads/backup/photo.jpg  (+1 hardlink)
    sha256:e35563611edabf0f…
  TOTAL RECLAIMABLE: 586 KB
```

## Usage

```
fox-space scan <PATH>   Full report: summary, top dirs, largest files, dupes
fox-space tree <PATH>   Directory size tree
fox-space top  <PATH>   Largest files
fox-space dupes <PATH>  Duplicate files only
```

Useful flags: `--min-size 10M`, `-j/--threads N`, `--depth N`, `--limit N`,
`--all`, `--no-hidden`, `--json`, `--no-color`.
Colors auto-disable when not a TTY or when `NO_COLOR` is set; force with `FOX_COLOR=1`.

## Graphical interface (FOX SPACE GUI)

The same scanning engine, wrapped in a GTK3 frontend (`gui/` crate,
`fox-space-gui`):

- **Overview** — summary cards (files, folders, total, scan time,
  reclaimable), largest folders and largest files with proportional bars.
- **Duplicates** — groups sorted by wasted space, expandable to the exact
  files, live filter by path or hash, copy path / copy hash / open folder.
- **Tree** — collapsible directory tree with size bars and file counts.
- Header bar with folder picker, min-size filter, hidden-files toggle and
  a threads counter; hamburger menu with dark theme, About and Quit.
- Scans run on a background worker; the UI stays responsive and progress
  is cancellable via **Stop**.

```
cargo build --release --workspace   # builds fox-space and fox-space-gui
./target/release/fox-space-gui [PATH]
```

Runtime requirement: GTK 3 (`libgtk-3-0` on Debian/Ubuntu, `gtk3` on
Arch/Fedora). The icon is embedded, so the binary is self-contained.

## Packaging

```
packaging/make-dist.sh              # builds + packs dist/fox-space-<ver>-linux-x86_64.tar.gz
packaging/install.sh                # from the tarball or repo: install to /usr/local
packaging/install.sh --user         # or per-user into ~/.local (no root)
PREFIX=/opt/fox packaging/install.sh   # custom prefix
```

The tarball carries both binaries, the icon set and `install.sh`; the
installer places binaries in `bin/`, icons in the hicolor icon theme and
a `.desktop` entry, refreshing the desktop/icon caches when available.

## How duplicate detection works (staged, cheap-first)

1. **Size grouping** — files of different sizes can never be duplicates.
2. **Prefix fingerprint** — SHA-256 of the first 4 KiB splits same-size groups.
3. **Full SHA-256** — only survivors are hashed completely (parallel workers).
4. **Byte confirmation** — hash-matched files are compared byte-for-byte,
   to verify matches for files that remain unchanged during analysis.
5. **Hard-link collapse** — paths sharing an inode count as one copy and are
   annotated `(+N hardlinks)` to improve reclaimable-space estimates.

**Reclaimable space is an estimate based on allocated blocks.** Actual free
space may differ due to reflinks, snapshots, open files, compression or
concurrent changes:

- *Sparse files* count their allocated blocks (`st_blocks × 512`), never
  the apparent size — a 64 MiB hole-filled duplicate frees a few KiB.
- *Hard links outside the scan* pin an inode: if `nlink` exceeds the links
  seen inside the tree, deleting the listed paths frees nothing, so such
  copies contribute 0 (and are annotated `+N link(s) outside scan`).
- `--json` exposes the raw facts per file (`hardlinks`, `nlink`) plus the
  computed `reclaimable` per group, so you can audit the math.

**Incomplete scans are loud.** Any unreadable directory or file flips
`scan.complete` to `false` (JSON) and prints an `⚠ INCOMPLETE SCAN` line
(human output); duplicate detection reports its own `dupes.complete`.
Silent partial results are not a thing here.

`top` and `tree` are metadata-only views: they never hash anything, and
the full-hash stage reuses group digests; candidates also undergo prefix
hashing and byte-by-byte comparison.

Symlinks and special files are skipped; unreadable directories are reported
as warnings (human output) or in `--json` (`scan.errors`, `dupes.io_errors`).

## Testing

```
cargo test          # 22 unit + 11 end-to-end tests (real binary on sandboxes)
cargo clippy --all-targets   # zero warnings
```

E2E tests cover: exact duplicates, same-size near-duplicates (must NOT match),
hard links, symlinks, min-size filtering, JSON validity (including newline,
quote and control-char paths in the root), tree `--depth` in JSON, the
incomplete-scan flag, sparse/external-link reclaimable accounting, CLI errors.

## Safety

FOX SPACE only reads. It never modifies or deletes user files.

### Known beta limitations

- Stop may wait for the current large-file read or comparison to finish.
- The GUI may show stale duplicate results during a new scan and does not
  expose all duplicate-stage I/O errors. Use the CLI for detailed reports.
- Scan results are not an atomic filesystem snapshot. Verify files and
  estimated savings before manually deleting anything.
- Tested on Linux; broader distribution and very large tree testing is welcome.
