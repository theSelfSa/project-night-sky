// What a look is chosen for: everything, or one part that then keeps a look
// of its own, whatever the rest changes to.
import { createResource, createSignal } from 'solid-js'
import { api, type LookPatch, type OwnLook } from './api'
import { say, type Act } from './components/ui'
import { same } from './list'
import { lookOf, saveLook } from './look'
import { coloured, keepable, listed, lookWords, wearing, type Worn } from './lookrules'
import { model, takeModel } from './store'
import { lightness, solidity, tokensOf } from './theme'

/** Each part: its page, and what it's called there and in a sentence. */
export const PARTS = [
  { id: 'dock', page: 'dock', name: 'Dock', the: 'the dock' },
  { id: 'island', page: 'island', name: 'Island', the: 'the island' },
  { id: 'wheel', page: 'wheels', name: 'Wheels', the: 'the wheels', many: true },
  { id: 'menu', page: 'menu', name: 'Right-click menu', the: 'the right-click menu' },
  { id: 'start', page: 'start', name: 'Start', the: 'Start' },
  { id: 'switcher', page: 'windows/alt-tab', name: 'Alt+Tab', the: 'Alt+Tab' },
] as const
export type PartId = (typeof PARTS)[number]['id']
export const partCalled = (id: string) => PARTS.find((p) => p.id === id)!

export type Scope = 'all' | PartId
/** What the Themes page is changing now. */
export const [scope, setScope] = createSignal<Scope>('all')

const look = () => lookOf(model())
const kept = (): OwnLook => ({ theme: look().theme, ...look().keep })
export const ownOf = (part: PartId): OwnLook | undefined => look().parts?.[part]
export const owners = () => PARTS.filter((p) => ownOf(p.id))
/** Everyone's look as a part's own: light or dark still goes with the rest. */
const shared = (): OwnLook => {
  const { theme, colour, colour_all, layers, glass, font } = look()
  return { theme, colour, colour_all, layers, glass, font, mode: null } as OwnLook
}
/** The look a choice changes: a part without one of its own starts from everyone's. */
export const wornBy = (of: Scope): Worn => (of === 'all' ? look() : ownOf(of) ?? shared())
/** What a part is drawn with: its own values, or everyone's. */
export const valuesOf = (of: Scope): Record<string, string> => (of !== 'all' && ownOf(of) && look().own?.[of]) || look().values
export const themeOf = (part: PartId) => ownOf(part)?.theme || look().theme || 'graphite'
/** How much would show through, while the slider for it is held. */
export const [holding, setHolding] = createSignal<number | null>(null)
/** For a small drawing of a part that isn't in the window's own look. */
export const dressOf = (part: PartId) => ({
  ...(ownOf(part) ? tokensOf(valuesOf(part)) : {}),
  ...(holding() !== null && (scope() === part || (scope() === 'all' && !ownOf(part))) ? { '--solid': solidity({ 'see-through': String(holding()) }) } : {}),
})
/** The part a style is for, which may have a theme of its own to come from. */
export const partOfStyle = (id: string): PartId | undefined => ({ 'appearance.menu': 'menu', 'appearance.start': 'start', 'appearance.switcher': 'switcher' } as const)[id]
export const nameOfTheme = (id: string) => id.split('-').map((w) => w.charAt(0).toUpperCase() + w.slice(1)).join(' ')
export const isLight = (of: Scope) => (lightness(valuesOf(of).panel) ?? 0) > 0.3

/** What a part looks like, in a few words. */
export const partWords = (part: PartId) => (ownOf(part) ? lookWords(wornBy(part), nameOfTheme(themeOf(part))) : 'Like everything else')

/** `The dock and the island have a look of their own` */
export function ownersSay(verb: [string, string] = ['has a look of its own', 'have looks of their own']) {
  const who = owners()
  if (!who.length) return ''
  const said = listed(who.map((p) => p.the))
  return `${said.charAt(0).toUpperCase()}${said.slice(1)} ${verb[who.length > 1 || 'many' in who[0] ? 1 : 0]}`
}

async function save(said: string, patch: LookPatch, more?: { text?: string; acts?: Act[] }) {
  try {
    await saveLook(said, patch, takeModel, more)
  } catch (e) {
    say(String(e), true)
  }
}

/** Changes the look of everything, or of one part, which has its own from then on. */
export function changeLook(of: Scope, change: Worn, words: string, more?: { text?: string; acts?: Act[] }) {
  const now = wornBy(of)
  if (Object.entries(change).every(([k, v]) => same(now[k as keyof Worn] || null, v || null) || (k === 'layers' && !Object.keys(now.layers ?? {}).length && !Object.keys(v ?? {}).length))) return
  if (of === 'all') return save(words, change as LookPatch, more)
  const own = { ...shared(), ...ownOf(of), ...change } as OwnLook
  const rest = words.charAt(0).toLowerCase() + words.slice(1)
  return save(`${partCalled(of).name}, ${rest}`, { parts: { ...look().parts, [of]: own } }, more)
}

const SAID: Record<string, string> = { theme: "the theme's", wallpaper: "the wallpaper's", windows: "Windows'", cover: "what's playing" }
/** Colours from somewhere: `picked` starts as the one there is now. */
export function colourFrom(of: Scope, from: string) {
  const to = from === 'picked' ? (valuesOf(of).signal ?? '#2F6FD8').slice(0, 7).toUpperCase() : from
  return changeLook(of, coloured(of !== 'all', wornBy(of), to), `Colours: ${SAID[from] ?? to}`)
}

/** A theme, whole. What it took the place of, and the parts it left alone, are said and one click away. */
export function wear(of: Scope, t: { id: string; name: string; modes: string[] }) {
  const now = JSON.parse(JSON.stringify(wornBy(of))) as Worn
  const acts: Act[] = keepable(now).map(({ label, patch }) => ({ label, run: () => void changeLook(of, patch, `Theme: ${t.name}, ${label === 'Keep my mix' ? 'with my mix' : 'colours as before'}`) }))
  const stay = of === 'all' ? ownersSay(['kept its own look', 'kept their own looks']) : ''
  if (stay) acts.push({ label: owners().length > 1 || 'many' in owners()[0] ? 'Change them too' : 'Change it too', run: () => void sameForAll() })
  return changeLook(of, wearing(of !== 'all', now, t.id, t.modes), `Theme: ${t.name}`, { text: `${of === 'all' ? '' : `${partCalled(of).name}: `}${t.name}${stay ? `. ${stay}` : ''}`, acts })
}

/** A part keeps the look it has this moment, or goes with everything else again. */
export function setOwn(part: PartId, on: boolean) {
  if (!!ownOf(part) === on) return
  const { [part]: _, ...rest } = look().parts ?? {}
  return save(`${partCalled(part).name}, look: ${on ? 'kept as it is' : 'like everything else'}`, { parts: on ? { ...rest, [part]: kept() } : rest })
}

export const sameForAll = () => save('Everything has one look', { parts: {} })

/** The fonts on this PC, asked for once, and the few that come with Project Night Sky. */
const OURS = ['Chakra Petch', 'Shippori Mincho B1', 'JetBrains Mono']
const [fonts] = createResource(() => api.widgets({ do: 'kinds' }).then((k) => (k.fonts as string[] | undefined) ?? []).catch(() => [] as string[]))
export const fontNames = () => [...new Set([...OURS, ...(fonts() ?? [])])].sort((a, b) => a.localeCompare(b))
