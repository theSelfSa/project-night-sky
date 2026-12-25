// What you changed, in words: for Home, and for Changes and backup.
import type { ChangeEntry } from './api.ts'
// The message at the bottom says the same.
import { nameOf, pageOf, placeOf, setting, valueWords, type Setting } from './list.ts'

/** The row a place in the file belongs to: itself, or the nearest one around it. */
export function settingAt(path: string[]): Setting | undefined {
  for (let n = path.length; n > 0; n--) {
    const s = setting(path.slice(0, n).join('.'))
    if (s) return s
  }
}

/** What a setting became, in a word or two. */
const became = (s: Setting, value: unknown, exact: boolean) => (s.kind === 'aim' ? 'moved' : s.secret || !exact ? 'changed' : valueWords(s, value))

/** A change to one setting, as it's said when it's made and listed afterwards. */
export const saidOf = (s: Setting, value: unknown, exact = true) => `${nameOf(s)}: ${became(s, value, exact)}`

/** What isn't a row of its own, by the part of the file it's in. */
const PARTS: Record<string, [string, string]> = {
  controls: ['A key or button', 'keys'],
  contexts: ['The dial', 'dial'],
  wheels: ['A wheel', 'wheels'],
  app: ['An app', 'apps'],
  mods: ['A mod', 'mods'],
  wallpaper_sets: ['A set of wallpapers', 'wallpaper/sets'],
  appearance: ['Your look', 'themes'],
  launch: ['Apps and games on the wheel', 'wheels/apps-games'],
}

/** One change as a name and what it became. `usual`: what a setting is when nothing's chosen. */
export function changeWords(c: ChangeEntry, usual: (id: string) => unknown): { title: string; to: string; page?: string } {
  const first = c.items[0]
  const s = first && settingAt(first.path)
  const [part, partPage] = PARTS[first?.path[0] ?? ''] ?? ['Settings', undefined]
  const page = s?.page ?? (partPage && pageOf(partPage) ? partPage : undefined)
  if (c.what) {
    const [title, ...rest] = c.what.split(': ')
    return { title, to: rest.join(': '), page }
  }
  if (!s) return { title: part, to: '', page }
  const exact = s.id === first.path.join('.')
  const to = became(s, first.to ?? usual(s.id), exact && !first.private)
  return { title: nameOf(s), to: c.items.length > 1 ? `${to} and ${c.items.length - 1} more` : to, page }
}

/** When, as people say it: "10:42", "yesterday", "3 days ago". */
export function whenWords(at: number, now = new Date()): string {
  const then = new Date(at * 1000)
  const day = (d: Date) => new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime()
  const days = Math.round((day(now) - day(then)) / 86_400_000)
  if (days <= 0) return then.toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' })
  if (days === 1) return 'Yesterday'
  if (days < 7) return `${days} days ago`
  return then.toLocaleDateString([], { day: 'numeric', month: 'short' })
}

export const pageName = (page?: string) => (page ? placeOf(page) : '')
