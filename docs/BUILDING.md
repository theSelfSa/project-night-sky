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
A fork needs a key pair and an address of its own, under `plugins.updater` in
[`tauri.conf.json`](../apps/settings/src-tauri/tauri.conf.json).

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
