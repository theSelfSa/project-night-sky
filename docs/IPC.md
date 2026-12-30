# Project Night Sky local channel

The background app (`nightskyd.exe`) listens on the named pipe `\\.\pipe\nightsky-<session>`, where
`<session>` is the Windows session id, so each signed-in user has their own. Only that user (and
SYSTEM) can open it, and remote clients are refused. A client has to be in the same session: `nightsky`
run over SSH isn't. Messages are JSON, one per line (UTF-8, `\n` at the end), in both directions, at most
4 MiB a line. A client that sends more is dropped. Nothing polls: a client waits on its read. A client that stops reading loses
messages once 512 are waiting for it.

Clients in this repository: the settings app, `nightsky.exe` (command line, hooks, browser bridge), the
live wallpaper program and the VS Code extension. Rust code uses `nightsky_ipc::Client`; anything else can open the pipe as a
file, once it knows its session id.

An unknown `op` is written to the log and otherwise ignored. Only these get a reply: `status`,
`desktops`, `usage`, `usage_clear`, `tray`, `mods_status`, `wallpaper` and `lock`.

## Client to Project Night Sky

| Message | Effect |
| --- | --- |
| `{"op":"hello","client":"<kind>"}` | Names the client. Send it first. Kinds in use: `settings`, `settings-command`, `cli`, `hook`, `vscode`, `browser`, `browser-context`, `live`, `live-out`. |
| `{"op":"subscribe","topics":["status","input","trace"]}` | Receive broadcasts for those topics. |
| `{"op":"status"}` | Replies with one `status` message (below). |
| `{"op":"run","action":"media:play_pause"}` | Runs any [action](ACTIONS.md), as if a key did. A bad action is logged and does nothing. |
| `{"op":"notify","title":"…","text":"…"}` | Shows a notice on the island. |
| `{"op":"activity","do":"set","id":"build","title":"cargo build","detail":"Compiling","progress":40,"kind":"session","icon":"code","seconds_in":0,"actions":[{"label":"Open","open":"C:\\…"},{"label":"Stop","name":"stop"}]}` | A live activity on the island, put up or brought up to date. `progress` is 0–1 or a percentage (`percent` is always a percentage); `seconds_left` counts down, `seconds_in` counts up; `phase` is `running`, `paused` or `needs_you`; `kind` is `progress` (the default), `call`, `countdown`, `recording`, `session` or `state`; `quiet` keeps it off the island (dashboard and ring only); `app` is a program's file name, for its icon and its icon on the dock; `stale_seconds` is how long it may go without news before it's taken as gone (10 minutes, or 6 hours for a session, call or recording). An update need only say what changed. Up to three `actions`: `run` an action, `open` a file or address, `name` `hide` to put it away, or any other `name`, which comes back to your client as an `activity_action` message. |
| `{"op":"activity","do":"end","id":"build","ok":false,"detail":"Exit code 1"}` | Ends it: done (or failed) for a moment, then gone. `"do":"remove"` takes it away at once. Luau scripts send these two with `nightsky.activity.start`, `update`, `finish` and `remove` (see [SCRIPTING.md](SCRIPTING.md)): the same fields, checked in the script, an id of the script's own (`<script>:<id>`), and a button's `name` calling the script back. |
| `{"op":"desktops"}` | Replies with one `desktops` message (below). |
| `{"op":"desktop","do":"new","name":"Work"}` | Changes the virtual desktops. `do` is `new` (optional `name`, and `go` to switch to it), `close`, `rename` (`name`), `reorder` (`to`), `go` or `wallpaper` (`path`), each naming its desktop by `id` (as `desktops` gives it), or by `index` (from 0). One that names neither does nothing. |
| `{"op":"usage","top":30}` | Replies with one `usage` message: whether counting is on, how many days are kept and since when, and the `top` most used as `{"what":"Browser \| function: Tabs","count":96}`. `what` is where (the context, and the app's name) and what (`key:`, `wheel:`, `open:`, `turn:`, `function:`, `can't:`, how a function ended, or a volume turn right after one ended). For checks: `nightsky usage`. |
| `{"op":"usage_clear"}` | Forgets every count, `usage.json` too, and replies with the empty `usage` message. `nightsky usage clear`. |
| `{"op":"dashboard","open":true}` / `{"op":"dashboard","scroll":1}` | Opens the island's dashboard without the pointer (it stays up 12 s; `"open":false` closes it), or moves it that many panes. For checks: `nightsky dashboard open`. |
| `{"op":"simulate","control":"top_left","pressed":true}` | A dial event without the dial. Controls: `top_left`, `top_middle`, `top_right`, `side_left_upper`, `side_left_lower`, `side_right_upper`, `side_right_lower`, `knob_click`, `knob_left`, `knob_right`, `knob_press_left`, `knob_press_right`. `pressed` is true unless you say otherwise; a knob notch needs only `true`. `"hand":"mouse"` or `"keyboard"` acts as those instead. As on the dial, the `knob_click` after a `knob_press_*` is the knob let go, and does nothing. For checks: `nightsky press`, `nightsky turn`. |
| `{"op":"panel","do":"nightsky"}` | Opens Project Night Sky's menu on the dock. Any other `do` closes the panel. For checks: `nightsky panel nightsky`, `nightsky panel close`. |
| `{"op":"start","do":"open"}` | Project Night Sky's Start: `open`, `toggle` or `close`. |
| `{"op":"tray"}` | Replies with one `tray` message: every icon the dock's tray holds, and how its app is told of clicks. `nightsky tray`. |
| `{"op":"widgets","do":"edit"}` | The desktop widgets, below. |
| `{"op":"cutout","do":"choose","path":"C:\\…\\subject.png"}` | Your own cutout of the wallpaper's subject: a transparent PNG in the wallpaper's shape, kept (scaled to the picture) for the picture on every screen, on one (`"screen":"<id>"`, as `status.cutout` names them) or for one picture (`"picture":"<path or we:id>"`). `"do":"forget"` forgets it the same way. Ink bleed and Dust gather round it, and the desk clock may sit a little behind it. It's done in the background: `status.cutout` says how it went. |
| `{"op":"wallpaper","do":"status"}` | Wallpapers, below. |
| `{"op":"lock","do":"status"}` | Project Night Sky's lock screen: `status`, `try` (plays the design named in `design`, or the next one, without locking) or `look` (look again whether it's set up). Replies with one `lock` message, its `answer` inside. |
| `{"op":"menu","do":"pictures","styles":["blades"],"width":564,"height":600}` | The right-click menu: `pictures` (each style named, as a PNG in base64, in the look that's on; with `look`, `{"theme":…,"ink":…}`, only if that's the one, or else `other`) or `try` (opens one that does nothing). Replies with one `menu` message, its `answer` inside. |
| `{"op":"timer","minutes":25}` | Starts the focus timer, up to 240 minutes (a live activity with +5 min and Stop). `0` stops it. |
| `{"op":"switcher","do":"open"}` | The window switcher: `open`, `next`, `previous`, `pick` or `cancel`. |
| `{"op":"theme_try","json":"<theme.json as text>"}` | Shows a theme that isn't saved, from the Studio. It goes away 10 s after the last change. |
| `{"op":"theme_try_end"}` | Ends that now. |
| `{"op":"look","do":"try","appearance":{"theme":"washi"}}` | Draws everything in another look, given whole as `[appearance]` has it, for 15 s or until `"do":"end"`; nothing is saved. `"do":"plain"` draws plain Graphite, or your look again (`"on":true` or `false` sets it). `"do":"sound"` plays one of the sound pack's sounds, and `"do":"again"` draws everything once more. `status.look` says how it stands. |
| `{"op":"mods_status"}` | Replies with one `mods_status` message: each mod running, stopped or busy, and which of Project Night Sky's parts Windhawk's mods hold off (`windhawk`). |
| `{"op":"mod_restart","id":"hello-front"}` | Starts a mod again after its errors stopped it. |
| `{"op":"context","url":"www.youtube.com/watch"}` | From `browser-*`: address of the page in front, for `match.url`. |
| `{"op":"context","notice":"1.5×"}` | From `browser-*`: what a video command did, shown on the island. |
| `{"op":"edit_mode","on":true}` | Settings window focused: the dial moves around Settings instead of acting. The System wheel still opens and keeps the dial while it's up. Only counts while `nightsky-settings.exe` is in front. |
| `{"op":"pause"}` / `{"op":"resume"}` | Hands the dial back to its stored shortcuts / takes it again (so does a double click on the paused dial's knob). |
| `{"op":"reload"}` | Reads `nightsky.toml` again. |
| `{"op":"reload_data"}` | Reads the dock's pins (`dock.json`) and what typing learned (`typing.json`) again, for after an import. Project Night Sky otherwise reads them only when it starts, and writes over them. Typing that's open closes. |
| `{"op":"glass","do":"kill"}` | Glass's kill switch: Project Night Sky's DLL leaves every app and stays out. `"do":"revive"` lets it back in; `"do":"allow","app":"C:\…\app.exe"` allows an app the crash watch turned off again. |
| `{"op":"autostart","on":true}` | Start with Windows on or off (the scheduled task's sign-in trigger; the per-user Run key on a build with no task). |
| `{"op":"quit"}` | Stops Project Night Sky; it hands the dial back first. |

### Widgets

`{"op":"widgets","do":…}` is answered with one `{"type":"widgets","answer":{…},"re":…}`, where `re` is the
request's own, if it had one. An answer has `ok`, and `error` in words when that's false. Subscribe to `widgets`
for a `{"type":"widgets","list":{…}}` whenever the list changes, whoever changed it.

| `do` | What it does |
| --- | --- |
| `list` | What's on each screen: its `rect` in pixels, its `size` in the units widgets are placed in, each widget's `id`, `kind`, `rect`, `own` options and how well it reads, the options all of them share (`shared`), what can be undone, the saved desktops, and what the editor is doing |
| `kinds` | Every kind of widget with its options, the ready-made backgrounds, typefaces and desktops |
| `act` | Changes something: `"act":{"do":"set","id":3,"key":"tilt","value":5}`. Without an `id`, `set`, `reset`, `preset` and `fix` are for every widget. The others: `zoom`, `kind`, `add` (`kind`, `at`), `remove`, `twin`, `lock`, `behind`, `front`, `auto` (`on`), `spot` (`col`, `row`), `at` (`x`, `y`), `nudge`, `fit`, `copy`, `paste`, `share`, `arrange`, `ready` (`name`), `clear`, `undo`, `redo`. `"hold":true` while a slider or a drag goes on makes it one step to undo |
| `save`, `load`, `forget` | A saved desktop, by `name` |
| `picture` | A drawing on the wallpaper that's there now, as a PNG: `of` a `kind`, `preset`, `face`, `ready` or `saved` one by `name`, or `now`; `width` and `height` in pixels |
| `edit`, `close`, `choose`, `try`, `dip` | The editor: opens it, closes it, chooses a widget by `id`, tries the widgets out (`on`), takes a colour from the wallpaper for the option `key` |
| `curtain` | Draws the privacy curtain or takes it away; `"on":true` or `false` sets it |
| `fonts`, `panel`, `reload` | Opens the fonts folder; opens the editor's side panel; reads the widgets' file again |
| `reset_layouts`, `clear_pins` | From before: every widget finds its place again; nothing |

`screen` names a screen, as `list` has it. Without one it's the screen of the chosen widget, else the main one.
For checks: `nightsky widgets edit`, `nightsky widgets curtain`, `nightsky widgets reset`.

The settings window itself may send only `status`, `pause`, `resume`, `edit_mode`, `autostart`,
`theme_try`, `theme_try_end`, `look`, `reload_data`, `desktops`, `desktop`, `usage`, `usage_clear`, `glass`,
`mods_status`, `mod_restart`, `wallpaper`, `widgets`, `cutout` and `lock`. The Rust side refuses
anything else, so a page that went wrong can't start things on your PC.

### Wallpapers

`{"op":"wallpaper","do":"…"}` replies with one `{"type":"wallpaper","answer":…}`. An answer that isn't
data is `{"ok":true}`, or `{"ok":false,"error":"…"}`.

| `do` | Does |
| --- | --- |
| `status`, or nothing | What the sources, Wallpaper Engine, Lively and the live scenes are doing |
| `everyday` | The set in use, whether rotation is held, and how many are in the history |
| `history`, `clear_history` | The last wallpapers shown; forgets them |
| `go` (`key`) | One from the history again |
| `back`, `pin`, `never` | As the actions `wallpaper:back`, `wallpaper:keep` and `wallpaper:never` |
| `hidden`, `unhide` (`key`) | The wallpapers you hid; shows one again |
| `sets`, `use_set` (`name`), `unpick` (`set`, `key`) | The sets; puts one in use; takes a picture you added out of one |
| `folder` (`path`) | Shows one from a folder just chosen |
| `daily`, `next_online`, `keep` | Online pictures: today's, the next one, keeps the one shown |
| `import` (`heic`, `folder`) | Brings in a macOS dynamic wallpaper |
| `engine_library` (`screen`?), `engine_open` (`id`, `screen`?), `engine_close` (`screen`), `engine_prop` (`id`, `screen`, `key`, `value`) | Wallpaper Engine's items: lists, opens, closes, and changes a setting of one |
| `lively_open` (`id`, `screen`), `lively_close` (`screen`?) | The same for Lively |

### Between Project Night Sky's own parts

These are listed so that the log makes sense. They can change at any time.

| Message | From |
| --- | --- |
| `{"op":"live_note","note":"ready"}` | The live wallpaper program: `ready`, `first_frame`, `still` or `trouble`. |
| `{"op":"wheel_pointer","what":0,"far":0}` | Tests: what the wheel's window reports about the pointer. |
| `{"op":"chip","label":"…","icon":"…","tone":"good"}` | A mod's `nightsky.chip`. |
| `{"op":"mod_window","do":"minimize","id":42}` | A mod's `nightsky.windows` functions. |
| `{"op":"mod_glass","do":"backdrop","app":"notepad.exe","rule":{}}` | A mod's `nightsky.glass` functions: `backdrop`, `recipe`, `clear` or `clear_all`. |
| `{"op":"mods_listen","bits":0}` | The mods' thread: which events any mod listens to, so the rest cost nothing. |

`chip`, `mod_window` and `mod_glass` are taken only from a mod (a client whose kind starts with
`mod:`), and `mods_listen` only from the mods' thread. See [MODS.md](MODS.md) for what a mod may do.

## Project Night Sky to client

| Message | When |
| --- | --- |
| `{"type":"status","connected":true,"paused":false,"profile":"YouTube","context":"Video","battery":82,"focus":{"exe":"zen.exe","title":"…","url":"…"},"clients":["settings","vscode"],"autostart":true,"version":"1.0.0","uptime_s":120,"memory_kb":4500,"scripts":"C:\\…\\scripts"}` | Reply to `status`; topic `status` on any change. |
| `{"type":"activity_action","id":"ipc:build","action":"stop"}` | One of your activity's buttons was pressed (its `name`). |
| `{"type":"desktops","list":[{"id":"…","name":"Desktop 1","named":false,"windows":3,"apps":["C:\…\zen.exe"]}],"current":0,"full":true}` | Reply to `desktops`. `full` is false when this Windows doesn't let Project Night Sky rename, reorder or move windows. |
| `{"type":"input","control":"knob_turn","pressed":true,"right":true}` | Topic `input`: every dial press and release. The knob's two turns arrive as `knob_turn` and `knob_press_turn`, and `right` says which way. Nothing is sent while the dock, a panel or the dashboard has the dial, or while a wheel or typing is up. |
| `{"type":"trace","profile":"YouTube","text":"…"}` | Topic `trace`: what the engine did with a press, with typed text left out. |
| `{"type":"command","command":"editor.action.marker.next"}` | To `vscode` clients, for `vscode:` actions. |
| `{"type":"command","command":"seek","value":-5}` | To `browser` clients, for `browser:` actions. |

In `status`:

- `profile` is the app entry in use, such as YouTube, and `context` is the kind of app (Video, Music,
  Browser, Work or Game).
- `app_wheel` is the title of the App wheel here.
- `battery` is a percentage, or `null` until the dial has said.
- `clients` lists the kinds connected now.
- `scripts` is the folder scripts live in.
- `memory_kb` is memory only Project Night Sky uses, and `null` if Windows didn't say. `heap_kb` is what
  its heap has in use, then what it keeps for later.
- `shortcuts_taken` lists keys another app has, and `shortcuts_typing` keys left to your keyboard layout.
- `win_key` says how Start is taken from Windows (`path` is `shell` or `hook`), whether the administrator
  `helper` runs, whether Win+A and Win+W are taken now, and whether a `screen_reader` runs, which leaves
  Start and Win+A to Windows.
- `wallpaper`, `wallpapers`, `look`, `switcher`, `dock`, `island` and `windhawk` say how those stand; the
  last four name Windhawk's mods that hold a part of Project Night Sky off.
- `window_effects` says what other apps' windows do: the style of `minimize` and
  `close`, `glide` and `snap`, `held_by` (what holds them off: a
  Windhawk mod that does the same, or calm motion), `ready` (the graphics card is set for them),
  `flights` so far, and the last one's `first_frame_ms` and `worst_frame_ms`.
- `desk` says what the desktop widgets do: `on`, whether the `curtain` is drawn, `editing`, `locked`,
  `display_on`, `saver` (battery saver), how many screens are `covered` by a maximized or
  full-screen window, the `fonts` found in the fonts folder, whether the desktop `layer` is up, how
  often it woke (`wakes`) and drew (`draws`), and how many desktops are `saved`. Per screen: its
  `rect` and `scale`, the picture `read` (its content `key`, how long reading took in `ms`, whether it
  stands `still`, whether it has `scenery` to stand behind and its pixels are ready
  (`subject_pixels`)), whether it's still `unread`, and each widget's `id`, `rect`, `contrast`, `ink`,
  `shade`, whether it's `behind` the scenery, `shown`, how much (`alpha`), its windows and whether it's
  `moving`. Also what the media widget is `playing` (`title`, the session's `app`, `playing`, whether it
  has `art`), whether it has `lyrics`, the `spectrum` while it runs (the `app` it listens to, its
  `pid`, or `whole_output` when no process was found, and its `peak` band, 0 to 1), whether the PC's
  `meters` run, the `weather` (not asked, a forecast's `place`, `temp_c`, `hours` and `age_s`, or
  `failed_s_ago` and whether one is `kept`) and how many `meetings` the calendar has.
- `cutout` says what your own cutouts are: per screen the `screen`, the `picture` it shows (as
  chosen: a file, `we:<id>` or a video), its `name` and whether it `has` a cutout; how many are
  `kept`, whether one is being kept or forgotten now (`working`), and how the `last` went (`what`,
  the `picture`'s name, an `error`).
- `glass` says what Glass does to other apps' windows: `on`, `active` (on and held by nothing),
  `held_by` (Windhawk's Translucent Windows while it's on), the `windows` it changed and
  `applied` changes so far, per app its `rule`, `windows`, whether its `inside` layer is in, and
  which values went back as the app's defaults (`restored_as_default`), because Windows can't read
  them; under `inside`, whether an app `wanted` it, what `held` it, the `dll` it uses, the
  `kill_key`, and the apps the crash watch `turned_off`. `errors` lists the latest things that
  went wrong.

## Example (PowerShell)

```powershell
$pipe = [System.IO.Pipes.NamedPipeClientStream]::new('.', "nightsky-$((Get-Process -Id $PID).SessionId)", 'InOut')
$pipe.Connect(1000)
$w = [System.IO.StreamWriter]::new($pipe); $w.AutoFlush = $true
$r = [System.IO.StreamReader]::new($pipe)
$w.WriteLine('{"op":"hello","client":"script"}')
$w.WriteLine('{"op":"status"}')
$r.ReadLine()
```
