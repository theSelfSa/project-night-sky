// Project Night Sky browser bridge: tells Project Night Sky which page is in front, and hands the
// dial's video commands to the frame with the main video of that page.
const api = globalThis.browser ?? globalThis.chrome
const HOST = 'app.nightsky.host'

let port = null
let retry = 1000
let focused = true // this browser is the foreground app
const frames = new Map() // tabId -> Map(frameId -> { area, playing })
const pages = new Map() // tabId -> what the page says of itself (YouTube's views, live, speed)

function connect() {
  try {
    port = api.runtime.connectNative(HOST)
  } catch {
    return later()
  }
  port.onMessage.addListener(onCommand)
  port.onDisconnect.addListener(() => {
    port = null
    later()
  })
  retry = 1000
  report()
  reportDownloads()
}

function later() {
  setTimeout(connect, retry)
  retry = Math.min(retry * 2, 60000)
}

function post(message) {
  try {
    port?.postMessage(message)
  } catch {
    // Reconnects on its own.
  }
}

// Page address only (no query): enough to match a profile, nothing more.
async function report() {
  if (!focused) return
  const [tab] = await api.tabs.query({ active: true, lastFocusedWindow: true })
  let url = ''
  try {
    const u = new URL(tab?.url ?? '')
    if (u.protocol.startsWith('http')) url = u.host + u.pathname
  } catch {}
  post({ url, page: pages.get(tab?.id) ?? {} })
}

// Downloads, live on Project Night Sky's island: each one's name, how far, and how long
// left, once a second while any are going; and a word when one ends.
const names = new Map() // id -> { name, path }
let ticking = null

function fileName(path) {
  return (path || '').split(/[\\/]/).pop() || 'Download'
}

async function reportDownloads() {
  if (!api.downloads) return
  let items = []
  try {
    items = await api.downloads.search({ state: 'in_progress' })
  } catch {}
  const now = Date.now()
  const list = items.map((d) => {
    names.set(d.id, { name: fileName(d.filename), path: d.filename })
    const total = d.totalBytes > 0 ? d.totalBytes : d.fileSize > 0 ? d.fileSize : 0
    const end = d.estimatedEndTime ? Date.parse(d.estimatedEndTime) : NaN
    return { id: d.id, name: fileName(d.filename), received: d.bytesReceived, total, paused: !!d.paused, left: Number.isFinite(end) ? Math.max(0, (end - now) / 1000) : null }
  })
  post({ downloads: list })
  if (list.length > 0 && !ticking) ticking = setInterval(reportDownloads, 1000)
  if (list.length === 0 && ticking) {
    clearInterval(ticking)
    ticking = null
  }
}

if (api.downloads) {
  api.downloads.onCreated.addListener(() => reportDownloads())
  api.downloads.onChanged.addListener((delta) => {
    const state = delta.state?.current
    if (delta.filename?.current) names.set(delta.id, { name: fileName(delta.filename.current), path: delta.filename.current })
    if (state === 'complete' || state === 'interrupted') {
      const known = names.get(delta.id) ?? {}
      // Cancelled by you is gone, not failed.
      const canceled = state === 'interrupted' && delta.error?.current === 'USER_CANCELED'
      post({ download_done: { id: delta.id, ok: state === 'complete', canceled, name: known.name, path: known.path } })
      names.delete(delta.id)
    }
    reportDownloads()
  })
}

// A button on the island for a download: pause, resume or cancel it.
async function onDownloadAction(action) {
  const [what, id] = String(action).split(':')
  const n = Number(id)
  try {
    if (what === 'pause') await api.downloads.pause(n)
    if (what === 'resume') await api.downloads.resume(n)
    if (what === 'cancel') await api.downloads.cancel(n)
  } catch {}
  reportDownloads()
}

async function onCommand(message) {
  if (message?.type === 'activity_action') return onDownloadAction(message.action)
  if (message?.type !== 'command' || !focused) return
  const [tab] = await api.tabs.query({ active: true, lastFocusedWindow: true })
  if (!tab) return
  // The frame with the biggest playing video; else the biggest video.
  const known = [...(frames.get(tab.id) ?? new Map()).entries()]
  known.sort((a, b) => Number(b[1].playing) - Number(a[1].playing) || b[1].area - a[1].area)
  const frameId = known[0]?.[0] ?? 0
  try {
    const reply = await api.tabs.sendMessage(tab.id, message, { frameId })
    if (reply?.notice) post({ notice: reply.notice })
  } catch {
    post({ notice: 'No video on this page' })
  }
}

api.runtime.onMessage.addListener(async (message, sender) => {
  // The page in front says what's on (theater, an ad…): Project Night Sky marks its wheels.
  if (message?.type === 'page' && sender.tab && sender.frameId === 0) {
    pages.set(sender.tab.id, message.state)
    if (!focused) return
    const [tab] = await api.tabs.query({ active: true, lastFocusedWindow: true })
    if (tab?.id === sender.tab.id) post({ page: message.state })
    return
  }
  if (message?.type !== 'videos' || !sender.tab) return
  const tab = frames.get(sender.tab.id) ?? new Map()
  if (message.area > 0) tab.set(sender.frameId, { area: message.area, playing: message.playing })
  else tab.delete(sender.frameId)
  frames.set(sender.tab.id, tab)
})

api.tabs.onRemoved.addListener((tabId) => {
  frames.delete(tabId)
  pages.delete(tabId)
})
api.tabs.onActivated.addListener(report)
api.tabs.onUpdated.addListener((_id, change, tab) => {
  if (change.url && tab.active) report()
  if (change.status === 'loading') {
    frames.delete(_id)
    pages.delete(_id)
  }
})
api.windows.onFocusChanged.addListener((windowId) => {
  focused = windowId !== api.windows.WINDOW_ID_NONE
  report()
})

connect()
