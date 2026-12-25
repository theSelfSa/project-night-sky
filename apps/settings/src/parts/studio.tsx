// The Studio: a theme of your own, changed value by value and checked as you go.
import { For, Match, Show, Switch, createEffect, createSignal, on, onCleanup, onMount } from 'solid-js'
import { api, guardLeaving, mayLeave, type ThemeCheck, type ThemeEntry, type ThemeList, type TokenSpec } from '../api'
import { ask } from '../components/Sheet'
import { Icon, Seg, Toggle, say, sayPath } from '../components/ui'
import { SWITCHER_STYLES, WALL_PICKERS, WALL_TRANSITIONS, styleName } from '../model'

type Tab = 'simple' | 'advanced' | 'reading' | 'history'
type Choices = { background: string; armour: string; chosen: string; signal: string; accent: string; text: string; material: string }
const CHOICES: { key: keyof Choices; title: string; sub: string }[] = [
  { key: 'background', title: 'Background', sub: 'Screens, panels and the island' },
  { key: 'armour', title: 'Armour', sub: 'The plates of the wheel' },
  { key: 'chosen', title: 'Chosen', sub: 'The plate you are on' },
  { key: 'signal', title: 'Signal', sub: 'What lights up' },
  { key: 'accent', title: 'Markings', sub: 'Hazard stripes, marks and lines' },
  { key: 'text', title: 'Text', sub: 'Moved toward white or black only as far as it must be' },
]
const MATERIALS = ['solid', 'glass', 'frost', 'amoled']
const FORMS = ['clamp', 'shutter', 'elbow', 'vee']
const POINTERS = ['brush', 'blade', 'wire', 'neon', 'armour', 'launch', 'console', 'fin']
const MOTIONS = ['snap', 'heavy', 'glide', 'quick']
/** A theme's signature: weather, the screen's ornament, and how names change. */
const SIGNATURE: Record<string, string[]> = {
  atmosphere: ['none', 'rain', 'dust', 'ash', 'embers', 'leaves'],
  centre: ['plain', 'iris', 'accretion', 'shield', 'halo', 'spiral', 'lens'],
  digits: ['plain', 'nixie', 'type', 'sort', 'ink'],
  walltransition: WALL_TRANSITIONS,
  wallpicker: WALL_PICKERS,
}
const STYLES = SWITCHER_STYLES
const name = styleName

export function StudioEditor(props: {
  entry: ThemeEntry
  tokens: TokenSpec[]
  windowsMode: string
  active: boolean
  onClose: () => void
  onSaved: (list: ThemeList) => void
  onUse: () => void
  onRemoved: (folder?: string | null) => void
}) {
  const id = props.entry.id
  const first = (() => {
    try {
      return JSON.parse(props.entry.json ?? '{}')
    } catch {
      return { format: 1, id, name: id, tokens: {} }
    }
  })()
  const [draft, setDraft] = createSignal<Record<string, any>>({ format: 1, ...first, id })
  const [saved, setSaved] = createSignal(JSON.stringify(draft(), null, 2))
  const [tab, setTab] = createSignal<Tab>('simple')
  const [check, setCheck] = createSignal<ThemeCheck | null>(null)
  const [live, setLive] = createSignal(false)
  const [picks, setPicks] = createSignal<Choices | null>(null)
  const [history, setHistory] = createSignal<{ version: string; json: string }[]>([])
  const modes = () => (draft().modes?.length ? draft().modes : ['dark']) as string[]
  const both = () => modes().length > 1
  const [view, setView] = createSignal(props.windowsMode === 'light' && first.modes?.includes('light') ? 'light' : first.modes?.[0] ?? 'dark')
  const text = () => JSON.stringify(draft(), null, 2)
  const dirty = () => text() !== saved()

  const section = (): Record<string, any> => (both() ? draft()[view()]?.tokens : draft().tokens) ?? {}
  const setTokens = (change: (tokens: Record<string, any>) => Record<string, any>) =>
    setDraft((d) => (both() ? { ...d, [view()]: { ...d[view()], tokens: change(d[view()]?.tokens ?? {}) } } : { ...d, tokens: change(d.tokens ?? {}) }))
  const setToken = (key: string, value: unknown) =>
    setTokens((tokens) => {
      const next = { ...tokens }
      if (value === undefined) delete next[key]
      else next[key] = value
      return next
    })

  // The checks run as you change things; the wheel on screen follows.
  let timer: number | undefined
  let asked = 0
  const send = () => api.ipc({ op: 'theme_try', json: text() }).catch(() => say('Project Night Sky is not running', true))
  createEffect(
    on([text, view, live], () => {
      window.clearTimeout(timer)
      timer = window.setTimeout(async () => {
        const n = ++asked
        const mode = both() ? view() : undefined
        try {
          const result = await api.themeCheck(id, text(), mode)
          if (n === asked) setCheck(result)
        } catch (e) {
          say(String(e), true)
        }
        if (live()) send()
      }, 120)
    }),
  )
  // It ends by itself soon after the last change, so this keeps it up.
  const keep = window.setInterval(() => { if (live()) send() }, 7000)
  onCleanup(() => {
    window.clearInterval(keep)
    window.clearTimeout(timer)
    if (live()) api.ipc({ op: 'theme_try_end' }).catch(() => {})
  })
  const toggleLive = (on: boolean) => {
    setLive(on)
    if (!on) api.ipc({ op: 'theme_try_end' }).catch(() => {})
  }

  createEffect(() => {
    const v = check()?.values
    if (v && !picks()) setPicks({ background: v.screen, armour: v['plate-lit'], chosen: v['hot-lit'], signal: v.signal, accent: v.accent, text: v.ink, material: v.material })
  })
  let simpleAsked = 0
  const pick = async (key: keyof Choices, value: string) => {
    const next = { ...picks()!, [key]: value }
    setPicks(next)
    const n = ++simpleAsked
    try {
      const tokens = await api.themeSimple(next)
      // What Simple doesn't choose (form, fonts, your hand tuning) stays.
      if (n === simpleAsked) setTokens((now) => ({ ...now, ...tokens }))
    } catch (e) {
      say(String(e), true)
    }
  }

  onMount(() => api.themeHistory(id).then(setHistory).catch(() => {}))
  const save = async () => {
    try {
      const list = await api.themeSave(id, text())
      setSaved(text())
      setHistory(await api.themeHistory(id))
      props.onSaved(list)
      say('Saved')
    } catch (e) {
      say(String(e), true)
    }
  }
  // Any way out of the Studio asks first while there's something unsaved.
  onCleanup(guardLeaving(async () => !dirty() || ask({ title: 'Leave without saving?', body: `Your changes to ${draft().name || 'this theme'} aren't saved.`, yes: 'Leave without saving', no: 'Keep editing' })))
  const back = async () => {
    if (await mayLeave()) props.onClose()
  }
  const fix = async () => {
    try {
      const tokens = await api.themeFix(id, text(), both() ? view() : undefined)
      setTokens((t) => ({ ...t, ...tokens }))
      say('Fixed · it reads now')
    } catch (e) {
      say(String(e), true)
    }
  }
  const share = async () => {
    try {
      const where = await api.themeExport(id)
      if (where) sayPath(`Saved to ${where}`, where)
    } catch (e) {
      say(String(e), true)
    }
  }
  const remove = async () => {
    try {
      const { set_aside } = await api.themeRemove(id)
      props.onRemoved(set_aside)
    } catch (e) {
      say(String(e), true)
    }
  }
  // Values only older themes have change nothing, so they aren't offered.
  const offered = () => props.tokens.filter((t) => !t.label.startsWith('No longer used'))
  const groups = () => [...new Set(offered().map((t) => t.group))]
  const failing = () => check()?.readings.filter((r) => !r.passes) ?? []
  const setModes = (v: string) => {
    const next = v === 'both' ? ['dark', 'light'] : [v]
    setDraft((d) => ({ ...d, modes: next }))
    if (v !== 'both') setView(v)
  }
  const setAccent = (from: string) => setDraft((d) => ({ ...d, accent: { from } }))

  return (
    <>
      <div class="studio-head">
        <button class="btn quiet" onClick={back}><Icon name="back" />All of yours</button>
        <input class="field bare studio-name" aria-label="Theme name" value={draft().name ?? ''} onInput={(e) => { const name = e.currentTarget.value; setDraft((d) => ({ ...d, name })) }} />
        <span class="spacer" />
        <button class="btn" disabled={!dirty()} onClick={save}><Icon name="save" />Save</button>
        <button class="btn" disabled={props.active || dirty()} onClick={props.onUse}><Icon name="check" />{props.active ? 'In use' : 'Use it'}</button>
      </div>
      <Show when={check()?.problems.length}>
        <div class="error">
          <For each={check()!.problems}>{(p) => <div>{p.at}: {p.message}</div>}</For>
        </div>
      </Show>
      <div class="studio">
        <div>
          <Seg
            items={[
              { value: 'simple' as Tab, label: 'Simple' },
              { value: 'advanced' as Tab, label: 'Every value' },
              { value: 'reading' as Tab, label: failing().length ? `Reading · ${failing().length}` : 'Reading' },
              { value: 'history' as Tab, label: 'History' },
            ]}
            value={tab()}
            onChange={setTab}
          />
          <Show when={both() && (tab() === 'simple' || tab() === 'advanced' || tab() === 'reading')}>
            <div class="studio-mode">
              <span class="muted">Editing the</span>
              <Seg items={[{ value: 'dark', label: 'Dark' }, { value: 'light', label: 'Light' }]} value={view()} onChange={setView} />
              <span class="muted">side</span>
            </div>
          </Show>
          <Switch>
            <Match when={tab() === 'simple'}>
              <h2>Colours</h2>
              <div class="rows">
                <Show when={picks()}>
                  <For each={CHOICES}>
                    {(c) => (
                      <div class="row">
                        <div><div class="t">{c.title}</div><div class="s">{c.sub}</div></div>
                        <div class="colour">
                          <input type="color" aria-label={c.title} value={picks()![c.key]} onInput={(e) => pick(c.key, e.currentTarget.value)} />
                          <input class="field" aria-label={`${c.title} as a colour code`} value={picks()![c.key]} onChange={(e) => pick(c.key, e.currentTarget.value)} />
                        </div>
                      </div>
                    )}
                  </For>
                  <div class="row">
                    <div><div class="t">Material</div><div class="s">Frost blurs what's behind; glass stays clear; solid hides it</div></div>
                    <select class="field" aria-label="Material" value={picks()!.material} onChange={(e) => pick('material', e.currentTarget.value)}>
                      <For each={MATERIALS}>{(m) => <option value={m}>{name(m)}</option>}</For>
                    </select>
                  </div>
                </Show>
              </div>
              <h2>Behaviour</h2>
              <div class="rows">
                <div class="row">
                  <div><div class="t">Alt+Tab</div><div class="s">How your windows come up: the Reactor, Rider, Dive and Sortie have moving backdrops; Magazine, Bulkhead, Drum and Ink Stack are quieter stacks; Flip 3D is Windows Vista's, the windows themselves; Spread shows every window at once in rows; Rail is flat</div></div>
                  <select class="field" aria-label="Alt+Tab style" value={check()?.values['switcher-style'] ?? 'magazine'} onChange={(e) => setToken('switcher-style', e.currentTarget.value)}>
                    <For each={STYLES}>{(m) => <option value={m}>{name(m)}</option>}</For>
                  </select>
                </div>
                <div class="row">
                  <div><div class="t">Island</div><div class="s">The Clamp is bolted to the top of the screen; the Shutter floats under it, with doors that slide open</div></div>
                  <Seg items={[{ value: 'clamp', label: 'Clamp' }, { value: 'shutter', label: 'Shutter' }, { value: 'elbow', label: 'Elbow' }, { value: 'vee', label: 'Vee' }]} value={check()?.values['island-form'] ?? 'clamp'} onChange={(v) => setToken('island-form', v)} />
                </div>
                <div class="row">
                  <div><div class="t">Light and dark</div><div class="s">With both, the theme follows Windows</div></div>
                  <Seg items={[{ value: 'dark', label: 'Dark' }, { value: 'light', label: 'Light' }, { value: 'both', label: 'Both' }]} value={both() ? 'both' : modes()[0]} onChange={setModes} />
                </div>
                <div class="row">
                  <div><div class="t">Key colour</div><div class="s">It can follow the cover of what's playing, or your wallpaper</div></div>
                  <Seg items={[{ value: 'theme', label: 'Its own' }, { value: 'cover', label: 'Cover' }, { value: 'wallpaper', label: 'Wallpaper' }]} value={draft().accent?.from ?? 'theme'} onChange={setAccent} />
                </div>
                <div class="row">
                  <div><div class="t">Description</div></div>
                  <input class="field" aria-label="Description" value={draft().description ?? ''} onInput={(e) => { const description = e.currentTarget.value; setDraft((d) => ({ ...d, description })) }} />
                </div>
              </div>
            </Match>
            <Match when={tab() === 'advanced'}>
              <For each={groups()}>
                {(group) => (
                  <>
                    <h2>{group}</h2>
                    <div class="rows">
                      <For each={offered().filter((t) => t.group === group)}>
                        {(spec) => <TokenRow spec={spec} value={check()?.values[spec.name] ?? ''} own={section()[spec.name] !== undefined} onChange={(v) => setToken(spec.name, v)} />}
                      </For>
                    </div>
                  </>
                )}
              </For>
            </Match>
            <Match when={tab() === 'reading'}>
              <p class="note">Measured over this theme's own surfaces and over plain white and black screens behind it.</p>
              <Show when={failing().length}>
                <button class="btn studio-fix" onClick={fix}><Icon name="check" />Fix what's hard to read</button>
              </Show>
              <div class="rows">
                <For each={[...(check()?.readings ?? [])].sort((a, b) => Number(a.passes) - Number(b.passes))}>
                  {(r) => (
                    <div class="row">
                      <div><div class="t">{r.what}</div><div class="s">Needs {r.least}:1</div></div>
                      <span class={r.passes ? 'read ok' : 'read bad'}><Icon name={r.passes ? 'check' : 'warning'} />{r.ratio.toFixed(1)}:1</span>
                    </div>
                  )}
                </For>
              </div>
            </Match>
            <Match when={tab() === 'history'}>
              <p class="note">Every save keeps the version before it. Bringing one back fills the Studio; nothing changes until you save.</p>
              <Show when={history().length} fallback={<p class="muted">Nothing yet. Earlier versions appear here after you save.</p>}>
                <div class="rows">
                  <For each={history()}>
                    {(h) => (
                      <div class="row">
                        <div><div class="t">Version {Number(h.version)}</div></div>
                        <button class="btn quiet" onClick={() => { setDraft({ ...JSON.parse(h.json), id }); setPicks(null); say('Brought back · save to keep it') }}><Icon name="history" />Bring back</button>
                      </div>
                    )}
                  </For>
                </div>
              </Show>
            </Match>
          </Switch>
          <h2>This theme</h2>
          <div class="theme-tools">
            <button class="btn quiet" onClick={share}><Icon name="open_file" />Save as one file</button>
            <button class="btn quiet" onClick={remove}><Icon name="bin" />Set aside</button>
          </div>
        </div>
        <aside class="studio-side">
          <Show when={check()}><Mini v={check()!.values} name={draft().name ?? ''} /></Show>
          <div class="studio-try">
            <div><div class="t">Try on screen</div><div class="s">The real wheel, updating as you change things</div></div>
            <Toggle on={live()} onChange={toggleLive} label="Try on screen" />
          </div>
        </aside>
      </div>
    </>
  )
}

function TokenRow(props: { spec: TokenSpec; value: string; own: boolean; onChange: (value: unknown) => void }) {
  const s = () => props.spec
  return (
    <div class="row">
      <div><div class="t">{s().label}</div><div class="s">{s().name}</div></div>
      <div class="token">
        <Show when={props.own}>
          <button class="btn quiet" aria-label="Back to what it extends" onClick={() => props.onChange(undefined)}><Icon name="reset" /></button>
        </Show>
        <Switch>
          <Match when={s().kind === 'color'}>
            <div class="colour">
              <input type="color" aria-label={s().label} value={props.value} onInput={(e) => props.onChange(e.currentTarget.value)} />
              <input class="field" aria-label={`${s().label} as a colour code`} value={props.value} onChange={(e) => props.onChange(e.currentTarget.value)} />
            </div>
          </Match>
          <Match when={s().kind === 'number'}>
            <input class="field" type="number" step="0.01" min="0" aria-label={s().label} value={props.value} onChange={(e) => props.onChange(Number(e.currentTarget.value))} />
          </Match>
          <Match when={s().kind === 'flag'}>
            <Toggle on={props.value === 'true'} onChange={props.onChange} label={s().label} />
          </Match>
          <Match when={s().kind === 'switch'}>
            <select class="field" aria-label={s().label} value={props.value} onChange={(e) => props.onChange(e.currentTarget.value)}>
              <For each={STYLES}>{(m) => <option value={m}>{name(m)}</option>}</For>
            </select>
          </Match>
          <Match when={s().kind === 'pointer'}>
            <select class="field" aria-label={s().label} value={props.value} onChange={(e) => props.onChange(e.currentTarget.value)}>
              <For each={POINTERS}>{(m) => <option value={m}>{name(m)}</option>}</For>
            </select>
          </Match>
          <Match when={s().kind === 'motion'}>
            <select class="field" aria-label={s().label} value={props.value} onChange={(e) => props.onChange(e.currentTarget.value)}>
              <For each={MOTIONS}>{(m) => <option value={m}>{name(m)}</option>}</For>
            </select>
          </Match>
          <Match when={s().kind === 'form'}>
            <select class="field" aria-label={s().label} value={props.value} onChange={(e) => props.onChange(e.currentTarget.value)}>
              <For each={FORMS}>{(m) => <option value={m}>{name(m)}</option>}</For>
            </select>
          </Match>
          <Match when={s().kind === 'material'}>
            <select class="field" aria-label={s().label} value={props.value} onChange={(e) => props.onChange(e.currentTarget.value)}>
              <For each={MATERIALS}>{(m) => <option value={m}>{name(m)}</option>}</For>
            </select>
          </Match>
          <Match when={SIGNATURE[s().kind]}>
            <select class="field" aria-label={s().label} value={props.value} onChange={(e) => props.onChange(e.currentTarget.value)}>
              <For each={SIGNATURE[s().kind]}>{(m) => <option value={m}>{name(m)}</option>}</For>
            </select>
          </Match>
          <Match when={true}>
            <input class="field" aria-label={s().label} value={props.value} onChange={(e) => props.onChange(e.currentTarget.value)} />
          </Match>
        </Switch>
      </div>
    </div>
  )
}

/** A wedge of the ring, as an SVG path. */
function wedge(i: number, n: number, inner: number, outer: number) {
  const gap = 2.4
  const from = ((i * 360) / n - 90 - 180 / n + gap) * (Math.PI / 180)
  const to = ((i * 360) / n - 90 + 180 / n - gap) * (Math.PI / 180)
  const p = (r: number, a: number) => `${(100 + r * Math.cos(a)).toFixed(2)} ${(100 + r * Math.sin(a)).toFixed(2)}`
  return `M${p(inner, from)} L${p(outer, from)} A${outer} ${outer} 0 0 1 ${p(outer, to)} L${p(inner, to)} A${inner} ${inner} 0 0 0 ${p(inner, from)}Z`
}

/** The tokens at a glance; Try on screen shows the real thing. */
function Mini(props: { v: Record<string, string>; name: string }) {
  const v = () => props.v
  return (
    <div class="mini" style={{ background: `linear-gradient(155deg, ${v().line}, ${v().machine})` }}>
      <div class="mini-island" style={{ background: v()['island-bottom'], color: v().ink, 'font-family': v()['font-ui'] }}>
        <span style={{ background: v().signal }} />{props.name}
      </div>
      <svg viewBox="0 0 200 200" aria-hidden="true">
        <defs>
          <linearGradient id="mini-plate" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color={v()['plate-lit']} /><stop offset="1" stop-color={v()['plate-shade']} /></linearGradient>
          <linearGradient id="mini-hot" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color={v()['hot-lit']} /><stop offset="1" stop-color={v()['hot-shade']} /></linearGradient>
        </defs>
        <circle cx="100" cy="100" r="97" fill={v()['bezel-shade']} stroke={v()['bezel-lit']} stroke-width="2" />
        <circle cx="100" cy="100" r="83" fill={v().machine} />
        <For each={[0, 1, 2, 3, 4, 5, 6, 7]}>{(i) => <path d={wedge(i, 8, 51, 81)} fill={i === 1 ? 'url(#mini-hot)' : 'url(#mini-plate)'} stroke={i === 1 ? v()['hot-line'] : v().outline} stroke-width="0.8" />}</For>
        <circle cx="100" cy="100" r="47" fill={v().screen} stroke={v().bolt} stroke-width="1.5" />
        <text x="100" y="92" text-anchor="middle" font-size="7" fill={v().signal} font-family={v()['font-kanji']}>起動</text>
        <text x="100" y="110" text-anchor="middle" font-size="15" fill={v().ink} font-family={v()['font-display']}>Apps</text>
        <text x="100" y="122" text-anchor="middle" font-size="5" fill={v().soft} font-family={v()['font-ui']}>CLICK TO RUN</text>
      </svg>
      <div class="mini-panel" style={{ background: v().panel, color: v().ink, 'border-color': v()['panel-edge'], 'font-family': v()['font-ui'] }}>
        <b style={{ color: v().soft }}>STATUS</b>82%
      </div>
    </div>
  )
}
