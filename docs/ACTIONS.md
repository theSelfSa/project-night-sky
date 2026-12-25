# Actions

An action is what a key, a wheel item or the dial does. Settings lists the common ones by name. This is
how each is written in `nightsky.toml`, in a [script](SCRIPTING.md) or after `nightsky run`.

```toml
[controls.map]
"ctrl+alt+shift+j" = "window:pip"
"ctrl+alt+shift+l" = "files:open:D:\\Pictures"
"ctrl+alt+shift+u" = "none"          # nothing: the key is the app's again
```

An action can also be a list, run in order: `["text:Hello", "keys:enter"]`.

In the table, a row's first action shows the whole form. Short ones after it leave out the same start, so
`minimize` after `window:maximize` is `window:minimize`.

| Area | Actions |
| --- | --- |
| Keys and text | `keys:<combination>`, `text:<text>`, `type`, `type:<action>` (runs it, then types) |
| Wheels and lists | `wheel:<name>`, `list:apps`, `list:games`, `list:sound`, `list:layouts`, `list:desktops`, `list:activities`, `switch` |
| Media | `media:play_pause`, `media:next`, `media:previous`, `media:stop`, `media:shuffle`, `media:repeat`, `media:seek:+10` |
| Volume | `volume:<whose>:+5`, `mute:<whose>`, `mic:toggle`. Whose is `playing`, `master`, `focused`, `background` or a program such as `spotify.exe` |
| Sound devices | `output:<name>`, `audio:connect:<name>`, `audio:disconnect:<name>` |
| Windows | `window:maximize`, `minimize`, `restore`, `close`, `end`, `top`, `pip`, `all`, `layout:<n>`, `size:+1`, `move:+1`, `opacity:-5` |
| Browser pop-outs | `window:back_to_tab`, `window:close_pop_out` |
| Desktops | `desktop:new`, `close`, `next`, `previous`, `go:<n>`, `pin`, `panel`, `move:<where>` (and go with it), `send:<where>` (and stay). Where is `next`, `previous`, `new` or a number |
| Wallpaper | `wallpaper:pick`, `next`, `previous`, `random`, `shuffle`, `keep`, `never`, `back`, `folder`, `set:<name>`, `<file>`, `we:<id>` (Wallpaper Engine), `lively:<id>` |
| Widgets | `widgets:edit`, `widgets:curtain`, `widgets:idle` (the idle clock) |
| Project Night Sky | `nightsky:start`, `dock`, `dashboard`, `settings`, `clipboard`, `keys`, `plain`, `island`, `monitor`, `lookup`, `expand`, `swap`, `handback` |
| Files | `files:open`, `files:open:<folder>`, `menu:context` (the menu for what's selected) |
| Time | `countdown:<minutes>`, `countdown:stop`, `stopwatch`, `stopwatch:stop`, `timer:+5` (the focus timer) |
| Keep awake | `awake:toggle`, `on`, `off`, `<minutes>`, `app`, `app:<program>`, `more:<minutes>` |
| Sign-in codes | `code:copy` |
| Screen and pointer | `brightness:+5`, `scroll:vertical:120`, `pointer:x:+16`, `pointer:y:+16`, `click`, `click:right` |
| The PC | `system:lock`, `sleep`, `restart`, `shutdown`, `signout`, `empty_bin` |
| Programs | `run:<command>`, `launch:<file or address>`, `exec:<command line>` (with no window) |
| Extensions | `vscode:…`, `browser:…`, `obs:…`, `govee:…`, `signalrgb:…`; see [INTEGRATIONS.md](INTEGRATIONS.md) |
| Your own | `script:<name>`, `script:<name>:<text>`, `mod:<id>:<name>` |
| The dial | `strength:<0-255>` (how hard the knob clicks) |

A few of these, `type`, `switch`, `wheel:` and `list:`, open something on the wheel rather than run at
once, so they work on a key, a wheel or the dial but not after `nightsky run`.

On the knob, write what each way does, `{ left = "timer:-5", right = "timer:+5" }`, or use a preset:
`volume:playing`, `scroll:vertical`, `seek:5`, `browser:speed`, `govee:brightness`, `script:<name>`.

While the PC is locked, only volume and media actions run.
