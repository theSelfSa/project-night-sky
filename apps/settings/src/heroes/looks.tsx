// The top of Themes: your desktop as it looks now, what to change (everything
// or one part), and its colours, light and font. The themes come under it.
import { For, Show, createMemo, onCleanup, onMount, type JSX } from 'solid-js'
import { Slider } from '../components/fields'
import { Seg, Select, TextBox, Toggle, follows } from '../components/ui'
import { api } from '../api'
import { go } from '../go'
import { lookOf } from '../look'
import { CLEAR, FROSTED, coloured, glassAt, glassOf, lookWords, picked, seen, type Worn } from '../lookrules'
import { styleCalled } from '../menu'
import { START_STYLES, styleName } from '../model'
import { PARTS, changeLook, colourFrom, isLight, nameOfTheme, ownOf, owners, ownersSay, partCalled, sameForAll, scope, setHolding, setOwn, setScope, valuesOf, wornBy, type PartId } from '../own'
import { FontFor } from '../parts/own'
import { themes } from '../parts/themes'
import { change, get, model } from '../store'
import { picture, readWallpaper } from '../wallnow'
import { MiniMenu } from './menu'
import { Backdrop, MiniDock, MiniIsland, MiniStart, MiniSwitcher, MiniWheel } from './scene'

const DRAWN: Record<PartId, () => JSX.Element> = {
  dock: () => <MiniDock scale={0.62} />,
  island: () => <MiniIsland />,
  wheel: () => <MiniWheel />,
  menu: () => <MiniMenu />,
  start: () => <MiniStart />,
  switcher: () => <MiniSwitcher />,
}
const look = () => lookOf(model())

const Line = (props: { id?: string; name: string; help?: string; children: JSX.Element }) => (
  <div class="line" data-id={props.id}>
    <div class="says"><div class="name">{props.name}</div><Show when={props.help}><div class="help">{props.help}</div></Show></div>
    {props.children}
  </div>
)

const SOURCES = [{ value: 'theme', label: "The theme's" }, { value: 'wallpaper', label: "The wallpaper's" }, { value: 'picked', label: 'A colour I pick' }, { value: 'windows', label: "Windows'" }, { value: 'cover', label: "What's playing" }]
const sourceOf = (w: Worn) => (picked(w) ? 'picked' : w.colour || 'theme')

const WHEN: [string, string][] = [['wallpaper', 'With the wallpaper'], ['sun', 'With the sun'], ['hours', 'At set hours']]
const BY_ITSELF = WHEN.map(([v]) => v)

/** What it is now, in a sentence, and the one thing to do about it. */
function Now() {
  const of = scope
  const part = () => (of() === 'all' ? null : partCalled(of()))
  const own = () => part() && ownOf(part()!.id)
  const words = () => lookWords(wornBy(of()), nameOfTheme(wornBy(of()).theme || 'graphite'))
  const said = () => (!part() ? `${words()}. ${ownersSay() || 'Every part follows it'}.` : own() ? `${words()}. Stays like this when the rest changes.` : 'Looks like everything else. Change anything here and it gets a look of its own.')
  return (
    <Line name={part()?.name ?? 'Everything'} help={said()}>
      <Show when={!part()}><Show when={owners().length}><button class="btn" onClick={() => void sameForAll()}>Make everything the same</button></Show></Show>
      <Show when={part()}>{(p) => <button class="btn" onClick={() => void setOwn(p().id, !own())}>{own() ? 'Follow everything else' : 'Keep it as it is now'}</button>}</Show>
    </Line>
  )
}

function Light() {
  const of = scope
  const mode = () => wornBy(of()).mode ?? ''
  const theme = () => wornBy(of()).theme || 'graphite'
  const entry = () => themes().find((t) => t.id === theme())
  const now = () => (BY_ITSELF.includes(mode()) ? 'itself' : mode())
  const set = (v: string) => changeLook(of(), { mode: v || null }, `Light or dark: ${({ '': of() === 'all' ? "the theme's" : 'like everything else', dark: 'dark', light: 'light', wallpaper: 'with the wallpaper', sun: 'with the sun', hours: 'at set hours' } as Record<string, string>)[v]}`)
  const both = () => (entry()?.modes.length ?? 2) > 1
  const help = () => {
    if (of() !== 'all') return undefined
    const name = nameOfTheme(theme())
    if (!mode()) return both() ? `${name} is light or dark as Windows is.` : `${name} is a ${isLight('all') ? 'light' : 'dark'} theme.`
    return !both() && (mode() === 'sun' || mode() === 'hours') ? `${name} only comes ${isLight('all') ? 'light' : 'dark'}, so it stays that way.` : undefined
  }
  return (
    <>
      <Line id={`appearance.mode ${mode() === 'hours' ? '' : 'appearance.light_from appearance.dark_from'} ${of() === 'all' && mode() ? '' : 'appearance.mode_windows'}`} name="Light or dark" help={help()}>
        <Seg label="Light or dark" items={[{ value: '', label: of() === 'all' ? "The theme's" : 'Like everything else' }, { value: 'dark', label: 'Dark' }, { value: 'light', label: 'Light' }, ...(of() === 'all' ? [{ value: 'itself', label: 'Changes by itself' }] : [])]} value={now()} onChange={(v) => v !== now() && void set(v === 'itself' ? (look().colour === 'wallpaper' ? 'wallpaper' : 'hours') : v)} />
        <Show when={of() === 'all' && now() === 'itself'}>
          <Select label="When it changes" class="field pick" value={mode()} onChange={(v) => void set(v)}><For each={WHEN}>{([v, words]) => <option value={v}>{words}</option>}</For></Select>
        </Show>
      </Line>
      <Show when={of() === 'all' && mode() === 'hours'}>
        <Line id="appearance.light_from" name="Light from"><TextBox type="time" label="Light from" value={look().light_from || '07:00'} onSave={(v) => void change('appearance.light_from', v)} /></Line>
        <Line id="appearance.dark_from" name="Dark from"><TextBox type="time" label="Dark from" value={look().dark_from || '19:00'} onSave={(v) => void change('appearance.dark_from', v)} /></Line>
      </Show>
      <Show when={of() === 'all' && mode()}>
        <Line id="appearance.mode_windows" name="Windows changes too" help="Windows and its apps go light and dark as well."><Toggle label="Windows changes too" on={!!get('appearance.mode_windows')} onChange={(on) => void change('appearance.mode_windows', on)} /></Line>
      </Show>
    </>
  )
}

const GLASS = [{ value: 'theme', label: "The theme's" }, { value: 'solid', label: 'Solid' }, { value: 'frosted', label: 'Frosted' }, { value: 'clear', label: 'Clear' }]

/** Solid, frosted or clear, and anything between them. */
function Glass() {
  const chosen = () => seen(wornBy(scope()))
  const now = () => chosen() ?? (look().solid ? 0 : Number(valuesOf(scope())['see-through']) || 0)
  const percent = () => Math.round(now() * 100)
  const set = (to: Worn['glass'], words: string) => changeLook(scope(), { glass: to }, `Glass: ${words}`)
  const pick = (v: string) => (v === 'theme' ? set(null, "the theme's") : now() !== { solid: 0, frosted: FROSTED, clear: CLEAR }[v] || chosen() === null ? set(v as Worn['glass'], v) : undefined)
  return (
    <Line id="appearance.glass" name="Glass" help={look().solid ? 'Windows has see-through effects off, or battery saver is on, so everything is solid now.' : "How much of what's behind shows through. Words stay readable."}>
      <span class="glass">
        <Seg label="Glass" items={GLASS} value={chosen() === null ? 'theme' : glassOf(now())} onChange={(v) => void pick(v)} />
        <Slider label="How see-through" min={0} max={95} value={percent()} words={(n) => `${n}%`} onMove={(n) => setHolding(n === null ? null : n / 100)} onSave={(n) => void set(glassAt(n / 100), n ? `${n}% see-through` : 'solid')} />
      </span>
      <Show when={look().solid}><button class="btn" onClick={() => void api.open('ms-settings:colors')}>Windows' settings</button></Show>
    </Line>
  )
}

/** The three parts whose style is chosen by itself: what it is, and where. */
const STYLES: Partial<Record<PartId, () => { is: string; id: string }>> = {
  menu: () => ({ is: look().menu ? styleCalled(look().menu!) : '', id: 'appearance.menu' }),
  start: () => ({ is: START_STYLES.find(([s]) => s === look().start)?.[1] ?? '', id: 'appearance.start' }),
  switcher: () => ({ is: look().switcher ? styleName(look().switcher!) : '', id: 'appearance.switcher' }),
}

export function LooksHero() {
  onMount(() => { if (!picture()) void readWallpaper() })
  // The next time, it starts with everything again.
  onCleanup(() => setScope('all'))
  const worn = createMemo(() => wornBy(scope()))
  /** How much of the look the colours change can be said. */
  const amount = () => !['theme', 'cover'].includes(sourceOf(worn()))
  const style = () => (scope() === 'all' ? undefined : STYLES[scope() as PartId]?.())
  const Piece = (props: { id: PartId }) => (
    <button class={`piece p-${props.id}`} classList={{ sel: scope() === props.id }} tabindex="-1" aria-hidden="true" title={partCalled(props.id).name} onClick={() => setScope(props.id)}>{DRAWN[props.id]()}</button>
  )
  return (
    <>
      <div class="map looks-map">
        <button class="piece p-wall" tabindex="-1" aria-hidden="true" title="Everything" onClick={() => setScope('all')}><Backdrop /></button>
        <For each={PARTS}>{(p) => <Piece id={p.id} />}</For>
      </div>
      <div class="scope" data-id="look.parts">
        <span id="scope-says">Change the look of</span>
        <div class="seg" role="group" aria-labelledby="scope-says">
          <For each={[{ id: 'all', name: 'Everything' } as const, ...PARTS]}>
            {(p) => (
              <button class={scope() === p.id ? 'on' : ''} aria-pressed={scope() === p.id} onClick={() => setScope(p.id)}>
                <Show when={p.id !== 'all' && ownOf(p.id as PartId)}><i class="has-own" role="img" aria-label="Has a look of its own" title="Has a look of its own" style={{ background: valuesOf(p.id).signal, 'border-color': valuesOf(p.id).panel }} /></Show>
                {p.name}
              </button>
            )}
          </For>
        </div>
      </div>
      <div class="box looks">
        <Show when={look().plain}><div class="line"><div class="says"><div class="name">Plain look is on</div><div class="help">Everything is plain Graphite until you choose something here.</div></div></div></Show>
        <Now />
        <Line id={`appearance.colour look.match ${amount() ? '' : 'appearance.colour_all'}`} name="Colours">
          <span class="colour">
            <Show when={picked(worn())}>{(c) => <input ref={follows(() => c().toLowerCase())} type="color" aria-label="The colour" value={c().toLowerCase()} onChange={(e) => void changeLook(scope(), coloured(scope() !== 'all', worn(), e.currentTarget.value.toUpperCase()), `Colours: ${e.currentTarget.value.toUpperCase()}`)} />}</Show>
            <Seg label="Colours" items={SOURCES} value={sourceOf(worn())} onChange={(v) => v !== sourceOf(worn()) && void colourFrom(scope(), v)} />
          </span>
        </Line>
        <Show when={amount()}>
          <Line id="appearance.colour_all" name="How much of it">
            <Seg label="How much of it" items={[{ value: 'all', label: 'Everything' }, { value: 'accent', label: 'Only the highlights' }]} value={worn().colour_all ? 'all' : 'accent'} onChange={(v) => void changeLook(scope(), { colour_all: v === 'all' }, `Colours change ${v === 'all' ? 'everything' : 'only the highlights'}`)} />
          </Line>
        </Show>
        <Glass />
        <Light />
        <Line id="appearance.font" name="Font"><FontFor of={scope()} /></Line>
        <Show when={style()}>
          {(s) => (
            <Line name="Style" help={s().is ? `${s().is}, in every theme.` : 'The one its theme comes with.'}>
              <button class="btn" onClick={() => void go({ page: partCalled(scope()).page, id: s().id })}>Change its style</button>
            </Line>
          )}
        </Show>
      </div>
    </>
  )
}
