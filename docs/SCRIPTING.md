# Scripts

When an action is not enough, a key or the knob can run a small [Luau](https://luau.org) script.

```toml
[contexts.work]
top_middle = "script:date"               # a key: runs date.luau
knob_turn = "script:stepper"             # the knob: -1 or +1 per notch
side_left_upper = "script:date:time"     # text after the name is passed in
```

Scripts live in `%APPDATA%\Project Night Sky\scripts\<name>.luau`. To open the folder, go to
Settings › Project Night Sky › Your settings file › Scripts folder. The first run puts three examples there: [`date.luau`](../examples/scripts/date.luau),
[`stepper.luau`](../examples/scripts/stepper.luau) and [`progress.luau`](../examples/scripts/progress.luau)
(a live activity the knob moves along).

## Shape

A script returns the function Project Night Sky calls each time:

```lua
local count = 0              -- runs once; locals keep their value between calls

return function(input)       -- nil for a key, -1/+1 for a knob notch, or the text after the name
	count += 1
	nightsky.notify("Pressed", `{count} times`)
end
```

The file loads again when you save it (state starts over). Scripts run one at a time on their
own thread, so a slow script never holds up the dial.

## The `nightsky` table

| Function | Does |
| --- | --- |
| `nightsky.run(action)` | runs any [action](ACTIONS.md), e.g. `"media:next"`, `"volume:playing:+4"`, `"obs:record"`, `"exec:adb shell input keyevent 4"` |
| `nightsky.keys(combo)` | a shortcut, e.g. `"ctrl+shift+p"` |
| `nightsky.text(text)` | types text |
| `nightsky.notify(title, text?)` | a notice on the island |
| `nightsky.wait(ms)` | pauses the script (at most 5000 ms each) |
| `nightsky.focus()` | `{ exe, title, url }` of the window in front |
| `nightsky.time()` | milliseconds since the script loaded |
| `nightsky.log(text)` | a line in `%LOCALAPPDATA%\Project Night Sky\nightsky.log` |
| `nightsky.activity.start(id, fields)` | puts a live activity on the island; `fields` needs a `title` |
| `nightsky.activity.update(id, fields)` | brings it up to date: only what changed |
| `nightsky.activity.finish(id, { ok?, detail? })` | ends it: done (or failed with `ok = false`) for a moment, then gone. Also `nightsky.activity["end"]`, as `end` is a word Luau keeps for itself |
| `nightsky.activity.remove(id)` | takes it away at once |

Actions are checked when called: a typo stops the script with an error on the island.
Everything Luau's standard library offers in its sandbox is there (`string`, `table`, `math`,
`os.date`, `os.time`, …); files, network and other programs are reached only through actions.

### Live activities

`nightsky.activity` sends the local channel's `activity` op (see [IPC.md](IPC.md)), so an activity
from a script looks and behaves like one from any program. The fields are the op's own: `title`,
`detail`, `value`, `icon`, `app`, `kind` (`progress`, `call`, `countdown`, `recording`, `session`
or `state`), `phase` (`running`, `paused` or `needs_you`), `progress` (0 to 1, or a percentage),
`percent`, `seconds_left`, `seconds_in`, `stale_seconds`, `quiet` and `actions`.

```lua
nightsky.activity.start("backup", {
	title = "Backup",
	kind = "progress",
	percent = 0,
	actions = {
		{ label = "Stop", icon = "stop", name = "stop" },  -- comes back as input "stop"
		{ label = "Folder", icon = "folder", open = "D:\\Backups" },
		{ label = "Put away", icon = "close", name = "hide" },
	},
})
nightsky.activity.update("backup", { percent = 40, detail = "12 of 30 files" })
nightsky.activity.finish("backup", { detail = "30 files" })
```

- Ids are the script's own: `backup` in two scripts is two activities.
- Up to three buttons, each with a `label`, an `icon` and one of `run` (any action, checked when
  called), `open` (a file, folder or address) or `name`. A `name` calls the script again with that
  name as its input, as `script:<name>:<text>` does, so the script can act on it. `name = "hide"`
  puts the activity away.
- A mistake (a field it doesn't take, a kind or phase it doesn't know, no title on `start`, more
  than three buttons, a bad action) stops the script with an error, and nothing is sent.
- Text is cut at 200 characters and an id is at most 64. Each call counts towards the 120 a second
  a script may post, so update a progress bar a few times a second, not on every step.
- They show only while live activities are on (Settings › Island › Live activities).

## Limits

- One call may take 10 seconds at most, waits included; then it is stopped with a notice.
- A script may hold 32 MB of memory and post 120 actions, notices and activity changes a second; past that it is stopped.
- Luau is sandboxed: a script cannot change the `nightsky` table or the standard library, and has no
  files or network of its own. That covers Luau and not what actions do. `nightsky.run` can run
  `exec:`, `run:` and `launch:`, so a script can start any program with your rights, as `nightsky.toml` can.
  Only use scripts you trust.
- Errors show on the island as `Script <name>` and in the log with the line number.

## Examples

Open a project folder in VS Code and its terminal:

```lua
return function()
	nightsky.run("exec:cmd /c code C:\\Projects\\my-app")
	nightsky.wait(1500)
	nightsky.keys("ctrl+backtick")
end
```

Per-app behaviour from one key:

```lua
return function()
	local app = nightsky.focus().exe:lower()
	if app == "code.exe" then
		nightsky.keys("ctrl+shift+p")
	elseif app == "figma.exe" then
		nightsky.keys("ctrl+slash")
	else
		nightsky.keys("win+s")
	end
end
```
