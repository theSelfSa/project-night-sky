// How long the wallpaper waits before changing on its own: the choices
// Settings offers, and your own number of seconds, minutes or hours.

/** The shortest and longest wait, in seconds. */
export const SHORTEST = 30
export const LONGEST = 86_400

/** The choices, in seconds. */
export const EVERY: { value: number; label: string }[] = [
  { value: 30, label: '30 seconds' },
  { value: 60, label: '1 minute' },
  { value: 300, label: '5 minutes' },
  { value: 900, label: '15 minutes' },
  { value: 1800, label: '30 minutes' },
  { value: 3600, label: '1 hour' },
  { value: 10_800, label: '3 hours' },
  { value: 21_600, label: '6 hours' },
  { value: 43_200, label: '12 hours' },
  { value: 86_400, label: 'A day' },
]

export type Unit = 'seconds' | 'minutes' | 'hours'
export const UNITS: Record<Unit, number> = { seconds: 1, minutes: 60, hours: 3600 }

/** Your own number in a unit, as seconds the daemon takes. */
export function ownSeconds(n: number, unit: Unit): number {
  if (!Number.isFinite(n) || n <= 0) return SHORTEST
  return Math.min(LONGEST, Math.max(SHORTEST, Math.round(n * UNITS[unit])))
}

/** Seconds shown as your own number: the largest unit it's whole in. */
export function asOwn(seconds: number): { n: number; unit: Unit } {
  if (seconds % 3600 === 0) return { n: seconds / 3600, unit: 'hours' }
  if (seconds % 60 === 0) return { n: seconds / 60, unit: 'minutes' }
  return { n: seconds, unit: 'seconds' }
}

/** A rotation's wait, from its seconds or else its minutes. */
export function everyOf(r: { seconds?: number; minutes?: number }): number {
  return r.seconds && r.seconds > 0 ? Math.max(SHORTEST, r.seconds) : Math.max(1, r.minutes ?? 30) * 60
}
