# ClipboardFilter - Developer Guide

## 🏗️ Architecture

ClipboardFilter is written in [Rust](https://rust-lang.org/). Its windows are web pages shown by the system's own web view ([Tauri 2](https://tauri.app/)): their content is in HTML and CSS, and the program that makes them work is in Rust too, compiled to WebAssembly.

```
clipboardfilter/
├── crates/
│   ├── filter-core/            # Filtering engine, without any interface
│   │   ├── src/engine.rs       # Compiles the filters and applies them to a text
│   │   ├── src/syntax.rs       # Differences between `regress` and JavaScript regular expressions
│   │   ├── src/literal.rs      # Skips quickly the filters that cannot match
│   │   ├── src/replacement.rs  # Replacement templates ($1, $&, $<name>…)
│   │   ├── src/runner.rs       # Runs the engine in another process, with a timeout
│   │   ├── src/worker.rs       # That other process
│   │   └── tests/              # Tests, with results of the 1.x engine to compare with
│   ├── ui/                     # Program of the interface (WebAssembly)
│   │   ├── src/main_page.rs    # The main window; each tab has its own file
│   │   ├── src/update_page.rs  # The update window
│   │   ├── src/api.rs          # Calls the commands of the app
│   │   └── src/dom.rs          # Shortcuts for the page
│   ├── e2e/                    # End-to-end tests
│   └── app/                    # The app
│       ├── build.rs            # Compiles crates/ui to ui/generated
│       ├── src/app.rs          # Start, windows, tray icon, notifications, command line
│       ├── src/ipc.rs          # Commands offered to the interface
│       ├── src/manager.rs      # Filters, folders, settings: validation, storage, migrations
│       ├── src/library.rs      # Filters by country, by job, and the user's templates
│       ├── src/clipboard.rs    # Reads and writes the clipboard
│       ├── src/watcher.rs      # Automatic mode
│       ├── src/shortcut.rs     # Global shortcut (system, GNOME, desktop portal)
│       ├── src/paste.rs        # Sends the paste keystroke to the active window
│       ├── src/platform.rs     # Session detection, external tools
│       ├── src/updates.rs      # Looks for new versions
│       ├── src/installer.rs    # Downloads, checks and installs them
│       ├── src/locale.rs       # Translations
│       ├── data/               # Former default filters, to update the ones users have
│       ├── ui/                 # Pages of the interface (HTML and CSS)
│       └── tauri.conf.json     # Version, identity and installers
├── default-filters.json        # The 112 default filters
├── presets/                    # The filters by country and by job
├── locales/                    # en, fr, de, es, it
└── scripts/                    # Prepares a distribution for the tests
```

### Filtering
- Patterns are JavaScript regular expressions, run by [`regress`](https://github.com/ridiculousfish/regress). `syntax.rs` handles the few differences, so that the filters users wrote for the 1.x give the same results.
- Filters run in a separate process (the app started with `--filter-worker`), which ends itself after 3 seconds, or a little more for a large text. Nothing is pasted then, and the slow filter is named in a notification: a text is never returned unfiltered.

### Security model
- The interface has no access to the system. It only reaches the app through the `ipc` command; `ipc.rs` lists what it may ask and checks every input. Its Content Security Policy forbids remote content and inline scripts.
- Every dynamic value inserted in the page is escaped, and imported templates are checked by `manager.rs`.
- External tools (`wl-copy`, `xdotool`…) are run without a shell and with a timeout.
- The configuration file is only readable by the user. Copied texts are neither stored nor logged; automatic mode only remembers a fingerprint of the last one.
- An update is only downloaded from the releases of this repository, and checked against their `SHA256SUMS.txt`.
- CI actions are pinned to commit SHAs. CodeQL and a dependency review run on every pull request.

## 🚀 Getting started

You need [Rust](https://rustup.rs/); `rust-toolchain.toml` adds the WebAssembly target. On Linux, also install `libwebkit2gtk-4.1-dev libayatana-appindicator3-dev librsvg2-dev`. Node.js is only used by the Tauri command line, which makes the installers.

```bash
cargo run -p clipboardfilter2      # Run the app (quit the installed one first)
cargo test                         # Unit tests
cargo fmt && cargo clippy --all-targets

npm install
npm run bundle                     # Installers, in target/release/bundle
```

Changes of the interface need a new `cargo run` too: it is part of the program.

## 🧪 Tests

| Test | What it checks |
|------|----------------|
| `cargo test` | Engine, default filters, storage, migrations, updates, texts of the interface |
| `crates/filter-core/tests/reference.rs` | Same results as the 1.x engine on 39,000 texts (`reference.jsonl.gz`, written by that engine) |
| `e2e x11` | The real app on X11: every part of the interface, shortcut, paste, automatic mode |
| `e2e wayland` | The real app on Wayland (sway) |
| `e2e desktop` | The real app on Windows and macOS |
| `e2e update` | In-app updates with a fake GitHub (build with `--features test-server`) |

```bash
cargo build --profile e2e -p clipboardfilter2
cargo build -p e2e
dbus-run-session -- xvfb-run -a target/debug/e2e x11 target/e2e/clipboardfilter2
```

`scripts/e2e-setup.sh` installs what they need on each distribution. The *Build & Release* workflow runs them on Windows, macOS and nine Linux distributions.

## 📋 Default filters

They are in `default-filters.json`:

```json
{
  "descriptionKey": "filters.hr.employeeId",
  "category": "HR",
  "pattern": "...",
  "replacement": "...",
  "useRegex": true,
  "enabled": true
}
```

- `descriptionKey` is translated in `locales/*.json` (`en` is used when a translation is missing).
- `caseSensitive` is optional: the case is ignored by default.
- When you change a pattern, add the previous one to `crates/app/data/migrations.json`: the app then updates it for the users who did not edit this filter.

## 🌍 Translations

Copy `locales/en.json`, translate its values, add the language to `crates/app/src/locale.rs` and its name to `LOCALE_NAMES` in `crates/ui/src/settings.rs`.

## 🚢 Releases

See [CONTRIBUTING.md](CONTRIBUTING.md#releases-maintainer).
