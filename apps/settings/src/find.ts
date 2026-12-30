// Finding a setting by the words people use for it.
import { PAGES, SETTINGS, pageOf, placeOf, type Page, type Place, type Setting } from './list.ts'

/** Something found that isn't a setting: a page, a theme, an app, a wheel, an action. */
export type Extra = { title: string; note: string; words?: string; place: Place }

export type Found = { settings: { page: string; items: Setting[] }[]; extras: Extra[]; count: number }

/** Said around what's looked for, never the thing itself. */
const SMALL = new Set('a an the my of in on to is it i me and or for with how do does can change set setting settings turn make where'.split(' '))

const split = (text: string) => text.toLowerCase().replace(/[’‘]/g, "'").split(/[^\p{L}\p{N}+'%-]+/u).filter(Boolean)
const joined = (w: string) => (/.[-+]./.test(w) ? w.replace(/[-+]/g, '') : w)

export function wordsOf(query: string) {
  const all = split(query).map(joined)
  const said = all.filter((w) => !SMALL.has(w) && w !== 'off')
  return said.length ? said : all
}

/** Every word, and Wi-Fi and Alt+Tab whole as well as in their parts. */
const parts = (text: string) => split(text).flatMap((w) => (/.[-+]./.test(w) ? [joined(w), ...w.split(/[-+]/)] : [w]))

/** A plural finds the one thing, and the other way round. */
const stem = (w: string) => (w.length > 3 && w.endsWith('s') && !w.endsWith('ss') ? w.slice(0, -1) : w)

/** How well one word fits a text: whole, at its start, or somewhere inside a longer one. */
function fits(word: string, text: string[], whole: number, start: number, inside: number) {
  const w = stem(word)
  let best = 0
  for (const t of text) {
    if (stem(t) === w) return whole
    if (t.startsWith(w)) best = Math.max(best, start)
    else if (w.length > 3 && t.includes(w)) best = Math.max(best, inside)
  }
  return best
}

type Said = { title: string; alone?: string; words?: string; about?: string; options?: string; page?: string }

/** Nothing when a word isn't there at all. */
function score(query: string[], s: Said) {
  const title = parts(s.title)
  // Its name away from its page counts as much as its words do.
  const alone = parts(s.alone ?? '')
  const words = parts(s.words ?? '')
  let sum = 0
  for (const w of query) {
    const at = Math.max(
      fits(w, title, 100, 70, 30),
      // The first of its words is the one it's best known by.
      fits(w, words, stem(words[0] ?? '') === stem(w) ? 66 : 60, 40, 15),
      fits(w, alone, 60, 40, 15),
      fits(w, parts(s.page ?? ''), 50, 35, 0),
      fits(w, parts(s.options ?? ''), 35, 25, 0),
      fits(w, parts(s.about ?? ''), 20, 12, 0),
    )
    if (at === 0) return 0
    sum += at
  }
  // What's typed is how it's called.
  if (s.title.toLowerCase().startsWith(query.join(' '))) sum += 60
  return sum / query.length
}

const pageWords = (id: string) => {
  const p = pageOf(id)
  const up = id.includes('/') ? pageOf(id.split('/')[0]) : undefined
  return { said: placeOf(id), words: `${p?.words ?? ''} ${up?.words ?? ''}` }
}

/** What fits, the closest first, each page's together. */
export function find(query: string, extras: Extra[] = [], dial = true): Found {
  const words = wordsOf(query)
  if (!words.length) return { settings: [], extras: [], count: 0 }
  const shown = (p: Page | undefined) => dial || !p?.dial
  const rows = SETTINGS.filter((s) => (dial || !s.dial) && shown(pageOf(s.page)) && !s.in)
    .map((s) => {
      const p = pageWords(s.page)
      const own = score(words, { title: s.title, alone: s.alone, words: s.words, about: s.about, options: s.options?.map((o) => o[1]).join(' '), page: p.said })
      // A word only its page answers to finds the page's first rows, below the ones that say it themselves.
      return { s, at: own || score(words, { title: s.title, alone: s.alone, words: `${s.words ?? ''} ${p.words}`, about: s.about, page: p.said }) * 0.45 }
    })
    .filter((r) => r.at > 0)
    .sort((a, b) => b.at - a.at)
  // A close fit makes the loose ones noise.
  const least = (rows[0]?.at ?? 0) * 0.32
  const kept = rows.filter((r) => r.at >= least).slice(0, 24)
  const settings: Found['settings'] = []
  for (const { s } of kept) {
    const group = settings.find((g) => g.page === s.page)
    if (group) group.items.push(s)
    else settings.push({ page: s.page, items: [s] })
  }
  const all: Extra[] = [...PAGES.filter((p) => shown(p) && p.id !== 'home').map((p) => ({ title: placeOf(p.id), note: 'Page', words: p.words, place: { page: p.id } })), ...extras]
  const others = all
    .map((e) => ({ e, at: score(words, { title: e.title, words: e.words }) }))
    .filter((r) => r.at >= 35)
    .sort((a, b) => b.at - a.at)
    .slice(0, 8)
    .map((r) => r.e)
  return { settings, extras: others, count: kept.length }
}
