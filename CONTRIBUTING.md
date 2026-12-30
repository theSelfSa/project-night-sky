# Helping with Project Night Sky

## Reporting a bug

1. Look at **Settings › Project Night Sky › Help** first. It often says what's wrong.
2. Press **Copy a report** there. It leaves out window titles, web addresses and your account's folder, but it
   can name programs and wallpaper files, so read it before you post it.
3. Open an issue with what you did, what you expected, what happened, and the report.

Don't post the log file itself: it isn't cleaned like the report.

## Suggesting something

Open an issue and say what you want to do, not only what to add. It helps to know why.

## Changing the code

[docs/BUILDING.md](docs/BUILDING.md) says how to build and test. For anything larger than a fix, open an issue
first, so nobody's work is wasted.

What a change should keep to:

- **Light.** Nothing runs when nothing changes. At rest the background app uses a fraction of one percent of one
  processor core. If a change could add to that, measure it with `tools/measure.ps1` and say what you got.
- **Windows gets its things back.** Whatever a part takes over (the taskbar, a key, the pointer, the wallpaper)
  returns when that part is turned off, when the app quits, and after a crash.
- **Nothing goes online by itself.** A new connection needs a switch, and a line in the table in [docs/PRIVACY.md](docs/PRIVACY.md).
- **Every setting works at once,** can be undone, and is found by everyday words.
- **Plain words.** Say what a thing does in the words of the person using it.

Before you send it:

```powershell
pwsh -File tools/release.ps1 -Lint
```

It takes about half an hour. While you work, `cargo test -p nightsky-engine` and the like test one part.

- Files keep Unix line endings.
- Please don't run `cargo fmt` over whole files: the code has longer lines than it would make, and your change
  would be hard to find among them.
- If you take code from elsewhere, check that its licence allows it here (not GPL), and add it to
  `tools/notices.ps1`.

By sending a change you agree that it is shared under the [MIT licence](LICENSE).
