// The Windhawk import sheet and the hold-off lines, in words: what Rust's
// scan (`windhawk_scan`) says, made readable. Tested with `npm test`.

/** Project Night Sky's setting a row writes, as Rust plans it. */
export type Change = { path: string[]; value: unknown; label: string; now: unknown; same: boolean }
/** One of Windhawk's settings (or a few together) and what it becomes. */
export type WhRow = { id: string; from: string[]; was: string; to: Change | null; why: string }
export type WhMod = { id: string; name: string; version: string; on: boolean; unknown: boolean; builtins: string[]; rows: WhRow[] }
/** When the import last ran: seconds since 1970, settings written, mods picked from. */
export type WhRecord = { at: number; written: number; mods: string[] }
export type WhScan = { installed: false } | { installed: true; mods: WhMod[]; held: Record<string, string[]>; record: WhRecord | null }

/** A value as the sheet shows it. */
export function valueWords(v: unknown): string {
  if (v === true) return 'on'
  if (v === false) return 'off'
  if (Array.isArray(v)) return v.length ? v.map(valueWords).join(', ') : 'none'
  if (v === null || v === undefined || v === '') return '(not set)'
  return String(v)
}

/** A row's pick key, as the import takes it. */
export const pickKey = (mod: WhMod, row: WhRow) => `${mod.id}/${row.id}`

/** A row can be brought over: it changes something Project Night Sky doesn't already have. */
export const pickable = (row: WhRow) => !!row.to && !row.to.same

/**
 * What's ticked when the sheet opens: every row that changes something,
 * except keys for the keyboard map, which may be taken by another app.
 */
export function defaultPicks(mods: WhMod[]): Set<string> {
  const out = new Set<string>()
  for (const m of mods) for (const r of m.rows) if (pickable(r) && r.to!.path[0] !== 'controls') out.add(pickKey(m, r))
  return out
}

/** The import entry's words: what was found, and whether it ran before. */
export function entryLine(scan: Extract<WhScan, { installed: true }>, now = Date.now()): string {
  const on = scan.mods.filter((m) => m.on).length
  const found = `${scan.mods.length} Windhawk mod${scan.mods.length === 1 ? '' : 's'} found, ${on} on`
  if (!scan.record) return `${found}. See what each setting becomes in Project Night Sky, then pick what to bring over`
  return `${found}. Imported ${when(scan.record.at * 1000, now)} (${scan.record.written} setting${scan.record.written === 1 ? '' : 's'}); run it again any time`
}

/** A day in words: today, yesterday, or its date. */
export function when(at: number, now = Date.now()): string {
  const day = (t: number) => Math.floor((t - new Date(t).getTimezoneOffset() * 60_000) / 86_400_000)
  const ago = day(now) - day(at)
  if (ago === 0) return 'today'
  if (ago === 1) return 'yesterday'
  return `on ${new Date(at).toLocaleDateString(undefined, { day: 'numeric', month: 'short', year: 'numeric' })}`
}

/** The rows of a mod, those that carry something first. */
export function ordered(rows: WhRow[]): { carried: WhRow[]; same: WhRow[]; not: WhRow[] } {
  return { carried: rows.filter(pickable), same: rows.filter((r) => r.to?.same), not: rows.filter((r) => !r.to) }
}

/** The mod's line on the sheet: on or off in Windhawk, and what Project Night Sky leaves to it while on. */
export function modLine(m: WhMod, names: Record<string, string>): string {
  if (m.unknown) return `${m.on ? 'On' : 'Off'} in Windhawk · not one Project Night Sky stands in for`
  const features = m.builtins.map((b) => names[b] ?? b).join(' and ')
  return m.on ? `On in Windhawk, so Project Night Sky's ${features} holds off until you turn it off there` : `Off in Windhawk · Project Night Sky's ${features} stands in for it`
}
