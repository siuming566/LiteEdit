# LiteEdit

A Windows x64 editor derived from [RSCode v1.151.0.6](https://github.com/rokartur/rscode/tree/408c9e284dbfa3ce12127391db5fb3cbb55e3b5d). The sidebar contains Explorer and Search. The editor supports syntax highlighting and two-file comparison.

This development build omits the extension host, terminal host and task runner at startup. The workbench still shares Rust types and dependencies with removed services. The build still needs Zig. Cargo still emits rscode.exe. Windows builds use the LiteEdit icon. Syntax highlighting uses the bundled TextMate grammars without a WebAssembly runtime. See LICENSE.txt and NOTICE.txt for attribution.

## Build on Windows

Install Visual Studio C++ desktop tools with Windows SDK and CMake, Git, Python 3.12+, Rust via rustup and Zig 0.17.1. Put cargo, cmake and zig on PATH. Rust is pinned by native/rust-toolchain.toml. Run from the repository root in PowerShell.

    python prepare.py
    Set-Location native
    cargo --config 'profile.dev.package.app.opt-level="s"' --config 'profile.dev.package.app.debug-assertions=false' --config 'profile.dev.incremental=false' --config 'profile.dev.debug=0' --config 'profile.dev.codegen-units=64' build -j 4 -p app --locked
    .\target\debug\rscode.exe --user-data-dir "$PWD\target\profile" --extensions-dir "$PWD\target\extensions"

Run prepare.py once. It fetches matching VS Code source, Codicons and ripgrep into the ignored upstream folder and verifies their digests. Keep that folder when running the development build. No Bun or Node install is required. To compare files pass --diff followed by two paths. Comparisons open in a separate window by default. Pass --reuse-window to use an existing window.

## Selective updates

Use the rscode-v1.151.0.6-native tag as the initial snapshot. Review patches in native/crates/diff, search, files and textmate and app/src/editor, diff_editor, search_model and related sibling .rs files. Include workbench search actions, editor views, text files and command-line handling when checking dependencies. Apply small upstream changes with attribution and their regression tests. Keep product exclusions in app/src/liteedit.rs and the workbench setup.

Check editing, highlighting, Explorer, folder search, side-by-side diff and conflicting saves. The full upstream IDE tests assume services and fixtures that are absent from LiteEdit.
