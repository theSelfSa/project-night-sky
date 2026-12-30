// The one list of settings (settings.json): every row, where it is, what it
// may be set to and the words that find it. Project Night Sky's Start reads the same file.
// What a setting is when nothing's chosen comes from the engine, never from here.
import data from './settings.json' with { type: 'json' }

export type Kind = 'toggle' | 'choice' | 'number' | 'text' | 'time' | 'colour' | 'aim' | 'apps' | 'folders' | 'key' | 'own' | 'action'

/** What has to be so for a setting to do anything, and what's said while it isn't. */
export type Need = { key: string; why: string; is?: unknown; not?: unknown[]; starts?: string }

export type Setting = {
  /** Never changes; links use it. It's the setting's name in nightsky.toml, when it has one. */
  id: string
  page: string
  box?: string
  title: string
  /** Its name away from its page, where the title alone says too little. */
  alone?: string
  about?: string
  kind: Kind
  options?: [unknown, string][]
  min?: number
  max?: number
  step?: number
  unit?: string
  /** What one of the numbers shown is in the file: 1000 for seconds kept as
   * milliseconds. The range and the step are in the numbers shown. */
  scale?: number
  slider?: boolean
  /** May be left empty. */
  empty?: boolean
  placeholder?: string
  usual?: string
  /** A colour may be none at all, and so may keys. */
  none?: boolean
  part?: string
  /** Under More options. */
  more?: boolean
  /** At the end of the page, after the pages inside it and More options. */
  place?: 'after'
  /** Drawn inside another setting's part of the page. */
  in?: string
  /** Drawn in the picture and lines at the top of its page, not as a row there. */
  top?: boolean
  /** Fills its box instead of a row. */
  big?: boolean
  /** Its own control, by name. */
  ui?: string
  builtin?: string
  caps?: string
  windows?: string
  needs?: Need[]
  words?: string
  /** Old links that end here. */
  was?: string[]
  n?: number[]
  /** The theme decides it until you do. */
  theme?: boolean
  /** Part of the look: shown first, then kept. */
  look?: boolean
  /** Written even when it's the usual. */
  keep?: boolean
  secret?: boolean
  dial?: boolean
  /** Does something whether or not its page is on. */
  apart?: boolean
  /** A list that's never empty: emptied, it's the usual one again. */
  refill?: boolean
}

export type Page = {
  id: string
  label: string
  group?: string
  icon?: string
  lead?: string
  /** The setting that turns all of it on. */
  main?: string
  words?: string
  was?: string[]
  /** Only there with a dial. */
  dial?: boolean
  /** One part fills it. */
  big?: boolean
  /** Its sub-pages have switches of their own. */
  switches?: boolean
  /** Works whether or not the page above it is on. */
  apart?: boolean
}

export const PAGES = data.pages as Page[]
export const SETTINGS = data.settings as unknown as Setting[]

const byId = new Map(SETTINGS.map((s) => [s.id, s]))
const pages = new Map(PAGES.map((p) => [p.id, p]))

export const setting = (id: string) => byId.get(id)
export const pageOf = (id: string) => pages.get(id)
export const parentOf = (id: string) => (id.includes('/') ? pages.get(id.split('/')[0]) : undefined)
export const settingsOn = (page: string) => SETTINGS.filter((s) => s.page === page)
export const subPages = (page: string) => PAGES.filter((p) => p.id.startsWith(`${page}/`))

/** Where a page is, in words: `Dock › Hiding`. */
export function placeOf(page: string) {
  const p = pages.get(page)
  const up = parentOf(page)
  return p ? (up ? `${up.label} › ${p.label}` : p.label) : ''
}

/** Somewhere in the window: a page, the row to light on it, and which app, mod or wheel. */
export type Place = { page: string; id?: string; which?: string }

const old = new Map<string, Place>([
  ...PAGES.flatMap((p) => (p.was ?? []).map((w): [string, Place] => [w, { page: p.id }])),
  ...SETTINGS.flatMap((s) => (s.was ?? []).map((w): [string, Place] => [w, { page: s.page, id: s.id }])),
])

/** Pages that open one thing of a list: `apps/one/VLC`, `mods/one/focus-chime`,
 * `wheels/one/video`, `themes/studio/one/my-theme`. */
const ONE = /^(apps|mods|wheels|themes\/studio)\/one\/(.+)$/s

/** Where a link goes: `dock/hiding#dock.hide`, or any link there ever was, such
 * as `desktop#Hide the dock`. A row nobody knows still opens its page. */
export function resolve(route: string): Place | undefined {
  // A name may have anything in it, a # too.
  const one = ONE.exec(route)
  if (one) return { page: one[1], which: one[2] }
  const [path, id = ''] = route.split(/#(.*)/s)
  const known = byId.get(id)
  // The setting is what was asked for: it may have moved to another page since.
  if (known) return { page: known.page, id }
  const was = old.get(route) ?? old.get(path)
  if (was) return was
  return pages.has(path) ? { page: path } : undefined
}

/** The same value, as the file sees it: empty and unset are one. */
export function same(a: unknown, b: unknown): boolean {
  const none = (v: unknown) => v === null || v === undefined || v === ''
  if (none(a) || none(b)) return none(a) && none(b)
  if (typeof a === 'number' && typeof b === 'number') return Math.abs(a - b) < 1e-6
  if (typeof a === 'object' || typeof b === 'object') return JSON.stringify(a) === JSON.stringify(b)
  return a === b
}

export const met = (need: Need, value: unknown) =>
  need.starts !== undefined ? typeof value === 'string' && value.startsWith(need.starts)
  : need.not ? !need.not.some((n) => same(n, value))
  : (Array.isArray(need.is) ? need.is : [need.is]).some((i) => same(i, value))

/** What turns a row off with the rest of its page, while it's off. A row that
 * does something anyway is `apart`, and so is a page that needs none above it. */
export function offBy(s: Setting, on: (id: string) => boolean): Setting | undefined {
  const page = pages.get(s.page)
  if (!page || s.apart || page.main === s.id) return
  const up = page.apart ? undefined : parentOf(s.page)
  const main = [up?.main, page.main].find((id) => id && !on(id))
  return main && main !== s.id ? byId.get(main) : undefined
}

/** What the file gets for a value: nothing, for what it would be anyway. */
export function written(s: Setting | undefined, value: unknown, usual: unknown): unknown {
  if (value === '' && s?.none) return ''
  if (s?.refill && Array.isArray(value) && !value.length) return null
  return (same(value, usual) && !s?.keep) || value === '' ? null : value
}

/** Stays when a whole page goes back to how it came: a list you made, or something private. */
export const staysYours = (s: Setting, value: unknown) =>
  !!s.secret || s.kind === 'apps' || s.kind === 'folders' || (s.kind !== 'choice' && typeof value === 'object' && value !== null)

/** What stayed, in a few words. */
export function staysWords(stayed: Setting[]) {
  const lists = stayed.some((s) => !s.secret)
  // The one private value there is in the file.
  const address = stayed.some((s) => s.secret)
  return lists ? `Your lists${address ? ' and calendar address' : ''} stay` : address ? 'Your calendar address stays' : ''
}

const UNITS: Record<string, string> = { '%': '%', px: ' px', ms: ' ms', s: ' s', min: ' min', MB: ' MB', windows: ' windows' }

/** A setting's name wherever it stands without its page: messages, Home and Changes. */
export const nameOf = (s: Setting) => s.alone ?? s.title

/** What a setting is at, in a word or two. */
export function valueWords(s: Setting | undefined, value: unknown): string {
  if (s?.secret) return value ? 'set' : 'empty'
  if (typeof value === 'boolean' && (!s || s.kind !== 'choice')) return value ? 'on' : 'off'
  const option = s?.options?.find(([v]) => same(v, value))
  if (option) return option[1]
  if (Array.isArray(value)) return value.length === 0 ? 'none' : value.length <= 3 && value.every((v) => typeof v === 'string') ? value.join(', ') : `${value.length}`
  if (typeof value === 'number') return `${round(value / (s?.scale ?? 1))}${s?.unit ? UNITS[s.unit] ?? '' : ''}`
  if (value === '' && s?.none) return 'none'
  if (value === null || value === undefined || value === '') return s?.theme ? 'from the theme' : 'as it came'
  if (typeof value === 'object') return 'changed'
  const text = String(value)
  return text.length > 40 ? `${text.slice(0, 38)}…` : text
}

export const round = (n: number) => Math.round(n * 1000) / 1000
