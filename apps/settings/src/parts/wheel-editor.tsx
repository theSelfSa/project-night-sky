// The wheels: what each holds, in order clockwise from the top.
import { For, Show, createEffect, createMemo, createSignal } from 'solid-js'
import { api, type Value, type WheelEntry } from '../api'
import Picker from '../components/Picker'
import WheelArt from '../components/WheelArt'
import { Icon, Seg, focusAfter } from '../components/ui'
import { CONTEXT_ICONS, RING_MAX, mappingName, type Choice } from '../model'
import { plain } from '../copy'
import { place } from '../go'
import { dressOf } from '../own'
import { hasDial, make, model, startsWhen } from '../store'

/** Wheels whose built-in order changed in this update. One you set yourself
 * stays as you set it; Settings offers the new one. */
const REARRANGED = new Set(['system', 'video', 'browser'])

/** The wheel being looked at. It stays while the window is open. */
const [which, setWhich] = createSignal('system')

export function WheelEditor() {
  // A link can ask for one: `wheels/one/video`.
  createEffect(() => { const asked = place().which; if (place().page === 'wheels' && asked) setWhich(asked) })
  const [selected, setSelected] = createSignal<number | null>(null)
  const [picking, setPicking] = createSignal<number | null>(null)

  const ctx = createMemo(() => model().contexts.find((c) => c.key === which()))
  const view = createMemo(() => {
    const c = ctx()
    if (c) return { title: c.name, items: c.wheel, value: c.wheel_value ?? [], custom: c.wheel_custom }
    const w = model().wheels[which()]
    return { title: w?.title ?? which(), items: w?.items ?? [], value: w?.value ?? [], custom: w?.custom ?? false }
  })
  // What this kind of app can do, offered first in the picker.
  const extra = createMemo<Choice[]>(() => {
    const c = ctx()
    if (!c) return []
    return Object.entries(c.intents)
      .filter(([name, i]) => i.label && !['volume', 'play_pause', 'scrub', 'scroll', 'music_volume'].includes(name))
      .map(([name, i]) => ({ group: `${c.name} apps`, label: i.label, icon: i.icon, value: `@${name}` }))
  })

  const write = (items: Value[] | null, to: string) => make((what) => api.setWheel(which(), items && plain(items), what), `${view().title} wheel: ${to}`, startsWhen())
  const named = (value: Value) => extra().find((c) => c.value === value)?.label ?? mappingName(value)
  const put = (index: number, value: Value) => {
    const items = [...view().value]
    items[index] = value
    setPicking(null)
    void write(items, `${named(value)} ${index < view().value.length ? 'put in' : 'added'}`)
  }
  let list: HTMLDivElement | undefined
  const remove = async (index: number) => {
    const name = view().items[index]?.label ?? 'It'
    setSelected(null)
    await write(view().value.filter((_, i) => i !== index), `${name} removed`)
    const button = (row: number) => list?.querySelector<HTMLElement>(`[data-row="${row}"] [data-act="remove"]`)
    focusAfter(() => button(index) ?? button(index - 1))
  }
  const toBuiltIn = () => void write(null, 'back to built in')
  const move = async (index: number, by: number) => {
    const items = [...view().value]
    const to = (index + by + items.length) % items.length
    const name = view().items[index]?.label ?? 'an item'
    ;[items[index], items[to]] = [items[to], items[index]]
    setSelected(to)
    await write(items, `${name} moved`)
    // Focus goes with the item.
    focusAfter(() => list?.querySelector<HTMLElement>(`[data-row="${to}"] [data-act="${by < 0 ? 'earlier' : 'later'}"]`))
  }

  const tabs = () => [
    { value: 'system', label: 'System', icon: 'wheel' },
    { value: 'power', label: 'Power', icon: 'power' },
    ...model().contexts.map((c) => ({ value: c.key, label: c.name, icon: CONTEXT_ICONS[c.key] })),
  ]

  return (
    <>
      <div class="bar">
        <Seg items={tabs()} value={which()} onChange={(v) => { setWhich(v); setSelected(null) }} />
      </div>
      <div class="wheelpage">
        <div class="wheelart" style={dressOf('wheel')}>
          <WheelArt title={view().title} items={view().items} app={!!ctx()} selected={selected()} onSelect={(i) => setSelected(i)} onAdd={() => setPicking(view().items.length)} />
        </div>
        <div>
          <p class="muted wheelstate">
            <span class={`badge${view().custom ? ' mine' : ''}`}>{view().custom ? 'Yours' : 'Built in'}</span>{' '}
            {view().custom ? 'You set this wheel. It stays as you set it.' : 'The built-in wheel. New versions of Project Night Sky can improve it.'}
          </p>
          <Show when={view().custom && REARRANGED.has(which())}>
            <div class="row wheelnew">
              <span>
                <span class="t">The built-in {view().title} wheel was rearranged</span>
                <span class="s">In this update, by how often each item is used. Yours is unchanged. Try the new one; Undo brings yours back.</span>
              </span>
              <div class="actions"><button class="btn" onClick={toBuiltIn}><Icon name="reset" />Use the new built-in</button></div>
            </div>
          </Show>
          <div class="rows" ref={list}>
            <For each={view().items}>
              {(item: WheelEntry, i) => (
                <div class={`row wheelrow${selected() === i() ? ' on' : ''}`} data-row={i()}>
                  <button class="row-pick" aria-pressed={selected() === i()} onClick={() => setSelected(i())}>
                    <Icon name={item.icon} style={{ 'font-size': '16px', color: item.enabled ? 'var(--ink)' : 'var(--dim)' }} />
                    <span>
                      <span class="t">{item.label}</span>
                      <span class="s">{item.enabled ? (item.kind === 'turn' ? 'Turns the knob into this until you click' : item.kind === 'wheel' ? 'Opens another wheel' : `Position ${i() + 1}`) : 'Works in apps that have it (YouTube, VLC…)'}</span>
                    </span>
                  </button>
                  <div class="actions">
                    <button class="btn quiet" title="Earlier" aria-label={`Move ${item.label} earlier`} data-act="earlier" onClick={() => move(i(), -1)}><Icon name="back" /></button>
                    <button class="btn quiet" title="Later" aria-label={`Move ${item.label} later`} data-act="later" onClick={() => move(i(), 1)}><Icon name="forward_page" /></button>
                    <button class="btn" aria-label={`Change ${item.label}`} onClick={() => setPicking(i())}><Icon name="edit" />Change</button>
                    <button class="btn quiet" title="Remove" aria-label={`Remove ${item.label}`} data-act="remove" onClick={() => remove(i())}><Icon name="x" /></button>
                  </div>
                </div>
              )}
            </For>
          </div>
          <div class="bar after">
            <button class="btn" onClick={() => setPicking(view().items.length)}>Add to the wheel</button>
            <Show when={view().custom && !REARRANGED.has(which())}><button class="btn quiet" onClick={toBuiltIn}>Back to built in</button></Show>
          </div>
          <Show when={view().items.length >= RING_MAX}>
            <p class="after-note">A ring holds {RING_MAX}. Past that, the first eight stay on it, four each side of Cancel, and the rest wait behind More at the bottom. {hasDial() ? "On an app wheel the last item, the app's dial job, keeps the place one notch left. " : ''}Items an app can't do are left out of its wheel.</p>
          </Show>
        </div>
      </div>
      <Show when={picking() !== null}>
        <Picker
          title={picking()! < view().items.length ? `Change “${view().items[picking()!].label}”` : `Add to the ${view().title} wheel`}
          subtitle="Turning items (zoom, brightness…) make the knob that control until you click"
          turn={false}
          plain
          extra={[...extra(), ...turnChoices]}
          current={view().value[picking()!] ?? null}
          onPick={(v) => put(picking()!, v)}
          onClose={() => setPicking(null)}
        />
      </Show>
    </>
  )
}

// Knob controls a wheel item can hand the knob to.
const turnChoices: Choice[] = [
  { group: 'Turn the knob for', label: 'Zoom', icon: 'zoom', value: { left: 'keys:ctrl+minus', right: 'keys:ctrl+equals', label: 'Zoom', icon: 'zoom' } },
  { group: 'Turn the knob for', label: 'Screen brightness', icon: 'brightness', value: { left: 'brightness:-5', right: 'brightness:+5', label: 'Brightness', icon: 'brightness' } },
  { group: 'Turn the knob for', label: 'Focus timer', icon: 'timer', value: { left: 'timer:-5', right: 'timer:+5', label: 'Focus timer', icon: 'timer' } },
  { group: 'Turn the knob for', label: 'Desktops', icon: 'desktops', value: { left: 'keys:win+ctrl+left', right: 'keys:win+ctrl+right', label: 'Desktops', icon: 'desktops' } },
  { group: 'Turn the knob for', label: 'Tabs', icon: 'next_tab', value: { left: 'keys:ctrl+shift+tab', right: 'keys:ctrl+tab', label: 'Tabs', icon: 'next_tab' } },
  { group: 'Turn the knob for', label: 'App volume', icon: 'volume', value: { turn: 'volume:focused', label: 'App volume', icon: 'volume' } },
]
