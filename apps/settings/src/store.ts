// The settings as this window has them, and the one way to change one: saved,
// said, and with Undo. Every page and row reads from here.
import { createMemo, createSignal } from 'solid-js'
import { createStore, reconcile } from 'solid-js/store'
import { api, type ChangeEntry, type Model, type Status } from './api'
import { saidOf } from './history'
import { met, nameOf, offBy, same, setting, staysWords, staysYours, written, type Setting } from './list'
import type { LockState } from './lock'
import { say, settle, undoable } from './components/ui'

const [state, setState] = createStore<{ model: Model | null; usual: Record<string, any>; status: Status | null }>({ model: null, usual: {}, status: null })
export const [offline, setOffline] = createSignal(false)
/** Windows has met a Project Night Sky dial at some time. */
export const [dialMet, setDialMet] = createSignal(false)

export const loaded = () => state.model
/** The settings. Only read where a page is drawn, which is once they're there. */
export const model = () => state.model!
// New settings go over the old ones in place, row by row, so a save redraws
// only what changed and a list keeps its rows and the keyboard's place in them.
export function takeModel(m: Model | null) {
  const was = state.model?.lock?.on
  setState('model', reconcile(m, { merge: true, key: null }))
  // Windows' side of it went with it.
  if (was !== undefined && m && m.lock?.on !== was) void askLock()
}
export const takeUsual = (u: Record<string, any>) => setState('usual', reconcile(u))
export const takeStatus = (s: Status | null) => setState('status', reconcile(s, { merge: true, key: null }))
/** What Project Night Sky says of itself now; nothing while it isn't running. */
export const status = () => (offline() ? null : state.status)
export const lastStatus = () => state.status

/** Project Night Sky's lock screen as it stands in Windows. */
export const [lockState, setLockState] = createSignal<LockState | null>(null)
export const askLock = () => api.lockState().then((s) => { setLockState(s) }).catch(() => {})

/** Asks Project Night Sky how it is, now. */
export const refreshStatus = () => api.ipc({ op: 'status' }).then((s) => { if (s) { takeStatus(s); setOffline(false) } }).catch(() => { setOffline(true) })

/** Sends the background app one request, and says when it can't. */
export async function tell(message: Record<string, unknown>, said?: string): Promise<any> {
  try {
    const answer = await api.ipc(message)
    if (said) say(said)
    return answer ?? {}
  } catch (e) {
    say(String(e), true)
    return null
  }
}

/** There's a dial to talk about: connected, met before, or asked for in the file. */
export const hasDial = createMemo(() => !!state.status?.connected || dialMet() || (!!state.model?.controls?.dial && !!state.model.mine?.includes('controls.dial')))

const read = (from: any, path: string[]) => path.reduce((at, key) => at?.[key], from)

/** Settings that are several at once: what each comes to. */
/** The set of wallpapers in use, by name: how it changes is what its rows wait for. */
const [setInUse, setSetInUse] = createSignal('')
export { setSetInUse }
const TOGETHER: Record<string, () => unknown> = {
  'builtin.snapping': () => (model().motion?.snap ?? 0) > 0,
  'builtin.effects': () => (['minimize', 'close', 'open', 'morph'] as const).some((k) => model().motion?.[k] !== 'off'),
  'builtin.panels': () => !!model().start?.win_a || !!model().start?.win_n,
  'rotation.when': () => (model().wallpaper_sets ?? []).find((s) => s.name?.trim().toLowerCase() === setInUse().trim().toLowerCase())?.rotation?.when ?? 'off',
}

/** What a setting is now. */
export function get(id: string): any {
  if (TOGETHER[id]) return TOGETHER[id]()
  const path = id.split('.')
  const mine = read(state.model, path)
  return mine === undefined ? read(state.usual, path) : mine
}

/** What it is when nothing's chosen, as the engine has it. */
export const usual = (id: string): any => read(state.usual, id.split('.'))

/** The parts of the file one row stands for. */
export const keysOf = (s: Setting) => (s.kind === 'aim' ? [`${s.id}.at`, `${s.id}.shift`] : [s.id])
const HELD_ELSEWHERE = new Set(['own', 'action'])
const inFile = (s: Setting) => !HELD_ELSEWHERE.has(s.kind) || usual(s.id) !== undefined

/** You have it at something other than how it came. */
export const isChanged = (s: Setting) => inFile(s) && !TOGETHER[s.id] && keysOf(s).some((k) => !same(get(k), usual(k)))

/** What you changed, the newest first. */
export const changes = (): ChangeEntry[] => state.model?.changes ?? []

/** Turning the lock screen on or off is Windows' to allow. */
const warn = (paths: string[]) => paths.includes('lock.on') && say('Windows will ask for permission')

/** Puts one change back. Says what didn't go with it, if anything. */
export async function undoChange(id: number) {
  warn(changes().find((c) => c.id === id)?.items.map((i) => i.path.join('.')) ?? [])
  const m = await api.undoChange(id)
  takeModel(m)
  return m.note
}

/** The same from a list of changes, said by name. */
export const undoNamed = (id: number, title: string) => undoChange(id).then((note) => say(note ?? `${title}: put back`)).catch((e) => say(String(e), true))

/** Runs a change, says it, and offers it back. It's kept in the list of changes
 * under the same words. `then` is said after it. */
export async function make(run: (what: string) => Promise<Model>, said: string, then = ''): Promise<boolean> {
  try {
    const m = await run(said)
    takeModel(m)
    const shown = [said, then, m.note].filter(Boolean).join('. ')
    // Undo takes back this change and no other. With none to take back, it was so already, or it's private.
    if (typeof m.change === 'number') undoable(shown, () => undoChange(m.change!))
    else say(shown)
    return true
  } catch (e) {
    say(String(e), true)
    // What the file really has.
    await api.model().then(takeModel).catch(() => {})
    return false
  } finally {
    settle()
  }
}

/** Saves some settings as one change. `null` puts one back to how it came. */
export const save = (list: [string[], unknown][], said: string, then?: string) => make((what) => api.setValues(list, what), said, then)

const GONE = "This one can't be undone"

/** Changes one setting. */
export function change(id: string, value: unknown, path?: string[]) {
  if (same(value, get(id)) && !path) {
    settle()
    return Promise.resolve(true)
  }
  const s = setting(id) ?? setting(id.slice(0, id.lastIndexOf('.')))
  const to = written(setting(id), value, usual(id))
  return make(() => api.setValue(path ?? id.split('.'), to), s ? saidOf(s, to ?? usual(id)) : 'Saved', s?.secret ? GONE : '')
}

/** One of Project Night Sky's own pieces that is several settings, on or off. */
export const setBuiltin = (s: Setting, on: boolean) => make((what) => api.setBuiltin(s.builtin!, on, what), `${nameOf(s)}: ${on ? 'on' : 'off'}`)

function back(list: Setting[], what: string, then: string) {
  const paths = list.filter(isChanged).flatMap(keysOf).filter((k) => !same(get(k), usual(k)))
  if (!paths.length) return Promise.resolve(true)
  warn(paths)
  return save(paths.map((k) => [k.split('.'), null]), `${what}: as it came`, then)
}
/** Puts one setting back to how Project Night Sky came. */
export const putBack = (s: Setting) => back([s], nameOf(s), s.secret ? GONE : '')

/** Which of these a page puts back at once, and which stay yours. */
export function goingBack(list: Setting[]) {
  const stay = (s: Setting) => keysOf(s).some((k) => staysYours(s, get(k) ?? usual(k)))
  const changed = list.filter(isChanged)
  return { back: changed.filter((s) => !stay(s)), stays: staysWords(changed.filter(stay)) }
}
/** Puts several back as one change, but never a list you made or a private value. */
export function putAllBack(list: Setting[], what: string) {
  const going = goingBack(list)
  return back(going.back, what, going.stays)
}

// ---- what a setting waits for

export type Waiting = { why: string; fix?: { label: string; run: () => void } }

/** Windhawk's mods that stand in for one of Project Night Sky's own pieces. */
export const heldBy = (builtin: string): string[] => state.status?.windhawk?.held?.[builtin] ?? []

export function waiting(s: Setting): Waiting | null {
  for (const need of s.needs ?? []) {
    if (met(need, get(need.key))) continue
    return { why: need.why, fix: need.is === true ? { label: 'Turn on', run: () => void change(need.key, true) } : undefined }
  }
  return null
}

/** What turns off this row with the rest of its page, if anything does now. */
export const offWith = (s: Setting) => offBy(s, (id) => !!get(id))

/** When a change to the dial or a wheel really starts, if that isn't now. */
export function startsWhen() {
  const s = status()
  if (!s) return 'It starts when Project Night Sky does'
  if (s.paused) return 'It starts when you resume'
  return hasDial() && !s.connected ? 'The dial gets it when it wakes' : ''
}
