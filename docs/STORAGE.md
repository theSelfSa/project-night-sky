# What is stored where

Everything is on this PC. Settings › Project Night Sky › Changes and backup puts your settings, themes, scripts, the
dock's apps and what typing learned in one file, to keep or to move to another PC. Your OBS password stays
behind.

## `%APPDATA%\Project Night Sky`: what you set

| File or folder | What |
| --- | --- |
| `nightsky.toml` | Your settings. Only what you changed; the rest comes from [`defaults.toml`](../crates/nightsky-engine/defaults.toml) |
| `nightsky.toml.good`, `nightsky.toml.previous` | The last one that loaded, and the one before |
| `backups` | Copies from before an import or a reset |
| `themes`, `themes-set-aside` | Your themes, and ones you removed |
| `scripts` | Your [scripts](SCRIPTING.md) |
| `mods` | Your [mods](MODS.md) |
| `dock.json` | The dock's apps |

## `%LOCALAPPDATA%\Project Night Sky`: the programs, and what stays on this PC

| File or folder | What |
| --- | --- |
| The programs and `licences` | What the installer put there |
| `nightsky.log`, `nightsky.log.old` | The log: connections, app changes and errors, never every key |
| `crash.dmp`, `frozen.dmp` | Written if the background app crashes, or stops answering |
| `crashes` | When it last crashed, so that it stays off if it keeps on |
| `taskbar` | Whether Windows' taskbar hid by itself, while the dock has it put away |
| `usage.json` | Which keys and wheel items you use, for 90 days |
| `typing.json` | Words you typed with the dial |
| `clipboard` | Your copies, only if you chose to keep them through a restart |
| `files` | The list of file names Start searches |
| `desk` | Your widgets, their looks and your saved desktops |
| `fonts` | Fonts you put there for the widgets and the clock shown when you're away |
| `cutouts` | Pictures you cut out for wallpapers |
| `wallpaper`, `wallpapers` | Downloads, copies for Windows, and what each wallpaper keeps of its own |
| `changes` | What to give back to Windows' lock screen picture |
| `lyrics` | Lyrics fetched for songs, if you turned lyrics on |
| `mods` | What each mod stored |
| `lock` | What the lock screen shows next, if you use it |
| `pointers`, `thumbs`, `picture-colours.json` | Pictures and colours worked out for you |
| `exports`, `windows-mode.json` | What to put back when other apps no longer share your colours |
| `shell` | The copy of the DLL Explorer loads for the Windows key |
| `native` | The browser bridge |
| `window.json`, `look-now.json`, `plain-look` | Where the Settings window was, and the look now |

Settings' own small preferences are in `%LOCALAPPDATA%\app.nightsky.settings`.

## Elsewhere

| What | Where |
| --- | --- |
| Your OBS password | Windows Credential Manager, as `Project Night Sky/OBS` |
| Starting at sign-in | The scheduled task `Project Night Sky` |
| The browser bridge | Registry entries for your account |
| The administrator helper, if you set it up | `C:\Program Files\Project Night Sky\nightsky-keys.exe` and the task `Night Sky Keys` |
| The lock screen, if you turned it on | `C:\Program Files\Night Sky Lock\nightsky-lock.exe` and the task `Night Sky Lock` |

## What uninstalling removes

Always: the programs, shortcuts, scheduled tasks, the browser bridge, the helper and the lock screen
(Windows asks for approval for those two), and the painted pointers.

With the box for application data ticked: both `Project Night Sky` folders and the saved OBS password too. Without it
they stay for next time.
