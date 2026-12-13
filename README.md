<p align="center">
  <img src="assets/icon.svg" width="112" height="112" alt="QR-Bridge logo">
</p>

<h1 align="center">QR-Bridge</h1>

<p align="center">
  <a href="https://github.com/DanonekTM/QR-Bridge/actions/workflows/ci.yml"><img src="https://github.com/DanonekTM/QR-Bridge/actions/workflows/ci.yml/badge.svg" alt="CI status"></a>
  <a href="https://github.com/DanonekTM/QR-Bridge/releases/latest"><img src="https://img.shields.io/github/v/release/DanonekTM/QR-Bridge?display_name=tag&sort=semver" alt="Latest release"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-3B82F6" alt="MIT license"></a>
</p>

Copy a link on your computer, press a shortcut, and scan the QR code with your phone.

QR-Bridge lives in the system tray (menu bar on macOS). When you press the shortcut,
it reads the clipboard **once**. If the copied text contains one `http://` or `https://`
link (on its own or inside a sentence), QR-Bridge shows a QR code for just that link in a
small window on the screen under your mouse.
Point your phone camera at it. Press **Esc** or the **×** button to close it.

Everything happens on your computer. QR-Bridge never sends, stores, logs or displays the
link itself.

## Default shortcut

| Platform | Shortcut |
|----------|----------|
| Windows  | `Ctrl+Alt+Q` |
| Linux    | `Ctrl+Alt+Q` (on Wayland, set it up yourself: see [Linux notes](#linux-notes)) |
| macOS    | `Ctrl+Option+Q` (not `Cmd+Q`, which quits apps) |

Change it in **Settings → Shortcut**: click **Record…**, press the new combination, click
**Test**, then **Save**. If the new shortcut can't be registered, the old one stays active.

## Install

Click your system to download the latest version:

| System | Download |
|--------|----------|
| Windows 10/11 | [**QR-Bridge-windows-x64.msi**](https://github.com/DanonekTM/QR-Bridge/releases/latest/download/QR-Bridge-windows-x64.msi) (no admin rights needed) |
| macOS, Apple silicon (M1 and later) | [**QR-Bridge-macos-apple-silicon.dmg**](https://github.com/DanonekTM/QR-Bridge/releases/latest/download/QR-Bridge-macos-apple-silicon.dmg) |
| macOS, Intel | [**QR-Bridge-macos-intel.dmg**](https://github.com/DanonekTM/QR-Bridge/releases/latest/download/QR-Bridge-macos-intel.dmg) |
| Debian, Ubuntu, Mint, Pop!_OS | [**qr-bridge-linux-amd64.deb**](https://github.com/DanonekTM/QR-Bridge/releases/latest/download/qr-bridge-linux-amd64.deb) |
| Fedora, RHEL, openSUSE | [**qr-bridge-linux-x86_64.rpm**](https://github.com/DanonekTM/QR-Bridge/releases/latest/download/qr-bridge-linux-x86_64.rpm) |
| Arch, Manjaro, EndeavourOS | see [Arch Linux](#arch-linux) below |

Or install from a terminal in one command:

```sh
# Debian, Ubuntu, Mint, Pop!_OS
curl -fLo /tmp/qr-bridge.deb https://github.com/DanonekTM/QR-Bridge/releases/latest/download/qr-bridge-linux-amd64.deb && sudo apt install /tmp/qr-bridge.deb

# Fedora, RHEL
sudo dnf install https://github.com/DanonekTM/QR-Bridge/releases/latest/download/qr-bridge-linux-x86_64.rpm

# openSUSE
sudo zypper install https://github.com/DanonekTM/QR-Bridge/releases/latest/download/qr-bridge-linux-x86_64.rpm
```

```powershell
# Windows (PowerShell)
curl.exe -fLo "$env:TEMP\QR-Bridge.msi" https://github.com/DanonekTM/QR-Bridge/releases/latest/download/QR-Bridge-windows-x64.msi; msiexec /i "$env:TEMP\QR-Bridge.msi"
```

### Arch Linux

There's no Arch package yet. The program inside the `.deb` runs as is on Arch; this unpacks it
into `/usr/local`, so it shows up in your app menu:

```sh
sudo pacman -Syu --needed gtk3 libayatana-appindicator
cd "$(mktemp -d)" && \
curl -fLO https://github.com/DanonekTM/QR-Bridge/releases/latest/download/qr-bridge-linux-amd64.deb && \
bsdtar -xf qr-bridge-linux-amd64.deb && bsdtar -xf data.tar.* && \
sudo install -Dm755 usr/bin/qr-bridge /usr/local/bin/qr-bridge && \
sudo install -Dm644 usr/share/applications/io.github.danonektm.QRBridge.desktop /usr/local/share/applications/io.github.danonektm.QRBridge.desktop && \
sudo install -Dm644 usr/share/icons/hicolor/scalable/apps/qr-bridge.svg /usr/local/share/icons/hicolor/scalable/apps/qr-bridge.svg
```

`-Syu` also updates your system: Arch doesn't support installing packages without updating. To
update QR-Bridge, run the same commands again. To remove it:

```sh
qr-bridge --disable-autostart; sudo rm /usr/local/bin/qr-bridge /usr/local/share/applications/io.github.danonektm.QRBridge.desktop /usr/local/share/icons/hicolor/scalable/apps/qr-bridge.svg
```

Older versions are on the [releases page](https://github.com/DanonekTM/QR-Bridge/releases).

### Verify the download

Every release includes `SHA256SUMS`. Check your file before installing:

```sh
# Linux
sha256sum --check --ignore-missing SHA256SUMS
# macOS
shasum -a 256 -c --ignore-missing SHA256SUMS
# Windows (PowerShell): compare with the line for your file in SHA256SUMS
Get-FileHash .\QR-Bridge-windows-x64.msi -Algorithm SHA256
```

This catches damaged downloads. To also check the release signature or
where the file was built, see [SECURITY.md](SECURITY.md#verifying-a-download).

The macOS build is ad-hoc signed, not notarized: the first time, right-click the app and
choose **Open**. The Windows MSI is not Authenticode-signed, so SmartScreen may warn.

## Using it

- **Shortcut**: shows the QR code for the link on the clipboard.
- **Tray → Open**: shows the QR-Bridge window without reading the clipboard. Click
  **Read clipboard now** in it to read the clipboard.
- **Retry** (after an error): reads the clipboard again.
- **Tray → Settings**: launch at login (off by default), tray icon (monochrome or color;
  color is the default on Linux), shortcut, updates, debug logging, and what works on your
  desktop session (Platform Status).
- **Tray → Check for Updates**: checks once, only when you click it. QR-Bridge never
  checks or updates by itself, and never downloads installers. It opens the verified
  release page so you can download and install the update yourself.
- **Tray → Quit QR-Bridge**: quits.

Launching QR-Bridge again while it is running brings up the running copy instead of starting
a second one. Command-line options:

```
qr-bridge                    start, or bring up the running copy
qr-bridge --trigger          same as pressing the shortcut
qr-bridge --settings         open Settings
qr-bridge --disable-autostart  remove the launch-at-login entry (used by uninstallers)
```

### What counts as a link

Exactly one `http://` or `https://` URL with a valid host name or IP address. Whitespace and
line breaks around it are ignored; anything else in the clipboard (a second link, words,
`ftp://`, `mailto:`) is rejected with a specific message. The link is encoded exactly as
copied, including its query and `#fragment`. Links up to 2,331 bytes fit in one QR code; longer
links are refused rather than shortened.

## Linux notes

- **X11**: global shortcut, tray and popup placement work.
- **Wayland**: apps can't register global shortcuts. Add a custom shortcut in your desktop's
  keyboard settings that runs `qr-bridge --trigger`. QR-Bridge's window runs through XWayland
  (installed on most desktops), so the popup stays on top and opens in the middle of your
  primary monitor. Without XWayland it's a native Wayland window, which your compositor places
  and which doesn't draw on KDE Plasma. GNOME needs the
  [AppIndicator extension](https://extensions.gnome.org/extension/615/appindicator-support/)
  for the tray icon. Settings → Platform Status shows what is limited in your session.
- If neither a tray nor a global shortcut is available, QR-Bridge explains why and exits.

## Files

| What | Windows | macOS | Linux |
|------|---------|-------|-------|
| Settings | `%APPDATA%\danonektm\QR-Bridge\config\config.toml` | `~/Library/Application Support/io.github.danonektm.QR-Bridge/config.toml` | `~/.config/qr-bridge/config.toml` |
| Debug log (off by default) | `%LOCALAPPDATA%\danonektm\QR-Bridge\data\logs` | `~/Library/Application Support/io.github.danonektm.QR-Bridge/logs` | `~/.local/share/qr-bridge/logs` |

Settings → Diagnostics has buttons that open both (hover over them to see the exact paths). Restart
QR-Bridge after editing the settings file by hand. The settings file is written atomically, and a
last-known-good copy (`config.toml.bak`) is kept. If the file is damaged, it is kept as
`config.toml.damaged-<time>` and QR-Bridge falls back to the backup or the defaults, and tells you.

The debug log records only technical events (for example, "shortcut registered",
"QR generation failed: unsupported scheme"). It never contains links, clipboard contents or QR data.

## Privacy

- The clipboard is read only when you press the shortcut, use `--trigger`, or click
  **Retry** / **Read clipboard now**. It is never read at startup and never polled.
- The link stays in memory only while its QR code is being made. Closing the window discards
  the QR code.
- The only network access is the manual update check, which downloads a small signed file
  from this project's GitHub releases. See [SECURITY.md](SECURITY.md).

## Build from source

Requires Rust 1.95 or later.

```sh
# Debian/Ubuntu build dependencies
sudo apt-get install build-essential pkg-config libgtk-3-dev libxdo-dev \
  libayatana-appindicator3-dev libxkbcommon-dev libwayland-dev
cargo build --release
./target/release/qr-bridge
```

See [CONTRIBUTING.md](CONTRIBUTING.md) for tests and packaging.

## License

[MIT](LICENSE)
