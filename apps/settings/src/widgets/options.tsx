// Every option a widget has, in six parts. The same for one widget and for all
// of them, in the editor's side panel and on the settings page.
import { For, Match, Show, Switch, createSignal, type JSX } from 'solid-js'
import { api, type Launcher } from '../api'
import { Select, say } from '../components/ui'
import { Sheet } from '../components/Sheet'
import { act, actSaid, chosen, here, hold, kindOf, kinds, list, type Kind, type Screen, type Widget } from './live'
import { Colour, Field, Side, Slide, Typed, Words, type Bag } from './fields'
import { Shot } from './Shot'

/** The options that make a widget's background, as Project Night Sky groups them. */
const PANEL = ['back', 'strength', 'blur', 'fill', 'fill2', 'angle', 'picture', 'corner_size', 'corners', 'corner', 'border', 'border_width', 'border_colour', 'shadow', 'shadow_soft', 'shadow_far', 'pad_x', 'pad_y']
export const PARTS: Record<string, string> = { look: 'Look', text: 'Text', panel: 'Panel', place: 'Place', content: 'Content', action: 'Action' }

/** One widget's options, or the ones all widgets share. `where`: every screen
 * they're set on. */
export function bagOf(one: () => Widget | undefined, where: () => Screen[]): Bag {
  const each = (what: (id: number | null) => Parameters<typeof act>[0], how: (d: Parameters<typeof act>[0], screen: string) => unknown) => {
    for (const s of where()) void how(what(one()?.id ?? null), s.screen)
  }
  const mine = () => (one() ? one()!.own : where()[0]?.shared ?? {})
  return {
    get id() { return one()?.id ?? null },
    has: (k) => (k === 'panel' ? PANEL.some((p) => mine()[p] !== undefined) : mine()[k] !== undefined),
    now: (k) => {
      const o = one()
      const v = o?.own[k] ?? where()[0]?.shared[k] ?? kinds()?.defaults[k]
      // A panel that says nothing else is glass.
      return k === 'back' && v === 'auto' && o && kindOf(o.kind)?.panel ? 'glass' : v
    },
    set: (key, value) => each((id) => ({ do: 'set', id, key, value }), act),
    slide: (key, value) => each((id) => ({ do: 'set', id, key, value }), hold),
    reset: (key) => each((id) => ({ do: 'reset', id, key }), act),
    act: (what) => each((id) => ({ ...what, id }), act),
  }
}

/** The parts something has. */
export function partsOf(k: Kind | undefined, all: boolean): string[] {
  if (all) return ['look', 'text', 'panel', 'place', 'content']
  if (k?.panel) return ['look', 'panel', 'place']
  return ['look', 'text', 'panel', 'place', ...(k?.has.length ? ['content'] : []), 'action']
}

type Props = { one: Widget | undefined; bag: Bag; screen: Screen }

export function Options(props: Props & { part: string }) {
  return (
    <Switch>
      <Match when={props.part === 'look'}><Look {...props} /></Match>
      <Match when={props.part === 'text'}><Text {...props} /></Match>
      <Match when={props.part === 'panel'}><Panel {...props} /></Match>
      <Match when={props.part === 'place'}><Place {...props} /></Match>
      <Match when={props.part === 'content'}><Content {...props} /></Match>
      <Match when={props.part === 'action'}><Action {...props} /></Match>
    </Switch>
  )
}

const n = (v: unknown) => Number(v ?? 0)

function Look(props: Props) {
  const b = props.bag
  const kind = () => kindOf(props.one?.kind ?? '')
  const alike = () => kinds()!.kinds.filter((k) => !k.panel && k.group === kind()?.group)
  const number = (k: string) => <Slide k={k} value={n(b.now(k))} bag={b} />
  const panel = () => !!kind()?.panel
  return (
    <>
      <Show when={props.one} keyed={false} fallback={number('size')}>
        <Show when={!panel()} fallback={<><Slide k="width" value={n(b.now('width'))} bag={b} most={props.screen.size[0] / props.one!.zoom - 12} /><Slide k="height" value={n(b.now('height'))} bag={b} most={props.screen.size[1] / props.one!.zoom - 12} /></>}>
          <Field label={kind()?.styles ? 'Style' : 'Change to'}>
            <Words options={alike().map((k) => [k.id, k.name])} value={props.one!.kind} onChange={(to) => void act({ do: 'kind', id: props.one!.id, kind: to }, props.screen.screen)} />
          </Field>
          <Slide k="zoom" value={props.one!.zoom} own={{ do: 'zoom', id: props.one!.id }} screen={props.screen.screen} onDone={(zoom) => void act({ do: 'zoom', id: props.one!.id, zoom }, props.screen.screen)} />
        </Show>
      </Show>
      <Show when={!panel()}>
        <Colour label="Text" k="ink" bag={b} words={[['auto', 'Automatic'], ['light', 'Light', '#f7f4fb'], ['dark', 'Dark', '#1a1622']]} start={props.one?.ink ?? props.screen.widgets[0]?.ink} />
        <Show when={!props.one || kind()?.hot} fallback={<p class="wg-note">This style has no highlighted part.</p>}>
          <Colour label="Highlight" k="hot" bag={b} words={[['auto', 'Automatic'], ['text', 'Same as text']]} swatches={props.screen.swatches} start={props.one?.hot ?? props.screen.widgets[0]?.hot} />
          <Show when={!props.screen.swatches.length}><p class="wg-note">This wallpaper has no strong colours, so automatic uses the text colour.</p></Show>
        </Show>
      </Show>
      {number('clear')}
      <Show when={props.one} fallback={<p class="wg-note">These are for every widget. One you changed yourself keeps its own choice.</p>}>{number('tilt')}</Show>
      <Show when={panel()}>
        <button class="btn" disabled={!props.one!.carries} onClick={() => void act({ do: 'fit', id: props.one!.id }, props.screen.screen)}>Fit it around what's on it</button>
        <p class="wg-note">Put widgets on this panel and they move with it. Drag a corner on the desktop to change its shape.</p>
      </Show>
    </>
  )
}

const LINES: Record<string, string> = { left: 'M4 6h16M4 12h9M4 18h13', centre: 'M4 6h16M7.5 12h9M5.5 18h13', right: 'M4 6h16M11 12h9M7 18h13' }
const Lines = (props: { at: string }) => <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" aria-hidden="true"><path d={LINES[props.at]} /></svg>

function Text(props: Props) {
  const b = props.bag
  const font = () => String(b.now('font') ?? '')
  const face = () => kinds()!.faces.find((f) => f.name === font())
  // The person's own files first: they put them there to be used.
  const more = () => [...new Set([...(list()?.fonts ?? []), ...kinds()!.fonts])]
  return (
    <>
      <Field label="Typeface" k="font" bag={b}>
        <div class="wg-tiles three">
          <For each={kinds()!.faces}>{(f) => (
            <button class="wg-tile" classList={{ on: font() === f.name }} aria-pressed={font() === f.name} onClick={() => b.set('font', f.name)}>
              <Shot of={{ of: 'face', name: f.name, id: props.one?.id }} shape={1.6} depends={`${props.one?.kind} ${b.now('weight')} ${b.now('ink')} ${b.now('hot')} ${b.now('back')}`} />{f.name}
            </button>
          )}</For>
        </div>
        <Select label="Another font on this PC" value={font().startsWith('pc:') ? font().slice(3) : ''} onChange={(v) => (v ? b.set('font', `pc:${v}`) : b.reset('font'))}>
          <option value="">Another font on this PC</option>
          <For each={more()}>{(f) => <option value={f}>{f}</option>}</For>
        </Select>
      </Field>
      <Slide k="weight" value={n(b.now('weight')) || face()?.weight || 400} bag={b} />
      <Slide k="spacing" value={n(b.now('spacing'))} bag={b} />
      <Show when={props.one}>
        <Field label="Lines up" k="align" bag={b}><Side label="Lines up" value={props.one!.side} options={[['left', <Lines at="left" />, 'Left'], ['centre', <Lines at="centre" />, 'Centre'], ['right', <Lines at="right" />, 'Right']]} onChange={(v) => b.set('align', v)} /></Field>
      </Show>
      <Field label="Capital letters" k="caps" bag={b}><Side label="Capital letters" value={!!b.now('caps')} options={[[false, 'As written'], [true, 'All capitals']]} onChange={(v) => b.set('caps', v)} /></Field>
      <Field label="Text effect" k="effect" bag={b}><Words options={[['auto', 'Automatic'], ['none', 'None'], ['shadow', 'Shadow'], ['outline', 'Outline'], ['glow', 'Glow']]} value={b.now('effect')} onChange={(v) => b.set('effect', v)} /></Field>
    </>
  )
}

// What's folded open stays so while the window is there.
const [opened, setOpened] = createSignal<string[]>(['Background'])
function Fold(props: { name: string; says: string; children: JSX.Element }) {
  const open = () => opened().includes(props.name)
  return (
    <div class="wg-fold" classList={{ open: open() }}>
      <button aria-expanded={open()} onClick={() => setOpened(open() ? opened().filter((o) => o !== props.name) : [...opened(), props.name])}><span>{props.name}</span><small>{props.says}</small></button>
      <Show when={open()}><div class="in">{props.children}</div></Show>
    </div>
  )
}

const BACKS: [string, string][] = [['auto', 'Automatic'], ['none', 'Nothing'], ['shade', 'Soft shade'], ['glass', 'Glass'], ['solid', 'Colour'], ['two', 'Two colours'], ['picture', 'Picture']]
const EDGES: [string, string][] = [['none', 'None'], ['line', 'Line'], ['dash', 'Dashes'], ['light', 'Light edge'], ['corners', 'Corners only'], ['side', 'One side']]
const SHAPES: [string, string][] = [['round', 'Round'], ['cut', 'Cut'], ['scoop', 'Scooped']]
const wordOf = (of: [string, string][], v: unknown) => of.find(([k]) => k === v)?.[1] ?? ''
const alike = (a: unknown, b: unknown) => JSON.stringify(a ?? null) === JSON.stringify(b ?? null)

function Panel(props: Props) {
  const b = props.bag
  const back = () => String(b.now('back'))
  const filled = () => ['solid', 'two', 'glass', 'picture'].includes(back())
  const boxed = () => filled() || b.now('border') !== 'none'
  const corners = () => b.now('corners') as number[] | null | undefined
  const worn = (own: Record<string, unknown>) => PANEL.every((k) => alike(b.now(k) === 'glass' && k === 'back' && own.back === undefined ? 'auto' : b.now(k), own[k] ?? kinds()!.defaults[k]))
  const number = (k: string) => <Slide k={k} value={n(b.now(k))} bag={b} />
  const choose = async () => {
    const path = await api.pickPath(false).catch(() => null)
    if (!path) return
    if (!/\.(jpe?g|png|bmp|gif|tiff?|webp|jfif|heic)$/i.test(path)) return say('Pick a picture: JPG, PNG, BMP, GIF, TIFF or WebP', true)
    // The picture itself, before any colour is laid over it.
    if (!b.has('strength')) b.slide('strength', 0.2)
    b.set('picture', path)
  }
  // Told once for what the tiles are drawn with: the widget as it is, less its background.
  const drawn = () => JSON.stringify([props.one?.kind, Object.entries(props.one?.own ?? {}).filter(([k]) => !PANEL.includes(k))])
  return (
    <>
      <Field label="Ready-made" k="panel" bag={b}>
        <div class="wg-tiles three">
          <For each={kinds()!.presets}>{(p) => (
            <button class="wg-tile" classList={{ on: worn(p.own) }} aria-pressed={worn(p.own)} onClick={() => b.act({ do: 'preset', name: p.name })}>
              <Shot of={{ of: 'preset', name: p.name, id: props.one?.id }} shape={1.6} depends={drawn()} />{p.name}
            </button>
          )}</For>
        </div>
      </Field>
      <Fold name="Background" says={wordOf(BACKS, back())}>
        <Field label="Filled with" k="back" bag={b}><Words options={BACKS} value={back()} onChange={(v) => b.set('back', v)} /></Field>
        <Show when={back() === 'picture'}><button class="btn" onClick={choose}>{b.now('picture') ? 'Choose another picture' : 'Choose a picture'}</button></Show>
        <Show when={back() === 'glass'}>
          {number('blur')}
          <Show when={props.screen.moves}><p class="wg-note">This wallpaper moves. The glass shows a still picture of it, and doesn't move with it.</p></Show>
        </Show>
        <Show when={filled()}><Colour label={back() === 'two' ? 'First colour' : back() === 'solid' ? 'Colour' : 'Tint'} k="fill" bag={b} start={props.one?.shade} /></Show>
        <Show when={back() === 'two'}><Colour label="Second colour" k="fill2" bag={b} start={props.one?.hot} />{number('angle')}</Show>
        <Show when={filled() || back() === 'shade'}>{number('strength')}</Show>
      </Fold>
      <Show when={boxed()}>
        <Fold name="Corners" says={corners() ? 'Each its own' : n(b.now('corner_size')) ? `${wordOf(SHAPES, b.now('corner'))}, ${Math.round(n(b.now('corner_size')))} px` : 'Square'}>
          <Field label="Shape" k="corner" bag={b}><Side label="Shape" value={b.now('corner')} options={SHAPES} onChange={(v) => b.set('corner', v)} /></Field>
          <Show when={corners()} fallback={number('corner_size')}>
            <div class="wg-two">
              <For each={[0, 1, 3, 2]}>{(i) => <label class="wg-small"><span>{['Top left', 'Top right', 'Bottom right', 'Bottom left'][i]}</span><Num value={corners()![i]} least={0} most={200} onSave={(v) => b.set('corners', corners()!.map((c, at) => (at === i ? v : c)))} /></label>}</For>
            </div>
          </Show>
          <button class="btn" aria-pressed={!!corners()} onClick={() => { const c = corners(); if (c) { b.slide('corner_size', Math.max(...c)); b.set('corners', null) } else b.set('corners', Array(4).fill(Math.round(n(b.now('corner_size'))))) }}>{corners() ? 'All corners the same' : 'Set each corner on its own'}</button>
        </Fold>
      </Show>
      <Fold name="Border" says={wordOf(EDGES, b.now('border'))}>
        <Words options={EDGES} value={b.now('border')} onChange={(v) => b.set('border', v)} />
        <Show when={b.now('border') !== 'none'}>
          {number('border_width')}
          <Colour label="Colour" k="border_colour" bag={b} words={[['auto', 'Automatic'], ['hot', 'Highlight']]} start={props.one?.hot} />
        </Show>
      </Fold>
      <Show when={filled()}>
        <Fold name="Shadow" says={n(b.now('shadow')) ? `${Math.round(n(b.now('shadow')) * 100)}%` : 'None'}>
          {number('shadow')}
          <Show when={n(b.now('shadow'))}>{number('shadow_soft')}{number('shadow_far')}</Show>
        </Fold>
      </Show>
      <Show when={boxed() && !(props.one && kindOf(props.one.kind)?.panel)}>
        <Fold name="Space inside" says={`${Math.round(n(b.now('pad_x')) * 24)} × ${Math.round(n(b.now('pad_y')) * 24)} px`}>{number('pad_x')}{number('pad_y')}</Fold>
      </Show>
    </>
  )
}

/** A whole number in a box; one that isn't is put back. */
function Num(props: { value: number; least: number; most: number; disabled?: boolean; onSave: (v: number) => void }) {
  return (
    <input class="field" type="number" min={props.least} max={props.most} disabled={props.disabled} value={Math.round(props.value)} onChange={(e) => {
      const v = parseFloat(e.currentTarget.value)
      if (Number.isFinite(v)) props.onSave(Math.min(props.most, Math.max(props.least, v)))
      e.currentTarget.value = String(Math.round(props.value))
    }} />
  )
}

function Place(props: Props) {
  const b = props.bag
  const to = (d: Parameters<typeof act>[0]) => void act(d, props.screen.screen)
  return (
    <Show when={props.one} fallback={<AllPlaces {...props} />}>
      {(one) => {
        const at = (i: number) => {
          const [w, h] = props.screen.size
          const m = n(props.screen.shared.margin ?? kinds()!.defaults.margin)
          const [x, y, ww, hh] = one().rect
          const col = [m, (w - ww) / 2, w - m - ww][i % 3]
          const row = [m, (h - hh) / 2, h - m - hh][Math.floor(i / 3)]
          return Math.abs(x - col) < 3 && Math.abs(y - row) < 3
        }
        const id = () => one().id
        return (
          <>
            <Field label="Position"><Side label="Position" value={one().auto} disabled={one().locked} options={[[true, 'Automatic'], [false, 'Where I put it']]} onChange={(on) => to({ do: 'auto', id: id(), on })} /></Field>
            <div class="wg-placing">
              <div class="wg-nine" role="group" aria-label="Place on the screen">
                <For each={[0, 1, 2, 3, 4, 5, 6, 7, 8]}>{(i) => <button disabled={one().locked} aria-pressed={at(i)} classList={{ on: at(i) }} aria-label={`${['Top', 'Middle', 'Bottom'][Math.floor(i / 3)]} ${['left', 'centre', 'right'][i % 3]}`} onClick={() => to({ do: 'spot', id: id(), col: i % 3, row: Math.floor(i / 3) })} />}</For>
              </div>
              <div class="wg-from">
                <label class="wg-small"><span>From left</span><Num value={one().rect[0]} least={0} most={props.screen.size[0]} disabled={one().locked} onSave={(x) => to({ do: 'at', id: id(), x, y: null })} /></label>
                <label class="wg-small"><span>From top</span><Num value={one().rect[1]} least={0} most={props.screen.size[1]} disabled={one().locked} onSave={(y) => to({ do: 'at', id: id(), x: null, y })} /></label>
              </div>
            </div>
            <Field label="Layer">
              <Side label="Layer" value={one().behind && props.screen.scenery} disabled={!props.screen.scenery} options={[[false, 'In front'], [true, 'Behind the scenery']]} onChange={(on) => to({ do: 'behind', id: id(), on })} />
              <Show when={!props.screen.scenery}><p class="wg-note">This wallpaper has no scenery to stand behind.</p></Show>
              <div class="wg-two"><button class="btn" onClick={() => to({ do: 'front', id: id(), on: true })}>Bring to front</button><button class="btn" onClick={() => to({ do: 'front', id: id(), on: false })}>Send to back</button></div>
            </Field>
            <Show when={one().locked}><p class="wg-note">Locked, so it can't be moved by accident. The lock above frees it.</p></Show>
          </>
        )
      }}
    </Show>
  )
  function AllPlaces(p: Props) {
    return (
      <>
        <Slide k="margin" value={n(b.now('margin'))} bag={b} />
        <Slide k="gap" value={n(b.now('gap'))} bag={b} />
        <Field label="Line up while dragging" k="snap" bag={b}><Side label="Line up while dragging" value={!!b.now('snap')} options={[[true, 'On'], [false, 'Off']]} onChange={(v) => b.set('snap', v)} /></Field>
        <button class="btn" disabled={!p.screen.widgets.length} onClick={() => void actSaid({ do: 'arrange' }, 'Arranged', p.screen.screen)}>Arrange everything automatically</button>
        <p class="wg-note">When the wallpaper changes, automatic widgets find the best place again. Ones you moved yourself stay where you put them.</p>
      </>
    )
  }
}

/** Next New Year's Day, until a day is chosen. */
const newYear = () => `${new Date().getFullYear() + 1}-01-01`
const DATES: [string, Intl.DateTimeFormatOptions][] = [['full', { weekday: 'long', day: 'numeric', month: 'long' }], ['month', { day: 'numeric', month: 'long' }], ['short', { weekday: 'short', day: 'numeric', month: 'short' }], ['numbers', { day: '2-digit', month: '2-digit', year: 'numeric' }]]

function Content(props: Props) {
  const b = props.bag
  const has = (k: string) => (props.one ? kindOf(props.one.kind)?.has.includes(k) : ['hours', 'seconds', 'date', 'degrees', 'week'].includes(k))
  const pick = (k: string, label: string, options: [any, string][]) => <Show when={has(k)}><Field label={label} k={k} bag={b}><Side label={label} value={b.now(k)} options={options} onChange={(v) => b.set(k, v)} /></Field></Show>
  const typed = (k: string, label: string, most: number, rows?: number) => <Show when={has(k)}><Field label={label} k={k} bag={b}><Typed label={label} most={most} rows={rows} value={String(b.now(k) ?? '')} onType={(t) => b.slide(k, t)} onSave={(t) => b.set(k, t)} /></Field></Show>
  const todo = () => (b.now('list') ?? []) as [string, boolean][]
  /** Each line, with the tick it had. */
  const lines = (text: string) => text.split('\n').filter((t) => t.trim()).slice(0, 12).map((t) => [t.slice(0, 60), todo().find(([was]) => was === t)?.[1] ?? false])
  const parts = () => (b.now('parts') ?? []) as string[]
  const all = () => kinds()!.defaults.parts as string[]
  const near = (k: string, of: number[]) => of.reduce((a, c) => (Math.abs(c - n(b.now(k))) < Math.abs(a - n(b.now(k))) ? c : a))
  return (
    <>
      {pick('hours', 'Clock', [['auto', 'As Windows'], ['24', '24 hour'], ['12', '12 hour']])}
      {pick('seconds', 'Seconds', [[false, 'Off'], [true, 'On']])}
      <Show when={has('date')}>
        <Field label="Date" k="date" bag={b}>
          <Select label="Date" value={b.now('date')} onChange={(v) => b.set('date', v)}><For each={DATES}>{([v, f]) => <option value={v}>{new Date().toLocaleDateString([], f)}</option>}</For></Select>
        </Field>
      </Show>
      {pick('degrees', 'Temperature', [['c', 'Celsius'], ['f', 'Fahrenheit']])}
      {pick('week', 'Week starts on', [['auto', 'As Windows'], ['monday', 'Monday'], ['sunday', 'Sunday']])}
      <Show when={has('detail')}><Field label="Detail" k="detail" bag={b}><Side label="Detail" value={near('detail', [0.5, 1, 1.6])} options={[[0.5, 'Few'], [1, 'Normal'], [1.6, 'Many']]} onChange={(v) => b.set('detail', v)} /></Field></Show>
      <Show when={has('lively')}><Field label="Movement" k="lively" bag={b}><Side label="Movement" value={near('lively', [0.6, 1, 1.35])} options={[[0.6, 'Calm'], [1, 'Normal'], [1.35, 'Lively']]} onChange={(v) => b.set('lively', v)} /></Field></Show>
      {pick('rows', 'Meetings shown', [[1, '1'], [2, '2'], [3, '3']])}
      <Show when={has('list')}><Field label="Your list, one on each line" k="list" bag={b}><Typed label="Your list" rows={6} most={800} value={todo().map(([t]) => t).join('\n')} onType={(t) => b.slide('list', lines(t))} onSave={(t) => b.set('list', lines(t))} /></Field></Show>
      {typed('note', 'Note', 400, 5)}
      {typed('words', 'Your words', 400, 4)}
      {typed('day_name', 'Counting down to', 40)}
      <Show when={has('day')}><Field label="Date" k="day" bag={b}><Typed label="Date" type="date" most={10} value={String(b.now('day') || newYear())} onSave={(t) => b.set('day', t)} /></Field></Show>
      <Show when={has('parts')}>
        <Field label="Shown" k="parts" bag={b}>
          <div class="wg-words"><For each={all()}>{(p) => { const on = () => parts().includes(p); return <button class="wg-word" classList={{ on: on() }} aria-pressed={on()} disabled={on() && parts().length === 1} onClick={() => b.set('parts', all().filter((x) => (x === p ? !on() : parts().includes(x))))}>{p}</button> }}</For></div>
        </Field>
      </Show>
      <For each={['city1', 'city2', 'city3'].filter(has)}>{(k, i) => <Field label={`${['First', 'Second', 'Third'][i()]} city`} k={k} bag={b}><Select label="City" value={b.now(k)} onChange={(v) => b.set(k, v)}><For each={kinds()!.cities}>{(c) => <option value={c}>{c}</option>}</For></Select></Field>}</For>
    </>
  )
}

/** An installed app, found by typing. */
function PickApp(props: { onClose: () => void; onPick: (path: string) => void }) {
  const [apps, setApps] = createSignal<Launcher[] | null>(null)
  const [find, setFind] = createSignal('')
  api.installedApps().then(setApps).catch(() => setApps([]))
  const shown = () => (apps() ?? []).filter((a) => a.name.toLowerCase().includes(find().trim().toLowerCase())).slice(0, 200)
  const browse = async () => { const path = await api.pickPath(false).catch(() => null); if (path) props.onPick(path) }
  return (
    <Sheet label="Choose an app" onClose={props.onClose}>
      <header><div class="t">Choose an app</div></header>
      <div class="search"><input class="field" placeholder="Find an app" aria-label="Find an app" data-first value={find()} onInput={(e) => setFind(e.currentTarget.value)} /></div>
      <div class="list"><For each={shown()} fallback={<div class="empty-line">{apps() ? 'Nothing by that name.' : 'Looking…'}</div>}>{(a) => <button class="choice plain" onClick={() => props.onPick(a.path)}>{a.name}</button>}</For></div>
      <footer><button class="btn quiet" onClick={browse}>Find it on this PC</button><span class="gap" /><button class="btn quiet" onClick={props.onClose}>Close</button></footer>
    </Sheet>
  )
}

const CLICKS: [string, string][] = [['own', 'What the widget does itself'], ['app', 'Open an app'], ['web', 'Open a web page'], ['file', 'Open a file or folder'], ['music', 'Play or pause music']]
const last = (path: string) => path.split(/[\\/]/).filter(Boolean).pop()?.replace(/\.(exe|lnk)$/i, '') ?? path

function Action(props: Props) {
  const b = props.bag
  const [asking, setAsking] = createSignal(false)
  const to = () => String(b.now('to') ?? '')
  const click = () => String(b.now('click'))
  const pick = async (folder: boolean) => { const path = await api.pickPath(folder).catch(() => null); if (path) b.set('to', path) }
  const hour = (k: string, label: string) => <label class="wg-small"><span>{label}</span><Select label={label} value={Math.round(n(b.now(k)))} onChange={(v) => b.set(k, Number(v))}><For each={Array.from({ length: 24 }, (_, i) => i)}>{(i) => <option value={i}>{new Date(2000, 0, 1, i).toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' })}</option>}</For></Select></label>
  return (
    <>
      <Field label="When you click it" k="click" bag={b}>
        <Select label="When you click it" value={click()} onChange={(v) => { if (to()) b.slide('to', ''); b.set('click', v) }}><For each={CLICKS}>{([v, w]) => <option value={v}>{w}</option>}</For></Select>
        <Show when={click() === 'app'}><div class="wg-chosen"><span class="cut" title={to()}>{to() ? last(to()) : 'No app yet'}</span><button class="btn small" onClick={() => setAsking(true)}>{to() ? 'Another app' : 'Choose an app'}</button></div></Show>
        <Show when={click() === 'web'}><Typed label="Address" most={400} placeholder="example.com" value={to()} onSave={(t) => b.set('to', t.trim())} /></Show>
        <Show when={click() === 'file'}><div class="wg-chosen"><span class="cut" title={to()}>{to() ? last(to()) : 'Nothing yet'}</span><button class="btn small" onClick={() => void pick(false)}>A file</button><button class="btn small" onClick={() => void pick(true)}>A folder</button></div></Show>
      </Field>
      <Field label="While the pointer is over it" k="hover" bag={b}>
        <Side label="While the pointer is over it" value={b.now('hover')} options={[['none', 'Nothing'], ['fade', 'Fade out'], ['only', 'Appear']]} onChange={(v) => b.set('hover', v)} />
        <Show when={b.now('hover') === 'only'}><p class="wg-note">Hidden until the pointer is over it.</p></Show>
      </Field>
      <Field label="Shown" k="when" bag={b}>
        <Side label="Shown" value={b.now('when')} options={[['always', 'Always'], ['music', 'With music'], ['hours', 'At set hours']]} onChange={(v) => b.set('when', v)} />
        <Show when={b.now('when') === 'hours'}><div class="wg-two">{hour('from', 'From')}{hour('until', 'Until')}</div></Show>
      </Field>
      <Field label="Clicks go through to the desktop" k="through" bag={b}><Side label="Clicks go through to the desktop" value={!!b.now('through')} options={[[false, 'Off'], [true, 'On']]} onChange={(v) => b.set('through', v)} /></Field>
      <p class="wg-note">Widgets stay visible while you edit. Press Try it to see these work.</p>
      <Show when={asking()}><PickApp onClose={() => setAsking(false)} onPick={(path) => { setAsking(false); b.set('to', path) }} /></Show>
    </>
  )
}

/** Whether it can be read, in a line, with a way to put it right. */
export function State(props: { all: boolean }) {
  const s = () => here()
  const one = () => (props.all ? undefined : chosen())
  const kind = () => kindOf(one()?.kind ?? '')
  const fix = (id: number | null) => void act({ do: 'fix', id }, s()?.screen)
  type Said = { tone: 'good' | 'fair' | 'bad' | ''; says: string; label?: string; run?: () => void }
  const said = (): Said => {
    const o = one()
    if (!s()?.widgets.length) return { tone: '', says: 'The desktop is empty. Add a widget to begin.' }
    if (!o) {
      const bad = s()!.trouble.length
      return bad ? { tone: 'bad', says: bad === 1 ? 'One widget is hard to read' : `${bad} widgets are hard to read`, label: 'Fix', run: () => fix(null) } : { tone: 'good', says: 'Every widget is easy to read here' }
    }
    if (kind()?.panel) return { tone: '', says: o.carries ? (o.carries === 1 ? 'One widget is on this panel' : `${o.carries} widgets are on this panel`) : 'Nothing is on this panel yet. Drag widgets onto it.' }
    if (o.contrast < 2.3) return { tone: 'bad', says: 'Hard to read here', label: 'Make it readable', run: () => fix(o.id) }
    if (o.faint) return { tone: 'bad', says: 'The highlight is hard to see here', label: 'Fix', run: () => fix(o.id) }
    if (o.covers) return { tone: 'fair', says: `Covers the ${o.covers.toLowerCase()}`, label: o.locked ? undefined : 'Find a free place', run: () => void act({ do: 'auto', id: o.id, on: true }, s()!.screen) }
    return o.contrast < 3.6 ? { tone: 'fair', says: 'Readable here' } : { tone: 'good', says: 'Easy to read here' }
  }
  return (
    <div class={`wg-state ${said().tone}`} role="status">
      <Show when={said().tone}><i /></Show><span>{said().says}</span>
      <Show when={said().label}><button class="btn small" onClick={() => said().run!()}>{said().label}</button></Show>
    </div>
  )
}
