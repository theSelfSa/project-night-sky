// Glass on other apps' windows: a look of an app's own, the layer inside it,
// and the way to stop that everywhere at once.
import { For, Show, createSignal } from 'solid-js'
import type { GlassRule } from '../api'
import { AppPick, Choice, ColourField, KeyField, type Option } from '../components/fields'
import { Mark } from '../components/Mark'
import { Row, Toggle } from '../components/ui'
import { setting, valueWords } from '../list'
import { change, get, model, refreshStatus, save, status, tell } from '../store'
import type { PartProps } from '.'

type Part = 'backdrop' | 'dark' | 'corners' | 'border' | 'title' | 'extend'
/** The parts of a look, as the page's own rows have them. */
const PARTS: Part[] = ['backdrop', 'dark', 'corners', 'border', 'title', 'extend']
const optionsOf = (part: Part) => (setting(`glass.default.${part}`)!.options ?? []) as Option[]
const rules = () => (model().glass?.apps ?? {}) as Record<string, GlassRule>
const live = () => status()?.glass ?? null
const INSIDE = setting('glass.inside')!

/** One app's rule: what it leaves alone is as for all the others. */
function AppRule(props: { name: string }) {
  const rule = () => rules()[props.name] ?? {}
  const put = (key: string, value: unknown, said: string) => void save([[['glass', 'apps', props.name, key], value]], said)
  const inside = () => live()?.apps?.find((a) => a.rule === props.name)?.inside ?? null
  return (
    <div class="folded">
      <Row title="Glass for this app" sub="Off leaves it alone, even with all the others on."><Toggle on={rule().on !== false} onChange={(v) => put('on', v, `Glass in ${props.name}: ${v ? 'on' : 'off'}`)} /></Row>
      <Show when={rule().on !== false}>
        <For each={PARTS}>
          {(part) => {
            const s = setting(`glass.default.${part}`)!
            const set = (v: unknown) => put(part, v, `Glass in ${props.name}, ${s.title.toLowerCase()}: ${v === null ? 'as the others' : valueWords(s, v)}`)
            const asRest: Option = [null, 'As the others']
            return (
              <Row title={s.title}>
                <Show when={s.kind === 'colour'} fallback={<Choice options={part === 'extend' ? [asRest, [true, 'On'], [false, 'Off']] : [asRest, ...optionsOf(part)]} value={rule()[part] ?? null} onChange={set} />}>
                  <ColourField value={rule()[part] as string} words={[asRest, ['leave', "The app's own"], ...(s.none ? [['none', 'None'] as Option] : [])]} onChange={set} />
                </Show>
              </Row>
            )
          }}
        </For>
        <Row title={INSIDE.title} sub={inside() ? `Now: ${inside()!.state}${inside()!.why ? `, ${inside()!.why}` : ''}` : INSIDE.about}>
          <Toggle on={!!rule().inside} onChange={(v) => put('inside', v || null, `Glass in ${props.name}, further inside: ${v ? 'on' : 'off'}`)} />
        </Row>
      </Show>
      <Row title="Take this app out"><button class="btn" onClick={() => void save([[['glass', 'apps', props.name], null]], `Glass in ${props.name}: as the others`)}>Remove</button></Row>
    </div>
  )
}

export function GlassApps() {
  const [open, setOpen] = createSignal<string | null>(null)
  const [adding, setAdding] = createSignal(false)
  const names = () => Object.keys(rules()).sort((a, b) => a.localeCompare(b))
  const about = (name: string) => {
    const r = rules()[name]
    if (!r || r.on === false) return 'Left alone'
    const own = PARTS.filter((p) => r[p] !== undefined && r[p] !== null).length + (r.inside ? 1 : 0)
    return own ? `${own} of its own` : 'As the others'
  }
  const add = async (list: string[]) => {
    setAdding(false)
    const name = list[0]?.trim()
    if (!name) return
    if (!rules()[name]) await save([[['glass', 'apps', name, 'on'], true]], `Glass in ${name}: added`)
    setOpen(name)
  }
  return (
    <div class="lines">
      <For each={names()} fallback={<p class="empty-line">None yet. Add one to give it a look of its own.</p>}>
        {(name) => (
          <>
            <button class="sub-link" aria-expanded={open() === name} onClick={() => setOpen(open() === name ? null : name)}>
              <span class="name">{name}</span>
              <span class="state">{about(name)}</span>
              <Mark name="go" size={16} class={open() === name ? 'turned' : ''} />
            </button>
            <Show when={open() === name}><AppRule name={name} /></Show>
          </>
        )}
      </For>
      <div class="bar after"><button class="btn" onClick={() => setAdding(true)}>Add an app</button></div>
      <Show when={adding()}><AppPick close={() => setAdding(false)} add={add} /></Show>
    </div>
  )
}

/** How many apps have it, and any that were turned off for crashing. */
export function GlassInside() {
  const on = () => Object.values(rules()).filter((r) => r.inside && r.on !== false).length
  const off = () => live()?.inside?.turned_off ?? []
  return (
    <span class="chips">
      <span class="quiet-word">{on() ? `On in ${on()} ${on() === 1 ? 'app' : 'apps'}` : "Off. It's inside each app above"}</span>
      <For each={off()}>
        {(exe) => <button class="btn small" title="It crashed twice soon after, so it was turned off" onClick={async () => { await tell({ op: 'glass', do: 'allow', app: exe }, 'Allowed again'); setTimeout(refreshStatus, 600) }}>Allow {exe.split('\\').pop()} again</button>}
      </For>
    </span>
  )
}

/** The keys that do the same from anywhere, and what's wrong with them if they don't. */
export function GlassKeys(props: PartProps) {
  const keys = () => (get(props.s.id) ?? '') as string
  const wrong = () => (/^mouse/i.test(keys()) ? "A mouse button can't stop it. Pick keys" : live()?.inside?.kill_key?.error)
  const set = async (to: string) => {
    await change(props.s.id, to)
    setTimeout(refreshStatus, 600)
  }
  return (
    <>
      <Show when={wrong()}><span class="quiet-word" role="status">{wrong()}</span></Show>
      <KeyField title={props.s.title} none value={keys()} onChange={set} />
    </>
  )
}

export function GlassStop() {
  const stopped = () => live()?.inside?.held === 'the kill switch'
  const go = async (what: string, said: string) => {
    await tell({ op: 'glass', do: what }, said)
    setTimeout(refreshStatus, 600)
  }
  return (
    <Show when={stopped()} fallback={<button class="btn" disabled={!get('glass.on')} onClick={() => go('kill', 'Out of every app')}>Stop it now</button>}>
      <button class="btn" onClick={() => go('revive', "It's back on")}>Turn it back on</button>
    </Show>
  )
}
