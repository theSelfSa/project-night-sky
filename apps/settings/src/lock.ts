// The lock screen's designs and the words the page says about a choice.
// The ids are nightsky-lockart's; a test holds them together.

export type LockModel = {
  on: boolean
  designs: 'theme' | 'picks' | 'all'
  picks: string[]
  change: 'lock' | 'day'
  behind: 'design' | 'wallpaper'
  weather: boolean
  song: boolean
  meeting: boolean
  battery: boolean
}

export const DESIGNS: { id: string; name: string; for: string }[] = [
  { id: 'depth', name: 'Depth', for: 'Any wallpaper' },
  { id: 'hatch', name: 'Hatch', for: 'Mobile Suit' },
  { id: 'quiet', name: 'Quiet', for: 'Any wallpaper' },
  { id: 'dial', name: 'Dial', for: 'Graphite' },
  { id: 'paper', name: 'Paper', for: 'Washi' },
  { id: 'neon', name: 'Neon', for: 'Neo-Tokyo' },
  { id: 'reactor', name: 'Reactor', for: 'Arc' },
  { id: 'dive', name: 'Dive', for: 'Section' },
  { id: 'launch', name: 'Launch', for: 'Sortie' },
  { id: 'bridge', name: 'Bridge', for: 'Bridge' },
  { id: 'flip', name: 'Flip', for: 'Any theme' },
  { id: 'horizon', name: 'Horizon', for: 'Any theme' },
]

const nameOf = (id: string) => DESIGNS.find((d) => d.id === id)?.name ?? id

/** The designs in use, in the page's order. `theme` is the theme's own. */
export function chosen(lock: LockModel, theme: string | null): string[] {
  if (lock.designs === 'all') return DESIGNS.map((d) => d.id)
  const picks = lock.designs === 'picks' ? DESIGNS.map((d) => d.id).filter((id) => lock.picks.includes(id)) : []
  return picks.length > 0 ? picks : theme ? [theme] : []
}

/** What a click on a design makes of the choice: from the theme's it starts
 * with that one alone, from all it takes one away. Null keeps the last one. */
export function clicked(lock: LockModel, id: string): string[] | null {
  const from = lock.designs === 'theme' ? [] : chosen(lock, null)
  const next = DESIGNS.map((d) => d.id).filter((d) => (d === id ? !from.includes(d) : from.includes(d)))
  return next.length > 0 ? next : null
}

/** What's said once a click on a design is saved. One just picked is always the
 * next to be seen, whoever's turn it was. */
export function picked(on: boolean, picks: string[], id: string): string {
  if (!picks.includes(id)) return `${nameOf(id)} is out`
  return on ? `${nameOf(id)} is on your next lock` : `${nameOf(id)} is in`
}

/** What the choice comes to, in a sentence. */
export function says(lock: LockModel, theme: { name: string; design: string } | null): string {
  const on = chosen(lock, theme?.design ?? null)
  if (lock.designs === 'theme') return theme ? `Your theme is ${theme.name}, so you get ${nameOf(theme.design)}. Change theme and the lock screen changes with it.` : 'The design that goes with your theme. Change theme and the lock screen changes with it.'
  if (on.length === 0) return 'Pick at least one. Until then you get the one that goes with your theme.'
  if (on.length === 1) return `Always ${nameOf(on[0])}.`
  const every = lock.change === 'day' ? 'every day' : 'every time you lock'
  if (on.length === DESIGNS.length) return `A different one ${every}, from all twelve.`
  return `A different one ${every}, from ${on.slice(0, -1).map(nameOf).join(', ')} and ${nameOf(on[on.length - 1])}.`
}

export type LockState = 'off' | 'on' | 'stopped' | 'other' | 'update'

/** The line under the switch, for how it stands in Windows. */
export function standing(on: boolean, state: LockState | null): string {
  if (state === 'other') return 'It’s set up for another account on this PC. Turning it on here moves it to yours; Windows asks for administrator approval once'
  if (on && state === 'stopped') return 'Windows isn’t starting it. Turn it off and on again to put that right'
  if (on && state === 'update') return 'This version of Project Night Sky has a newer one. Turn it off and on again to bring it up to date'
  if (on && state === 'off') return 'It isn’t set up any more. Turn it off and on again to set it up'
  if (on) return 'Above Windows’ own, until you press a key or click. Turning it off removes everything and gives your lock screen picture back'
  return 'Above Windows’ own, until you press a key or click. Windows asks for administrator approval once'
}
