// Project Night Sky for VS Code: runs commands the dial sends (`vscode:<command>`) in the
// focused window. Talks JSON lines over Project Night Sky's local pipe.
const { execFile } = require('child_process')
const net = require('net')
const vscode = require('vscode')

let socket = null
let pipe = null
let retry = 1000
let timer = null
let stopped = false

function send(message) {
  if (socket && !socket.destroyed) socket.write(JSON.stringify(message) + '\n')
}


// Project Night Sky's pipe has the Windows session in its name, and Node has no way to ask
// for that but through a tool: in `"code.exe","1234","Console","1",...` it's the
// fourth field.
function findPipe(found) {
  if (pipe) return found(pipe)
  const args = ['/FI', `PID eq ${process.pid}`, '/FO', 'CSV', '/NH']
  execFile('tasklist.exe', args, { windowsHide: true }, (error, out) => {
    const session = error ? null : /^"[^"]*","\d+","[^"]*","(\d+)"/m.exec(out)
    if (session) pipe = `\\\\.\\pipe\\nightsky-${session[1]}`
    found(pipe)
  })
}

function connect() {
  clearTimeout(timer)
  if (stopped) return
  findPipe((name) => {
    if (stopped) return
    if (name) open(name)
    else tryLater()
  })
}

function tryLater() {
  timer = setTimeout(connect, retry)
  retry = Math.min(retry * 2, 30000)
}

function open(name) {
  const s = net.connect(name)
  let buffer = ''
  s.setEncoding('utf8')
  s.on('connect', () => {
    socket = s
    retry = 1000
    send({ op: 'hello', client: 'vscode' })
  })
  s.on('data', (chunk) => {
    buffer += chunk
    let line
    while ((line = buffer.indexOf('\n')) >= 0) {
      const text = buffer.slice(0, line).trim()
      buffer = buffer.slice(line + 1)
      if (text) onMessage(text)
    }
  })
  s.on('error', () => {})
  s.on('close', () => {
    if (socket === s) socket = null
    if (!stopped) tryLater()
  })
}

// Tasks and debugging, live on Project Night Sky's island: a build or a test run with how
// long it's taken, then done or failed with its exit code.
const path = require('path')
const app = path.basename(process.execPath)
const tasks = new Map() // execution -> id
const debugging = new Map() // id -> session
let counter = 0

function where() {
  return vscode.workspace.name ? `VS Code · ${vscode.workspace.name}` : 'VS Code'
}

function watchWork(context) {
  context.subscriptions.push(
    vscode.tasks.onDidStartTaskProcess((e) => {
      const id = `vscode-task-${process.pid}-${++counter}`
      tasks.set(e.execution, id)
      // A watch task runs as long as you work: listed in the dashboard, kept off the island.
      const quiet = e.execution.task.isBackground === true
      send({ op: 'activity', do: 'set', id, kind: 'session', title: e.execution.task.name, detail: quiet ? `Watching · ${where()}` : where(), icon: 'code', app, seconds_in: 0, quiet })
    }),
    vscode.tasks.onDidEndTaskProcess((e) => {
      const id = tasks.get(e.execution)
      if (!id) return
      tasks.delete(e.execution)
      const ok = e.exitCode === 0 || e.exitCode === undefined
      send({ op: 'activity', do: 'end', id, ok, detail: ok ? 'Done' : `Exit code ${e.exitCode}` })
    }),
    vscode.debug.onDidStartDebugSession((session) => {
      const id = `vscode-debug-${process.pid}-${session.id}`
      debugging.set(id, session)
      send({ op: 'activity', do: 'set', id, kind: 'session', title: `Debugging · ${session.name}`, detail: where(), icon: 'code', app, seconds_in: 0, actions: [{ label: 'Stop', icon: 'stop', name: 'debug-stop' }] })
    }),
    vscode.debug.onDidTerminateDebugSession((session) => {
      const id = `vscode-debug-${process.pid}-${session.id}`
      debugging.delete(id)
      send({ op: 'activity', do: 'end', id, detail: 'Stopped' })
    }),
  )
}

function onMessage(text) {
  let message
  try {
    message = JSON.parse(text)
  } catch {
    return
  }
  // A button on the island: only the window that owns the session acts.
  if (message.type === 'activity_action') {
    const session = debugging.get(String(message.id).replace(/^ipc:/, ''))
    if (session && message.action === 'debug-stop') vscode.debug.stopDebugging(session)
    return
  }
  // Every VS Code window is connected; only the one in front acts.
  if (message.type !== 'command' || !vscode.window.state.focused) return
  // `command` or `command|{json args}` for commands that take arguments.
  const [command, args] = String(message.command).split(/\|(.*)/s)
  let parsed
  try {
    parsed = args ? JSON.parse(args) : undefined
  } catch {
    parsed = args
  }
  const run = parsed === undefined ? vscode.commands.executeCommand(command) : vscode.commands.executeCommand(command, parsed)
  run.then(undefined, (e) => vscode.window.setStatusBarMessage(`Project Night Sky: ${command} failed: ${e.message ?? e}`, 4000))
}

function activate(context) {
  connect()
  watchWork(context)
  context.subscriptions.push(
    vscode.commands.registerCommand('nightsky.reconnect', () => {
      socket?.destroy()
      retry = 1000
      connect()
    }),
    { dispose: deactivate },
  )
}

function deactivate() {
  stopped = true
  clearTimeout(timer)
  socket?.destroy()
}

module.exports = { activate, deactivate }
