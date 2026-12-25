<p align="center"><img src="assets/icon/nightsky.svg" width="96" alt=""></p>

# Project Night Sky

A desktop shell for Windows 11, with its own Start, dock, island, wheels, wallpapers, widgets and lock screen.
Free, open source, and nothing about you leaves your PC unless you ask for it.

![The System wheel and the island over a night sky](docs/pictures/hero.jpg)

It runs beside Windows and draws its own versions of the parts you use most. Each part has a switch,
so you can use all of it or one piece. You work it with a mouse and a keyboard. A Ulanzi D100H dial
works too, if you have one.

- [What it does](#what-it-does)
- [Install](#install) and [first steps](#first-steps)
- [Keys](#keys)
- [If something is wrong](#if-something-is-wrong)
- [What it can't do](#what-it-cant-do)
- [What leaves your PC](#what-leaves-your-pc) and [what is stored where](#what-is-stored-where)
- [Uninstall](#uninstall)
- [Build it](#build-it) and [help with it](#help-with-it)

## What it does

| Part | What it is | When you install it |
| --- | --- | --- |
| [Start](docs/DESKTOP.md#start) | Search for apps, files, settings and sums, with what's going on beside it | On, with the Windows key |
| [Dock](docs/DESKTOP.md#the-dock) | Your apps, Wi-Fi, sound, battery, tray icons and the clock, in place of the taskbar | Off |
| [Island](docs/DESKTOP.md#the-island) | A small panel at the top of the screen: music, calls, timers, volume, what you just changed | On |
| [Alt+Tab](docs/DESKTOP.md#alttab) | Live windows, in fifteen styles | On |
| [All windows](docs/DESKTOP.md#all-windows-at-once) | Every open window at once, with your desktops along the top | On the Windows wheel; Win+Tab opens it if you turn that on |
| [Moving windows](docs/DESKTOP.md#moving-windows) | Snapping, dragging from anywhere with the Windows key, and motion for opening and closing | On |
| [Desktops](docs/DESKTOP.md#desktops) | Keys, names and moving windows for Windows' own virtual desktops | On |
| [Wheels](docs/WHEELS.md) | Rings of actions you open with a key, a mouse button or the dial. One is for the app in front | On from the keyboard; mouse buttons are off |
| [Right-button menu](docs/DESKTOP.md#the-right-button-menu) | Hold the right button over files for their menu as a wheel | On |
| [Quick Look](docs/DESKTOP.md#quick-look) | Space shows a file without opening it | On |
| [Night Sky Files](docs/DESKTOP.md#night-sky-files) | A small, quick file window | Opens when you ask for it |
| [Clipboard panel](docs/DESKTOP.md#clipboard-panel) | Your last 50 copies, to find and paste | On |
| [Shortcut sheet](docs/KEYS.md#the-shortcut-sheet) | The keys of the app in front and Project Night Sky's own | On |
| [Keep awake](docs/DESKTOP.md#keep-awake) | Keeps the PC and its screen on for a while | When you ask for it |
| [Wallpapers](docs/WALLPAPERS.md) | A picker, transitions, sets, videos, live scenes, Wallpaper Engine and online pictures | On; online pictures, live scenes and changing by itself are off |
| [Widgets](docs/WALLPAPERS.md#widgets) | Forty widgets that take their colours and place from the picture, each yours to change | On, with only a clock |
| [Idle clock](docs/WALLPAPERS.md#the-idle-clock) | One large clock over your wallpaper when you leave the PC alone | On |
| [Lock screen](docs/WALLPAPERS.md#the-lock-screen) | Twelve designs above Windows' own sign-in | Off; asks for administrator approval once |
| [Themes and Vibes](docs/THEMES.md) | 25 themes, parts you can mix, colours from the wallpaper, and a file that holds a whole look | Graphite |
| [Glass](docs/GLASS.md) | See-through backdrops on other apps' windows | Off |
| [Mods](docs/MODS.md) | Small programs that add to Project Night Sky, each with only the permissions you give it | None |
| [Dial](docs/DIAL.md) | A Ulanzi D100H as the knob and keys for all of this | Used when one is connected |

It also works with [VS Code, browsers, OBS, Govee and SignalRGB lights, calendars, Claude Code and
Codex](docs/INTEGRATIONS.md), and can run [your own scripts](docs/SCRIPTING.md). None of these is
needed.

### Start

![Start, with search results, a focus timer, sound, desktops and messages](docs/pictures/start.jpg)

### Widgets

Forty of them, plain on the wallpaper or on a panel you shape. This is some.

| | |
| --- | --- |
| ![Clocks, dates, calendars and weather](docs/pictures/widgets.jpg) | ![The same widgets on glass, paper and other panels](docs/pictures/widget-panels.jpg) |

### Lock screens

![Six of the twelve lock screen designs](docs/pictures/lock-screens.jpg)

Everything in these pictures was drawn by Project Night Sky, with made-up names and times.

## Install

You need 64-bit Windows 11. Windows 10 hasn't been tested.

1. Download `ProjectNightSky-<version>-setup.exe` from the
   [Releases page](https://github.com/theSelfSa/project-night-sky/releases).
2. Run it. Project Night Sky isn't code-signed, so Windows warns about an unknown publisher. If you see "Windows
   protected your PC", choose More info, then Run anyway. Do this only with a file from the Releases
   page.

It installs for your account only and doesn't need an administrator. It starts now, and again each
time you sign in. Its settings window uses Microsoft Edge WebView2. Windows 11 has it; if yours
doesn't, the installer gets it from Microsoft.

Two optional parts do need an administrator, and each asks once when you turn it on:

- **Admin windows** (Settings › Keys and mouse › Windows' own shortcuts), a helper that keeps
  Project Night Sky's shortcuts working while an app that runs as administrator is in front.
- **The lock screen** (Settings › Lock screen).

## First steps

Settings opens the first time Project Night Sky runs and asks four things: a look, a wallpaper, which pieces you
want, and which keys open them. You can see these steps again under Project Night Sky › Help › Welcome.

After that, open Settings from Project Night Sky's icon in the tray, which may be behind the arrow by the clock.
Right-click it for Pause and Quit. In Settings:

- **Home** shows a small picture of your desktop. Click a part of it to change that part.
- **Ctrl+F** finds a setting by everyday words, such as "taskbar" or "notch".
- **Ctrl+Z** undoes the last change. Project Night Sky › Changes and backup lists them all.

Three things to try:

1. Press **Ctrl+Alt+Shift+Space** for the System wheel. Move with the arrow keys, Enter picks, Esc closes.
2. Hold **Win** and press **W** to go through your wallpapers.
3. Press **Ctrl+Alt+Shift+F10** to see every shortcut.

Coming from Windhawk? [docs/WINDHAWK.md](docs/WINDHAWK.md) says where each mod's feature is and how to
bring your settings over.

## Keys

These are the ones to know first. [docs/KEYS.md](docs/KEYS.md) has all of them. You can change them in
Settings › Keys and mouse.

| Key | Does |
| --- | --- |
| Win | Start |
| Win+S | Start, ready to search |
| Win+W | Next wallpaper; keep Win held to browse |
| Alt+Tab | The window switcher |
| Alt and the key above Tab | The windows of the app in front |
| Win and drag | Moves a window from anywhere on it; the right button sizes it |
| Ctrl+Alt+Shift+Space | System wheel |
| Ctrl+Alt+Shift+A | App wheel: actions for the app in front |
| Ctrl+Alt+Shift+B | Clipboard panel |
| Ctrl+Alt+Shift+W | Wallpaper picker |
| Ctrl+Alt+Shift+E | Edit the widgets |
| Ctrl+Alt+Shift+Y | Keep awake, on or off |
| Ctrl+Alt+Shift+F1 to F8 | Go to desktop 1 to 8 |
| Ctrl+Alt+Shift+F10 | All shortcuts on one sheet |
| Ctrl+Alt+Shift+Backspace | A plain look, for when yours can't be read; again for yours |

With the dock on, Win+A opens Quick Settings, Win+N the clock and notifications, and Win and a number
the app at that place.

## If something is wrong

Start with **Settings › Project Night Sky › Help**. It lists what isn't working and why, copies a report for you
to send, and opens the log. The report names the program in front, but leaves out window titles, web
addresses, what notices said and your devices' names. It can still name programs and wallpaper files, so
look it over before you post it. The log itself isn't cleaned like this.

- **Project Night Sky isn't running.** Open Settings; it says so and starts it.
- **You can't read anything.** Ctrl+Alt+Shift+Backspace gives a plain look.
- **Windows' own Alt+Tab or Start comes up over some windows.** Those windows run as administrator,
  and Windows hides keys from Project Night Sky there. The helper under
  [Install](#install) fixes it.
- **You want Windows' own parts back.** Turn off that part in Settings, or quit Project Night Sky from the tray:
  the taskbar, Start and Alt+Tab are Windows' again. Pause Project Night Sky gives back only your keys and
  buttons.

More, with the dial and sound among them: [docs/TROUBLESHOOTING.md](docs/TROUBLESHOOTING.md).

## What it can't do

- **Administrator windows.** Windows drops keys, typing and pointer moves that Project Night Sky sends to an app
  run as administrator. Sound and media still work.
- **Permission prompts and signing in.** Project Night Sky can't answer a User Account Control prompt or sign you
  in. Your PIN and Windows Hello stay Windows' own.
- **Games.** Nothing Project Night Sky sends lands in a full-screen game, except volume and media. Alt+Tab stays
  Windows' own there. You can change the first under Settings › Apps.
- **The first sign-in after a restart** shows Windows' own lock screen, with a picture that matches.
- **Pointers an app draws itself**, such as a game's, stay as they are.

## What leaves your PC

There are no accounts, no telemetry and no crash reports. These are the only times Project Night Sky goes online:

| When | Who it asks | What it sends |
| --- | --- | --- |
| Weather shows on the dashboard, Start, a widget or the lock screen; every 30 minutes at most | `wttr.in` | The city you set. With none set, wttr.in goes by your internet address |
| Live lyrics are on (off by default) | `lrclib.net` | The song's name, artist, album and length |
| You choose online wallpapers (off by default) | Bing, Windows Spotlight, NASA or Wallhaven, whichever you chose | The request for a picture; for Wallhaven, the words you typed |
| You paste a calendar address | That address, every 5 minutes | The request for the calendar |
| You press Look for an update | `github.com` | The request for the latest version |
| You choose the web line in Start, or look a word up | Your browser opens Bing for the first and Merriam-Webster for the second, or the addresses you set | The words |
| The installer finds no WebView2 | Microsoft | The request for it |

OBS, Govee lights, SignalRGB and the browser extension talk to Project Night Sky on your own PC or network, and
only if you use them. The browser extension sends the address of the page in front, without the part
after `?`, to Project Night Sky on this PC.

Project Night Sky counts which keys and wheel items you use, so that you can arrange them. The counts stay on
this PC for 90 days, and you can turn that off under Settings › Wheels › How they behave.

Actions, scripts and mods you add can do more than this. Use only ones you trust.

## What is stored where

| What | Where |
| --- | --- |
| Your settings, themes, scripts, mods and the dock's apps | `%APPDATA%\Project Night Sky` |
| The programs, the log, and what Project Night Sky learns or makes for you | `%LOCALAPPDATA%\Project Night Sky` |
| Your OBS password | Windows Credential Manager, never in a file |

[docs/STORAGE.md](docs/STORAGE.md) lists every file. To move to another PC, use Settings › Project Night Sky ›
Changes and backup › Back up or move to another PC.

## Uninstall

To update, press Look for an update under Settings › Project Night Sky, or run a newer installer over this one.
Your settings stay.

To remove Project Night Sky, use Windows Settings › Apps › Installed apps › Project Night Sky › Uninstall. It stops Project Night Sky,
gives Windows its taskbar, keys and pointers back, and removes the programs. If you set up the lock
screen or the administrator helper, Windows asks for approval to remove them. Tick the box to delete
the application data if you want your settings gone too.

Two things are yours to remove: the VS Code and browser extensions, and any Claude Code, Codex or
PowerShell lines you pasted.

## Build it

You need Rust 1.87 or later (MSVC) and Node 22 or later.

```powershell
pwsh -File tools/release.ps1
```

This runs the tests, then builds the programs and the installer into `target\release\bundle\nsis`.
[docs/BUILDING.md](docs/BUILDING.md) has the options, the tools and how to work on one part.

| Crate | What it is |
| --- | --- |
| [`nightsky-daemon`](crates/nightsky-daemon) | `nightskyd.exe`, the background app: the dock, Start, the island, wheels, wallpapers and widgets |
| [`nightsky-cli`](crates/nightsky-cli) | `nightsky.exe`, the command line: status, notices, activities, hooks, the browser bridge, setup and checks |
| [`nightsky-engine`](crates/nightsky-engine) | The rules, with no Windows calls: the settings file, actions, keys, wheels, what each app's keys do |
| [`nightsky-win`](crates/nightsky-win) | What Project Night Sky asks of Windows: keys, windows, desktops, sound, Bluetooth, media, power |
| [`nightsky-theme`](crates/nightsky-theme) | The themes, their file format, and how a theme resolves |
| [`nightsky-search`](crates/nightsky-search) | Start's search: ranking, sums and typed commands |
| [`nightsky-index`](crates/nightsky-index) | `nightsky-index.exe`, the list of file names Start searches |
| [`nightsky-shell`](crates/nightsky-shell) | A DLL loaded into Explorer that takes the Windows key, Win+S and Win+number, and gives them back |
| [`nightsky-files`](crates/nightsky-files) | `nightsky-files.exe`, Night Sky Files |
| [`nightsky-look`](crates/nightsky-look) | `nightsky-look.exe`, Quick Look |
| [`nightsky-menu`](crates/nightsky-menu) | `nightsky-menu.exe`, which reads Windows' own menu for what's selected |
| [`nightsky-paint`](crates/nightsky-paint) | What the windowed programs draw with |
| [`nightsky-paperfx`](crates/nightsky-paperfx) | skwd-paper's wallpaper transitions on Direct3D 11 |
| [`nightsky-live`](crates/nightsky-live) | `nightsky-live.exe`, the live wallpapers |
| [`nightsky-lock`](crates/nightsky-lock) | `nightsky-lock.exe`, the optional lock screen |
| [`nightsky-lockart`](crates/nightsky-lockart) | The lock screen's twelve designs |
| [`nightsky-glass`](crates/nightsky-glass) | Glass, from outside a window |
| [`nightsky-glass-hook`](crates/nightsky-glass-hook) | Glass's DLL for the apps you pick |
| [`nightsky-keys`](crates/nightsky-keys) | `nightsky-keys.exe`, the optional administrator helper |
| [`nightsky-ipc`](crates/nightsky-ipc) | The [local channel](docs/IPC.md) between Project Night Sky and its clients |
| [`nightsky-protocol`](crates/nightsky-protocol) | The [dial's protocol](docs/PROTOCOL.md) |
| [`nightsky-device`](crates/nightsky-device) | The connection to the dial |

The settings window is in [`apps/settings`](apps/settings) (Tauri and SolidJS), the extensions in
[`integrations`](integrations), and how the dial's protocol was worked out in
[`research`](research/README.md). What changed between versions is in the [changelog](CHANGELOG.md).

## Help with it

Bug reports, ideas and code are welcome: [CONTRIBUTING.md](CONTRIBUTING.md) says how. For a security problem,
follow [SECURITY.md](SECURITY.md) instead of opening an issue.

## Licence

[MIT](LICENSE): use it, change it and share it, and keep the copyright line. Other people's work in it is listed in
[THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md), and the licences of its libraries are in
[LIBRARIES.txt](licences/LIBRARIES.txt). Both are installed with it: Settings › Project Night Sky › Licences opens
the first.
