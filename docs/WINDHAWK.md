# Moving over from Windhawk

Project Night Sky does what fourteen Windhawk mods did: window motion, snapping, the taskbar, Quick
Settings and the clock's panel, Start, Alt+Tab, the island and translucent windows. This guide
says where each one went, how to bring your settings over, and what stays behind.

Project Night Sky only ever reads Windhawk's settings. It never changes, turns off or uninstalls anything of
Windhawk's: those steps are yours, and the list below says when.

## The four steps

1. **Import.** Settings › Mods › **Import from Windhawk**. The sheet lists each mod, on or off in
   Windhawk, and under it every setting with the Project Night Sky setting and value it becomes, or why
   nothing in Project Night Sky matches it. Tick what you want and press **Import**; nothing changes before
   that. Hotkeys start unticked, since another app may already use those keys. Project Night Sky notes that
   the import ran. **Import again** runs it again whenever you like.
2. **Turn the Windhawk mods off**, in Windhawk. While a mod is on, the Project Night Sky feature it overlaps
   holds off so the two don't fight, and Settings › Project Night Sky › Help says which one. Project Night Sky watches Windhawk's settings and takes over the
   moment you switch a mod off; there's nothing to restart.
3. **Try each feature** with the table below, and set what the import couldn't.
4. **Uninstall Windhawk** yourself once you're happy, from Windows' Installed apps.

## Each mod and where it went

| Windhawk mod | In Project Night Sky | Its settings | Held off while the mod is on |
| --- | --- | --- | --- |
| Windows Animations (`windows-animations`) | Window effects | Windows › Effects | Minimize, close, maximize and snap, open and switch effects |
| Slick Window Arrangement (`slick-window-arrangement`) | Snapping | Windows › Moving and snapping | Snapping and the glide |
| Translucent Windows (`translucent-windows`) | Glass | Windows › Glass | Glass |
| Windows 11 Notification Center Styler (`windows-11-notification-center-styler`) | Quick Settings and the clock's panel | Dock › Panels; Themes for how they're drawn | Win+A and Win+N, so Windows' panels open |
| Shell Flyout Positions (`shell-flyout-positions`) | Where panels and Start open | Dock › Panels; Start and files › Place | Win+A and Win+N |
| Windows 11 Start Menu Styler (`windows-11-start-menu-styler`) | Start and the Win key | Start and files; Keys and mouse › Windows' own shortcuts; Themes for how it's drawn | The dock's Start button and the Win key, so Windows' Start opens |
| Windows 11 Taskbar Styler (`windows-11-taskbar-styler`) | The dock | Dock; Themes for how it's drawn | The dock: Windows' taskbar is back |
| Taskbar auto-hide when maximized (`taskbar-auto-hide-when-maximized`) | The dock's hiding | Dock › Hiding | The dock |
| Taskbar Auto-Hide Better (`taskbar-autohide-better`) | The dock's hiding | Dock › Hiding › Stay up when an app wants you | The dock |
| Middle click to close on the taskbar (`taskbar-button-click`) | Middle-click on the dock | Dock › Clicks › Middle-click an app | The dock |
| Taskbar Dock Animation (`taskbar-dock-animation`) | The dock's magnify | Dock › Grow under the pointer | The dock |
| Taskbar height and icon size (`taskbar-icon-size`) | The dock's size | Dock › Size, Height, Icons | The dock |
| Alt+Tab Flip 3D (`alt-tab-flip-3d`) | Project Night Sky's Alt+Tab | Windows › Alt+Tab | Alt+Tab, Win+Tab and Ctrl+Alt+Tab (the dial still opens Project Night Sky's) |
| Dynamic Island for Windows (`dynamic-island-for-windows`) | The island | Island | The island |

Every one of these has a switch of its own on the page named above.

## What is different in Project Night Sky

- **Its own windows, not Windows' restyled.** The dock, Start, Quick Settings, the clock's panel,
  the island and Alt+Tab are Project Night Sky's own windows, drawn by its theme. A Windows update that moves
  Explorer's insides around doesn't break them, and a theme changes all of them at once.
- **One place for settings.** Everything above is in Project Night Sky's Settings, and its search finds it by name.
- **Window effects** have a Random style for minimize and close, a
  dock icon to fly into, and its timing in `nightsky status`.
- **Glass gives back what it took.** Turning it off restores each window's own backdrop, title bar
  and corners. It never touches full-screen windows or games, and the layer inside an app goes
  only into apps you pick.
- **Alt+Tab** has fifteen styles with live pictures, and the dial opens it too.
- **The island** carries live activities, timers, lyrics, a file shelf and quick lookup, all in
  your theme.
- **The dial** drives all of it: wheels, Alt+Tab, desktops and the island.

## What isn't carried over

The import sheet gives the reason for each setting it can't bring over. The bigger ones:

- **Game FPS on the island.** It needs admin event tracing, which Project Night Sky doesn't do.
- **The island's theme presets.** The island follows Project Night Sky's theme like everything else.
- **The stylers' themes and style rules** (taskbar, Start, notification centre). Project Night Sky's look comes
  from its themes; no XAML styling carries over.
- **Translucent Windows' colour blend over the blur, and its rules for every app at once**
  (theme rendering, system colours, menus and tooltips). Glass uses Windows' own tint, and its
  inside layer is per app only. Rules for a whole folder become one rule per app, added by hand.
- **A smaller second icon size** and **the taskbar on the main screen only**. The dock has one
  icon size, and each screen's dock hides by that screen's windows.
- **Start opening at the top or by a vertical shift.** Project Night Sky's Start always stands on the dock.
- **Flip 3D's fine tuning** (its motion, blur, dim, title place and shadows) and its key for every
  screen. Each Project Night Sky style has its own motion and look, set by the theme.
- **A separate restore effect.** Project Night Sky's restore is its minimize played back.
