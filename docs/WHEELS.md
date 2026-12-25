# Wheels

A wheel is a ring of actions. Open one from the [keyboard](KEYS.md), a [mouse button](KEYS.md#mouse-buttons)
or the [dial](DIAL.md), go to an item, and pick it.

Every wheel opens on Cancel at the top. Go back to it, or press Esc, to close without running anything.
A wheel closes by itself after 5 seconds with nothing happening. You can change that under Wheels › How
they behave.

The two items beside Cancel are the quickest to reach, so they hold what's used most. A wheel with more
than nine items keeps eight on its ring and puts the rest behind More, at the bottom. Nothing moves by
itself, so your hand learns where things are.

Change what's on a wheel under Settings › Wheels. A wheel you changed stays as you set it.

## The System wheel

Ctrl+Alt+Shift+Space, the back side button, or the dial's lower left key. It's the same everywhere.

| Item | Opens |
| --- | --- |
| Switch | The window switcher |
| Apps | Your apps, set under Wheels › Apps and games. Until you add any, the ones on your dock or taskbar |
| Type | [Typing with the dial](DIAL.md#type) |
| Windows | The Windows wheel |
| Wallpaper | [The picker](WALLPAPERS.md#the-picker) |
| Power | Lock, Sleep, Pause dial, Restart, Shut down, Sign out. The last three ask for a second click |
| Sound | Sound outputs, then each app that makes sound |
| Desktops | The Desktops wheel |
| Tools | The Tools wheel |

**The Windows wheel** arranges the window in front: Layout (ready-made places, shown as you turn; Cancel
puts it back), Pick and lay out, All windows, Maximise, Minimise, Close window, Size, Position, Show
desktop, Keep on top, Picture in picture, See-through and End program.

**The Desktops wheel** has Switch, Go to, New desktop, Window left, Window right, Window to new, On
every desktop, Desktops panel and Close desktop.

**The Tools wheel** has Screenshot, Settings, Dashboard and Taskbar down the right, and Start, Timer,
Brightness and Voice typing back up the left. Behind More: Activities, Games, Wallpaper, Widgets, Keep
awake, Clipboard, Shortcuts, Calculator, Magnifier, Pointer, On-screen keyboard, Island detail, Swap
activities and Empty recycle bin.

Games are your Steam games, found by themselves, and any you add under Wheels › Apps and games.

## The App wheel

Ctrl+Alt+Shift+A, the forward side button, or the dial's lower right key. It has the actions of the app
in front, and only what that app can do. Its title says whose it is.

Project Night Sky sorts apps into five types: video, music, browser, work and game. A type gives an app a wheel even
when Project Night Sky doesn't know that app. Apps it knows have their own keys and items: browsers, YouTube,
Netflix, Twitch, Spotify, VLC, PotPlayer, mpv, MPC, Stremio, VS Code, Claude, Figma, Office, File
Explorer, Terminal and more. All of them are in
[`defaults.toml`](../crates/nightsky-engine/defaults.toml).

One step left of Cancel is always the app's main turning job: Tabs in a browser, Speed on a video, Zoom
in a work app. An item the app has no key for stays in its place, greyed, and says why.

Change an app's type, keys or wheel on its page under Settings › Apps.

**Items that turn.** Items such as Tabs, Zoom, Speed or Brightness turn the knob, or the arrow keys, into
that control. It stays until you click, press another key, open a wheel, or go to another window.

**View.** Video and music wheels have a View item with the player's own views: full screen, theater, mini
player, pop out, big lyrics. The one that's on is marked. Theater, mini player and captions are only
known with the [browser extension](INTEGRATIONS.md#browsers-zen-firefox-chrome-edge-brave-vivaldi-opera).

**Popped-out videos.** A video popped out of a browser gets an activity on the island with Play, Back to
tab and Close, and a wheel of its own once you click into it.

## The Keys wheel

Ctrl+Alt+Shift+K, or right-click the System wheel twice: a right-click goes round the System, App and
Keys wheels. It holds what the dial's keys do in the app in front: back, forward, previous, next and the
main action.

## Your own wheel

In `nightsky.toml`:

```toml
[wheels.mine]
title = "Mine"
items = [
    { do = "launch:https://example.com", label = "Site", icon = "open" },
    { do = "keys:ctrl+shift+n", label = "Private window", icon = "window" },
    { left = "brightness:-5", right = "brightness:+5", label = "Brightness", icon = "brightness" },
]

[controls.map]
"ctrl+alt+shift+m" = "wheel:mine"
```

[ACTIONS.md](ACTIONS.md) lists what `do`, `left` and `right` can be.

## Most used

Project Night Sky counts, for each day, which keys and wheel items you use and in which app, so you can arrange
wheels by what you use. The counts stay on this PC for 90 days. They hold no window titles, page
addresses or typing. See them, turn them off or clear them under Wheels › How they behave, or with
`nightsky usage`.
