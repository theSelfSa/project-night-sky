// One app, all in one place: its kind, whether Space plays it, what each of the
// dial's actions does in it, and keys and buttons that differ only there.
import { For, Show, createSignal } from 'solid-js'
import { api, type AppModel, type Value } from '../api'
import Picker from '../components/Picker'
import { Choice, type Option } from '../components/fields'
import { Mark } from '../components/Mark'
import { Icon, Row, Toggle, focusAfter } from '../components/ui'
import { plain } from '../copy'
import { goUp } from '../go'
import { RING_MAX, caps, mappingName, valueText } from '../model'
import { make, model } from '../store'
import { KeyList } from './mappings'

export const describeMatch = (app: AppModel) => {
  const parts = []
  if (app.exe.length) parts.push(app.exe.map((e) => e.replace(/\.exe$/i, '')).join(', '))
  if (app.title.length) parts.push(`${app.browser ? 'tab' : 'window'} titled ${app.title.join(' / ')}`)
  if (app.playing_only) parts.push('while playing')
  return parts.join(' · ')
}

/** One action as key caps ("keys:shift+n"), or its text. */
function One(props: { text: string; dim?: boolean }) {
  return (
    <Show when={props.text.startsWith('keys:')} fallback={<span class="mono muted">{props.text.replace(/^(media|volume|seek):/, '') || 'Nothing'}</span>}>
      <span style={{ opacity: props.dim ? 0.55 : 1 }}><For each={caps(props.text.slice(5))}>{(k) => <span class="cap">{k}</span>}</For></span>
    </Show>
  )
}

/** An app's way of doing something: one action, or left / right for the knob. */
function Keys(props: { value: Value | null | undefined; dim?: boolean }) {
  const v = () => props.value
  const pair = () => {
    const x = v()
    return x && typeof x === 'object' && x.left && x.right ? [x.left, x.right] : null
  }
  return (
    <Show when={pair()} fallback={<One text={valueText(v())} dim={props.dim} />}>
      <span><One text={pair()![0]} dim={props.dim} /><span class="muted" style={{ margin: '0 6px' }}>↺ ↻</span><One text={pair()![1]} dim={props.dim} /></span>
    </Show>
  )
}

export default function AppPage(props: { name: string }) {
  const [picking, setPicking] = createSignal<{ intent: string; label: string; turn: boolean } | null>(null)
  const app = () => model().apps.find((a) => a.name === props.name)
  const set = (changes: Record<string, any>, said: string) => make((what) => api.setApp(props.name, changes, what), said)
  const ctx = () => model().contexts.find((c) => c.key === app()?.context)
  const builtinKind = () => model().contexts.find((c) => c.key === app()?.builtin_raw?.context)
  const chosen = () => (app()?.builtin ? app()?.mine?.context ?? '' : app()?.context ?? '')
  const kinds = (): Option[] => [['', builtinKind() ? `Built in: ${builtinKind()!.name}` : 'By itself'], ...model().contexts.map((c): Option => [c.key, c.name])]

  const own = (key: string) => app()?.mine?.[key] ?? app()?.builtin_raw?.[key]

  /** The app's own wheel, in place of the one its type has. */
  function OwnWheel() {
    const [at, setAt] = createSignal<number | null>(null)
    let list: HTMLDivElement | undefined
    const items = () => (own('wheel') ?? []) as Value[]
    const put = (next: Value[] | null, to: string) => set({ wheel: next && plain(next) }, `${props.name}'s wheel: ${to}`)
    const nameOfItem = (v: Value) => {
      const text = typeof v === 'string' ? v : v.use ?? ''
      if (text.startsWith('@')) return ctx()?.intents?.[text.slice(1)]?.label || text.slice(1).replace(/_/g, ' ')
      return (typeof v === 'object' && v.label) || mappingName(v)
    }
    const move = async (i: number, by: number) => {
      const next = [...items()]
      ;[next[i], next[i + by]] = [next[i + by], next[i]]
      await put(next, `${nameOfItem(items()[i])} moved`)
      focusAfter(() => list?.querySelector<HTMLElement>(`[data-row="${i + by}"] [data-act="${by < 0 ? 'up' : 'down'}"]:not(:disabled)`) ?? list?.querySelector<HTMLElement>(`[data-row="${i + by}"] button:not(:disabled)`))
    }
    const begin = () => put(items().length ? items() : ctx()?.wheel_value ?? [], 'its own now')
    return (
      <Show when={items().length} fallback={<div class="line"><span class="says quiet-word">It uses the wheel of its type.</span><button class="btn small" disabled={!ctx()} onClick={begin}>Give it its own</button></div>}>
        <div class="lines" ref={list}>
          <For each={items()}>
            {(v, i) => (
              <div class="line" data-row={i()}>
                <span class="says">{nameOfItem(v)}</span>
                <button class="btn small quiet" data-act="up" disabled={i() === 0} aria-label={`Move ${nameOfItem(v)} up`} onClick={() => move(i(), -1)}><Mark name="down" size={14} class="flip" /></button>
                <button class="btn small quiet" data-act="down" disabled={i() === items().length - 1} aria-label={`Move ${nameOfItem(v)} down`} onClick={() => move(i(), 1)}><Mark name="down" size={14} /></button>
                <button class="btn small" aria-label={`Change ${nameOfItem(v)}`} onClick={() => setAt(i())}>Change</button>
                <button class="btn small quiet" aria-label={`Remove ${nameOfItem(v)}`} onClick={() => put(items().filter((_, j) => j !== i()), `${nameOfItem(v)} removed`)}><Mark name="x" size={14} /></button>
              </div>
            )}
          </For>
          <div class="bar after">
            <button class="btn" onClick={() => setAt(items().length)}>Add to it</button>
            <Show when={app()?.mine?.wheel}><button class="btn quiet" onClick={() => put(null, app()?.builtin_raw?.wheel ? 'back to how it came' : 'the one of its type')}>Put it back</button></Show>
            <Show when={items().length > RING_MAX}><span class="quiet-word">The ring shows eight. The rest wait behind More.</span></Show>
          </div>
        </div>
        <Show when={at() !== null}>
          <Picker title={`${props.name}'s wheel`} subtitle="What this place on the wheel does" turn={false} plain extra={ownChoices()} current={items()[at()!] ?? null} onPick={(v) => { const next = [...items()]; next[at()!] = v; setAt(null); void put(next, `${nameOfItem(v)} put in`) }} onClose={() => setAt(null)} />
        </Show>
      </Show>
    )
  }
  /** What this type of app can do, offered first. */
  const ownChoices = () => Object.entries(ctx()?.intents ?? {}).filter(([n, i]) => i.label && !['volume', 'play_pause', 'scrub', 'scroll', 'music_volume'].includes(n)).map(([n, i]) => ({ group: `${ctx()!.name} apps`, label: i.label, icon: i.icon, value: `@${n}` as Value }))

  /** One action back to built in, with what it was to put back. */
  const clearIntent = async (intent: string) => {
    await set({ intents: { [intent]: null } }, `${ctx()?.intents?.[intent]?.label ?? 'A button'} in ${props.name}: back to built in`)
  }
  /** Takes your entry for the app away, with the whole of it to put back. */
  const drop = async (to: string, leave: boolean) => {
    if (await make((what) => api.removeApp(props.name, what), `${props.name}: ${to}`) && leave) goUp()
  }

  const Up = () => <button class="up" onClick={goUp}><Mark name="back" size={15} />Apps</button>
  return (
    <main class="page" data-page="apps">
      <Show when={app()} fallback={<header class="head"><div class="titles"><Up /><h1>{props.name}</h1></div><p class="lead">It isn't in your apps any more.</p></header>}>
        <header class="head"><div class="titles"><Up /><h1>{props.name}</h1></div></header>
        <p class="lead can-copy">{describeMatch(app()!)}</p>
        <div class="box">
          <Row title="Type of app" sub="Decides what every key and button means while it's in front.">
            <Choice options={kinds()} value={chosen()} onChange={(v) => void set({ context: v || null }, `${props.name}, type: ${kinds().find(([k]) => k === v)?.[1] ?? v}`)} />
          </Row>
          <Show when={app()!.exe.length}>
            <Row title="Space plays and pauses" sub="For a player Windows' media controls don't reach. Project Night Sky brings it to the front, presses Space, and says Paused or Playing.">
              <Toggle
                on={app()!.space_pauses}
                onChange={(on) => {
                  // The built-in setting again is no change of yours to keep.
                  const builtIn = app()!.builtin_raw?.space_pauses === true
                  void set({ space_pauses: app()!.builtin && on === builtIn ? null : on }, `Space plays and pauses ${props.name}: ${on ? 'on' : 'off'}`)
                }}
              />
            </Row>
            <Row title="Its own volume keys" sub="For a player that turns its own volume: the keys it uses, instead of Windows' volume.">
              <Show when={own('own_volume')}><Keys value={own('own_volume')} /></Show>
              <button class="btn small" onClick={() => setPicking({ intent: 'own_volume', label: 'Volume', turn: true })}>{own('own_volume') ? 'Change' : 'Set them'}</button>
              <Show when={app()?.mine?.own_volume}><button class="btn small quiet" onClick={() => void set({ own_volume: null }, `${props.name}'s volume keys: taken out`)}>Take them out</button></Show>
            </Row>
          </Show>
        </div>

        <section>
          <h2>What its buttons do</h2>
          <Show when={ctx()} fallback={<p class="lead">{props.name} has no type: a video playing counts as video and everything else as work. Choose a type above to set its buttons.</p>}>
            <div class="box">
              <div class="lines">
                <For each={Object.entries(ctx()?.intents ?? {}).filter(([, i]) => i.label)}>
                  {([name, info]) => {
                    const mine = () => app()?.mine?.intents?.[name]
                    const built = () => app()?.builtin_raw?.intents?.[name]
                    return (
                      <div class="line">
                        <span class="says"><Icon name={info.icon} /> {info.label}</span>
                        <Show when={mine() ?? built()} fallback={<Show when={valueText(info.value) && valueText(info.value) !== 'none'} fallback={<span class="quiet-word">Nothing</span>}><Keys value={info.value} dim /><span class="from">Usual</span></Show>}><Keys value={mine() ?? built()} /></Show>
                        <button class="btn small" aria-label={`Set ${info.label}`} onClick={() => setPicking({ intent: name, label: info.label, turn: info.kind === 'turn' })}>Set</button>
                        <Show when={mine()}><button class="btn small quiet" aria-label={`${info.label} back to how it came`} onClick={() => clearIntent(name)}>Put it back</button></Show>
                      </div>
                    )
                  }}
                </For>
              </div>
            </div>
          </Show>
        </section>

        <section>
          <h2>Its own wheel</h2>
          <div class="box"><OwnWheel /></div>
        </section>

        <section>
          <h2>Keys only in this app</h2>
          <div class="box"><KeyList only={props.name} /></div>
        </section>

        <Show when={app()!.custom}>
          <p class="foot">
            <Show when={app()!.builtin} fallback={<button class="link" onClick={() => drop('removed', true)}>Remove {props.name}</button>}>
              <button class="link" onClick={() => drop('back to how it came', false)}>Put {props.name} back to how it came</button>
            </Show>
          </p>
        </Show>
      </Show>
      <Show when={picking()}>
        <Picker
          title={`${picking()!.label} in ${props.name}`}
          subtitle={picking()!.turn ? 'What turning does in this app' : 'Usually a shortcut: press the keys the app uses for it'}
          turn={picking()!.turn}
          plain
          current={null}
          onPick={(v: Value) => {
            const p = picking()!
            setPicking(null)
            if (p.intent === 'own_volume') return void set({ own_volume: v }, `${props.name}'s volume keys: changed`)
            // Keys alone keep the kind's words; knob pairs are written whole.
            const text = typeof v === 'string' ? v : p.turn ? '' : v.do ?? ''
            void set({ intents: { [p.intent]: text || v } }, `${p.label} in ${props.name}: ${mappingName(v)}`)
          }}
          onClose={() => setPicking(null)}
        />
      </Show>
    </main>
  )
}
