// The controls a row can have: each shows a value and says the new one.
import { For, Show, createSignal, onCleanup } from 'solid-js'
import { api } from '../api'
import { round, same } from '../list'
import { triggerCaps } from '../model'
import Capture from './Capture'
import { Sheet } from './Sheet'
import { Mark } from './Mark'
import { NumberBox, Select, TextBox, follows, useWords } from './ui'

export type Option = [unknown, string]

/** One of a few, side by side; more than fit, a list that opens. */
export function Choice(props: { options: Option[]; value: unknown; label?: string; onChange: (v: any) => void }) {
  const words = useWords()
  const at = () => props.options.findIndex(([v]) => same(v, props.value))
  const few = () => props.options.length <= 4 && props.options.reduce((n, o) => n + o[1].length + 4, 0) <= 46
  return (
    <Show
      when={few()}
      fallback={
        <Select class="field pick" label={props.label} value={at()} onChange={(v) => props.onChange(props.options[Number(v)][0])}>
          <Show when={at() < 0}><option value={-1}>Your own</option></Show>
          <For each={props.options}>{(o, i) => <option value={i()}>{o[1]}</option>}</For>
        </Select>
      }
    >
      <div class="seg" role="group" aria-label={props.label} aria-labelledby={props.label ? undefined : words?.title}>
        <For each={props.options}>
          {(o, i) => <button class={at() === i() ? 'on' : ''} aria-pressed={at() === i()} onClick={() => at() !== i() && props.onChange(o[0])}>{o[1]}</button>}
        </For>
      </div>
    </Show>
  )
}

/** Follows the pointer at once, and saves when it rests or is let go. */
export function Slider(props: { value: number; min: number; max: number; step?: number; words: (n: number) => string; label?: string; onSave: (n: number) => void; onMove?: (n: number | null) => void }) {
  const row = useWords()
  const [moving, setMoving] = createSignal<number | null>(null)
  let wait: number | undefined
  const now = () => moving() ?? props.value
  const save = () => {
    clearTimeout(wait)
    const n = moving()
    if (n === null) return
    setMoving(null)
    props.onMove?.(null)
    if (n !== props.value) props.onSave(n)
  }
  onCleanup(save)
  return (
    <span class="slider">
      <input
        type="range"
        aria-label={props.label}
        aria-labelledby={props.label ? undefined : row?.title}
        aria-describedby={row?.sub}
        aria-valuetext={props.words(now())}
        min={props.min}
        max={props.max}
        step={props.step ?? 1}
        value={now()}
        style={{ '--at': `${((now() - props.min) / (props.max - props.min)) * 100}%` }}
        onInput={(e) => {
          const n = Number(e.currentTarget.value)
          setMoving(n)
          props.onMove?.(n)
          clearTimeout(wait)
          wait = window.setTimeout(save, 220)
        }}
        onChange={save}
      />
      <output>{props.words(now())}</output>
    </span>
  )
}

const UNIT_WORDS: Record<string, string> = { '%': '%', px: 'pixels', ms: 'ms', s: 'seconds', min: 'minutes', MB: 'MB', windows: 'windows' }

export function NumberField(props: { value: number | null | undefined; min: number; max: number; step?: number; unit?: string; scale?: number; onSave: (n: number) => void; onEmpty?: () => void }) {
  const scale = () => props.scale ?? 1
  return (
    <span class="with-unit">
      <NumberBox min={props.min} max={props.max} step={props.step} value={props.value === null || props.value === undefined ? null : round(props.value / scale())} onSave={(n) => props.onSave(round(n * scale()))} onEmpty={props.onEmpty} />
      <Show when={props.unit}><span class="unit">{UNIT_WORDS[props.unit!] ?? props.unit}</span></Show>
    </span>
  )
}

/** A colour, or one of the words that stand for none of your own. */
export function ColourField(props: { value: string | null | undefined; words: Option[]; start?: string; onChange: (v: string | null) => void }) {
  const own = () => /^#[0-9a-f]{6}$/i.test(props.value ?? '')
  const at = () => (own() ? 'own' : String(props.words.findIndex(([v]) => same(v, props.value))))
  return (
    <span class="colour">
      <Select class="field pick" value={at()} onChange={(v) => props.onChange(v === 'own' ? props.start ?? '#808080' : (props.words[Number(v)][0] as string | null))}>
        <For each={props.words}>{(o, i) => <option value={String(i())}>{o[1]}</option>}</For>
        <option value="own">A colour</option>
      </Select>
      <Show when={own()}>
        <input ref={follows(() => props.value?.toLowerCase())} type="color" aria-label="The colour" value={props.value!.toLowerCase()} onChange={(e) => props.onChange(e.currentTarget.value)} />
      </Show>
    </span>
  )
}

/** What's in a list, each with a way out. */
export function Chips(props: { items: string[]; none?: string; name?: (item: string) => string; onRemove: (item: string) => void; children?: any }) {
  return (
    <span class="chips">
      <For each={props.items} fallback={<Show when={props.none}><span class="quiet-word">{props.none}</span></Show>}>
        {(item) => (
          <span class="chip-item">
            <span class="can-copy" title={item}>{props.name?.(item) ?? item}</span>
            <button aria-label={`Take out ${item}`} onClick={() => props.onRemove(item)}><Mark name="x" size={13} weight={2} /></button>
          </span>
        )}
      </For>
      {props.children}
    </span>
  )
}

export function AppsField(props: { value: string[]; none?: string; onChange: (v: string[]) => void }) {
  const [adding, setAdding] = createSignal(false)
  const list = () => props.value ?? []
  const add = (names: string[]) => {
    const fresh = names.map((n) => n.trim()).filter((n) => n && !list().some((o) => o.toLowerCase() === n.toLowerCase()))
    if (fresh.length) props.onChange([...list(), ...fresh])
    setAdding(false)
  }
  return (
    <Chips items={list()} none={props.none ?? 'None'} name={(a) => a.split(/[\\/]/).pop()!.replace(/\.exe$/i, '')} onRemove={(a) => props.onChange(list().filter((o) => o !== a))}>
      <button class="btn small" onClick={() => setAdding(true)}>Add an app</button>
      <Show when={adding()}><AppPick close={() => setAdding(false)} add={add} /></Show>
    </Chips>
  )
}

/** An app that's open now, a program from the PC, or its name typed. */
export function AppPick(props: { title?: string; close: () => void; add: (names: string[]) => void }) {
  const [open, setOpen] = createSignal<{ exe: string }[] | null>(null)
  api.windows().then(setOpen).catch(() => setOpen([]))
  const seen = () => [...new Set((open() ?? []).map((w) => w.exe))]
  const browse = async () => {
    const path = await api.pickPath(false).catch(() => null)
    const exe = path?.split(/[\\/]/).pop()
    if (exe) props.add([exe])
  }
  let typed: HTMLInputElement | undefined
  return (
    <Sheet label={props.title ?? 'Add an app'} onClose={props.close}>
      <header>
        <div class="t">{props.title ?? 'Add an app'}</div>
        <div class="s">Choose one that's open, or type a program's name.</div>
      </header>
      <form class="search row-line" onSubmit={(e) => { e.preventDefault(); if (typed?.value.trim()) props.add(typed.value.split(',')) }}>
        <input ref={typed} class="field" placeholder="vlc.exe" aria-label="A program's name" data-first />
        <button class="btn" type="submit">Add</button>
      </form>
      <div class="list">
        <For each={seen()} fallback={<div class="empty-line">{open() ? 'Nothing else is open.' : 'Looking…'}</div>}>
          {(exe) => <button class="choice plain" onClick={() => props.add([exe])}>{exe.replace(/\.exe$/i, '')}<small>{exe}</small></button>}
        </For>
      </div>
      <footer>
        <button class="btn quiet" onClick={browse}>Find it on this PC</button>
        <span style={{ flex: 1 }} />
        <button class="btn quiet" onClick={props.close}>Close</button>
      </footer>
    </Sheet>
  )
}

export function FoldersField(props: { value: string[]; none?: string; onChange: (v: string[]) => void; onAdd?: (path: string) => void }) {
  const list = () => props.value ?? []
  const add = async () => {
    const path = await api.pickPath(true).catch(() => null)
    if (!path || list().some((f) => f.toLowerCase() === path.toLowerCase())) return
    props.onChange([...list(), path])
    props.onAdd?.(path)
  }
  return (
    <Chips items={list()} none={props.none ?? 'None'} onRemove={(f) => props.onChange(list().filter((o) => o !== f))}>
      <button class="btn small" onClick={add}>Add a folder</button>
    </Chips>
  )
}

/** `none`: having no keys at all is a choice too. */
export function KeyField(props: { value: string; title: string; none?: boolean; onChange: (v: string) => void }) {
  const [asking, setAsking] = createSignal(false)
  return (
    <>
      <button class="keybutton" aria-label={`Change ${props.title}`} onClick={() => setAsking(true)}><Show when={props.value} fallback="None"><Caps keys={props.value} /></Show></button>
      <Show when={props.none && props.value}><button class="btn small quiet" onClick={() => props.onChange('')}>None</button></Show>
      <Show when={asking()}>
        <Capture title={props.title} keysOnly onDone={(t) => { setAsking(false); props.onChange(t) }} onClose={() => setAsking(false)} />
      </Show>
    </>
  )
}

/** Keys as the caps you press. */
export const Caps = (props: { keys: string }) => <span class="caps"><For each={triggerCaps(props.keys)}>{(k) => <kbd>{k}</kbd>}</For></span>

export type AimValue = { at: string; shift: number }
/** Where along the screen something stands, and how far from there. */
export function AimField(props: { value: AimValue; part: string; onChange: (v: AimValue) => void }) {
  const places: Option[] = [['part', props.part], ['left', 'Left'], ['centre', 'Middle'], ['right', 'Right']]
  return (
    <span class="aim">
      <Select class="field pick" value={props.value?.at ?? 'part'} onChange={(at) => props.onChange({ ...props.value, at })}>
        <For each={places.filter((p, i) => i === 0 || p[1] !== props.part)}>{([v, l]) => <option value={v as string}>{l}</option>}</For>
      </Select>
      <span class="with-unit">
        <NumberBox label="Moved by, in pixels; less than nothing is left" min={-4000} max={4000} value={props.value?.shift ?? 0} onSave={(shift) => props.onChange({ ...props.value, shift })} />
        <span class="unit">pixels over</span>
      </span>
    </span>
  )
}

/** Text you'd rather not have on screen: dots, until you ask. */
export function SecretBox(props: { value: string; placeholder?: string; onSave: (t: string) => void }) {
  const [shown, setShown] = createSignal(false)
  return (
    <span class="row-line">
      <TextBox type={shown() ? 'text' : 'password'} value={props.value} placeholder={props.placeholder} onSave={props.onSave} />
      <Show when={props.value}><button class="btn small quiet" aria-pressed={shown()} onClick={() => setShown(!shown())}>{shown() ? 'Hide' : 'Show'}</button></Show>
    </span>
  )
}
