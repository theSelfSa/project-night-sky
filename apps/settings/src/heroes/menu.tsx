// The right-click menu at the top of its page and on Home: the menu's own
// picture where Project Night Sky can draw it, and a small drawing of the
// same shape where it can't.
import { For, Show, onMount, type JSX } from 'solid-js'
import { menuPictures, styleCalled, styleNow, tryMenu } from '../menu'
import { dressOf } from '../own'
import { get } from '../store'
import { picture, readWallpaper } from '../wallnow'
import { Scene } from './scene'

/** How wide the menu's pictures are for their height (island/menu/picture.rs). */
export const MENU_SHAPE = 0.94

// Its shape, as the menu has it (island/menu/ring.rs): eight options from
// just past the top round to the lower left, open towards the hand.
const STEP = 29.75
const FROM = -13
const TO = 225
const INNER = 57
const at = (r: number, d: number): [number, number] => {
  const a = (d * Math.PI) / 180
  return [r * Math.sin(a), -r * Math.cos(a)]
}
const outer = (d: number) => {
  const u = (d - FROM) / (TO - FROM)
  return 132 + 42 * Math.sin(Math.PI * u * (1.28 - 0.28 * u)) - (u > 0 ? 18 * u * u : 0)
}
const points = (list: [number, number][]) => list.map(([x, y]) => `${x.toFixed(1)},${y.toFixed(1)}`).join(' ')
const along = (r: (d: number) => number, from: number, to: number, parts = 4) => Array.from({ length: parts + 1 }, (_, i) => from + ((to - from) * i) / parts).map((d) => at(r(d), d))
const wedge = (i: number, gap = 1.4, out = 0) => {
  const [a, b] = [FROM + i * STEP + gap, FROM + (i + 1) * STEP - gap]
  return [...along((d) => outer(d) + out, a, b), ...along(() => INNER, a, b).reverse()]
}
const blade = (i: number, tip = 0) => {
  const [a, b] = [FROM + i * STEP + 1.4, FROM + (i + 1) * STEP - 1.4]
  return [at(outer(a) - 4, a), ...(tip ? [at(outer(b) + tip, b - 3)] : []), at(outer(b) + (tip ? -6 : 6), b), at(INNER, b), at(INNER, a)]
}
const hexagon = (x: number, y: number, r: number): [number, number][] => [0, 60, 120, 180, 240, 300].map((d) => { const [dx, dy] = at(r, d); return [x + dx, y + dy] })
const EIGHT = [0, 1, 2, 3, 4, 5, 6, 7]
const CHOSEN = 3
const OUT = [126, 97, 137, 101, 141, 101, 130, 86]

export function MenuDrawing(props: { style: string }) {
  const plate = (i: number): JSX.Element => {
    const mid = FROM + (i + 0.5) * STEP
    const is = { class: `mm-${props.style}`, classList: { hot: i === CHOSEN, odd: i % 3 === 1, third: i % 3 === 2 } }
    switch (props.style) {
      case 'wings':
        return <polygon {...is} points={points(blade(i, 22))} />
      case 'trails': {
        const [x, y] = at(110, mid)
        return <circle {...is} cx={x} cy={y} r="27" />
      }
      case 'field':
        return <polygon {...is} points={points(hexagon(...at(OUT[i], mid), 33))} />
      case 'reactor':
        return <polygon {...is} points={points(wedge(i, 4, -12))} />
      case 'ink':
      case 'scope':
        return <polygon {...is} points={points(wedge(i, 0.3))} />
      case 'console':
        return <polygon {...is} points={points(wedge(i, 1))} />
      default:
        return <polygon {...is} points={points(blade(i))} />
    }
  }
  const ring = () => along((d) => outer(d) + 16, FROM + 8, TO, 24).map(([x, y], i) => `${i ? 'L' : 'M'}${x.toFixed(1)} ${y.toFixed(1)}`).join('')
  return (
    <svg class="mm" style={dressOf('menu')} viewBox="-138 -206 376 400" aria-hidden="true">
      <path class="mm-ring" d={ring()} />
      <For each={EIGHT}>{plate}</For>
      <circle class="mm-core" r="48" />
      <path class="mm-x" d="M-9-9 9 9M9-9-9 9" />
    </svg>
  )
}

/** One style: its picture once there is one. */
export const MenuPicture = (props: { style: string; url?: string }) => (
  <Show when={props.url} fallback={<MenuDrawing style={props.style} />}><img class="mm" src={props.url} alt="" draggable={false} /></Show>
)

export const MiniMenu = () => <MenuDrawing style={styleNow()} />

const HIGH = 268
export function MenuHero() {
  onMount(() => { if (!picture()) void readWallpaper() })
  const drawn = menuPictures(() => [styleNow()], () => [HIGH * MENU_SHAPE, HIGH])
  return (
    <Scene class={`menu-scene ${get('controls.hold_menu') ? '' : 'dimmed'}`}>
      <div class="stand middle">
        <span class="icon-file"><i /><b /></span>
        <span class="menu-now" title={styleCalled(styleNow())}><MenuPicture style={styleNow()} url={drawn()[styleNow()]} /></span>
      </div>
    </Scene>
  )
}

export const MenuHead = () => <button class="btn" onClick={() => void tryMenu()}>Try it</button>
