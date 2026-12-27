# LiteEdit

A lightweight Windows x64 text editor derived from [RSCode v1.151.0.6](https://github.com/rokartur/rscode/tree/408c9e284dbfa3ce12127391db5fb3cbb55e3b5d). Built in Rust/GPUI with no Bun, Node.js, or WebView2 runtime.

[![Download LiteEdit for Windows x64](docs/download-windows.svg)](https://github.com/siuming566/LiteEdit/releases/download/v0.2.0/LiteEdit-win-x64.zip)

[v0.2.0 · Release notes](https://github.com/siuming566/LiteEdit/releases/tag/v0.2.0) · Portable ZIP · 24.3 MiB · No WebView2 or Node.js required

## Features

- **Core editor:** syntax highlighting (TextMate grammars, no Wasm runtime), multi-cursor, breadcrumbs, minimap, CRLF/LF preservation, UTF-8/Unicode path support.
- **Sidebar:** Explorer and Search/Replace (powered by `rg.exe`).
- **Standalone Diff:** two-file comparison via `--diff <left> <right>` (with `--wait` and `--reuse-window` support).
- **Native previews (zero WebView2 / zero JS):**
  - **Markdown Preview:** `Ctrl+Shift+V`, `Ctrl+K V`, title-bar preview icon, Command Palette, or the `Text Editor` / `Markdown Preview` breadcrumbs dropdown.
  - **Image Preview:** `png`, `jpg`/`jpeg`, `gif`, `webp`, `bmp`, `ico`, and `svg`.
  - **PDF Preview (Windows):** native page rendering via built-in `Windows.Data.Pdf` with page navigation (`Prev` / `Next`) and zoom controls (`-` / `+` / `100%`).
- **Isolated profile:** stores user data in `~/.liteedit` with its own Windows named pipe, so LiteEdit and RSCode can run side-by-side.

> **Platform status:** Windows x64 is currently built, tested, and released. macOS and Linux support is deferred for later (unused `webkit2gtk` has been removed from Linux dependencies).

## Screenshots

| Side-by-side Diff | Native Markdown Preview |
| --- | --- |
| [![LiteEdit side-by-side diff view](docs/screenshots/diff-view.png)](docs/screenshots/diff-view.png) | [![LiteEdit native Markdown preview](docs/screenshots/markdown-preview.png)](docs/screenshots/markdown-preview.png) |

| Native Image Preview | Native PDF Preview (Windows) |
| --- | --- |
| [![LiteEdit native image preview](docs/screenshots/image-preview.png)](docs/screenshots/image-preview.png) | [![LiteEdit native PDF preview](docs/screenshots/pdf-preview.png)](docs/screenshots/pdf-preview.png) |

Select any screenshot to view it at full size.

## Usage (Windows Portable)

The portable package contains just 6 files: `LiteEdit.exe`, `resources.zip` (trimmed themes, grammars, icons, and `rg.exe`, extracted once to `%LOCALAPPDATA%\LiteEdit\resources\` on first run), `install.bat`, `uninstall.bat`, `LICENSE.txt`, and `NOTICE.txt`.

1. Extract `LiteEdit-win-x64.zip` to a permanent folder (e.g. `C:\Tools\LiteEdit`).
2. Run `LiteEdit.exe` directly, or compare two files:
   ```powershell
   .\LiteEdit.exe --diff left.txt right.txt
   ```
   Pass `--reuse-window` to open in an existing window, or `--wait` to block until the window/diff tab closes.
3. Optional Explorer context menu (**Open with LiteEdit** on files, folders, and folder backgrounds — per-user `HKCU`, no admin required):
   - Install: run `install.bat` (or `install.bat --silent`)
   - Remove: run `uninstall.bat` (or `uninstall.bat --silent`)

## Build & Package on Windows

Prerequisites: Visual Studio C++ desktop build tools (with Windows SDK & CMake), Git, Python 3.12+, and Rust via `rustup` (toolchain pinned in `native/rust-toolchain.toml`).

```powershell
# 1. Fetch pinned VS Code assets, Codicons, and ripgrep into ./upstream (run once)
python prepare.py

# 2. Build and package a release zip (outputs dist\LiteEdit\ and dist\LiteEdit-win-x64.zip)
.\scripts\package-windows.ps1 -Release -ZipPath dist\LiteEdit-win-x64.zip

# Or build a fast compact dev package for local testing
.\scripts\package-windows.ps1 -ZipPath dist\LiteEdit-dev-win-x64.zip
```

## Releases (GitHub Actions)

Pushing a version tag (e.g. `v0.1.0`) triggers [`.github/workflows/release.yml`](.github/workflows/release.yml), which runs `scripts/package-windows.ps1 -Release` on `windows-latest` and attaches `LiteEdit-win-x64.zip` to the GitHub Release.

## Selective Upstream Updates

Use the `rscode-v1.151.0.6-native` tag as the baseline snapshot. Review patches in `native/crates/diff`, `search`, `files`, `textmate`, and `native/crates/app/src/{editor,diff_editor,search_model}` plus related workbench modules. Apply selected upstream changes with attribution and re-verify editing, highlighting, Explorer, search, diff, and previews.

## License

See [LICENSE.txt](LICENSE.txt) and [NOTICE.txt](NOTICE.txt) for attribution.
