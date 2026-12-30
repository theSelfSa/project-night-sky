// A small desktop in the theme's colours: the wallpaper, and the pieces that
// stand on it as they are now. Still, and drawn with nothing but boxes.
import { For, Show, createMemo, createSignal, onCleanup, onMount, type JSX } from 'solid-js'
import { get } from '../store'
import { bodyOf, deskOf } from '../minidesk'
import { dressOf } from '../own'
import { picture } from '../wallnow'
import { follow, here, kindOf } from '../widgets/live'

const Land = () => (
  <>
    <rect class="sky-1" width="640" height="400" />
    <path class="sky-2" d="M0 150 640 90v310H0z" />
    <circle class="sun" cx="470" cy="150" r="46" />
    <path class="hill-1" d="M0 268 90 214l58 36 88-86 70 64 66-34 92 70 78-40 98 54v172H0z" />
    <path class="hill-2" d="M0 318 76 276l84 30 96-50 90 60 94-36 86 44 114-34v110H0z" />
    <path class="hill-3" d="M0 366l120-34 110 28 130-40 120 38 160-30v72H0z" />
  </>
)
/** Hills in the theme's own colours, where the wallpaper's picture isn't at hand. */
const Hills = () => (
  <svg class="hills" aria-hidden="true" viewBox="0 0 640 400" preserveAspectRatio="xMidYMid slice"><Land /></svg>
)
export const Backdrop = () => <Show when={picture()} fallback={<Hills />}><img class="hills" src={picture()} alt="" /></Show>

export const Scene = (props: { class?: string; children?: JSX.Element }) => (
  <div class={`scene ${props.class ?? ''}`} aria-hidden="true"><Backdrop />{props.children}</div>
)

const TILES = [1, 2, 3, 4, 5, 6]
/** The dock, its icons and its height in the sizes it has now. */
export function MiniDock(props: { scale?: number }) {
  const k = () => props.scale ?? 1
  const icon = () => (get('dock.icon') ?? 28) * k()
  const cell = () => (get('dock.cell') ?? 46) * k()
  return (
    <div class="mini-dock" style={{ ...dressOf('dock'), height: `${(get('dock.height') ?? 50) * k()}px`, 'border-radius': `${Math.min(14, (get('dock.height') ?? 50) * 0.28) * k()}px`, padding: `0 ${8 * k()}px` }}>
      <For each={TILES}>{(n) => <span class="slot-app" style={{ width: `${cell()}px` }}><i class={`app-${n}`} style={{ width: `${icon()}px`, height: `${icon()}px`, 'border-radius': `${icon() * 0.26}px` }} /><Show when={n < 3}><b /></Show></span>}</For>
    </div>
  )
}

/** The time, said again each minute while it's on screen. */
export function useClock() {
  const [now, setNow] = createSignal(new Date())
  let timer: number | undefined
  const next = () => { timer = window.setTimeout(() => { setNow(new Date()); next() }, 60_000 - (Date.now() % 60_000)) }
  onMount(next)
  onCleanup(() => clearTimeout(timer))
  // The digits alone: there's no room for more on so small a clock.
  const hour12 = () => (get('desk.hours') === '12' ? true : get('desk.hours') === '24' ? false : undefined)
  return { time: () => now().toLocaleTimeString([], { hour: 'numeric', minute: '2-digit', hour12: hour12() }).replace(/\s*[ap]\.?m\.?/i, ''), day: () => now().toLocaleDateString([], { weekday: 'long', day: 'numeric' }) }
}

export function MiniIsland(props: { scale?: number }) {
  const size = () => Math.min(1.5, Math.max(0.6, (get('island.size') ?? 100) / 100))
  return <div class="mini-pill" style={{ ...dressOf('island'), zoom: (props.scale ?? 1) * size() }}><span class="bars"><i /><i /><i /><i /></span>Night drive</div>
}

/** The kinds of widget on the desktop, a few words of each. */
export function MiniWidgets() {
  onCleanup(follow())
  const clock = useClock()
  const SAID: Record<string, () => [string, string]> = {
    Clock: () => [clock.time(), clock.day()],
    Date: () => [clock.day(), ''],
    Weather: () => ['14° Clear', 'Rain after 21:00'],
    'Your day': () => ['Review', 'Tomorrow, 11:00'],
    Music: () => ['Night drive', 'Now playing'],
  }
  const groups = () => {
    const there = new Set(here()?.widgets.map((w) => kindOf(w.kind)?.group ?? ''))
    const known = Object.keys(SAID).filter((g) => there.has(g) && !(g === 'Date' && there.has('Clock')))
    return known.length ? known.slice(0, 3) : ['Clock', 'Weather']
  }
  return (
    <div class="mini-widgets">
      <For each={groups()}>{(g) => <div class="w"><b classList={{ big: g === 'Clock' }}>{SAID[g]()[0]}</b><small>{SAID[g]()[1]}</small></div>}</For>
    </div>
  )
}

export const MiniWindow = (props: { class?: string; lines?: number[] }) => (
  <div class={`mini-window ${props.class ?? ''}`}>
    <div class="top"><i /><i /></div>
    <div class="body"><For each={props.lines ?? [70, 92, 84, 46]}>{(w) => <span style={{ width: `${w}%` }} />}</For></div>
  </div>
)

export const MiniStart = () => (
  <div class="mini-start" style={dressOf('start')}><span class="find" /><For each={[...TILES, ...TILES].slice(0, 8)}>{(n) => <i class={`app-${n}`} />}</For></div>
)

const SPOKES = [0, 1, 2, 3, 4, 5, 6, 7]
/** A wheel, open, with one of its eight pointed at. */
export const MiniWheel = () => (
  <svg class="mini-wheel" style={dressOf('wheel')} viewBox="-100 -100 200 200" aria-hidden="true">
    <circle class="disc" r="97" />
    <For each={SPOKES}>{(n) => <circle classList={{ hot: n === 2 }} cx={68 * Math.sin((n * Math.PI) / 4)} cy={-68 * Math.cos((n * Math.PI) / 4)} r="19" />}</For>
    <circle class="hub" r="32" />
    <path d="M-12-5H12M-8 6H8" />
  </svg>
)

/** Alt+Tab: windows one behind the other, the front one chosen. */
export const MiniSwitcher = () => (
  <div class="mini-switch" style={dressOf('switcher')}><MiniWindow lines={[80, 60]} /><MiniWindow lines={[70, 90]} /><MiniWindow class="front" lines={[76, 92, 54]} /></div>
)

/** The same small desktop in another theme: its colours, its shapes and its
 * lettering, from the theme's own values. One still drawing for each card. */
export function MiniDesk(props: { values?: Record<string, string> }) {
  return (
    <Show when={props.values}>
      {(values) => {
        const d = createMemo(() => deskOf(values()))
        return (
          <svg class="mini-desk" aria-hidden="true" viewBox="0 0 260 200" preserveAspectRatio="xMidYMid slice" style={{ '--void': d().body, '--signal': d().signal, '--warm': d().accent, 'font-family': d().ui }}>
            <g transform="translate(-30) scale(.5)"><Land /></g>
            <text x="19" y="60" font-size="22.5" font-family={d().clock} fill={d().onWall}>10:42</text>
            <text x="20" y="73" font-size="8" fill={d().onWall}>Tuesday 14</text>
            <rect x="98" y="38" width="146" height="112" rx="5" fill={d().body} stroke={d().line} stroke-width={d().outline} />
            <circle cx="108" cy="47" r="2.6" fill={d().signal} /><circle cx="117" cy="47" r="2.6" fill={d().line} />
            <path d="M98 56h146" stroke={d().line} stroke-width=".7" />
            <text x="108" y="77" font-size="15" font-family={d().display} fill={d().ink}>Today</text>
            <path d="M108 88h92M108 97h112" stroke={d().soft} stroke-width="3" />
            <rect x="106" y="106" width="130" height="16" rx="3" fill={d().signal} /><path d="M112 114h54" stroke={d().onSignal} stroke-width="3" />
            <path d="M108 131h78" stroke={d().dim} stroke-width="3" /><rect x="212" y="127" width="22" height="9" rx="3" fill={d().accent} />
            <g transform={`translate(80 ${d().island === 'clamp' || d().island === 'vee' ? 0 : 5})`}>
              <path d={bodyOf(d().island, 100, 19)} fill={d().islandBody} stroke={d().line} stroke-width={d().outline} />
              <Show when={d().island === 'elbow'}><path d="M9.5 0A9.5 9.5 0 0 0 9.5 19H14V0z" fill={d().accent} /></Show>
              <path d="M22 7v5M25.5 5v9M29 6.500v6" stroke={d().signal} stroke-width="1.8" />
              <text x="36" y="12.3" font-size="8" fill={d().ink}>Night drive</text>
            </g>
            <g transform={`translate(48 ${d().dock === 'clamp' || d().dock === 'vee' ? 200 : 196}) scale(1 -1)`}>
              <path d={bodyOf(d().dock, 164, 26)} fill={d().dockBody} stroke={d().dockBorder} stroke-width={d().outline} />
              <Show when={d().dock === 'elbow'}><path d="M13 0A13 13 0 0 0 13 26H19V0z" fill={d().accent} /></Show>
              <For each={TILES}>{(n, i) => <><rect class={`tile-${n}`} x={26 + i() * 20.5} y="8" width="13" height="13" rx="3.5" /><Show when={n < 3}><path d={`M${29 + i() * 20.5} 4h7`} stroke={d().open} stroke-width="1.8" /></Show></>}</For>
            </g>
          </svg>
        )
      }}
    </Show>
  )
}
