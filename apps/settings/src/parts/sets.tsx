// Sets of wallpapers: what's in each, how the one in use changes, what was up
// before, and what never shows.
import { For, Show, createEffect, createResource, createRoot, createSignal, type JSX } from 'solid-js'
import { api, type RotationModel, type WallSetModel } from '../api'
import { Chips, Choice, FoldersField, type Option } from '../components/fields'
import { Interval } from '../components/Interval'
import { Mark } from '../components/Mark'
import { Row, Seg, TextBox, Toggle, copy, say } from '../components/ui'
import { whileInFront } from '../front'
import { everyOf } from '../interval'
import { EVERYTHING, alike, inUse } from '../sets'
import { model, save, setSetInUse } from '../store'
import { Thumb, ago, wall } from './pictures'

/** A set nobody has written yet: every wallpaper there is. The engine's defaults for one. */
const ROTATION: RotationModel = { when: 'off', minutes: 30, seconds: 0, at: '07:00', order: 'shuffle', screens: 'alike', times: { morning: '06:00', day: '10:00', evening: '18:00', night: '22:00' }, period_sets: {}, light_set: '', dark_set: '' }
const full = (s: Partial<WallSetModel>): WallSetModel => ({ name: '', folders: [], subfolders: true, tags: [], items: [], exclude: [], ...s, rotation: { ...ROTATION, ...s.rotation, times: { ...ROTATION.times, ...s.rotation?.times } } })

const sets = () => (model().wallpaper_sets ?? []).map(full)
// What the background app knows: each set's members, history and hidden ones.
const [live, { refetch }] = createResource(() => api.wallpaper({ do: 'sets' }).then((a) => a ?? {}).catch(() => ({}) as any))
const [history, { refetch: rereadHistory }] = createResource(() => api.wallpaper({ do: 'history' }).then((a) => a ?? {}).catch(() => ({}) as any))
const [hidden, { refetch: rereadHidden }] = createResource(() => api.wallpaper({ do: 'hidden' }).then((a) => a ?? {}).catch(() => ({}) as any))
// Project Night Sky changes sets by itself, by the time of day or the theme, and the picker
// does too: asked again when a page with them opens and when you're back here.
let asked = 0
const reread = () => {
  if (Date.now() - asked < 300) return
  asked = Date.now()
  void refetch()
  void rereadHistory()
  void rereadHidden()
}
const fresh = () => whileInFront(reread)
const info = (name: string) => (live()?.sets ?? []).find((s: any) => alike(s.name, name))
const active = () => inUse(live()?.active, sets())
// The rows that wait for how it changes look it up by this.
createRoot(() => createEffect(() => setSetInUse(active())))
const names = () => [...(sets().some((s) => alike(s.name, EVERYTHING)) ? [] : [EVERYTHING]), ...sets().map((s) => s.name)]

const keep = async (list: WallSetModel[], said: string) => {
  const ok = await save([[['wallpaper_sets'], list.length ? list : null]], said)
  setTimeout(refetch, 400)
  return ok
}
const change = (name: string, f: (s: WallSetModel) => WallSetModel, to = 'changed') => {
  const at = sets().findIndex((s) => alike(s.name, name))
  // Everything isn't written down until it's changed.
  return keep(at >= 0 ? sets().map((s, i) => (i === at ? f(s) : s)) : [...sets(), f(full({ name }))], `The set ${name}: ${to}`)
}
const ask = async (request: Record<string, unknown>, said?: string) => {
  await wall(request, said)
  setTimeout(() => { void refetch(); void rereadHistory(); void rereadHidden() }, 400)
}

const KINDS: Record<string, [string, string]> = { still: ['picture', 'pictures'], online: ['online picture', 'online pictures'], video: ['video', 'videos'], live: ['live one', 'live ones'] }
function holds(name: string) {
  const i = info(name)
  if (!i) return ''
  const parts = Object.entries((i.kinds ?? {}) as Record<string, number>).map(([k, n]) => `${n} ${(KINDS[k] ?? [k, k])[n === 1 ? 0 : 1]}`)
  return i.count ? parts.join(', ') : 'Empty'
}

function Edit(props: { name: string; onName: (name: string) => void }) {
  const s = () => sets().find((x) => alike(x.name, props.name)) ?? full({ name: props.name })
  const picks = () => (info(props.name)?.picks ?? []) as string[]
  const rename = async (to: string) => {
    const name = to.trim()
    if (!name || alike(name, props.name)) return
    if (names().some((n) => alike(n, name))) return say(`There's a set called ${name} already`, true)
    if (await change(props.name, (x) => ({ ...x, name }), `now ${name}`)) props.onName(name)
  }
  const last = (k: string) => k.split(/[\\/]/).pop() ?? k
  return (
    <div class="folded">
      <Row title="Name"><TextBox value={props.name} onSave={rename} /></Row>
      <Row title="Folders" sub="Every picture and video in them." wide><FoldersField value={s().folders} onChange={(folders) => void change(props.name, (x) => ({ ...x, folders }))} /></Row>
      <Row title="Folders inside them"><Toggle on={s().subfolders} onChange={(subfolders) => void change(props.name, (x) => ({ ...x, subfolders }))} /></Row>
      <Row title="Tags" sub="Colours (red, blue, warm, dark), kinds (still, video, online, live), favourite, or Wallpaper Engine's own. Commas between.">
        <TextBox value={s().tags.join(', ')} placeholder="blue, video" onSave={(t) => void change(props.name, (x) => ({ ...x, tags: t.split(',').map((w) => w.trim()).filter(Boolean) }))} />
      </Row>
      <Show when={s().items.length + picks().length}>
        <Row title="Added by hand" sub="From the picker's menu." wide>
          <Chips items={[...s().items, ...picks()]} name={last} onRemove={(k) => (picks().includes(k) ? void ask({ do: 'unpick', set: props.name, key: k }, 'Taken out') : void change(props.name, (x) => ({ ...x, items: x.items.filter((y) => y !== k) })))} />
        </Row>
      </Show>
      <Row title="Left out" sub="Wallpapers it skips, though a folder above has them." wide>
        <Chips items={s().exclude} none="None" name={last} onRemove={(k) => void change(props.name, (x) => ({ ...x, exclude: x.exclude.filter((y) => y !== k) }))}>
          <button class="btn small" onClick={async () => { const path = await api.pickPath(false).catch(() => null); if (path) void change(props.name, (x) => ({ ...x, exclude: [...x.exclude, path] })) }}>Leave one out</button>
        </Chips>
      </Row>
      <Row title="Put it in use from a key" sub="Give this action to a key, a mouse button or the wheel."><button class="btn" onClick={() => copy(`wallpaper:set:${props.name}`)}>Copy the action</button></Row>
      <Row title="Remove this set" sub="Your pictures stay where they are."><button class="btn" onClick={() => void keep(sets().filter((x) => !alike(x.name, props.name)), `The set ${props.name}: removed`)}>Remove</button></Row>
    </div>
  )
}

export function Sets() {
  fresh()
  const [open, setOpen] = createSignal<string | null>(null)
  const add = async () => {
    let n = 1
    while (names().some((s) => alike(s, `Set ${n}`))) n++
    if (await keep([...sets(), full({ name: `Set ${n}` })], `The set Set ${n}: added`)) setOpen(`Set ${n}`)
  }
  return (
    <div class="lines">
      <For each={sets().map((s) => s.name)} fallback={<p class="empty-line">No sets yet, so everything in your folders takes a turn.</p>}>
        {(name) => (
          <>
            <button class="sub-link" aria-expanded={open() === name} onClick={() => setOpen(open() === name ? null : name)}>
              <span class="strip"><For each={(info(name)?.sample ?? []).filter(Boolean).slice(0, 3)}>{(p: string) => <Thumb path={p} />}</For></span>
              <span class="name">{name}</span>
              <span class="state">{alike(active(), name) ? 'In use. ' : ''}{holds(name)}</span>
              <Mark name="go" size={16} class={open() === name ? 'turned' : ''} />
            </button>
            <Show when={open() === name}><Edit name={name} onName={setOpen} /></Show>
          </>
        )}
      </For>
      <div class="bar after"><button class="btn" onClick={add}>New set</button></div>
    </div>
  )
}
export const SetsNote = () => <></>

export const SetInUse = () => {
  fresh()
  return <Choice options={names().map((n): Option => [n, n])} value={names().find((n) => alike(n, active()))} onChange={(name) => void ask({ do: 'use_set', name }, `${name} is in use`)} />
}

// ---- how the set in use changes

const rot = () => (sets().find((s) => alike(s.name, active())) ?? full({ name: active() })).rotation
/** Changes the set whose rows these are, and never another that came into use meanwhile. */
const turn = async (patch: Partial<RotationModel>) => {
  const shown = active()
  await refetch()
  if (!active()) return say('Project Night Sky has to run for this: it knows which set is in use', true)
  if (shown && !alike(shown, active())) return say(`${active()} is in use now, so nothing was changed. Choose again for that one`, true)
  await change(active(), (s) => ({ ...s, rotation: { ...s.rotation, ...patch } }))
}
const WHEN: Option[] = [['off', 'Never by itself'], ['minutes', 'Every so often'], ['hourly', 'On the hour'], ['daily', 'Once a day'], ['sign-in', 'Each time you sign in'], ['time-of-day', 'Morning, day, evening, night'], ['light-dark', 'When the theme turns light or dark']]
export const RotationWhen = () => {
  fresh()
  return <Choice options={WHEN} value={rot().when} onChange={(when) => turn({ when })} />
}

const PARTS = [['morning', 'Morning'], ['day', 'Day'], ['evening', 'Evening'], ['night', 'Night']] as const
const Other = (props: { label: string; value: string; onChange: (v: string) => void }): JSX.Element => (
  <Choice label={props.label} options={[['', 'This set'], ...names().filter((n) => !alike(n, active())).map((n): Option => [n, n])]} value={props.value} onChange={props.onChange} />
)
export function RotationTimes() {
  return (
    <Show when={['minutes', 'daily', 'time-of-day'].includes(rot().when)}>
      <Show when={rot().when === 'minutes'}><Interval label="Every" seconds={everyOf(rot())} onChange={(seconds) => turn({ seconds, minutes: Math.max(1, Math.round(seconds / 60)) })} /></Show>
      <Show when={rot().when === 'daily'}><TextBox type="time" value={rot().at} onSave={(at) => turn({ at })} /></Show>
      <Show when={rot().when === 'time-of-day'}>
        <span class="stacked">
          <For each={PARTS}>
            {([part, label]) => (
              <span class="row-line">
                <span class="quiet-word">{label}</span>
                <TextBox type="time" label={`${label} starts`} value={rot().times[part]} onSave={(v) => turn({ times: { ...rot().times, [part]: v } })} />
                <Other label={`${label}'s set`} value={rot().period_sets[part] ?? ''} onChange={(v) => { const { [part]: _, ...rest } = rot().period_sets; turn({ period_sets: v ? { ...rest, [part]: v } : rest }) }} />
              </span>
            )}
          </For>
        </span>
      </Show>
    </Show>
  )
}
export const RotationLight = () => (
  <Show when={rot().when === 'light-dark'}>
    <label class="one"><span>Light</span><Other label="While it's light" value={rot().light_set} onChange={(light_set) => turn({ light_set })} /></label>
    <label class="one"><span>Dark</span><Other label="While it's dark" value={rot().dark_set} onChange={(dark_set) => turn({ dark_set })} /></label>
  </Show>
)
export const RotationOrder = () => <Seg items={[{ value: 'shuffle', label: 'Shuffle' }, { value: 'in-order', label: 'In order' }]} value={rot().order} onChange={(order) => turn({ order })} />
export const RotationScreens = () => <Seg items={[{ value: 'alike', label: 'All alike' }, { value: 'each', label: 'Each its own' }]} value={rot().screens} onChange={(screens) => turn({ screens })} />

// ---- what was up

export function WallHistory() {
  fresh()
  const list = () => (history()?.list ?? []).slice(0, 50) as any[]
  // Going back moves the mark, not the list.
  const now = () => history()?.cursor ?? 0
  return (
    <>
      <Show when={list().length} fallback={<p class="empty-line">Nothing yet.</p>}>
        <div class="tiles small">
          <For each={list()}>
            {(h, i) => (
              <button class="tile" classList={{ on: i() === now() }} aria-pressed={i() === now()} title={[h.name, h.set, ago(h.at)].filter(Boolean).join(', ')} onClick={() => i() !== now() && void ask({ do: 'go', key: h.key }, 'Back up')}>
                <Thumb path={h.picture} class="wide" />
                <span class="cut">{i() === now() ? 'Now' : ago(h.at)}</span>
              </button>
            )}
          </For>
        </div>
      </Show>
      <div class="bar after">
        <button class="btn" onClick={() => void ask({ do: 'back' })}>The one before</button>
        <Show when={list().length}><button class="btn quiet" onClick={() => void ask({ do: 'clear_history' }, 'History cleared')}>Clear the history</button></Show>
      </div>
    </>
  )
}

export function WallHidden() {
  fresh()
  return (
    <div class="lines">
      <For each={(hidden()?.list ?? []) as any[]} fallback={<p class="empty-line">None.</p>}>
        {(h) => (
          <div class="line">
            <Thumb path={h.picture} />
            <span class="says cut">{h.name}</span>
            <button class="btn small" onClick={() => void ask({ do: 'unhide', key: h.key }, 'It shows again')}>Show again</button>
          </div>
        )}
      </For>
    </div>
  )
}
