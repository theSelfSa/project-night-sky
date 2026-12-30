# Building

You need Rust 1.87 or later with the MSVC toolchain, Node 22 or later, and PowerShell 7.

```powershell
pwsh -File tools/release.ps1
```

It runs the tests, then builds the programs in the order they need each other, then the installer, which
lands in `target\release\bundle\nsis`.

| Option | Does |
| --- | --- |
| `-SkipTests` | Builds without the tests |
| `-Lint` | Runs Clippy too. Newer versions have more rules: the one that counts is in [`ci.yml`](../.github/workflows/ci.yml) |

The installer is `ProjectNightSky-<version>-setup.exe`. When `TAURI_SIGNING_PRIVATE_KEY_PATH` points at the
signing key, `latest.json` is made beside it: the app reads that file to find an update, so a release needs both.

A release isn't built on anyone's PC. A tag `v<version>` has GitHub build it
([`release.yml`](../.github/workflows/release.yml)) and state that it did. Download that installer, then:

```powershell
pwsh -File tools/sign.ps1 ProjectNightSky-<version>-setup.exe
```

This asks GitHub whether the installer is its own, signs it with the key, which never leaves your PC, and writes
`latest.json`. Put both on the release. `node tools/advisories.mjs` checks the libraries for known problems.

A fork needs a key pair and an address of its own, under `plugins.updater` in
[`tauri.conf.json`](../apps/settings/src-tauri/tauri.conf.json).

## What is where

| Crate | What it is |
| --- | --- |
| [`nightsky-daemon`](../crates/nightsky-daemon) | `nightskyd.exe`, the background app: the dock, Start, the island, wheels, wallpapers and widgets |
| [`nightsky-cli`](../crates/nightsky-cli) | `nightsky.exe`, the command line: status, notices, activities, hooks, the browser bridge, setup and checks |
| [`nightsky-engine`](../crates/nightsky-engine) | The rules, with no Windows calls: the settings file, actions, keys, wheels, what each app's keys do |
| [`nightsky-win`](../crates/nightsky-win) | What Project Night Sky asks of Windows: keys, windows, desktops, sound, Bluetooth, media, power |
| [`nightsky-theme`](../crates/nightsky-theme) | The themes, their file format, and how a theme resolves |
| [`nightsky-search`](../crates/nightsky-search) | Start's search: ranking, sums and typed commands |
| [`nightsky-index`](../crates/nightsky-index) | `nightsky-index.exe`, the list of file names Start searches |
| [`nightsky-shell`](../crates/nightsky-shell) | A DLL loaded into Explorer that takes the Windows key, Win+S and Win+number, and gives them back |
| [`nightsky-files`](../crates/nightsky-files) | `nightsky-files.exe`, Night Sky Files |
| [`nightsky-look`](../crates/nightsky-look) | `nightsky-look.exe`, Quick Look |
| [`nightsky-menu`](../crates/nightsky-menu) | `nightsky-menu.exe`, which reads Windows' own menu for what's selected |
| [`nightsky-paint`](../crates/nightsky-paint) | What the windowed programs draw with |
| [`nightsky-paperfx`](../crates/nightsky-paperfx) | skwd-paper's wallpaper transitions on Direct3D 11 |
| [`nightsky-live`](../crates/nightsky-live) | `nightsky-live.exe`, the live wallpapers |
| [`nightsky-lock`](../crates/nightsky-lock) | `nightsky-lock.exe`, the optional lock screen |
| [`nightsky-lockart`](../crates/nightsky-lockart) | The lock screen's twelve designs |
| [`nightsky-glass`](../crates/nightsky-glass) | Glass, from outside a window |
| [`nightsky-glass-hook`](../crates/nightsky-glass-hook) | Glass's DLL for the apps you pick |
| [`nightsky-keys`](../crates/nightsky-keys) | `nightsky-keys.exe`, the optional administrator helper |
| [`nightsky-ipc`](../crates/nightsky-ipc) | The [local channel](IPC.md) between Project Night Sky and its clients |
| [`nightsky-protocol`](../crates/nightsky-protocol) | The [dial's protocol](PROTOCOL.md) |
| [`nightsky-device`](../crates/nightsky-device) | The connection to the dial |

The settings window is in [`apps/settings`](../apps/settings) (Tauri and SolidJS), the extensions in
[`integrations`](../integrations), and how the dial's protocol was worked out in [`research`](../research/README.md).

## While you work

- `cargo test --workspace` runs the Rust tests. In `apps/settings`, `npx tsc --noEmit` checks the types and
  `npm test` runs the tests.
- `nightsky.exe quit` stops the background app cleanly, and `nightsky.exe status` prints its state.
- `nightsky.exe run <action>` runs one [action](ACTIONS.md). `nightsky.exe trace` shows each press and what
  Project Night Sky did with it.
- `nightsky.exe press <key>` and `nightsky.exe turn right 3` act as the dial. They reach the window in front.
- `nightskyd.exe --preview <folder>` draws the island's states to pictures, without touching anything that
  runs.
- `nightsky.exe` with no command shows live dial events, once Project Night Sky is stopped. `nightsky.exe help` lists every
  command.
- `npm run dev` in `apps/settings` shows Settings in a browser. Write its data first with
  `cargo test -p nightsky-settings preview_model -- --ignored`, then copy `target\preview\model.json` to
  `apps\settings\preview\model.json`. `?window=widgets` is the widget editor's side panel; the check
  `desk::live::the_panel_in_a_browser` gives it a desk to work on.
- A development build talks to another Project Night Sky than the one that runs when `NIGHTSKY_PIPE` names its
  channel.
- The table of values in [THEMES.md](THEMES.md) is written from the code. After changing a value, run
  `cargo test -p nightsky-theme` with `UPDATE_DOCS=1` set.

## Tools

| Tool | Does |
| --- | --- |
| `tools/release.ps1` | Checks, programs and installer |
| `tools/notices.ps1` | Writes [THIRD-PARTY-NOTICES.md](../THIRD-PARTY-NOTICES.md) and [LIBRARIES.txt](../licences/LIBRARIES.txt). Run it after changing a package: `release.ps1` stops when they are out of date |
| `tools/e2e.ps1` | Checks a running Project Night Sky without the dial |
| `tools/measure.ps1` | Measures what a running Project Night Sky costs |
| `tools/gallery.ps1` | One page with every theme, light and dark |
| `tools/lock-thumbs.ps1` | Draws the lock screen's designs for Settings |
| `tools/wordlist.ps1`, `tools/namelist.ps1` | Make the word lists typing uses |
| `tools/hands` | Live tests of the mouse and keyboard. They swap your build in for the installed Project Night Sky while they run |
