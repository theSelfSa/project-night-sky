// The wallpaper picker's styles: their names, and which of them a shuffle takes
// from.

/** The styles, as themes and [wallpaper] name them (nightsky-theme's wall.rs), with what each is. */
export const PICKER_STYLES: { value: string; label: string; what: string }[] = [
  { value: 'strip', label: 'Strip', what: 'a calm row' },
  { value: 'slant', label: 'Slant', what: 'sliced, leaning' },
  { value: 'fan', label: 'Fan', what: 'a hand of cards' },
  { value: 'cards', label: 'Cards', what: 'slivers that open' },
  { value: 'deck', label: 'Deck', what: 'deal the next one' },
  { value: 'coverflow', label: 'Coverflow', what: 'one faces you' },
  { value: 'flow', label: 'Flow', what: 'a gentle wave' },
  { value: 'hexagons', label: 'Hexagons', what: 'a honeycomb' },
  { value: 'orbit', label: 'Orbit', what: 'round the ring' },
  { value: 'fisheye', label: 'Fisheye', what: 'the whole folder' },
  { value: 'tunnel', label: 'Tunnel', what: 'fly into it' },
  { value: 'radial-fan', label: 'Radial fan', what: 'from the edge' },
]

/** Older names, which the picker still reads, as the style each became. */
export const OLD_PICKERS: Record<string, string> = {
  hangar: 'coverflow', drum: 'coverflow', magazine: 'fisheye', byobu: 'cards', liquid: 'slant',
  'split-flap': 'strip', timeline: 'strip', screens: 'strip', 'contact-sheet': 'fisheye', mosaic: 'fisheye',
  'dial-ring': 'orbit', 'colour-wheel': 'orbit', spiral: 'orbit', hive: 'hexagons',
}

/** The style used when none is chosen: skwd-wall's slices. No theme picks one. */
export const DEFAULT_PICKER = 'slant'

/** The style a stored value stands for (unset: the default; older names: the style each became). */
export const pickerOf = (value: string | null | undefined) => (value ? OLD_PICKERS[value] ?? value : DEFAULT_PICKER)

/** Another style each time: `picker` holds this, and `pickers` the ones it takes from. */
export const SHUFFLE = 'random'

/** The styles a shuffle takes from, by name, in order; none kept: all of them. */
export const shuffled = (list: string[] | null | undefined): string[] => {
  const kept = new Set((list ?? []).map((v) => OLD_PICKERS[v] ?? v))
  const of = PICKER_STYLES.map((s) => s.value).filter((v) => kept.has(v))
  return of.length ? of : PICKER_STYLES.map((s) => s.value)
}

/** The list to keep once `style` was clicked in a shuffle: in or out, never the last one out; all of them is kept as none. */
export const toggled = (list: string[] | null | undefined, style: string): string[] | null => {
  const now = shuffled(list)
  const next = now.includes(style) ? now.filter((v) => v !== style) : [...now, style]
  const of = next.length ? PICKER_STYLES.map((s) => s.value).filter((v) => next.includes(v)) : now
  return of.length === PICKER_STYLES.length ? null : of
}
