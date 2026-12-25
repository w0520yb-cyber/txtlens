<p align="center">
  <img src="packaging/windows/txtlens-icon-1024.png" width="128" alt="TxtLens icon">
</p>

<h1 align="center">TxtLens</h1>

<p align="center"><b>As simple as Notepad — but huge files open instantly, and stay searchable and editable.</b></p>

<p align="center">
  <b>English</b> |
  <a href="readme/README.zh-CN.md">简体中文</a> |
  <a href="readme/README.zh-TW.md">繁體中文</a> |
  <a href="readme/README.ja.md">日本語</a> |
  <a href="readme/README.ko.md">한국어</a> |
  <a href="readme/README.es.md">Español</a> |
  <a href="readme/README.fr.md">Français</a> |
  <a href="readme/README.de.md">Deutsch</a> |
  <a href="readme/README.pt.md">Português</a> |
  <a href="readme/README.ru.md">Русский</a>
</p>

<p align="center">
  <a href="https://github.com/w0520yb-cyber/txtlens/actions/workflows/ci.yml"><img src="https://github.com/w0520yb-cyber/txtlens/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue.svg" alt="MIT License"></a>
  <img src="https://img.shields.io/badge/platform-Windows%20%7C%20macOS%20%7C%20Linux-lightgrey.svg" alt="Platform: Windows | macOS | Linux">
  <img src="https://img.shields.io/badge/Rust-stable-orange.svg" alt="Rust stable">
</p>

## Download

| Platform | Download |
|---|---|
| **Windows** (installer, per-user, no admin needed) | **[TxtLens-Setup-0.4.0.exe](https://tool.hiwenhua.cn/bigpad/TxtLens-Setup-0.4.0.exe)** |
| All platforms / other versions | [GitHub Releases](https://github.com/w0520yb-cyber/txtlens/releases) |

> The Windows installer is not code-signed yet, so SmartScreen may warn on
> first run — choose **More info → Run anyway**. macOS builds are not
> notarized yet; right-click the app and choose **Open** the first time.

## Why TxtLens?

Windows Notepad freezes solid on a multi-hundred-megabyte log. Segmented
viewers open the file, but chop it into chunks that are painful to read and
impossible to edit as one document. Full-blown editors load the whole file
into memory and crawl.

TxtLens keeps the segmentation invisible. The file is memory-mapped, not
loaded; only the visible lines are rendered; edits go through a piece table.
You get one continuous, editable document — whether it is 2 KB or 2 GB.

## Features

- **Huge files open instantly** — `mmap` + a sparse line index (one
  checkpoint per 1024 lines). No "opening mode" dialog, no read-only lock.
- **Virtual scrolling** — only visible lines are laid out and drawn, so
  scrolling a million-line log stays smooth.
- **Fully editable** — piece-table editing, undo/redo, selection and
  clipboard, CJK IME composition, atomic save (temp file + rename; the
  mapping is released first on Windows).
- **Encoding-aware** — auto-detects UTF-8, UTF-16LE/BE and GB18030 (GBK
  included), and saves back in the original encoding without transcoding.
  Built for Chinese text files that other editors garble.
- **Fast find** — `Ctrl+F` popup, background byte-level search with
  progress and cancellation, hit highlighting and k/N jump navigation.
- **Multi-tab** — opening a file adds a tab instead of replacing the
  current one; same-file deduplication, unsaved dot, close confirmation,
  `Ctrl+W` / `Ctrl+Tab` / `Ctrl+1..9`, new empty tab with save-as.
- **SQL syntax highlighting** — `.sql`/`.ddl`/`.dml` files get keyword/string/number/comment coloring (visible lines only, huge files stay fast), and TxtLens appears in the Open With menu for them.
- **Markdown preview** — `.md` files open in a rendered preview
  automatically (`Ctrl+Shift+V` toggles back to editing): headings, lists,
  quotes, code blocks, tables and links. Oversized files stay in edit mode.
- **Native, razor-sharp text (GPUI, since 0.4.0)** — the Windows build
  renders with GPUI on the OS font engine (DirectWrite on Windows,
  CoreText on macOS), the same engine as Notepad: no more blurry,
  over-bold glyphs, and CJK IME composition follows the caret.
- **Clean, Apple-inspired UI** — hairline separators, capsule tabs, card
  dialogs, dark mode following the system, and a friendly empty-state page
  with Open / New entry points. No demo data, no clutter.
- **Windows integration** — registers in "Open with" for 22 text extensions
  without stealing your defaults; in-app update check that shows the
  version and release notes and downloads the installer for you (never
  installs silently).
- **Recent files, find & replace, log tailing** — recent list on the
  empty-state page and File menu; `Ctrl+H` replace / replace-all (one undo
  restores everything, million-hit safety cap); tail mode follows appended
  log lines with incremental indexing and rotation detection.
- **Customizable shortcuts & persisted settings** — Help → Shortcuts to
  rebind keys (conflict detection included); dark mode, font size and line
  numbers are remembered across launches.
- **Cross-platform** — one Rust codebase for Windows, macOS and Linux.

Deliberate non-goals: syntax highlighting, plugins, project trees, settings
centers, cloud sync. Simplicity is the point.

## Performance

Measured with the bundled benchmark scripts (release build, warm cache,
Linux VM, 2026-12-24; see [docs/BENCHMARKS.md](docs/BENCHMARKS.md) for the
method and full table):

| Sample | Operation | Median |
|---|---|---:|
| 200 MiB UTF-8 log, 1,969,942 lines | Open + build line index (`info`) | **89.7 ms** |
| 200 MiB UTF-8 log | Full-text search for `ERROR` | **77.3 ms** |

Reproduce it yourself:

```bash
python3 scripts/gen_big_log.py --size-mb 200 --out samples/big.log
python3 scripts/bench.py samples/big.log
```

`gen_big_log.py` streams a reproducible log sample (UTF-8/GBK, ERROR lines,
Chinese lines, extra-long lines); `bench.py` times the CLI `info` and
`search` commands.

## Screenshots

<!-- TODO: add real screenshots (main window with a huge log, Markdown preview, dark mode) -->

<p align="center">
  <img src="packaging/windows/txtlens-icon-1024.png" width="96" alt="TxtLens">
</p>

## Keyboard shortcuts

| Shortcut | Action |
|---|---|
| `Ctrl+O` | Open file |
| `Ctrl+N` | New tab |
| `Ctrl+S` | Save |
| `Ctrl+W` | Close tab |
| `Ctrl+Tab` / `Ctrl+Shift+Tab` | Next / previous tab |
| `Ctrl+1..9` | Jump to tab |
| `Ctrl+F` | Find (Enter = next, Shift+Enter = previous, Esc = close) |
| `Ctrl+H` | Find & replace |
| `Ctrl+Shift+T` | Toggle log tailing |
| `Ctrl+Z` / `Ctrl+Y` | Undo / redo |
| `Ctrl+A` / `Ctrl+C` / `Ctrl+X` / `Ctrl+V` | Select all / copy / cut / paste |
| `Ctrl+Shift+V` | Toggle Markdown preview |
| `Ctrl++` / `Ctrl+-` / `Ctrl+0` | Zoom in / out / reset |

On macOS, use `Cmd` instead of `Ctrl`. All shortcuts are customizable via Help → Shortcuts.

## Build from source

Requires Rust stable:

```bash
cargo build --release -p txtlens-gpui   # official GUI (Windows)
cargo test --workspace
```

On Windows, GPUI's shader build needs the Windows SDK HLSL compiler
(`fxc.exe`): with the SDK installed it is found automatically, otherwise
point `GPUI_FXC_PATH` at an `fxc.exe`. Linux builds need the usual
eframe/winit system libraries and OpenSSL (the update check uses the
system native TLS); see [docs/PACKAGING.md](docs/PACKAGING.md). The
Windows installer is built with NSIS from `packaging/windows/txtlens.nsi`
(`makensis /INPUTCHARSET UTF8 packaging\windows\txtlens.nsi`).

## Architecture

```
crates/
  txtlens-core/   # mmap document, encoding detection, sparse line index,
                  # piece-table editing, byte-level search — zero platform code
  txtlens-gpui/   # GPUI GUI (official since 0.4.0): native DirectWrite/
                  # CoreText text, virtual scrolling, tabs, find popup,
                  # Markdown preview, update check
  txtlens-app/    # legacy egui/eframe GUI, kept for macOS/Linux until
                  # GPUI is verified on real devices there
```

The core crate never reads a whole large file into a `String`/`Vec`;
positions are byte offsets in the original encoding. Platform differences
(fonts, dialogs, packaging, file associations, Ctrl/Cmd mapping) live in the
thin app layer.

## Roadmap

- [x] Migrate rendering to GPUI (native DirectWrite/CoreText text) for
      crisper fonts — shipped as the official Windows build in 0.4.0
- [x] Recent files on the empty-state page
- [x] Persist settings (theme, font size, line numbers)
- [ ] Verify GPUI on real macOS/Linux devices and switch those builds too
- [ ] Segmented rendering for single lines with millions of characters
- [ ] Signed Windows installer / notarized macOS builds

## Contributing

Issues and pull requests are welcome. Please keep the scope tight — TxtLens
is a notepad, not an IDE — and run `cargo test --workspace`,
`cargo clippy --workspace -- -D warnings` and `cargo fmt --all` before
submitting. Benchmark claims must come with the machine, sample and cache
state, per [docs/BENCHMARKS.md](docs/BENCHMARKS.md).

## License

[MIT](LICENSE) © TxtLens Contributors
