# Security

Please don't open a public issue for a security problem. Use **Report a vulnerability** on the repository's
[Security page](https://github.com/theSelfSa/project-night-sky/security), which only the maintainer sees. Say what
you found, the version (Settings › Project Night Sky), and how to repeat it.

Fixes go into the newest version. Older ones aren't kept up.

## What to know about it

- It runs as you, not as an administrator. Two optional parts have a small program that needs approval once: the
  helper for administrator windows, and the lock screen.
- It reads keys and pointer moves to act on its shortcuts, and counts which shortcuts and wheel items you use. It
  keeps no record of what you type, except words typed with the dial, so it can suggest them. Both stay on your
  PC, and in a password box the dial learns nothing.
- With Start on the Windows key, a DLL of its own is loaded into Explorer. Glass can load one into apps you pick.
- The lock screen is a picture above Windows' own. It never sees your PIN or password.
- Scripts and mods run with the permissions you give them, and actions can start any program. Use only ones you
  trust.
- The clipboard panel keeps your last 50 copies in memory until the app quits, or on disk if you choose to keep
  them through a restart. Copies an app marks as private aren't kept. [docs/STORAGE.md](docs/STORAGE.md) lists
  everything that is stored.
- The installer isn't code-signed. Updates the app fetches itself are checked against a key built into it.
