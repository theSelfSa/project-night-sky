# Integrations

Everything here is optional. An integration adds what a shortcut can't do. Most are
[actions](ACTIONS.md) you can put on a key, a wheel or the dial, in Settings under Keys and mouse, Wheels
and Dial, or in `nightsky.toml`. What needs an address or a password is under Settings › Connections.

## VS Code

Extension in [`integrations/vscode`](../integrations/vscode/README.md).

- `vscode:<command id>` runs a VS Code command in the window in front;
  `vscode:<command id>|<JSON args>` for commands with arguments.
- The VS Code App wheel already has Terminal, Run / debug and Git without the extension.

## Browsers (Zen, Firefox, Chrome, Edge, Brave, Vivaldi, Opera)

Extension in [`integrations/browser`](../integrations/browser/README.md), bridged through
`nightsky.exe native-host`. The installer registers the bridge for you.

- Knob presets `browser:seek[:<s>]`, `browser:speed`, `browser:chapter`, and on YouTube Shorts
  `browser:shorts` (the next or previous Short, by the page's own buttons).
- Actions `browser:captions`, `browser:play_pause`, `browser:restart`, and `browser:skip_ad`
  (YouTube's own Skip button, when it shows one).
- `match = { url = "youtube.com/watch" }` makes an app profile for one site.
- On YouTube the page says what's on, so the wheels can show it:
  - theater, mini player and captions are marked on the wheel;
  - Skip ad shows in View only while an ad plays;
  - Shorts get their own wheel;
  - Speed shows its value as you turn it;
  - on a live stream, Speed says there's none.
  That's the page's state only (which views are on, live, the speed), sent when it changes. It
  reads YouTube's page as it is today, so a change on their side can stop it until Project Night Sky is updated.

Without the extension, YouTube, Netflix and other sites still work through their own keys,
which Project Night Sky knows. Full screen and a popped-out video are still marked, from their windows.

The same extension and bridge work in Chrome and Edge: the YouTube state above was read the same in
a test with Chrome 146. `nightsky native-host install` registers the bridge for Chrome, Edge and Brave;
Vivaldi and Opera read Chrome's entry.

### Popped-out videos

A pop-out is known from its window, without the extension:

| Browser | Window | Back to tab | Its keys |
| --- | --- | --- | --- |
| Zen, Firefox | class `MozillaDialogClass`, on top | button `unpip`, else Shift+Esc | Space, arrows, Ctrl+arrows, `<` `>`, F, Ctrl+W |
| Chrome, Edge, Brave, Vivaldi | class `Chrome_WidgetWin_1`, on top, no maximise; titled "Picture in picture" in the browser's language | button `OverlayWindowBackToTabButton` | Space, Left / Right (10 s), Alt+F4 |
| The same, a page popped out (document picture-in-picture) | as above, with its page's title | button `BackToTabButton` | the page's |

App entries match one with `match = { pop_out = "video" }` or `"page"`. `window:back_to_tab` and
`window:close_pop_out` press the pop-out's own buttons. An item with `do = "none"` and
`why = "..."` stays greyed in its place and says why when chosen.

## Live activities

What's going on stays in view on the island:

- calls (any app on the microphone, with its mute) and [incoming calls](#incoming-calls);
- sign-in codes that come in a notification;
- file copies in File Explorer, browser downloads (with the extension) and Steam downloads;
- timers, the stopwatch, the focus timer and keep awake;
- your next meeting;
- recording and streaming in OBS;
- a Windows update waiting for a restart;
- the game you're playing, and videos popped out of the browser;
- Claude Code and Codex sessions, VS Code tasks and debugging (with the extension), and long PowerShell
  commands;
- headphones connecting, charging and low battery;
- anything you send from a script or a program.

What needs you comes first, with one short sound. Click the island for an activity's buttons. The
dashboard and Activities on the Tools wheel list them all, and an app's icon on the dock shows its
progress. Settings › Island › Live activities has a switch for each source and for the sound.

### Incoming calls

An app shows an incoming call as a notification marked as a call (`scenario="incomingCall"` in
Microsoft's notification format: the one that stays up and rings). That one is a needs-you activity,
"Incoming call · WhatsApp" with who's calling, Open (the app) and Put away, and it goes when the
notification does: answered, declined or missed. A message that says "call" is still a message.

- Windows' notification listener gives an app's notifications and their words, but not whether one
  is a call. Windows keeps each notification as the app sent it in your notification store
  (`%LOCALAPPDATA%\Microsoft\Windows\Notifications\wpndatabase.db`); Project Night Sky reads it there,
  read-only, and only for notifications the listener gives. The store isn't documented, so if a
  Windows update changes it, nothing is taken for a call.
- It needs notifications on in Windows, and "Notifications by the clock" and Calls on in Settings.
  Nothing is read with those off.
- An app that rings in a window of its own, without a notification, doesn't show. WhatsApp marks its
  call notifications. Teams and Phone Link haven't been checked.

### Timers

The Activities ring starts a 5 or 25 minute timer and the stopwatch. On a key or a wheel:
`countdown:<minutes>` (again while one runs adds the minutes), `countdown:stop`, `stopwatch`
(starts, pauses, goes on) and `stopwatch:stop`. A timer that's done needs you until you choose
Done, or +1 min. Both carry on if Project Night Sky starts again.

From any script: `nightsky activity set <id> --title "Backup" --progress 40` (a percentage), then
`nightsky activity end <id>`; `nightsky track -- <command>` shows a command while it runs and ends
done or failed with its exit code. Programs use the `activity` message in [IPC.md](IPC.md).

### Calendar

Paste your calendar's private iCal address under Settings › Connections › Calendar
(Google Calendar: Settings > your calendar > Secret address in iCal format; Outlook on the web:
Settings > Calendar > Shared calendars > Publish a calendar). The next meeting counts down from 15
minutes before it starts, with Join when it has a Meet, Teams, Zoom or Webex link.

### PowerShell

Settings › Connections › PowerShell copies a few lines for your `$PROFILE`: any command
that took 10 seconds or more then says done or failed on the island. They read PowerShell's own
history (your history settings stay as they are), give your prompt `$?` and `$LASTEXITCODE` back as
they were, and show only the command and its first word.

## Claude Code

Each session live on the island: working (with what it's doing, such as Editing dock.rs, and for how
long), needs you (with its question, coming first), then done or failed.

In Settings › Connections, copy what Claude Code and Codex gives you and paste it into
`~/.claude/settings.json`. It names `nightsky.exe` in full, since that isn't on your PATH. It looks like
this, with your own path, and the same for `UserPromptSubmit`, `PreToolUse`, `PostToolUse`,
`PostToolUseFailure`, `PermissionRequest`, `StopFailure` and `SessionEnd`:

```json
"hooks": {
  "Stop": [{ "hooks": [{ "type": "command", "command": "\"C:/Users/you/AppData/Local/Project Night Sky/nightsky.exe\" hook claude" }] }],
  "Notification": [{ "hooks": [{ "type": "command", "command": "\"C:/Users/you/AppData/Local/Project Night Sky/nightsky.exe\" hook claude" }] }]
}
```

The hook never blocks or fails Claude Code, and when Project Night Sky isn't running it does nothing. The notice
names the project folder (`Claude Code · my-app`, then `done`). `Stop` and `SubagentStop` say done,
`Notification` and `PermissionRequest` say needs you, and `StopFailure` and `PostToolUseFailure` say
hit an error. `nightsky hook codex` works the same way for Codex.

## Venuta

The dial's top middle key is Like in Venuta, and the App wheel has Desktop lyrics. For these, set these global shortcuts in Venuta > Settings > Shortcuts:

| Venuta action | Shortcut |
| --- | --- |
| Like | `Ctrl+Alt+Shift+L` |
| Desktop lyrics | `Ctrl+Shift+D` |

## OBS Studio

Turn on Tools › WebSocket Server Settings in OBS. Then fill in the address, port and password under
Settings › Connections. It starts on `127.0.0.1`, port `4455`.

The password goes in Windows Credential Manager, never in your settings file. The address and port
are `host` and `port` under `[integrations.obs]` in `nightsky.toml`.

| Action | Does |
| --- | --- |
| `obs:record`, `obs:stream` | start / stop recording, streaming |
| `obs:replay` | start / stop the replay buffer |
| `obs:replay_save` | save the replay buffer |
| `obs:scene:next`, `obs:scene:previous`, `obs:scene:<name>` | switch scenes |
| `obs:mute:<input>` | mute / unmute an audio input |

## Lights

- **Govee** (LAN API): turn on LAN Control per light in the Govee Home app. Project Night Sky finds lights on
  the network. You can also list them under Settings › Connections › Govee lights, or as
  `[integrations.govee] ips = [...]` in `nightsky.toml`. Actions `govee:toggle`,
  `govee:on`, `govee:off`; knob presets `govee:brightness[:<step>]`, `govee:temperature`.
- **SignalRGB**: turn on its HTTP API (needs Pro). Actions `signalrgb:next`,
  `signalrgb:previous`, `signalrgb:shuffle`, `signalrgb:on`, `signalrgb:off`, `signalrgb:brightness:+10`.

## Android (adb) and any command

`exec:<command line>` runs a program without a window, for example with
[adb](https://developer.android.com/tools/adb) over USB or Wi-Fi. An app entry fills in its
context's intents. In Work, the knob turns volume and its click is play / pause, the upper
left side key is back, the top middle key main and the top right key next:

```toml
[[app]]
name = "Phone"
match = { exe = "scrcpy.exe" }
context = "work"
intents.volume = { left = "exec:adb shell input keyevent 25", right = "exec:adb shell input keyevent 24", label = "Phone volume" }
intents.play_pause = { do = "exec:adb shell input keyevent 85", label = "Play / pause" }
intents.back = { do = "exec:adb shell input keyevent 4", label = "Back" }
intents.main = { do = "exec:adb shell input keyevent 3", label = "Home" }
intents.next = { do = "exec:adb shell input keyevent 187", label = "Recents" }
```

## Scripts

`script:<name>` runs `%APPDATA%\Project Night Sky\scripts\<name>.luau`; see [SCRIPTING.md](SCRIPTING.md).

## Your own program

Anything can talk to Project Night Sky over its local channel: see [IPC.md](IPC.md).
