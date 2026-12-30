# What leaves your PC

There are no accounts, no telemetry and no crash reports. These are the only times Project Night Sky goes online:

| When | Who it asks | What it sends |
| --- | --- | --- |
| You turn weather on (off by default), or add a weather widget; every 30 minutes at most while it shows | `wttr.in` | The city you set. With none set, wttr.in goes by your internet address |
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

[STORAGE.md](STORAGE.md) lists what is kept on your PC, and [SECURITY.md](../SECURITY.md) what to know before you
trust it.
