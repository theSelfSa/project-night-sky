// Which set of wallpapers is in use, as the background app says it.

export const EVERYTHING = 'Everything'
export const alike = (a: string, b: string) => a.trim().toLowerCase() === b.trim().toLowerCase()

/** The set in use. When Project Night Sky can't be asked and there's more than one it
 * could be, nothing: a guess would change the wrong one. */
export const inUse = (said: unknown, sets: { name: string }[]) => (said ? String(said) : sets.every((s) => alike(s.name, EVERYTHING)) ? EVERYTHING : '')
