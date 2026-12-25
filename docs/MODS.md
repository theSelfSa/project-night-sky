# Writing a Project Night Sky mod

A mod is a small Luau program that adds to Project Night Sky: a chip when an app comes to the front, a tint
over a window, a key that tidies your windows. Project Night Sky runs it on its own, with only the permissions
you agreed to, and draws whatever it shows. A mod never ships native code, and it can't reach your
files, the network or other apps' insides.

This guide is for authors. Two complete mods are in [`examples/mods`](../examples/mods): **focus-chime** (events, the
island, storage, a command) and **app-tint** (an overlay that follows a window, a hotkey).

## Your first mod in five minutes

1. Open Settings › Mods › **Open the mods folder** (`%APPDATA%\Project Night Sky\mods`).
2. Make a folder named after your mod's id, say `hello-front`, holding two files:

   `mod.toml`
   ```toml
   id = "hello-front"
   name = "Hello front"
   version = "1.0.0"
   author = "You"
   description = "Says which app came to the front."
   nightsky = ">=1.2.0"
   api = 1
   permissions = ["windows.read", "island"]
   ```

   `main.luau`
   ```lua
   nightsky.on("focus", function(w)
       nightsky.chip(if w.program ~= "" then w.program else w.exe)
   end)
   ```
3. Settings lists it at once, without a restart. Switch it on, agree to what it asks for, and bring another app to the front.

Save `main.luau` again and Project Night Sky reloads just that mod. A mistake shows on the mod's row in
Settings (with the file and line) and in `%LOCALAPPDATA%\Project Night Sky\nightsky.log`.

To share it, zip the folder. **Add a mod** checks every file before anything is unpacked, and **Add from
a folder** takes one that isn't zipped.

## The folder

```
hello-front\
  mod.toml       the manifest (required)
  main.luau      runs when the mod starts (required)
  lib\*.luau     your own modules, for require("lib/name")
  README.md      optional
```

- The folder name is the id, and `id` in `mod.toml` must match it: 3 to 40 of `a-z`, `0-9` and
  `-`, starting with a letter. Ids starting `nightsky` are Project Night Sky's own.
- Only `.toml`, `.luau`, `.md`, `.png` and `.txt` files are read. A zip holding anything else is
  refused; from a folder, other files are left behind.
- At most 1 MB a file, 4 MB and 256 files in all, four folders deep. Names are plain: `A-Z a-z
  0-9 _ - .`, nothing hidden, no `..`, no Windows device names.

## `mod.toml`

| Key | Required | Rule |
| --- | --- | --- |
| `id` | yes | as above |
| `name` | yes | 1 to 40 characters |
| `version` | yes | `1.2.3` |
| `author` | yes | 1 to 60 characters |
| `description` | no | up to 300 characters |
| `nightsky` | yes | the Project Night Sky versions it works with: `">=1.2.0"` (mods came in 1.2), or a range like `">=1.2.0, <2.0.0"` |
| `api` | yes | `1` |
| `permissions` | no | from the table below |
| `memory_mb` | no | 1 to 64, default 16 |
| `homepage` | no | `https://` only |
| `[[settings]]` | no | up to 64 fields, below |

Unknown keys are errors, so a typo can't quietly drop a permission.

### Settings

Each `[[settings]]` table is one field on the mod's page in Settings. Your code reads
`nightsky.settings.<key>`, always valid and with defaults filled in. Search finds every field by
its label and help.

```toml
[[settings]]
key = "quiet_ms"
type = "number"
label = "Quiet after showing"
help = "Another app coming to the front within this time shows nothing."
unit = "ms"
min = 0
max = 5000
step = 100
integer = true
default = 600
show_if = { key = "style", equals = "chip" }
```

| `type` | Holds | Extra keys |
| --- | --- | --- |
| `bool` | `true` / `false` | |
| `number` | a number, brought into range | `min`, `max` (required), `step`, `unit`, `integer` |
| `choice` | one of the values | `options = [{ value, label }, …]` (2 to 32) |
| `text` | text | `max_length` (default 200), `multiline`, `placeholder` |
| `colour` | `"#RRGGBB"` (`"#RRGGBBAA"` with `alpha = true`) | `alpha` |
| `hotkey` | a key combination like `"ctrl+alt+m"` | `trigger` (pressing it sends a `hotkey` event) |
| `app_list` | program file names, `["code.exe"]` | `max` (default 50) |
| `file` | a path you can hand to an action; you can't read it | `folder`, `extensions` |
| `heading` | nothing: a section title | |

`show_if` hides a field unless an earlier `bool`, `choice` or `number` field `equals` a value, is
`in` a list, or is `not` a value. Hidden fields keep their value.

When someone changes a setting, `nightsky.settings` is replaced and your `settings` handler runs
with `{ changed = { "style", … } }`. The mod is not restarted.

## Permissions

What a mod asks for is shown when it's turned on, with a switch for each. Any of them can be turned
off then, or later on the mod's page. If a new version asks for more, that isn't given until someone
agrees to it. A function of a permission you weren't granted raises
`nightsky.<name> needs the <permission> permission`, so check with `pcall` if your mod can do
without it.

| Permission | Lets the mod |
| --- | --- |
| `island` | show notices, chips and live activities |
| `windows.read` | see windows: `focus`, `window_*` events, `nightsky.focus()`, `nightsky.windows.list()` |
| `windows.control` | move, size, minimize, close, raise and send windows to a desktop |
| `actions` | run Project Night Sky actions (volume, media, desktops, the switcher…) |
| `programs` | **open programs, files and pages**, run scripts, sleep or shut down |
| `input.send` | **press keys and type in any app** |
| `input.hotkeys` | use the keyboard shortcuts set on its page |
| `input.dial` | see dial presses and turns |
| `media` | see what's playing |
| `overlay` | draw small panels on the screen |
| `glass` | ask Glass to change how the apps listed on its page look |

## Events

`nightsky.on(name, function(payload) … end)` registers one handler per event; a second call
replaces it, `nightsky.on(name, nil)` removes it. Handlers run one at a time, in order.

| Event | Needs | Payload | How often |
| --- | --- | --- | --- |
| `start` | | `{}` | once, after `main.luau` ran |
| `stop` | | `{ reason = "off" \| "reload" \| "quit" }` | once; 250 ms to tidy up |
| `settings` | | `{ changed = { keys… } }` | on a change |
| `focus` | `windows.read` | `{ id, exe, program, title, class, url, game, fullscreen }` | latest wins, at most 20 a second |
| `window_opened` | `windows.read` | `{ id, exe, program, title, class }` | up to 50 a second; past that the next says `dropped = n` |
| `window_closed` | `windows.read` | `{ id, exe }` | as above |
| `window_moved` | `windows.read` | `{ id, exe, x, y, w, h, state, monitor }` | each window's latest, one per 100 ms |
| `desktop` | | `{ index, id, name, count }` | on a switch |
| `media` | `media` | `{ app, title, artist, album, playing, position, duration }` | latest wins, at most 4 a second |
| `power` | | `{ on_charger, percent, saver }` | on a change |
| `network` | | `{ connected, kind = "wifi" \| "ethernet" \| "other" \| "none" }` | on a change |
| `theme` | | `{ mode = "dark" \| "light", accent = "#RRGGBB" }` | on a change |
| `sleep`, `wake`, `lock`, `unlock` | | `{}` | on a change |
| `hotkey` | `input.hotkeys` | `{ key }` (the setting's key) | each press |
| `command` | | `{ name, input }` | each time the action `mod:<id>:<name>[:input]` runs |
| `dial` | `input.dial` | `{ control, pressed, right }` | up to 60 a second; never while a Project Night Sky surface has the dial |
| `activity_action` | `island` | `{ id, name }` | a press of a button on your live activity |
| `overlay_click` | `overlay` | `{ overlay, region, x, y }` | a click on a region |

Window ids are numbers, valid until the window closes. Project Night Sky's own windows are never reported.
`window_closed` has an empty `exe` for a window that was open before any mod listened.
Listening costs nothing until a mod registers: the window-move hook and the network watch exist
only while some mod listens. `state` is `"normal"`, `"maximized"` or `"minimized"`; `monitor` and
`desktop` count from 1.

**Commands** are how a mod is put on a key: bind the action `mod:hello-front:tidy` to any dial key,
knob, wheel item or shortcut in Settings, and your `command` handler gets `{ name = "tidy" }`. On
a knob, `input` is `-1` or `1`. A command may take up to 10 seconds and may `nightsky.wait(ms)`:
the command pauses there while everything else (your other handlers and timers, and other mods)
goes on, then carries on from that line.

## Functions

### Always there

| Function | Does |
| --- | --- |
| `nightsky.settings` | your settings, read-only |
| `nightsky.mod` | `{ id, name, version, folder_name }` |
| `nightsky.version` | `{ nightsky = "1.2.0", api = 1 }` |
| `nightsky.time()` | milliseconds since the mod started |
| `nightsky.log(text)` | a line in `nightsky.log` as `mod <id>: …` (500 characters, 20 a second) |
| `nightsky.after(ms, fn)` | runs `fn` once, at least 50 ms later; returns a handle with `:cancel()` |
| `nightsky.every(ms, fn)` | runs `fn` every `ms`, at least 250; 16 timers at most. Timers pause while the PC sleeps or is locked |
| `nightsky.store.get(key)`, `.set(key, value)`, `.keys()` | values kept across restarts (below) |
| `nightsky.wait(ms)` | in a `command` only, not inside a coroutine of your own: pauses the command up to 5 s (never past its 10 s) without holding anything else up. A waiting command counts as one of your 16 timers; turning the mod off or reloading it drops the wait |
| `require("lib/name")` | runs `lib/name.luau` from your folder once and returns what it returns |

### By permission

| Permission | Functions |
| --- | --- |
| `island` | `nightsky.notify(title, text?)`, `nightsky.chip(label, { icon?, tone? = "plain" \| "good" \| "warn" \| "alert" })`, `nightsky.activity.start(id, { title, … })`, `.update`, `.finish`, `.end`, `.remove`, as scripts have them (see [SCRIPTING.md](SCRIPTING.md)) |
| `windows.read` | `nightsky.focus()`, `nightsky.windows.list()` |
| `windows.control` | `nightsky.windows.minimize(id)`, `.restore`, `.maximize`, `.close`, `.activate`, `.move(id, { x, y, w, h })`, `.topmost(id, on)`, `.to_desktop(id, index)`: each returns `true`, or `false` and why. 30 a second |
| `actions` | `nightsky.run(action)`, any action you could put on a key; `exec:`, `open:` and the like need `programs`, `keys:` and `text:` need `input.send` |
| `input.send` | `nightsky.keys("ctrl+s")`, `nightsky.text("hello")` |
| `media` | `nightsky.media()`: what's playing, as the `media` event gives it |
| `overlay` | `nightsky.overlay.new{…}` (below) |
| `glass` | `nightsky.glass.backdrop(app, {…})`, `.recipe(app, name)`, `.clear(app)` (below) |

Everything a mod shows is labelled with its name: a chip reads `Focus chime · Now in Code`.
Windows running as administrator can be activated and closed, nothing else, and Project Night Sky's own
windows can't be touched.

## Drawing: overlays

Project Night Sky draws; your mod describes. An overlay is a small see-through panel that never takes the
keyboard. Up to 4 per mod.

```lua
local o = nightsky.overlay.new({ anchor = "top-right", margin = 16, w = 240, h = 60, monitor = "focus" })
-- placed:  { x = 20, y = 20, w = 240, h = 60, monitor = "primary" }   (or a monitor number)
-- or over a window, following it: { window = id, inset = 0 }
o:clear()
o:rect({ x = 0, y = 0, w = 240, h = 60, radius = 12, fill = "surface", stroke = "line", width = 1 })
o:text({ x = 16, y = 18, text = "Build passed", size = 14, weight = "semibold", colour = "ink" })
o:icon({ x = 200, y = 18, name = "check", size = 20, colour = "good" })
o:ring({ x = 210, y = 30, radius = 10, value = 0.25 })
o:line({ x1 = 16, y1 = 48, x2 = 224, y2 = 48, colour = "#FFFFFF40" })
o:present()               -- what was drawn since clear() shows, all at once
o:show(false); o:opacity(0.5); o:move({ … }); o:close()
local w, h = o:size()     -- an overlay over a window takes the window's size
```

- `text` takes `font = "ui" | "mono"`, `size` 8 to 72, `weight` (`regular`, `medium`,
  `semibold`, `bold` or 100 to 900), `align` (`left`, `centre`, `right`) and `max_w`, past which
  it's cut off.
- Colours are `#RRGGBB[AA]` or a theme word: `ink`, `ink-2`, `surface`, `line`, `accent`, `good`,
  `warn`, `signal`. Theme words follow the user's theme.
- Clicks: create it with `clickable = true`, add `o:region({ name = "ok", x, y, w, h })`, and
  clicks there arrive as `overlay_click`. A clickable overlay takes clicks on everything it drew, also
  outside its regions. Without `clickable` it lets every click through.
- Limits: 2000 shapes a present, 30 presents a second, 500 characters of text a call, 64 regions,
  4096 pixels a side. Overlays hide while a full-screen app or game is in front and while the
  window they're over is minimized.
- Every mistake (a missing field, a colour that isn't one) raises in your call, with the line.

## Storage

`nightsky.store` keeps nil, booleans, numbers, text and tables of them (a list, or text keys; 8
deep) for your mod alone, in `%LOCALAPPDATA%\Project Night Sky\mods\<id>\store.json`. It's written 2 s after
the last change and when the mod stops. 256 KB at most: a `set` past that raises. `set(key, nil)`
removes a key.

## Glass

With `glass`, a mod can ask Project Night Sky's Glass to style **apps listed in one of the mod's own
`app_list` settings** — so every app a mod changes is one the user typed in.

```lua
nightsky.glass.backdrop("notepad.exe", { kind = "acrylic", dark_title = true, corners = "round" })
nightsky.glass.recipe("notepad.exe", "alpha-text")
nightsky.glass.clear("notepad.exe")
```

- `backdrop` options: `kind` (`acrylic`, `mica`, `tabbed`, `none`), `dark_title`, `corners`
  (`round`, `small`, `square`), `border` (`#RRGGBB` or `none`), `title` (`#RRGGBB`), `extend`.
- Recipes are Project Night Sky's own: `transparent-classic`, `alpha-text`, `dark-colours`, `keep-backdrop`.
  A recipe needs the app switched on for Glass's inside layer in Settings › Windows › Glass, which a mod can't
  do; the inside layer then applies its recipes together.
- The user's own rule for an app always wins; Glass's safety rules (no games, administrator or
  protected apps, browsers; see [GLASS.md](GLASS.md)) still apply. Both return `false` and why when Glass is off.
- What a mod asked for ends with it: off, stopped or removed, Glass forgets it.

## Budgets: a broken mod never breaks Project Night Sky

| Limit | Value | When it's hit |
| --- | --- | --- |
| `main.luau` and `start` | 1 s | the mod doesn't start; the row says why |
| a handler or timer | 250 ms | that call is stopped: one strike |
| a `command` | 10 s | as above |
| memory | `memory_mb` | the call fails: one strike |
| processor | 1 s of every 5 s | the mod is paused for 10 s ("Paused for a moment") |
| events waiting | 256 | the oldest repeat is dropped first, then the count is in `dropped` |

Five strikes in a minute stop the mod until you press **Start again** on its row (or save a fix).
Each mod has its own Luau state, budget and strikes: one mod's mistakes never reach another's.

## Sandbox

Mods run in Luau's sandbox: no `io`, `os.execute`, `loadfile`, `dofile`, `debug` or `getfenv`;
`require` reaches only `.luau` files in your folder. The `nightsky` table and `nightsky.settings` are
read-only. Globals you set are your own.

## Versions

- `nightsky` is checked against Project Night Sky's own version. Outside the range, the mod isn't started and its row
  says so.
- `api` is the level of the functions here. Within a level, things are only added. A mod that asks for a
  higher level than Project Night Sky has isn't started.

## Checking a mod

- The row on Settings › Mods says Running, Off, Stopped (with the error and **Start again**),
  Couldn't start, or what it isn't allowed; the mod's page shows the last error in full.
- `nightsky.log` lines go to `%LOCALAPPDATA%\Project Night Sky\nightsky.log`, with every error a mod made.
