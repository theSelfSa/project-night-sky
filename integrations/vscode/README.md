# Project Night Sky for VS Code

- Shows tasks and debugging on Project Night Sky's island while they run.
- Runs any VS Code command from a key, a wheel or the dial: `vscode:<command id>`, for example
  `vscode:workbench.action.debug.stepOver` or `vscode:editor.action.marker.next`.
  Commands that take arguments: `vscode:<command id>|<JSON>`, for example
  `vscode:workbench.action.terminal.sendSequence|{"text":"npm test\r"}`.

Every VS Code window connects; only the one in front acts. It reconnects by itself when Project Night Sky
restarts (or run **Project Night Sky: Reconnect**).

Find command ids in Keyboard Shortcuts (Ctrl+K Ctrl+S): right-click a command › Copy Command ID.

## Install

```
powershell -ExecutionPolicy Bypass -File integrations\vscode\install.ps1
```

It packs the extension (needs Node) and installs it with `code --install-extension`. Reload
VS Code afterwards. Remove it from the Extensions view like any other extension.
