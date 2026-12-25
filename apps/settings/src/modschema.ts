// A mod's settings schema, as nightsky_engine::mods serialises it, and the rules
// the generated page needs. They mirror the Rust ones (show-if, numbers kept
// in range) so the page shows what Project Night Sky will use; Rust still checks every save.

export type Choice = { value: string; label: string }
export type ShowIf = { key: string; equals?: unknown; in?: unknown[]; not?: unknown }

type Common = { key: string; label: string; help: string; default: unknown; show_if: ShowIf | null }
export type Field = Common &
  (
    | { type: 'bool' }
    | { type: 'number'; min: number; max: number; step: number | null; unit: string; integer: boolean }
    | { type: 'choice'; options: Choice[] }
    | { type: 'text'; max_length: number; multiline: boolean; placeholder: string }
    | { type: 'colour'; alpha: boolean }
    | { type: 'hotkey'; trigger: boolean }
    | { type: 'app_list'; max: number }
    | { type: 'file'; folder: boolean; extensions: string[] }
    | { type: 'heading' }
  )

export type Values = Record<string, unknown>

export type Manifest = {
  id: string
  name: string
  version: string
  author: string
  description: string
  nightsky: string
  api: number
  permissions: string[]
  memory_mb: number
  homepage: string
  settings: Field[]
}

export type Permission = { name: string; words: string; strong: boolean; granted: boolean }

/** One mod as Settings' `mods_list` gives it. A mod with `problems` has no manifest. */
export type ModInfo = {
  id: string
  on: boolean
  granted: string[]
  /** What's written under `[mods.<id>.settings]`: only what was changed. */
  stored: Values
  problems: string[]
  /** Why this Project Night Sky can't run it, if it can't. */
  compatible?: string | null
  permissions?: Permission[]
  /** Every setting, defaults filled in, as Project Night Sky reads them. */
  values?: Values
  notes?: string[]
  manifest?: Manifest
}

/** One of Project Night Sky's own features, as the Mods page lists it: its switch is the setting on its own page. */
export type Builtin = { id: string; name: string; about: string; page: string; windhawk: string; on: boolean; /** Windhawk's mods on now that hold it off. */ held_by?: string[] }

/** How a running mod is doing, as Project Night Sky's `mods_status` says. */
export type ModStatus = {
  id: string
  state: 'running' | 'busy' | 'stopped' | 'failed'
  error: string | null
  errors: number
  listens?: string[]
  store_bytes?: number
  overlays?: number
  timers?: number
}

/** What a mod's row says about it: whether that's a problem, and whether
 * Start again would help. `now` is Project Night Sky's word on it; `reached` whether
 * Project Night Sky answered at all. */
export function statusLine(m: ModInfo, now: ModStatus | null, reached: boolean): { text: string; bad: boolean; stopped: boolean } {
  const say = (text: string, bad = false, stopped = false) => ({ text, bad, stopped })
  if (m.problems.length) return say(`Can't be read: ${m.problems[0]}${m.problems.length > 1 ? ` (and ${m.problems.length - 1} more)` : ''}`, true)
  if (m.compatible) return say(`Can't run: ${m.compatible}`, true)
  const fell = m.notes?.length ? ` · ${m.notes.length} setting${m.notes.length > 1 ? 's' : ''} fell back to the default` : ''
  if (!m.on) return say(`Off${fell}`, !!fell)
  const wants = (m.permissions ?? []).filter((p) => !p.granted)
  const more = wants.length ? ` · not allowed: ${wants.map((p) => p.words).join('; ')}` : ''
  if (!reached) return say(`On${more}${fell} · Project Night Sky isn't running`, !!fell)
  if (!now) return say(`On${more}${fell} · starting`, !!fell)
  const first = (now.error ?? '').split('\n')[0]
  if (now.state === 'stopped') return say(`Stopped: ${first}`, true, true)
  if (now.state === 'failed') return say(`Couldn't start: ${first}`, true, true)
  if (now.state === 'busy') return say(`Paused for a moment: it used too much of the processor${more}`, true)
  const errors = now.errors ? ` · ${now.errors} error${now.errors > 1 ? 's' : ''}${first && `, the last: ${first}`}` : ''
  return say(`Running${more}${fell}${errors}`, !!(errors || fell))
}

/** Numbers compare as numbers; everything else as written. */
const same = (a: unknown, b: unknown) => (typeof a === 'number' && typeof b === 'number' ? a === b : JSON.stringify(a) === JSON.stringify(b))

/** What a field holds: the stored value, else its default. */
export function valueOf(fields: Field[], key: string, values: Values): unknown {
  return key in values ? values[key] : fields.find((f) => f.key === key)?.default
}

/** Whether a field shows. One whose show-if field is hidden is hidden too. */
export function visible(fields: Field[], key: string, values: Values): boolean {
  const field = fields.find((f) => f.key === key)
  if (!field) return false
  const rule = field.show_if
  if (!rule) return true
  if (!visible(fields, rule.key, values)) return false
  const v = valueOf(fields, rule.key, values)
  if ('equals' in rule) return same(v, rule.equals)
  if (rule.in) return rule.in.some((x) => same(v, x))
  if ('not' in rule) return !same(v, rule.not)
  return true
}

/** A typed number brought into the field's range, with what to say when it was moved. */
export function fitNumber(field: Extract<Field, { type: 'number' }>, n: number): { kept: number; note?: string } {
  const clamped = Math.min(field.max, Math.max(field.min, n))
  const kept = field.integer ? Math.round(clamped) : clamped
  return clamped === n ? { kept } : { kept, note: `${n} is outside ${field.min} to ${field.max}, so ${kept} is used` }
}

/** `#RRGGBB` or, when the field takes see-through, `#RRGGBBAA`. */
export function colourFits(field: Extract<Field, { type: 'colour' }>, text: string) {
  return field.alpha ? /^#([0-9a-f]{6}|[0-9a-f]{8})$/i.test(text) : /^#[0-9a-f]{6}$/i.test(text)
}

/** A program's file name for an app list: `code.exe`, never a path. */
export function appFits(name: string) {
  const n = name.trim()
  return n.length > 4 && n.toLowerCase().endsWith('.exe') && !/[\\/:]/.test(n)
}
