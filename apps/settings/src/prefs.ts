// Small things this window remembers for itself, and what Windows asks of it.
// Storage can be missing or full, so it never decides whether anything works.
import { createSignal } from 'solid-js'
import { isCalm } from './motion'

export function remembered(key: string) {
  try {
    return localStorage.getItem(key)
  } catch {
    return null
  }
}

export function remember(key: string, value: string | null) {
  try {
    if (value === null) localStorage.removeItem(key)
    else localStorage.setItem(key, value)
  } catch {
    // It just won't last past this session.
  }
}

const LARGE = 'nightsky.large-text'
const [large, setLarge] = createSignal(remembered(LARGE) === 'on')
document.documentElement.toggleAttribute('data-large', large())

/** Moves land on whole device pixels: one of them, and a Press's 2px sink in whole ones. */
function placePixels() {
  // Large text zooms the whole page, so a CSS pixel covers that much more of the screen.
  const scale = devicePixelRatio * (large() ? 1.2 : 1)
  const root = document.documentElement.style
  root.setProperty('--dpx', `${1 / scale}px`)
  root.setProperty('--press', `${Math.round(2 * scale) / scale}px`)
}
/** Watches for the window moving to a screen of another scale. */
function watchScale() {
  placePixels()
  matchMedia(`(resolution: ${devicePixelRatio}dppx)`).addEventListener('change', watchScale, { once: true })
}
watchScale()

/** Everything in this window a size up, for reading from the sofa. */
export const largeText = large
export function setLargeText(on: boolean) {
  setLarge(on)
  document.documentElement.toggleAttribute('data-large', on)
  placePixels()
  remember(LARGE, on ? 'on' : null)
}

/** Windows' animation effects are off. */
const reduced = matchMedia('(prefers-reduced-motion: reduce)')
/** Project Night Sky's own Motion setting, once the settings have loaded. */
let motion: { mode: string | null; windowsAnimates?: boolean } = { mode: null }

/** Nothing in this window moves: as the daemon decides it, from Project Night Sky's Motion setting. */
export const calm = () => isCalm(motion.mode, motion.windowsAnimates, reduced.matches)

const showCalm = () => {
  if (calm()) document.documentElement.dataset.motion = 'calm'
  else delete document.documentElement.dataset.motion
}
showCalm()
reduced.addEventListener('change', showCalm)

/** The theme's Motion feel sets the clock of every move here. */
const FEELS = ['snap', 'heavy', 'glide', 'quick']

/** The window moves as Project Night Sky does: `[motion] mode`, and the theme's `motion` token. */
export function setMotion(setting: { mode: string; windows_animates: boolean } | undefined, feel: string | undefined) {
  // No `[motion]` table is the usual, Lively.
  motion = { mode: setting?.mode ?? 'lively', windowsAnimates: setting?.windows_animates }
  showCalm()
  document.documentElement.dataset.feel = feel && FEELS.includes(feel) ? feel : 'snap'
}
