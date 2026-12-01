# Installing AI Usage

Requires macOS 14.5 or Windows 10, or newer. The installers are not signed by Apple or Microsoft, so
the system warns you the first time. Only continue if you got the file directly from the developer.

## macOS

1. Open the `.dmg` and drag **AI Usage** to **Applications**. Eject the disk image.
2. Open it from Applications. macOS blocks it: choose **Done**, never **Move to Trash**.
3. Go to **System Settings > Privacy & Security**, scroll down and choose **Open Anyway**.
4. Click the ring in the menu bar.

## Windows

1. Run the `-setup.exe`. If SmartScreen appears, choose **More info > Run anyway**.
2. Open **AI Usage** from the Start menu and click the ring near the clock. It may be under the `^`.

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

## Uninstalling

In Settings, turn off **Open at login** and **Claude** first, so nothing is left behind in your system
or in `~/.claude/settings.json`. Quit from the
ring's right-click menu, then delete the app on macOS or use **Installed apps** on Windows.
Remaining data is in `~/Library/Application Support/dev.aiusage.app` or `%LOCALAPPDATA%\dev.aiusage.app`.
