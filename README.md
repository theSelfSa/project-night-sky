<p align="center"><img src="assets/icon/nightsky.svg" width="96" alt=""></p>

<h1 align="center">Project Night Sky</h1>

<p align="center">
Make Windows 11 feel like yours: a new Start, dock, island, Alt+Tab, right-click menu, wallpapers, widgets and lock screen.<br>
Use all of it, or just the piece you like. Free, open source and light on your PC.
</p>

<p align="center"><a href="https://github.com/theSelfSa/project-night-sky/releases/latest"><b>Download for Windows 11</b></a></p>

![Live wallpapers changing, the island, Start, the dock, the right-click menu, three themes and two lock screens](docs/pictures/demo.webp)

## Use all of it, or just one piece

Every part has its own switch. The first time it runs, it asks which ones you want. Turn one off later and
Windows' own comes straight back.

| Part | What you get |
| --- | --- |
| [Start](docs/DESKTOP.md#start) | Press the Windows key and type: apps, files, settings, sums |
| [Dock](docs/DESKTOP.md#the-dock) | Your apps, sound, Wi-Fi, battery and the clock, in place of the taskbar |
| [Island](docs/DESKTOP.md#the-island) | Music, calls, timers and volume in a small pill at the top |
| [Right-click menu](docs/DESKTOP.md#the-right-click-menu) | What you can do with a file, fanned out round the pointer |
| [Alt+Tab](docs/DESKTOP.md#alttab) | Your windows, live, in fifteen styles from Flip 3D to a tunnel |
| [Wallpapers](docs/WALLPAPERS.md) | Hold Win and press W to flick through them, each arriving with its own transition |
| [Widgets](docs/WALLPAPERS.md#widgets) | Forty clocks, calendars, music and weather widgets that take their colours from your wallpaper |
| [Lock screen](docs/WALLPAPERS.md#the-lock-screen) | Twelve designs over Windows' own |
| [Wheels](docs/WHEELS.md) | Rings of actions, for the PC and for the app in front |
| [Window effects](docs/DESKTOP.md#moving-windows) | Snapping, dragging from anywhere, and motion as windows open and close |

| Plenty on | Just a little |
| --- | --- |
| ![The dock, the island and a tall column with the time, dates, weather and the PC](docs/pictures/desktop-all.jpg) | ![The dock, the time and one line of weather](docs/pictures/desktop-few.jpg) |

There is more: a [clipboard panel](docs/DESKTOP.md#clipboard-panel), [Quick Look](docs/DESKTOP.md#quick-look) with
the space bar, [virtual desktops](docs/DESKTOP.md#desktops) and
[mods](docs/MODS.md). It works with mouse and keyboard, and with a [Ulanzi D100H dial](docs/DIAL.md) if you
have one.

## Make it yours

Pick one of 25 [themes](docs/THEMES.md) for everything, or a different one for each part. Colours, light or dark
and the font are yours to change too, and everything can follow your wallpaper. Any change can be undone.

![Four desktops, each with its own wallpaper, theme and widgets](docs/pictures/looks.jpg)

![The same wheel in six themes](docs/pictures/themes.jpg)

![The right-click menu in six themes, each with its own shape and wallpaper](docs/pictures/right-click-menu.jpg)

![The island with a song, the volume, a timer beside a download, an incoming call, the player and the weather](docs/pictures/island.jpg)

![A window pouring into its icon on the dock, and Quick Settings](docs/pictures/dock.jpg)

![Start, with search results, a focus timer, sound, desktops and messages](docs/pictures/start.jpg)

![Two of the wallpaper pickers, and two of the ways a new wallpaper arrives](docs/pictures/wallpapers.jpg)

![Three of the fifteen Alt+Tab styles](docs/pictures/alt-tab.jpg)

| | |
| --- | --- |
| ![Clocks, a calendar, weather, music and the PC, straight on the wallpaper](docs/pictures/widgets.jpg) | ![Widgets on glass, paper and other panels](docs/pictures/widget-panels.jpg) |

![Six of the twelve lock screen designs](docs/pictures/lock-screens.jpg)

Project Night Sky's own drawing code made these pictures, with made-up names and times. The blur behind Start and
Alt+Tab, which Windows adds on a real desktop, is recreated. The live wallpapers are from the Steam Workshop and
don't come with the app: [credits](docs/pictures/CREDITS.md).

## Install it

You need 64-bit Windows 11.

1. Download `ProjectNightSky-<version>-setup.exe` from the
   [Releases page](https://github.com/theSelfSa/project-night-sky/releases/latest) and open it.
2. Windows may say **"Windows protected your PC"**. That's because the installer isn't signed with a paid
   certificate yet. If you downloaded it from the page above, choose **More info**, then **Run anyway**.
3. Pick a look, a wallpaper and the parts you want. That's all.

It installs for your account and doesn't need an administrator. Only two optional parts ask for one: the lock
screen, and a helper for apps that run as administrator.

**Three things to try first**

- Hold **Win** and press **W** to go through your wallpapers. Let go to choose.
- Press **Ctrl+Alt+Shift+Space** for the System wheel.
- Press **Ctrl+Alt+Shift+F10** to see every shortcut. You can [change any of them](docs/KEYS.md).

Settings opens from the icon in the tray, which may be behind the arrow by the clock.

## Is it safe?

- **It stays on your PC.** No account, no ads, no tracking and no crash reports. It goes online only for things
  you turn on, such as weather, and [every address is listed](docs/PRIVACY.md).
- **Windows stays as it was.** It draws its own parts beside Windows' and doesn't change Windows' files.
- **It never sees your PIN or password.** The lock screen is a picture above Windows' own.
- **You can read the code**, all of it, here.
- **What it needs to work:** it listens for its shortcuts, and a small part of it runs inside Explorer to open its Start
  with the Windows key. You can switch that part off. [SECURITY.md](SECURITY.md) explains both.

**Playing online games with anti-cheat?** It hasn't been tested with those. Close it before you play.

## Changed your mind?

- **For a while:** Settings › Project Night Sky › Close it. The taskbar, Start and Alt+Tab are Windows' again at once,
  and your settings stay for next time.
- **From anywhere, even if something is stuck:** press **Ctrl+Alt+Shift+Esc**.
- **If it ever crashes or freezes,** Windows' own desktop comes back by itself, and then Project Night Sky does. If it
  keeps crashing, it stays off and tells you.
- **For good:** Windows Settings › Apps › Installed apps › Project Night Sky › Uninstall. Tick the box to remove your
  settings as well.

## Questions

**Will it slow my PC down?**<br>
It's built to be light: when nothing on your screen changes, it does next to nothing. Its own moving
wallpapers rest behind windows and in full screen, and with energy saver on it does less still.

**Do I need Wallpaper Engine, or wallpapers of my own?**<br>
No. It starts with the pictures that come with Windows, and you can choose any folder. If you have Wallpaper Engine
or Lively, their wallpapers show up too.

**I can't read anything with the theme I picked.**<br>
Press **Ctrl+Alt+Shift+Backspace** for a plain look, and again for yours.

**Windows' own Start or Alt+Tab shows up over some apps.**<br>
Those apps run as administrator, and Windows keeps shortcuts from other programs there.
[An optional helper](docs/TROUBLESHOOTING.md#shortcuts-stop-over-some-windows) fixes it.

**I use Windhawk.**<br>
You can keep it. Where a mod does the same thing, Project Night Sky's part waits. [Bring your settings
over](docs/WINDHAWK.md) if you like.

**Something is wrong.**<br>
Settings › Project Night Sky › Help says what isn't working and why. There's
[more here](docs/TROUBLESHOOTING.md), or [open an issue](https://github.com/theSelfSa/project-night-sky/issues).

## Good to know

- After a restart, the first sign-in shows Windows' own lock screen with a matching picture.
- Screen readers can't read its Start, so Windows' own opens while one runs. Windows' contrast themes aren't
  followed yet.
- It has mostly been used on one screen. If you have more, tell us how it goes.
- StartAllBack, ExplorerPatcher and other taskbar or Start replacements change the same things. Use one or the
  other.

## For the curious

It's written in Rust and draws with Windows' own graphics, not in a browser. Only the settings window is a web page.
Script it with [actions](docs/ACTIONS.md), [Luau](docs/SCRIPTING.md) and [mods](docs/MODS.md), connect
[VS Code, OBS, lights and calendars](docs/INTEGRATIONS.md), or [build it yourself](docs/BUILDING.md).

Bug reports, ideas and code are welcome: see [CONTRIBUTING.md](CONTRIBUTING.md). New versions are in the
[changelog](CHANGELOG.md).

If you like it, a star helps others find it.

[MIT licence](LICENSE). Other people's work in it is listed in [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).
