# When something is wrong

Start with **Settings › Project Night Sky › Help**. It lists what isn't working and why. It can also copy a report with
versions, the state and the recent log, to paste where you ask for help.

The report leaves out window titles, web addresses, your city, your account's folder, your devices' names,
and whatever notices, mods and scripts said. It names the program in front, and can name other programs and
wallpaper files. The log file itself is not cleaned like this, so send the report and not the log.

Some steps below use the command line tool. It isn't on your PATH, so where you see `nightsky`, write this in
PowerShell:

```powershell
& "$env:LOCALAPPDATA\Project Night Sky\nightsky.exe" status
```

## Project Night Sky isn't running

Open Settings. It says so and starts it. `nightsky start` does the same. If it stops again, open the log under
Project Night Sky › Help › Log.

If it stops by itself more than twice in ten minutes, it stays off and says so, and Windows' own desktop is back.

## You can't read anything

Ctrl+Alt+Shift+Backspace draws everything in plain Graphite. Press it again for your own look, then change
the theme or colours under Themes.

## Shortcuts stop over some windows

Windows hides keys from Project Night Sky while a window that runs as administrator is in front, such as Task Manager.
Windows' own Alt+Tab, Start or volume popup comes up there instead.

Admin windows, under Keys and mouse › Windows' own shortcuts, sets up a small helper that passes Project Night Sky's keys
on. Windows asks for approval once. The helper is optional.

The helper runs as administrator, so know this before you approve it. Project Night Sky checks the helper against a hash
built into `nightsky.exe` before copying it to Program Files. But `nightsky.exe` itself is in a folder your
account can write to, and nothing here is code-signed. A program already running as you could replace it and
wait for you to approve the prompt. Approve that prompt only when you asked for it.

## A part of Project Night Sky doesn't come up

- **It holds off for Windhawk.** While one of Windhawk's mods does the same thing, Project Night Sky's part waits.
  Settings says so on its row. See [WINDHAWK.md](WINDHAWK.md).
- **It needs another part.** Win+A and Win+N need the dock. Settings dims what can't do anything now, and says
  why.
- **A game or a full-screen app has the screen.** Many parts stand aside then.
- **A screen reader runs.** The Windows key and Win+A are Windows' own until it closes.
- **Another app changes the same thing.** StartAllBack, ExplorerPatcher and Open-Shell also replace the
  taskbar or Start. Use one or the other: turn the part off here, or in that app.

## It's hard to see in a contrast theme

Project Night Sky draws with its own colours and doesn't follow Windows' contrast themes yet. Themes › Font and
the plain look, Ctrl+Alt+Shift+Backspace, help some.

## No Wi-Fi networks are listed

Windows only lists networks to apps while its Location is on. The network panel says so, and opens the
page where you turn it on. You stay connected either way.

## Your settings file has a mistake

Project Night Sky keeps running on the last copy that worked, and tells you. Settings offers to put it back.

## Sound

A device that looks connected but plays nothing often has a sound format saved in Windows that no longer
matches the device. Sound › Check my audio finds that out without playing anything, and offers Repair when
that is the cause. `nightsky audio check` and `nightsky audio repair` do the same.

When a device drops, Project Night Sky pauses what's playing and tries once to reconnect. Calls stay on their own output,
because using earbuds' microphone lowers their quality. All of this is under Sound.

## The dial

**It doesn't respond**

1. Look at the Dial page and at Help in Settings. They say what Project Night Sky thinks is going on.
2. Press any key on the dial to wake it. Check that it's charged and still paired in Windows.
3. If Project Night Sky is paused, double-click the knob, or choose Resume in the tray.
4. Close Ulanzi Studio, in the tray too.
5. If keys do nothing in one app only, that app may run as administrator.
6. If the dial lost its pairing, remove the old entry in Windows and [pair it again](DIAL.md#pair-it).

**The volume jumps just after the PC wakes**

Until Project Night Sky has reached the dial, the knob uses the dial's own shortcuts, which change Windows' volume in
bigger steps. Give it a moment before you turn it.

**It does little while the PC is locked**

Only volume and media work then. Windows keeps other programs out of the lock screen.

## Go back to Windows' own

Turn off a part in Settings, and Windows' own is back. To have all of Windows' own back, close Project Night Sky,
in any of these ways:

- Settings › Project Night Sky › Close it.
- The dock: right-click Project Night Sky's icon, then Close Project Night Sky. Without the dock, it's the icon by
  Windows' clock.
- **Ctrl+Alt+Shift+Esc**, from anywhere. It works even when something is stuck, and over windows that run as
  administrator.

The taskbar, Start, Alt+Tab, the right-click menu, the pointers and, if they followed the theme, Windows' light and
dark are as they were. Your settings stay. It starts again when you sign in, unless you turn off Start with Windows.
The lock screen has a switch of its own, on its page.

**If it crashes or freezes,** a small guard beside it does the same by itself, and then starts it again. A freeze
takes about half a minute to be sure of; the keys above don't wait. After Task Manager's End task it stays off.

**If the taskbar is still missing,** because the guard was ended too, open Project Night Sky from Start: that puts it
back. `nightsky restore` does the same.

[STORAGE.md](STORAGE.md#what-uninstalling-removes) says what uninstalling removes.
