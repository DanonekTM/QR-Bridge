# Contributing

## Setup

Rust 1.95 or later (`rustup`). On Debian/Ubuntu:

```sh
sudo apt-get install build-essential pkg-config libgtk-3-dev libxdo-dev \
  libayatana-appindicator3-dev libxkbcommon-dev libwayland-dev
```

Windows and macOS need no extra packages.

## Checks (same as CI)

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo deny check          # cargo install --locked cargo-deny
cargo test --lib network -- --ignored   # optional: real requests to github.com (update fetcher)
```

Run the app with an isolated profile so you don't touch your real settings:

```sh
XDG_CONFIG_HOME=/tmp/qb/cfg XDG_DATA_HOME=/tmp/qb/data XDG_RUNTIME_DIR=/tmp/qb/run cargo run
```

## Ground rules

- Never log, persist or send URLs, clipboard contents or QR data. Log only fixed codes
  (see `diagnostics::Safe`).
- New user-facing errors get a typed variant with a stable code and a plain-language message.
- Keep the popup and Settings usable by keyboard and screen readers; give custom widgets an
  accessible label.
- The update checker must fail closed. Add a test in `src/updates/tests.rs` for any new rule.
- Don't add dependencies for a few lines of code.

## Packaging

| Package | Command (from the repo root) | Built on |
|---------|------------------------------|----------|
| DEB | `cargo build --release && cargo deb --no-build -p qr-bridge` | Linux |
| RPM | `cargo build --release && cargo generate-rpm -p .` | Linux |
| MSI | `cargo wix --nocapture -p qr-bridge -I packaging/windows/main.wxs` (WiX Toolset 3) | Windows |
| DMG | `packaging/macos/build-dmg.sh [target-triple]` | macOS |

Then `sha256sum * > SHA256SUMS` in the output folder.

## Rebranding

The name, ids, update repository, icon and accent colours live in one file:
[`src/brand.rs`](src/brand.rs). Packaging can't read Rust, so a few files repeat the
values at the top, each marked `Branding: keep in sync with src/brand.rs`:

| File | What to change |
|------|----------------|
| `src/brand.rs` | `app_name!`, `QUALIFIER`/`ORG`/`APP_ID`, `DEFAULT_UPDATE_REPO`, colours |
| `Cargo.toml` | package `name` (the executable), `authors` and deb `maintainer` (publisher), `repository`, deb/rpm asset paths |
| `packaging/linux/<APP_ID>.desktop` | rename the file; `Name`, `Exec`, `Icon` |
| `packaging/macos/build-dmg.sh` | `NAME`, `APP_ID`, `BIN_NAME` |
| `packaging/windows/main.wxs` | `Name`, `Bin`, `Publisher`, and a **new** `UpgradeCode` GUID |
| `.github/workflows/release.yml` | `APP_NAME`, `BIN` |
| `README.md`, `SECURITY.md` | text and links |

`grep -rn QR-Bridge --exclude-dir=target` finds anything left over.

### Icon

`assets/logo.svg` is the mark (uses `currentColor`); `assets/icon.svg` is the app icon (the
mark on a dark tile); `assets/tray.svg` is the black and white tray icon. After editing either icon, regenerate the raster icons
(`assets/icon-128.png`, `assets/tray-128.png`, `packaging/windows/icon.ico`, `packaging/macos/icon.icns`):

```sh
sudo apt-get install librsvg2-bin imagemagick icnsutils
assets/render-icons.sh
```

## Releasing

1. Bump `version` in the root `Cargo.toml`, run `cargo check` (it updates `Cargo.lock`), commit both.
2. Tag `vX.Y.Z` and push the tag. `.github/workflows/release.yml` builds all packages,
   writes `SHA256SUMS`, signs `qr-bridge-manifest.json` with the `QB_SIGNING_KEY` secret,
   records build provenance and publishes the GitHub release.

See [SECURITY.md](SECURITY.md) for signing-key handling and rotation.
