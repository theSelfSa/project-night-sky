// Where the window is, and moving about in it.
import { createSignal } from 'solid-js'
import { mayLeave } from './api'
import { pageOf, parentOf, resolve, settingsOn, type Place } from './list'
import { readyParts } from './parts'
import { heroOf } from './heroes'
import { calm } from './prefs'

const [place, setPlace] = createSignal<Place>({ page: 'home' })
export { place }
const [query, setQuery] = createSignal('')
export { query, setQuery }

/** Pages been on, for Alt+Left. */
const been: Place[] = []

/** Has everything a page draws, so it comes up whole. Home has the switches of others. */
export const ready = (page: string) => Promise.all([readyParts(settingsOn(page).map((s) => s.ui).concat(pageOf(page)?.main || page === 'home' ? 'BuiltIn' : undefined)), heroOf(page)?.preload?.()].map((p) => Promise.resolve(p).catch(() => {})))

async function show(to: Place, focus?: string) {
  await ready(to.page)
  setQuery('')
  setPlace(to)
  // A page opens at its top; a row that was asked for lights up.
  if (to.id) light(to.id)
  else if (focus) requestAnimationFrame(() => document.querySelector<HTMLElement>(focus)?.focus({ preventScroll: false }))
}

export async function go(to: Place | string) {
  const at = typeof to === 'string' ? resolve(to) : to
  if (!at || !(await mayLeave())) return
  const now = place()
  if (now.page !== at.page || now.which !== at.which) been.push({ page: now.page, which: now.which })
  if (been.length > 40) been.shift()
  await show(at)
}

export async function goBack() {
  if (query()) return setQuery('')
  const to = been.pop()
  if (to && (await mayLeave())) await show(to)
}

/** Up from a sub-page, or from one app of a list, to the link that led there. */
export function goUp(): boolean {
  const now = place()
  const up = now.which ? pageOf(now.page) : parentOf(now.page)
  if (query()) {
    setQuery('')
    return true
  }
  if (!up) return false
  void mayLeave().then((yes) => { if (yes) void show({ page: up.id }, `[data-to="${CSS.escape(now.which ? `${now.page}/one/${now.which}` : now.page)}"]`) })
  return true
}

/** Finds a row, opening what it's folded in, and lights it for a moment. One
 * that isn't there now is answered for by the row that brings it. */
export function light(id: string) {
  let tries = 0
  const look = () => {
    const row = document.querySelector<HTMLElement>(`main [data-id~="${CSS.escape(id)}"]`)
    if (!row) return void (++tries < 40 && setTimeout(look, 40))
    row.scrollIntoView({ block: 'center', behavior: calm() ? 'auto' : 'smooth' })
    row.classList.add('found')
    row.querySelector<HTMLElement>('button:not(:disabled), input:not(:disabled), select:not(:disabled)')?.focus({ preventScroll: true })
    setTimeout(() => row.classList.remove('found'), 1800)
  }
  requestAnimationFrame(look)
}
