// What's on the desktop, as Project Night Sky has it: one list, told again whenever it
// changes. Everything done to a widget here goes to Project Night Sky and comes back in it.
import { createSignal } from 'solid-js'
import { createStore, reconcile } from 'solid-js/store'
import { api, onNightSky } from '../api'
import { say, undoable } from '../components/ui'

export type Own = Record<string, unknown>
export type Widget = {
  id: number
  kind: string
  own: Own
  zoom: number
  auto: boolean
  locked: boolean
  behind: boolean
  side: 'left' | 'centre' | 'right'
  rect: [number, number, number, number]
  contrast: number
  faint: boolean
  /** The widget it covers, by name. */
  covers: string | null
  /** How many widgets stand on it. */
  carries: number
  ink: string | null
  hot: string | null
  shade: string | null
}
export type Screen = {
  screen: string
  main: boolean
  /** In pixels: left, top, width, height. */
  rect: [number, number, number, number]
  size: [number, number]
  scenery: boolean
  moves: boolean
  read: string | null
  swatches: string[]
  widgets: Widget[]
  shared: Own
  set: string
  trouble: number[]
  undo: boolean
  redo: boolean
  style: boolean
  full: boolean
  held: boolean
}
export type List = {
  on: boolean
  curtain: boolean
  editing: boolean
  trying: boolean
  dip: string | null
  chosen: { screen: string; id: number } | null
  screens: Screen[]
  saved: { name: string; widgets: number }[]
  fonts: string[]
  h24: boolean
  monday: boolean
}
export type Kind = { id: string; group: string; name: string; title: string; has: string[]; hot: boolean; styles: boolean; panel: boolean }
export type Kinds = {
  groups: string[]
  kinds: Kind[]
  faces: { name: string; font: string; fallback: string; weight: number }[]
  presets: { name: string; own: Own }[]
  ready: string[]
  defaults: Own
  limits: Record<string, [number, number]>
  cities: string[]
  fonts: string[]
}

const [state, setState] = createStore<{ list: List | null; kinds: Kinds | null }>({ list: null, kinds: null })
export const list = () => state.list
export const kinds = () => state.kinds
export const kindOf = (id: string) => state.kinds?.kinds.find((k) => k.id === id)
/** Project Night Sky doesn't answer. */
export const [gone, setGone] = createSignal(false)

const take = (l: List) => { setGone(false); setState('list', reconcile(l, { key: 'id', merge: true })) }

/** Asks Project Night Sky something about widgets. */
export const askDesk = (message: Record<string, unknown>) => api.widgets(message)

let following = 0
/** Follows the list for as long as something shows it. Returns its end. */
export function follow() {
  let on = true
  const read = async () => {
    try {
      if (!state.kinds) {
        const k = await askDesk({ do: 'kinds' })
        if (k.ok) setState('kinds', k)
      }
      const l = await askDesk({ do: 'list' })
      if (l.ok) take(l)
    } catch {
      setGone(true)
    }
  }
  if (!following++) void read()
  const heard = onNightSky((m) => {
    if (!on) return
    if (m.type === 'widgets' && m.list) take(m.list)
    else if (m.type === 'offline') setGone(true)
    // Project Night Sky is back, and may be another version.
    else if (m.type === 'status' && gone()) void read()
  })
  return () => {
    on = false
    following--
    void heard.then((off) => off())
  }
}

export type Do = { do: string; [key: string]: unknown }
type Done = { ok: boolean; error?: string; changed?: boolean; choose?: number | null; screen?: string }

// One at a time, in order. What's still being dragged waits only as the last
// of its kind: Project Night Sky is never behind the hand.
let line: Promise<unknown> = Promise.resolve()
let held: { act: Do; screen?: string } | null = null
let asked = false

async function send(act: Do, screen?: string): Promise<Done> {
  try {
    const done = await askDesk({ do: 'act', act, screen })
    if (done.error) say(done.error, true)
    return done
  } catch (e) {
    say(String(e), true)
    return { ok: false }
  }
}
const next = <T,>(run: () => Promise<T>) => {
  const now = line.then(run)
  line = now.catch(() => {})
  return now
}

/** Does one thing to the desktop, as one step to undo. */
export function act(what: Do, screen?: string): Promise<Done> {
  // The last of a drag gives way to where it was let go; anything else held goes first.
  if (held && held.act.do === what.do && held.act.key === what.key) held = null
  return next(() => send(what, screen))
}

/** The same while it's still being changed: a slider under the hand. */
export function hold(what: Do, screen?: string) {
  held = { act: { ...what, hold: true }, screen }
  if (asked) return
  asked = true
  void next(async () => {
    asked = false
    const now = held
    held = null
    if (now) await send(now.act, now.screen)
  })
}

/** Does it, says it, and offers it back. */
export async function actSaid(what: Do, said: string, screen?: string) {
  const done = await act(what, screen)
  if (done.ok && done.changed) undoable(said, () => act({ do: 'undo' }, done.screen ?? screen))
  return done
}

/** The screen a page is about: the one with the chosen widget, else the main one. */
export const here = (): Screen | undefined => {
  const l = state.list
  if (!l) return undefined
  return l.screens.find((s) => s.screen === l.chosen?.screen) ?? l.screens.find((s) => s.main) ?? l.screens[0]
}
export const chosen = (): Widget | undefined => {
  const l = state.list
  return l?.chosen ? l.screens.find((s) => s.screen === l.chosen!.screen)?.widgets.find((w) => w.id === l.chosen!.id) : undefined
}

// ---- pictures, drawn by Project Night Sky with the desktop's own code

const kept = new Map<string, string>()
const KEEP = 160
let drawing: Promise<unknown> = Promise.resolve()

export type Of = { of: 'kind' | 'preset' | 'face' | 'ready' | 'saved' | 'now'; name?: string; id?: number }
/** A picture as a data URL; `key` says what it depends on. `wanted` is asked
 * again when its turn comes: what scrolled by isn't drawn. */
export function picture(of: Of, width: number, height: number, key: string, wanted: () => boolean): Promise<string | null> {
  const name = JSON.stringify([of, width, height, key])
  const had = kept.get(name)
  if (had) {
    kept.delete(name)
    kept.set(name, had)
    return Promise.resolve(had)
  }
  const run = async () => {
    if (!wanted()) return null
    const p = await askDesk({ do: 'picture', ...of, width, height }).catch(() => null)
    if (!p?.png) return null
    const url = `data:image/png;base64,${p.png}`
    kept.set(name, url)
    if (kept.size > KEEP) kept.delete(kept.keys().next().value!)
    return url
  }
  const now = drawing.then(run)
  drawing = now.catch(() => {})
  return now
}

/** Opens the editor on the desktop, with one widget chosen. */
export async function editWidgets(screen?: string, w?: Widget) {
  const done = await askDesk({ do: 'edit' }).catch(() => null)
  if (!done) return say("Project Night Sky isn't running, so the editor didn't open", true)
  if (w) await askDesk({ do: 'choose', screen, id: w.id }).catch(() => {})
}
