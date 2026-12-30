// Small shared pieces: icons, toggles, a segmented control whose highlight
// steps over like a detent, and a toast for "saved" and errors.
import { For, Show, createContext, createEffect, createSignal, createUniqueId, on, useContext, type JSX } from 'solid-js'
import { glyph } from '../model'
import { calm } from '../prefs'
import { Mark } from './Mark'

/** A Detent's tick of light as it lands: half a Heavy open's flash, decaying in real time. */
function tick(el: Element | undefined, lit: Keyframe, out: Keyframe) {
  if (!el || calm()) return
  const css = getComputedStyle(document.documentElement)
  const pace = Number(css.getPropertyValue('--pace')) || 1
  el.animate([lit, out], { duration: 120, delay: 120 * pace, easing: css.getPropertyValue('--decay').trim() || 'ease-out' })
}
const HALF_FLASH = 'color-mix(in srgb, var(--ink) calc(var(--flash) / 2), transparent)'

export const Icon = (props: { name: string; class?: string; style?: JSX.CSSProperties }) => (
  <i class={`icon ${props.class ?? ''}`} style={props.style} aria-hidden="true">{glyph(props.name)}</i>
)

/** Enter or Space on something drawn: what a real button does by itself. */
export const onPress = (act: () => void) => (e: KeyboardEvent) => {
  if (e.key === 'Enter' || e.key === ' ') {
    e.preventDefault()
    act()
  }
}

/** A real button for a file dialog: a hidden file box can't be reached by keyboard. */
export function FileButton(props: { accept: string; class?: string; onFile: (file: File) => void; children: JSX.Element }) {
  let input: HTMLInputElement | undefined
  return (
    <>
      <button class={props.class ?? 'btn'} onClick={() => input?.click()}>{props.children}</button>
      <input ref={input} type="file" accept={props.accept} hidden onChange={(e) => { const f = e.currentTarget.files?.[0]; e.currentTarget.value = ''; if (f) props.onFile(f) }} />
    </>
  )
}

/** After a list changes: moves focus to what `find` returns, once the new rows are drawn. */
export function focusAfter(find: () => HTMLElement | null | undefined) {
  requestAnimationFrame(() => find()?.focus())
}

/** The words of the Row a control sits in: its name for a screen reader. */
export const RowWords = createContext<{ title: string; sub?: string }>()
export const useWords = () => useContext(RowWords)

/** One setting. `spot` is what search calls it, when its title changes. */
export function Row(props: { title: string; spot?: string; sub?: string; wide?: boolean; children?: JSX.Element }) {
  const id = createUniqueId()
  const words = { title: `${id}-t`, get sub() { return props.sub ? `${id}-s` : undefined } }
  return (
    <div class={`row${props.wide ? ' wide' : ''}`} data-spot={props.spot ?? props.title}>
      <div>
        <div class="t" id={words.title}>{props.title}</div>
        <Show when={props.sub}><div class="s" id={words.sub}>{props.sub}</div></Show>
      </div>
      <div><RowWords.Provider value={words}>{props.children}</RowWords.Provider></div>
    </div>
  )
}

/** Fine-tuning a click away. Closed until opened; search opens it to show a row. */
export function More(props: { title: string; sub?: string; children: JSX.Element }) {
  const [open, setOpen] = createSignal(false)
  const id = createUniqueId()
  return (
    <div class="more">
      <button class="more-toggle" aria-expanded={open()} aria-controls={id} onClick={() => setOpen(!open())}>
        <Mark name="go" size={14} class={open() ? 'turned' : ''} />
        <span>{props.title}</span>
        <Show when={props.sub}><small>{props.sub}</small></Show>
      </button>
      <div class="more-body" id={id} hidden={!open()}>{props.children}</div>
    </div>
  )
}

export function Toggle(props: { on: boolean; onChange: (on: boolean) => void; label?: string; busy?: boolean }) {
  const row = useContext(RowWords)
  let button: HTMLButtonElement | undefined
  createEffect(on(() => props.on, () => tick(button, { boxShadow: `0 0 0 2px ${HALF_FLASH}` }, { boxShadow: '0 0 0 2px transparent' }), { defer: true }))
  return <button ref={button} class={`toggle${props.on ? ' on' : ''}`} role="switch" aria-checked={props.on} aria-label={props.label} aria-labelledby={props.label ? undefined : row?.title} aria-describedby={row?.sub} disabled={props.busy} onClick={() => props.onChange(!props.on)} />
}

const [settled, settle] = createSignal(undefined, { equals: false })
/** A save went through or was refused, or a look went back: every box and list
 * shows again what's really so. */
export { settle }

/** Keeps a box or list at `value`, whatever was last put in it. One being typed in is left alone. */
export function follows(value: () => unknown) {
  let box: HTMLInputElement | HTMLSelectElement | undefined
  let typing = false
  const show = () => {
    const now = String(value() ?? '')
    if (box && !typing && box.value !== now) box.value = now
  }
  createEffect(() => {
    settled()
    show()
  })
  return (el: HTMLInputElement | HTMLSelectElement) => {
    box = el
    el.addEventListener('input', () => { typing = true })
    el.addEventListener('change', () => { typing = false })
    el.addEventListener('blur', () => { typing = false })
  }
}

/** A list that opens. With options that come later, `value` reads them too. */
export function Select(props: { value: unknown; label?: string; class?: string; style?: JSX.CSSProperties; onChange: (value: string) => void; children: JSX.Element }) {
  const row = useContext(RowWords)
  return (
    <select ref={follows(() => props.value)} class={props.class ?? 'field'} style={props.style} aria-label={props.label} aria-labelledby={props.label ? undefined : row?.title} aria-describedby={row?.sub} value={String(props.value ?? '')} onChange={(e) => props.onChange(e.currentTarget.value)}>
      {props.children}
    </select>
  )
}

type BoxProps = { label?: string; placeholder?: string; style?: JSX.CSSProperties }

/** A text box that saves when you leave it or press Enter. A time can't be emptied. */
export function TextBox(props: BoxProps & { value: string; type?: string; onSave: (text: string) => void }) {
  const row = useContext(RowWords)
  const save = (text: string) => (props.type === 'time' && !text ? settle() : props.onSave(text))
  return <input ref={follows(() => props.value)} class="field" style={props.style} type={props.type} placeholder={props.placeholder} aria-label={props.label} aria-labelledby={props.label ? undefined : row?.title} aria-describedby={row?.sub} value={props.value} onChange={(e) => save(e.currentTarget.value)} />
}

/** A number box that keeps to its range and shows what it kept. Empty puts
 * the number back, unless it may be empty (`onEmpty`). */
export function NumberBox(props: BoxProps & { value: number | null; min: number; max: number; step?: number; onSave: (n: number) => void; onEmpty?: () => void }) {
  const row = useContext(RowWords)
  const save = (box: HTMLInputElement) => {
    if (box.value.trim() === '' || Number.isNaN(Number(box.value))) {
      // What isn't a number reads as empty too.
      if (props.onEmpty && !box.validity.badInput) {
        if (props.value !== null) props.onEmpty()
      } else box.value = String(props.value ?? '')
      return
    }
    const typed = Number(box.value)
    const kept = Math.min(props.max, Math.max(props.min, typed))
    box.value = String(kept)
    if (kept !== props.value) props.onSave(kept)
  }
  return <input ref={follows(() => props.value)} class="field" style={props.style} type="number" min={props.min} max={props.max} step={props.step} placeholder={props.placeholder} aria-label={props.label} aria-labelledby={props.label ? undefined : row?.title} aria-describedby={row?.sub} value={props.value ?? ''} onChange={(e) => save(e.currentTarget)} />
}

export function Seg<T extends string>(props: { items: { value: T; label: string; icon?: string }[]; value: T; label?: string; onChange: (v: T) => void }) {
  const row = useContext(RowWords)
  return (
    <div class="seg" role="group" aria-label={props.label} aria-labelledby={props.label ? undefined : row?.title}>
      <For each={props.items}>
        {(item) => (
          <button class={props.value === item.value ? 'on' : ''} aria-pressed={props.value === item.value} onClick={() => props.onChange(item.value)}>
            <Show when={item.icon}><Icon name={item.icon!} /></Show>
            {item.label}
          </button>
        )}
      </For>
    </div>
  )
}

/** Something to do about what was just said. */
export type Act = { label: string; run: () => void }
type Toasted = { text: string; bad?: boolean; action?: Act; more?: Act[] }

const [toast, setToast] = createSignal<Toasted | null>(null)
let toastTimer: number | undefined

const holdToast = () => clearTimeout(toastTimer)
/** A toast with something to read or do stays longer; a pointer or focus on it holds it. */
const leaveToast = () => {
  holdToast()
  const t = toast()
  if (t) toastTimer = window.setTimeout(() => setToast(null), t.more?.length ? 15000 : t.action ? 9000 : t.bad ? 6000 : 2000)
}
function show(t: Toasted) {
  setToast(t)
  if (t.bad) settle()
  leaveToast()
}

/** Shows a short message at the bottom of the window. */
export function say(text: string, bad = false) {
  show({ text, bad })
}

/** Copies, and only then says so. */
export async function copy(text: string, done = 'Copied') {
  try {
    await navigator.clipboard.writeText(text)
    say(done)
  } catch {
    say("Couldn't copy that", true)
  }
}

/** A message with a path in it, up long enough to read, and to copy. */
export function sayPath(text: string, path: string) {
  show({ text, action: { label: 'Copy path', run: () => copy(path, 'Path copied') } })
}

/** The one way something gets removed: say it's gone, and offer it back. What
 * `undo` answers is said after. `more`: what else can be done about it. */
export function undoable(text: string, undo: () => unknown, more?: Act[]) {
  show({
    text,
    more,
    action: {
      label: 'Undo',
      run: async () => {
        try {
          const said = await undo()
          say(typeof said === 'string' ? said : 'Put back')
        } catch (e) {
          say(String(e), true)
        }
      },
    },
  })
}

/** Ctrl+Z, while there's an Undo on screen. */
export function undoNow() {
  const action = toast()?.action
  if (action?.label !== 'Undo') return false
  setToast(null)
  action.run()
  return true
}

export function Toast() {
  return (
    // Always in the page: a screen reader only announces changes to what it already knows.
    <div role="status" aria-live="polite">
      <Show when={toast()} keyed>
        {(t) => (
          <div class={`toast${t.bad ? ' bad' : ''}`} onMouseEnter={holdToast} onMouseLeave={leaveToast} onFocusIn={holdToast} onFocusOut={leaveToast}>
            <span class="can-copy">{t.text}</span>
            <For each={t.more}>{(a) => <button class="btn small" onClick={() => { setToast(null); a.run() }}>{a.label}</button>}</For>
            <Show when={t.action}>
              <button class="link" title={t.action!.label === 'Undo' ? 'Ctrl+Z' : undefined} onClick={() => { setToast(null); t.action!.run() }}>{t.action!.label}</button>
            </Show>
          </div>
        )}
      </Show>
    </div>
  )
}
