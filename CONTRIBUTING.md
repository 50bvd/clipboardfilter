# Contributing to ClipboardFilter

Thanks for your interest! Bug reports, new filters, translations and code are all welcome.

## Branches

| Branch | Role |
|--------|------|
| `main` | Stable releases only. Never commit directly. |
| `develop` | Pre-production. Every pull request targets this branch. Each push produces test builds (Actions › *Build & Release* › Artifacts). |
| `feature/<name>`, `fix/<name>`, `docs/<name>` | Your work, created from `develop`. |
| `hotfix/<name>` | Urgent fix for a released version, created from `main` and merged into `main` **and** `develop`. |

```
feature/xyz ──PR──▶ develop ──(publish)──▶ pre-release
                       │
                       └──PR "Release x.y.z"──▶ main ──(publish)──▶ release
```

## Workflow

1. Fork the repository (or create a branch if you are a maintainer).
2. Create your branch from `develop`:
   ```bash
   git checkout develop && git pull
   git checkout -b feature/my-feature
   ```
3. Make your change, then run:
   ```bash
   cargo fmt
   cargo clippy --all-targets
   cargo test
   cargo run -p clipboardfilter2    # try it in the real app
   ```
4. Open a pull request **against `develop`** and fill in the template.
5. CI must be green and the maintainer must approve before merging. Pull requests are squash-merged.

## Commit messages

Use [Conventional Commits](https://www.conventionalcommits.org/):

```
feat: add a Wayland paste backend
fix(linux): read the clipboard with wl-paste when unfocused
docs: explain GNOME shortcuts
chore(deps): bump tauri to 2.14.0
```

Types: `feat`, `fix`, `perf`, `refactor`, `docs`, `test`, `chore`, `ci`, `i18n`.

## Adding or changing a default filter

- Edit `default-filters.json`. Add a `descriptionKey` (`filters.<category>.<name>`) and its translation in `locales/en.json` and `locales/fr.json` (other languages fall back to English).
- Check it in the **Test** tab against realistic text: a filter that matches ordinary words is worse than no filter.
- When you change the pattern of an existing filter, add the previous one to `crates/app/data/migrations.json`, so that installed versions get the new one.
- Avoid nested quantifiers such as `(a+)+`. They are stopped after 3 seconds, but the paste is then cancelled.
- **Never** put real secrets in examples, tests or issues. Tests put their fake secrets together from several parts (see `crates/filter-core/tests/engine.rs`).

## Filters by country and by job

They are in `presets/countries.json` and `presets/jobs.json`. Each one has a `kind` (translated in `presets.kinds` of `locales/*.json`), the local name of the number, and an invented `example`: the tests check that the filter masks it, and leaves ordinary texts alone.

- Numbers that are only digits need a word before them (`BSN: 111222333`), or any number would be masked.
- Countries have their two-letter code, and their name in every file of `locales/`.

## Translations

UI strings live in `locales/<lang>.json`. Missing keys fall back to English. To add a language, copy `en.json`, translate the values and add it to the list in `crates/app/src/locale.rs` and its name to `LOCALE_NAMES` in `crates/ui/src/settings.rs`.

## Releases (maintainer)

1. Set the version in `crates/app/tauri.conf.json` and in the `Cargo.toml` of each crate, and move the "Unreleased" entries of `CHANGELOG.md` under this version: they are the release notes.
2. **Actions › Build & Release › Run workflow**: choose the branch (`develop` for a beta, `main` for a stable version), tick *Publish the release when every test passes* and run it.

The workflow builds the installers, tests them on Windows, macOS and nine Linux distributions, then creates the tag and the release. A version like `2.1.0-beta.1` is published as a pre-release.

For a stable version, first merge `develop` into `main` with a pull request titled `Release x.y.z` from a `release/x.y.z` branch. Never use `develop` itself as the source of a pull request: GitHub would delete it after the merge ("Automatically delete head branches").

## Code of conduct

By participating you agree to follow the [Code of Conduct](CODE_OF_CONDUCT.md).
