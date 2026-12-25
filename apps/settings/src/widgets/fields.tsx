// What an option is changed with, in the side panel's narrow column: its name
// and value, a way back to automatic, and the control under them.
import { For, Show, createEffect, createSignal, on, type JSX } from 'solid-js'
import { round } from '../list'
import { askDesk, hold, list, type Do } from './live'

/** What an option is changed through: one widget, or all of them. */
export type Bag = {
  id: number | null
  has: (key: string) => boolean
  now: (key: string) => any
  set: (key: string, value: unknown) => void
  slide: (key: string, value: unknown) => void
  reset: (key: string) => void
  /** Something else done to the same. */
  act: (what: Do) => void
}

export function Field(props: { label: string; bag?: Bag; k?: string; value?: string; children: JSX.Element }) {
  const own = () => !!props.k && props.bag?.has(props.k)
  return (
    <div class="wg-field" role="group" aria-label={props.label}>
      <div class="wg-line">
        <span class="t">{props.label}</span>
        <Show when={props.value !== undefined}><output>{props.value}</output></Show>
        <Show when={own()}><button class="wg-reset" aria-label={`Reset ${props.label.toLowerCase()}`} onClick={() => props.bag!.reset(props.k!)}>Reset</button></Show>
      </div>
      {props.children}
    </div>
  )
}

/** A few side by side, filling the column. */
export function Side(props: { options: [any, string | JSX.Element, string?][]; value: unknown; label: string; disabled?: boolean; onChange: (v: any) => void }) {
  return (
    <div class="seg wg-side" role="group" aria-label={props.label}>
      <For each={props.options}>{([v, words, name]) => <button class={props.value === v ? 'on' : ''} aria-pressed={props.value === v} aria-label={name} title={name} disabled={props.disabled} onClick={() => props.value !== v && props.onChange(v)}>{words}</button>}</For>
    </div>
  )
}

/** Any number of words to choose one of. */
export function Words(props: { options: [any, string, string?][]; value: unknown; onChange: (v: any) => void; children?: JSX.Element }) {
  return (
    <div class="wg-words">
      <For each={props.options}>{([v, words, colour]) => <button class="wg-word" classList={{ on: props.value === v }} aria-pressed={props.value === v} onClick={() => props.value !== v && props.onChange(v)}><Show when={colour}><i style={{ background: colour }} /></Show>{words}</button>}</For>
      {props.children}
    </div>
  )
}

const pct = (v: number) => `${Math.round(v * 100)}%`
const px = (v: number) => `${Math.round(v)} px`
const em = (v: number) => `${Math.round(v * 24)} px`
const deg = (v: number) => `${Math.round(v)}°`
/** Each number: least, most, step, its words and its name. */
export const NUMBERS: Record<string, [number, number, number, (v: number) => string, string]> = {
  zoom: [0.35, 5, 0.05, pct, 'Size'],
  size: [0.6, 1.8, 0.02, pct, 'Size of every widget'],
  clear: [0, 0.9, 0.05, pct, 'Transparency'],
  tilt: [-90, 90, 1, deg, 'Tilt'],
  width: [50, 1500, 10, px, 'Width'],
  height: [40, 940, 10, px, 'Height'],
  weight: [100, 900, 50, (v) => (v <= 250 ? 'Thin' : v <= 350 ? 'Light' : v <= 450 ? 'Regular' : v <= 650 ? 'Medium' : v <= 750 ? 'Bold' : 'Heavy'), 'Weight'],
  spacing: [-0.06, 0.3, 0.01, (v) => (Math.abs(v) < 0.005 ? 'Normal' : `${v > 0 ? '+' : ''}${Math.round(v * 100)}`), 'Letter spacing'],
  strength: [0, 1, 0.05, pct, 'Strength'],
  blur: [0, 1, 0.05, (v) => (v ? pct(v) : 'Clear'), 'Blur'],
  angle: [0, 360, 5, deg, 'Direction'],
  corner_size: [0, 120, 1, px, 'Size'],
  border_width: [0.5, 12, 0.5, (v) => `${round(v)} px`, 'Thickness'],
  shadow: [0, 1, 0.05, (v) => (v ? pct(v) : 'None'), 'Strength'],
  shadow_soft: [0, 1, 0.05, pct, 'Softness'],
  shadow_far: [0, 1, 0.05, pct, 'Distance'],
  pad_x: [0, 4, 0.05, em, 'Left and right'],
  pad_y: [0, 4, 0.05, em, 'Top and bottom'],
  margin: [24, 170, 2, px, 'Distance from the screen edge'],
  gap: [16, 110, 2, px, 'Space between widgets'],
}

/** Follows the hand at once; letting go is one step to undo. */
export function Slide(props: { k: string; value: number; bag?: Bag; most?: number; own?: Do; screen?: string; onDone?: (v: number) => void }) {
  const [least, most, step, words, label] = NUMBERS[props.k]
  const max = () => Math.max(least + step, Math.min(props.most ?? most, 4000))
  const [hand, setHand] = createSignal<number | null>(null)
  const now = () => hand() ?? props.value
  // What Project Night Sky made of it is what's shown.
  createEffect(on(() => props.value, () => { if (!pressing) setHand(null) }, { defer: true }))
  let pressing = false
  const move = (v: number) => {
    setHand(v)
    if (props.own) hold({ ...props.own, [props.k]: v }, props.screen)
    else props.bag?.slide(props.k, v)
  }
  const done = (v: number) => {
    pressing = false
    if (props.onDone) props.onDone(v)
    else props.bag?.set(props.k, v)
  }
  return (
    <Field label={label} k={props.own ? undefined : props.k} bag={props.bag} value={words(now())}>
      <span class="slider wg-slide">
        <input
          type="range" aria-label={label} aria-valuetext={words(now())} min={least} max={max()} step={step} value={now()}
          style={{ '--at': `${Math.min(100, Math.max(0, ((now() - least) / (max() - least)) * 100))}%` }}
          onPointerDown={() => { pressing = true }}
          onInput={(e) => move(Number(e.currentTarget.value))}
          onChange={(e) => done(Number(e.currentTarget.value))}
        />
      </span>
    </Field>
  )
}

/** Text that shows on the desktop as it's typed; leaving it is one step to undo. */
export function Typed(props: { label: string; value: string; rows?: number; most: number; type?: string; placeholder?: string; onType?: (t: string) => void; onSave: (t: string) => void }) {
  const [mine, setMine] = createSignal<string | null>(null)
  let changed = false
  const all = {
    class: 'field',
    maxLength: props.most,
    onFocus: () => setMine(props.value),
    onInput: (e: { currentTarget: HTMLInputElement | HTMLTextAreaElement }) => {
      changed = true
      setMine(e.currentTarget.value)
      if (props.type !== 'date') props.onType?.(e.currentTarget.value)
    },
    onBlur: () => {
      const t = mine()
      setMine(null)
      if (changed && t !== null && (props.type !== 'date' || t)) props.onSave(t)
      changed = false
    },
  }
  return (
    <Show when={props.rows} fallback={<input {...all} type={props.type ?? 'text'} aria-label={props.label} placeholder={props.placeholder} value={mine() ?? props.value} onKeyDown={(e) => e.key === 'Enter' && e.currentTarget.blur()} />}>
      <textarea {...all} aria-label={props.label} rows={props.rows} placeholder={props.placeholder} value={mine() ?? props.value} />
    </Show>
  )
}

// ---- colours

type Hsv = { h: number; s: number; v: number }
const rgbOf = (hex: string) => [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16))
export function hsvOf(hex: string): Hsv {
  const [r, g, b] = rgbOf(hex).map((v) => v / 255)
  const most = Math.max(r, g, b)
  const d = most - Math.min(r, g, b)
  return { h: d ? (most === r ? ((g - b) / d + 6) % 6 : most === g ? (b - r) / d + 2 : (r - g) / d + 4) * 60 : 0, s: most ? d / most : 0, v: most }
}
export function hexOf({ h, s, v }: Hsv) {
  const f = (n: number) => {
    const k = (n + h / 60) % 6
    return Math.round(255 * (v - v * s * Math.max(0, Math.min(k, 4 - k, 1)))).toString(16).padStart(2, '0')
  }
  return `#${f(5)}${f(3)}${f(1)}`
}
/** `#abc`, `abcdef` and the like, as `#rrggbb`; nothing for what isn't one. */
export function readHex(text: string): string | null {
  const t = text.trim().replace(/^#?/, '#').toLowerCase()
  if (/^#[0-9a-f]{3}$/.test(t)) return `#${[...t.slice(1)].map((c) => c + c).join('')}`
  return /^#[0-9a-f]{6}$/.test(t) ? t : null
}

const held = (v: number) => Math.min(1, Math.max(0, v))
function Picker(props: { label: string; k: string; value: string; bag: Bag }) {
  const [at, setAt] = createSignal(hsvOf(props.value))
  // Another colour from elsewhere; its own coming back keeps the hue of a grey.
  createEffect(on(() => props.value, (v) => { if (v !== hexOf(at())) setAt(hsvOf(v)) }, { defer: true }))
  const move = (to: Partial<Hsv>) => { setAt({ ...at(), ...to }); props.bag.slide(props.k, hexOf(at())) }
  const done = () => props.bag.set(props.k, hexOf(at()))
  let down = false
  const point = (e: PointerEvent & { currentTarget: HTMLElement }) => {
    const r = e.currentTarget.getBoundingClientRect()
    move({ s: held((e.clientX - r.left) / r.width), v: 1 - held((e.clientY - r.top) / r.height) })
  }
  const keys = (e: KeyboardEvent) => {
    const by = { ArrowLeft: [-0.03, 0], ArrowRight: [0.03, 0], ArrowUp: [0, 0.03], ArrowDown: [0, -0.03] }[e.key]
    if (!by) return
    e.preventDefault()
    move({ s: held(at().s + by[0]), v: held(at().v + by[1]) })
    done()
  }
  const dipping = () => list()?.dip === props.k
  return (
    <div class="wg-picker">
      <div
        class="wg-sv" tabindex="0" role="group" aria-label={`${props.label}: use the arrow keys`} style={{ '--h': String(at().h) }}
        onPointerDown={(e) => { down = true; e.currentTarget.setPointerCapture(e.pointerId); point(e) }}
        onPointerMove={(e) => down && point(e)}
        onPointerUp={() => { if (down) done(); down = false }}
        onPointerCancel={() => { down = false }}
        onKeyDown={keys}
      ><i style={{ left: `${at().s * 100}%`, top: `${100 - at().v * 100}%`, background: hexOf(at()) }} /></div>
      <input class="wg-hue" type="range" min="0" max="359" aria-label="Hue" value={Math.round(at().h)} onInput={(e) => move({ h: Number(e.currentTarget.value) })} onChange={done} />
      <div class="wg-two">
        <input class="field mono" aria-label="Colour code" maxLength={7} spellcheck={false} value={props.value} onChange={(e) => { const v = readHex(e.currentTarget.value); if (v) props.bag.set(props.k, v); else e.currentTarget.value = props.value }} />
        <Show when={list()?.editing}><button class="btn small" aria-pressed={dipping()} onClick={() => void askDesk({ do: 'dip', key: dipping() ? '' : props.k, id: props.bag.id })}>{dipping() ? 'Click the wallpaper' : 'From wallpaper'}</button></Show>
      </div>
    </div>
  )
}

/** Automatic, a word, one of the wallpaper's colours, or your own. */
export function Colour(props: { label: string; k: string; bag: Bag; words?: [string, string, string?][]; swatches?: string[]; start?: string | null }) {
  const now = () => String(props.bag.now(props.k) ?? 'auto')
  const own = () => now()[0] === '#'
  return (
    <Field label={props.label} k={props.k} bag={props.bag}>
      <Words options={props.words ?? [['auto', 'Automatic']]} value={now()} onChange={(v) => props.bag.set(props.k, v)}>
        <button class="wg-word" classList={{ on: own() }} aria-pressed={own()} onClick={() => !own() && props.bag.set(props.k, props.start ?? '#7896f0')}><Show when={own()}><i style={{ background: now() }} /></Show>Your own</button>
        <For each={props.swatches}>{(c, i) => <button class="wg-dot" classList={{ on: now() === `w${i()}` }} aria-pressed={now() === `w${i()}`} aria-label={`Wallpaper colour ${i() + 1}`} title={`Wallpaper colour ${i() + 1}`} style={{ '--k': c }} onClick={() => props.bag.set(props.k, `w${i()}`)} />}</For>
      </Words>
      <Show when={own()}><Picker label={props.label} k={props.k} value={now()} bag={props.bag} /></Show>
    </Field>
  )
}
