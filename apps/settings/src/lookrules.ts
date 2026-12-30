// What each choice of a look changes, for everything and for one part alike.
// A choice always shows: a theme brings all of itself, and what it took the
// place of can be kept with one click.

import type { Glass } from './api'

/** A look as it's chosen: everything's, or a part's own. */
export type Worn = { theme?: string | null; colour?: string | null; colour_all?: boolean | null; layers?: Record<string, string> | null; glass?: Glass; mode?: string | null; font?: string | null }

const mixed = (look: Worn) => Object.values(look.layers ?? {}).some(Boolean)
const fixed = (mode?: string | null) => mode === 'light' || mode === 'dark'
export const picked = (look: Worn) => (look.colour?.startsWith('#') ? look.colour : null)

/** How much shows through each kind of glass (nightsky_theme::FROSTED and CLEAR). */
export const FROSTED = 0.55
export const CLEAR = 0.88

/** How much shows through, 0 to 1; nothing where the theme says. */
export function seen(look: Worn): number | null {
  const g = look.glass
  return typeof g === 'number' ? g : g === 'solid' ? 0 : g === 'frosted' ? FROSTED : g === 'clear' || (g === true && (look.theme || 'graphite') === 'graphite') ? CLEAR : null
}
/** The kind of glass that comes nearest. */
export const glassOf = (see: number) => (see < 0.05 ? 'solid' : see < 0.72 ? 'frosted' : 'clear')
/** An amount as it's kept: by its name where it has one. */
export const glassAt = (see: number): Glass => (see <= 0 ? 'solid' : see === FROSTED ? 'frosted' : see === CLEAR ? 'clear' : see)

/** Another theme, in its own colours. Light or dark stays as you have it,
 * unless it was the wallpaper's, or the theme comes only the other way. */
export function wearing(part: boolean, now: Worn, theme: string, modes: string[]): Worn {
  const only = modes.length === 1 ? modes[0] : null
  const mode = part ? only ?? now.mode : now.mode === 'wallpaper' || (only && fixed(now.mode) && now.mode !== only) ? null : now.mode
  return { theme, colour: null, colour_all: false, layers: {}, mode: mode || null }
}

/** What of the look before a theme can be put over it again. */
export function keepable(now: Worn): { label: string; patch: Worn }[] {
  return [
    ...(now.colour ? [{ label: now.colour === 'wallpaper' ? 'Keep the wallpaper’s colours' : 'Keep the colours I had', patch: { colour: now.colour, colour_all: !!now.colour_all, mode: now.mode || null } }] : []),
    ...(mixed(now) ? [{ label: 'Keep my mix', patch: { layers: { ...now.layers } } }] : []),
  ]
}

/** Colours from somewhere else: all of them, and with the wallpaper's its
 * light or dark too. A part's own light stays as it is. */
export function coloured(part: boolean, now: Worn, from: string): Worn {
  if (from === 'wallpaper' && !part) return { colour: from, colour_all: true, mode: from }
  const all = from !== 'theme' && from !== 'cover'
  // Another colour after the first changes as much as that one did.
  const again = all && picked(now) && from.startsWith('#')
  return { colour: from === 'theme' ? null : from, colour_all: again ? !!now.colour_all : all, ...(now.mode === 'wallpaper' ? { mode: null } : {}) }
}

/** A look in a few words: `Dusk in the wallpaper's colours, always dark`. */
export function lookWords(look: Worn, theme: string): string {
  const all = look.colour_all
  const colours = picked(look) ? (all ? 'in one colour' : 'with a colour you picked')
    : look.colour === 'wallpaper' ? `${all ? 'in' : 'with'} the wallpaper’s ${all ? 'colours' : 'colour'}`
    : look.colour === 'windows' ? 'in Windows’ colour'
    : look.colour === 'cover' ? 'with the colour of what’s playing'
    : mixed(look) ? 'mixed with other themes' : 'in its own colours'
  const see = seen(look)
  const glass = see === null ? '' : { solid: 'solid', frosted: 'as frosted glass', clear: 'as clear glass' }[glassOf(see)]
  return [`${theme} ${colours}`, glass, fixed(look.mode) ? `always ${look.mode}` : '', look.font ? `in ${look.font}` : ''].filter(Boolean).join(', ')
}

/** `the dock, the island and Start` */
export const listed = (names: string[]) => (names.length < 2 ? names.join('') : `${names.slice(0, -1).join(', ')} and ${names[names.length - 1]}`)
