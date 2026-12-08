# Installing AI Usage

Requires macOS 14.5, Windows 10, or a 64-bit Intel or AMD Linux as recent as Ubuntu 22.04, Debian 12
or a current Fedora. The installers are not signed, so macOS and Windows warn you the first time. Only
continue if you got the file directly from the developer.

## macOS

1. Open the `.dmg` and drag **AI Usage** to **Applications**. Eject the disk image.
2. Open it from Applications. macOS blocks it: choose **Done**, never **Move to Trash**.
3. Go to **System Settings > Privacy & Security**, scroll down and choose **Open Anyway**.
4. Click the ring in the menu bar.

## Windows

1. Run the `-setup.exe`. If SmartScreen appears, choose **More info > Run anyway**.
2. Open **AI Usage** from the Start menu and click the ring near the clock. It may be under the `^`.

## Linux

1. On Ubuntu, Debian or Mint: `sudo apt install ./<file>.deb`. On Fedora: `sudo dnf install ./<file>.rpm`.
2. Open **AI Usage** from the applications menu. The panel opens, and a ring appears in the tray.
3. Click the ring and choose **Show or hide**. Linux trays only offer the menu, not a direct click.

- GNOME shows no tray icons without the
  [AppIndicator extension](https://extensions.gnome.org/extension/615/appindicator-support/). Without
  it, open AI Usage from the applications menu each time: that brings the panel back.
- On Wayland the panel opens in the corner where the desktop keeps its tray: bottom right on KDE,
  top right elsewhere. Wayland lets no app place its own window, so the app runs through XWayland.

## First use

- **Claude:** connect, then follow the two steps on its tile: sign in with `claude auth login` in the
  terminal and send a message there. The app cannot offer that login itself.
- **Codex:** connect, open its tile and choose **Sign in to Codex**. Needs its CLI or VS Code extension.
- **Copilot:** install the [GitHub CLI](https://cli.github.com), run `gh auth login`, then connect.
- **Cursor:** sign in to Cursor, then connect.

To start it with the computer, turn on **Open at login** in Settings.

## Checking the file

Compare the output with the `.sha256` file sent along with the installer.

- macOS: `shasum -a 256 <file>.dmg`
- Windows: `certutil -hashfile <file>-setup.exe SHA256`
- Linux: `sha256sum <file>.deb` or `sha256sum <file>.rpm`

## Uninstalling

In Settings, turn off **Open at login** and **Claude** first, so nothing is left behind in your system
or in `~/.claude/settings.json`. Quit from the
ring's menu, then delete the app on macOS, use **Installed apps** on Windows, or run
`sudo apt remove ai-usage` or `sudo dnf remove ai-usage` on Linux.
Remaining data is in `~/Library/Application Support/dev.aiusage.app`, `%LOCALAPPDATA%\dev.aiusage.app`
or `~/.local/share/dev.aiusage.app`.
