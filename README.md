# <img src="assets/icon.png" alt="icon" style="width: 1em; height: 1em; vertical-align: -0.15em;"> ClipboardFilter

[![CI](https://github.com/50bvd/clipboardfilter/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/50bvd/clipboardfilter/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/50bvd/clipboardfilter?include_prereleases&sort=semver)](https://github.com/50bvd/clipboardfilter/releases)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)

A secure clipboard filtering application that automatically detects and masks sensitive information in real-time.

![image](https://50bvd.com/assets/img/Capture%20d%e2%80%99%c3%a9cran%202025-12-27%20185145.png)

## ✨ Features

- 🔒 **112 pre-configured filters** across 7 categories
- 🌍 **Multi-language support** (EN, FR, DE, ES, IT)
- ⚡ **Real-time filtering** with global hotkey (Ctrl+Shift+V)
- 🤖 **Automatic mode**: filters everything you copy, so a normal Ctrl+V is always safe
- 🧹 **Auto-clear** of the clipboard after a configurable delay
- 🐧 **Works on Windows, macOS and Linux** — X11 and Wayland (GNOME, KDE Plasma, Sway, Hyprland…)
- 🛡️ **Fail-safe filtering**: runs in a background thread, slow regexes are stopped and nothing is pasted
- 🧪 **Live preview** with per-filter match counts, 🔎 filter search
- 📦 **Template system** for import/export
- 🎨 **Auto theme detection** (Light/Dark)
- 🗂️ **Custom folders** for organization
- ⚙️ **Regex support** for advanced patterns (optionally case-sensitive)

## 📥 Download

Get the latest version on the [releases page](https://github.com/50bvd/clipboardfilter/releases/latest), or directly:

- **Windows**: [installer](<https://github.com/50bvd/clipboardfilter/releases/download/v2.0.0/ClipboardFilter2_2.0.0_x64-setup.exe>)
- **macOS** (Apple Silicon and Intel): [.dmg](<https://github.com/50bvd/clipboardfilter/releases/download/v2.0.0/ClipboardFilter2_2.0.0_universal.dmg>)
- **Linux**:
  - [.deb](<https://github.com/50bvd/clipboardfilter/releases/download/v2.0.0/ClipboardFilter2_2.0.0_amd64.deb>) (Debian 12+, Ubuntu 22.04+, Mint…)
  - [.rpm](<https://github.com/50bvd/clipboardfilter/releases/download/v2.0.0/ClipboardFilter2_2.0.0_x86_64.rpm>) (Fedora, openSUSE…)
  - [AppImage](<https://github.com/50bvd/clipboardfilter/releases/download/v2.0.0/ClipboardFilter2_2.0.0_amd64.AppImage>) (Arch and other distributions)

**Coming from the 1.x?** The 2.0 is a rewrite in Rust, much lighter, with the same filters. It is installed next to the 1.x as "ClipboardFilter 2" and copies your filters and settings on its first run. Quit the 1.x before starting it (both use the same shortcut), then uninstall the 1.x when you are happy with the new one. The [1.2.5](https://github.com/50bvd/clipboardfilter/releases/tag/v1.2.5) stays available.

When a new version is available, ClipboardFilter opens an update window: one click downloads it, checks it against the release's `SHA256SUMS.txt` and installs it, then the app restarts (Settings › Updates).

### Verify your download

Every release file is built by GitHub Actions from this repository and comes with a signed [build provenance attestation](https://docs.github.com/en/actions/security-for-github-actions/using-artifact-attestations) and a `SHA256SUMS.txt` file:

```bash
# Proves the file was built by this repository's release workflow
gh attestation verify ClipboardFilter2_2.0.0_amd64.AppImage --repo 50bvd/clipboardfilter

# Checks the file was not corrupted or modified
sha256sum -c SHA256SUMS.txt --ignore-missing
```

On Windows (PowerShell): `Get-FileHash .\ClipboardFilter2_2.0.0_x64-setup.exe` and compare with `SHA256SUMS.txt`.

## 🚀 Quick Start

### Windows
1. Download the [installer](#-download)
2. Run it (Windows may warn: the app has no paid certificate)
3. Launch from Start Menu
4. Copy sensitive text and press **Ctrl+Shift+V** to paste filtered content

### Linux
```bash
# Debian/Ubuntu/Mint
sudo apt install ./ClipboardFilter2_*_amd64.deb

# Fedora
sudo dnf install ./ClipboardFilter2_*_x86_64.rpm

# openSUSE
sudo zypper install --allow-unsigned-rpm ./ClipboardFilter2_*_x86_64.rpm

# AppImage (Arch and others)
chmod +x ClipboardFilter2_*_amd64.AppImage
./ClipboardFilter2_*_amd64.AppImage
```

**Recommended helpers:** `xdotool` (X11) or `wl-clipboard` + `ydotool`/`dotool`/`wtype` (Wayland) for automatic pasting.
Without them, the shortcut filters the clipboard and you press Ctrl+V yourself.
On Wayland, if the global shortcut is not supported by your desktop, bind `clipboardfilter2 --paste` to a custom keyboard shortcut.
See the [User Guide](USER-GUIDE.md#linux) for details; Settings › *System compatibility* shows what was detected.

### macOS
1. Download the [.dmg](#-download)
2. Open and drag to Applications
3. Launch ClipboardFilter 2 (macOS warns the first time: the app has no paid certificate), and allow it in *Accessibility* so that it can paste

## 📖 Usage

### Default Filters

ClipboardFilter includes **112 filters** across these categories:

| Category | Count | Examples |
|----------|-------|----------|
| 💻 Developer | 33 | API keys, tokens, secrets |
| 💰 Finance | 20 | Credit cards, IBAN, crypto |
| 👤 Personal | 12 | Emails, phones, addresses |
| 🏥 Health | 3 | Social security numbers |
| 👔 HR | 5 | Employee IDs, badges |
| ⚙️ System | 31 | IPs, paths, UUIDs |
| 💬 Communication | 8 | Slack, Discord, Teams |

### Creating Custom Filters

1. Click **"+ Add Filter"**
2. Fill in:
   - **Description**: Filter name
   - **Category**: Classification
   - **Pattern**: Text or regex to detect
   - **Replacement**: Substitution text
   - ☑️ **Use Regex**: For pattern matching
3. Click **"Save"**

**Example:**
```
Description: Employee Badge
Pattern: BADGE-\d{6}
Replacement: BADGE-******
☑ Use Regex
```

### Templates

Export/import filter collections:

```bash
# Export your custom filters
Templates > Export JSON > "My Filters"

# Import a template
Templates > Import JSON > Select file
```

## 🛠️ Development

ClipboardFilter 2.0 is written in Rust with [Tauri](https://tauri.app/): the app is in `crates/app` and the filtering engine in `crates/filter-core`. The interface (`src/*.html`, `src/*.js`) is shared with the 1.x.

```bash
npm install
cargo run -p clipboardfilter2        # Run the 2.0
cargo test                           # Unit tests
cd crates/app && mkdir -p ui && npx tauri build   # Make the installers
```

It needs [Rust](https://rustup.rs/) and Node.js, and on Linux `libwebkit2gtk-4.1-dev libayatana-appindicator3-dev librsvg2-dev`. See the [developer guide](DEVELOPER-GUIDE.md).

### 1.x (Electron)

### Prerequisites
- Node.js 20+ (22 recommended)
- npm 9+

### Setup
```bash
git clone https://github.com/50bvd/clipboardfilter.git
cd clipboardfilter
npm install
```

### Build
```bash
npm run build      # Compile TypeScript
npm start          # Run in development
npm test           # Unit tests (filter engine, storage, ReDoS protection)
npm run bench      # Compare the filtering speed with 1.0.0
```

### Package
```bash
npm run package:win          # Windows
npm run package:linux        # Linux (AppImage, deb, rpm, pacman)
npm run package:mac          # macOS (x64 + arm64)
```

## 📚 Documentation

- [User Guide](USER-GUIDE.md) - Complete user manual
- [Developer Guide](DEVELOPER-GUIDE.md) - Technical documentation

## 🤝 Contributing

Contributions are welcome: bug reports, new filters, translations and code.

- Read the [contribution guide](CONTRIBUTING.md). Pull requests target the **`develop`** branch; `main` only holds released versions.
- Test builds of `develop` are available in [Actions › Build & Release](https://github.com/50bvd/clipboardfilter/actions/workflows/release.yml) (Artifacts).
- Beta versions are published as [pre-releases](https://github.com/50bvd/clipboardfilter/releases).
- Security issue? See the [security policy](SECURITY.md). Please do not open a public issue.
- See the [changelog](CHANGELOG.md) for what changed in each version.

## 🔏 Code signing policy

Free code signing provided by [SignPath.io](https://about.signpath.io/), certificate by [SignPath Foundation](https://signpath.org/).

Windows releases are built by GitHub Actions from this repository and signed through SignPath. Only builds of tagged releases are signed, after manual approval.

Until the SignPath signing is active, Windows executables are signed with a self-signed certificate in the maintainer's name (Loup LIGNON KRASNIQI). It proves the files were not modified since they were built, but Windows does not know this certificate, so SmartScreen may still warn.

**Team roles**

- Committers and reviewers: [@50bvd](https://github.com/50bvd)
- Approvers: [@50bvd](https://github.com/50bvd)

**Privacy policy**

This program will not transfer any information to other networked systems unless specifically requested by the user or the person installing or operating it, with one exception: the update check (Settings › Updates, enabled by default and can be turned off) asks the GitHub releases API which versions exist, and an update is downloaded from GitHub only when you click "Download and install". No clipboard content, filter or personal data is ever sent.

## 📄 License

This project is licensed under the MIT License - see the [LICENSE](LICENSE) file for details.

## 👤 Author

**Loup LIGNON KRASNIQI**
- GitHub: [@50bvd](https://github.com/50bvd)
- Email: loup.lk-pro@protonmail.ch

## 🙏 Acknowledgments

- Built with [Tauri](https://tauri.app/) (2.0) and [Electron](https://www.electronjs.org/) (1.x)
- Icons from [Lucide](https://lucide.dev/)

---

**⭐ Star this repo if you find it useful!**









