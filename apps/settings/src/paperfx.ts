// The wallpaper layer's transitions, as [wallpaper] effect names them: the
// effect families (Fade, Wipe, Warp, Break, Sand, Studio), the plain fade,
// and Project Night Sky's own as one more family, stored as `nightsky:<id>`. Unset or
// "random": a different one each change, from every family.

export type Family = { name: string; ids: string[] }

export const FAMILIES: Family[] = [
  { name: 'Fade', ids: ['colour-distance', 'crossfade', 'fadecolor', 'perlin', 'pixelfade-wave', 'soft-warp-fade'] },
  { name: 'Wipe', ids: ['circle-crop', 'crosshatch', 'directional', 'directional-scaled', 'directional-wipe', 'iris', 'polka-dots-curtain', 'puzzle-right', 'randomsquares'] },
  { name: 'Warp', ids: ['crosswarp', 'heat-melt', 'morph', 'zoom-blur-pull'] },
  { name: 'Break', ids: ['chromatic-bloom', 'glitch', 'glitch-displace', 'ink-splash', 'inkwell-drop', 'mosaic-tumble', 'parametric-glitch', 'pixelate', 'plasma-flow', 'smoke', 'voronoi-shatter'] },
  { name: 'Sand', ids: ['sand-bloom', 'sand-maelstrom', 'sand-murmuration', 'sand-donut', 'sand-globe', 'sand-helix', 'sand-galaxy', 'sand-mobius', 'sand-tornado'] },
  { name: 'Studio', ids: ['photo-cutout', 'slat-turn', 'crop-relay', 'sunlit-arcade', 'paper-heart'] },
]

/** The plain fade (smoothstep), outside the families. */
export const PLAIN_FADE = 'fade'

/** The Studio effects' own lengths, used when "each effect's own timing" is on. */
export const STUDIO_MS: Record<string, number> = { 'photo-cutout': 3400, 'slat-turn': 3400, 'crop-relay': 3000, 'sunlit-arcade': 3100, 'paper-heart': 3900 }

/** How long an effect takes with no length set, in ms: as the daemon has it. */
export function ownLength(id: string): number {
  const own: Record<string, number> = { Fade: 1000, Wipe: 1100, Warp: 1300, Break: 1500, Sand: 2200 }
  return STUDIO_MS[id] ?? (id === PLAIN_FADE ? 700 : (own[familyOf(id)] ?? 1000))
}

/** The prefix Project Night Sky's own transitions are stored with. */
export const NIGHTSKY = 'nightsky:'

const SPECIAL: Record<string, string> = {
  fadecolor: 'Fade through colour',
  randomsquares: 'Random squares',
  'polka-dots-curtain': 'Polka-dot curtain',
  'colour-distance': 'Colour distance',
  'soft-warp-fade': 'Soft warp fade',
  'pixelfade-wave': 'Pixel fade wave',
  crosswarp: 'Cross warp',
  'sand-mobius': 'Sand Möbius',
  [PLAIN_FADE]: 'Plain fade',
}

/** An effect's name as Settings shows it ("Zoom blur pull"); a Project Night Sky one by `nightskyName`. */
export function effectName(id: string | null, nightskyName: (id: string) => string = (s) => s): string {
  if (!id || id === 'random') return 'Random'
  if (id.startsWith(NIGHTSKY)) return nightskyName(id.slice(NIGHTSKY.length))
  return SPECIAL[id] ?? id[0].toUpperCase() + id.slice(1).replace(/-/g, ' ')
}

/** Which family an effect is in ("Project Night Sky" for its own, "" for the plain fade or Random). */
export function familyOf(id: string | null): string {
  if (!id || id === 'random' || id === PLAIN_FADE) return ''
  if (id.startsWith(NIGHTSKY)) return 'Project Night Sky'
  return FAMILIES.find((f) => f.ids.includes(id))?.name ?? ''
}
