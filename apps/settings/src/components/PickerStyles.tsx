// The wallpaper picker's twelve styles as small drawings, to choose one by
// how it looks (Settings › Look › Wallpaper › Picker style).
import { For, JSX } from 'solid-js'
import { DEFAULT_PICKER, PICKER_STYLES, pickerOf, SHUFFLE, shuffled, toggled } from '../pickers'

const card = (x: number, y: number, w: number, h: number, focus = false, extra: { transform?: string } = {}) => (
  <rect x={x} y={y} width={w} height={h} rx={2} class={focus ? 'pk-focus' : 'pk-card'} transform={extra.transform} />
)

const hex = (cx: number, cy: number, r: number, focus = false) => {
  const pts = [0, 1, 2, 3, 4, 5].map((k) => `${cx + r * Math.cos((Math.PI / 3) * k)},${cy + r * Math.sin((Math.PI / 3) * k)}`).join(' ')
  return <polygon points={pts} class={focus ? 'pk-focus' : 'pk-card'} />
}

/** One style drawn in 120 × 72. */
export function PickerDrawing(props: { style: string }): JSX.Element {
  const shapes = (): JSX.Element => {
    switch (props.style) {
      case 'strip':
        return <>{card(4, 24, 16, 24)}{card(22, 22, 18, 28)}{card(42, 16, 36, 40, true)}{card(80, 22, 18, 28)}{card(100, 24, 16, 24)}</>
      case 'slant':
        return <g transform="skewX(-14) translate(10 0)">{card(4, 18, 12, 36)}{card(18, 18, 12, 36)}{card(32, 14, 40, 44, true)}{card(74, 18, 12, 36)}{card(88, 18, 12, 36)}</g>
      case 'fan':
        return <>{[-32, -16, 16, 32].map((a) => card(52, 18, 16, 28, false, { transform: `rotate(${a} 60 70)` }))}{card(50, 12, 20, 34, true)}</>
      case 'cards':
        return <>{[6, 14, 22, 30].map((x) => card(x, 10, 6, 52))}{card(38, 10, 44, 52, true)}{[84, 92, 100, 108].map((x) => card(x, 10, 6, 52))}</>
      case 'deck':
        return <>{card(34, 10, 44, 30)}{card(38, 16, 44, 30)}{card(42, 22, 44, 34, true)}</>
      case 'coverflow':
        return <>{['2,21 14,24 14,48 2,51', '106,24 118,21 118,51 106,48', '14,19.5 30,23 30,49 14,52.5', '90,23 106,19.5 106,52.5 90,49'].map((p) => <polygon points={p} class="pk-card" />)}{card(33, 18, 54, 36, true)}</>
      case 'flow':
        return <>{card(6, 28, 18, 16, false, { transform: 'rotate(-10 15 36)' })}{card(26, 30, 20, 18, false, { transform: 'rotate(-5 36 39)' })}{card(48, 20, 26, 30, true)}{card(76, 30, 20, 18, false, { transform: 'rotate(5 86 39)' })}{card(98, 28, 18, 16, false, { transform: 'rotate(10 107 36)' })}</>
      case 'hexagons':
        return <>{hex(40, 22, 11)}{hex(40, 50, 11)}{hex(80, 22, 11)}{hex(80, 50, 11)}{hex(22, 36, 11)}{hex(98, 36, 11)}{hex(60, 36, 15, true)}</>
      case 'orbit':
        return <><ellipse cx={60} cy={34} rx={48} ry={20} class="pk-line" />{[[14, 34, 6], [30, 18, 5], [90, 18, 5], [106, 34, 6]].map(([x, y, r]) => <circle cx={x} cy={y} r={r} class="pk-card" />)}<circle cx={60} cy={54} r={13} class="pk-focus" /></>
      case 'fisheye':
        return <>{[0, 1, 2, 3].map((r) => [0, 1, 2, 3, 4, 5].map((c) => card(6 + c * 18, 6 + r * 15, 16, 13)))}{card(40, 18, 38, 32, true)}</>
      case 'tunnel':
        return <><rect x={14} y={6} width={92} height={60} class="pk-line" /><rect x={34} y={18} width={52} height={36} class="pk-line" />{card(2, 24, 14, 24, false, { transform: 'skewY(12)' })}{card(104, 36, 14, 24, false, { transform: 'skewY(-12)' })}{card(44, 24, 32, 22, true)}</>
      case 'radial-fan':
        return <>{[-50, -25, 25, 50].map((a) => card(30, 30, 60, 12, false, { transform: `rotate(${a} 116 36)` }))}{card(26, 26, 66, 20, true)}</>
      default:
        return <></>
    }
  }
  return (
    <svg class="pk" viewBox="0 0 120 72" aria-hidden="true">
      {shapes()}
    </svg>
  )
}

/** The styles to choose from, drawn: one of them (the default stores nothing), or in a shuffle any number. */
export function PickerStyles(props: { value: string | null; among?: string[] | null; onChange: (v: string | null) => void; onAmong: (v: string[] | null) => void }): JSX.Element {
  const shuffles = () => props.value === SHUFFLE
  const on = (style: string) => (shuffles() ? shuffled(props.among).includes(style) : pickerOf(props.value) === style)
  const click = (style: string) => (shuffles() ? props.onAmong(toggled(props.among, style)) : props.onChange(style === DEFAULT_PICKER ? null : style))
  return (
    <div class="pk-grid" role={shuffles() ? 'group' : 'radiogroup'} aria-label="Picker style">
      <For each={PICKER_STYLES}>
        {(s) => (
          <button class="pk-tile" classList={{ cur: on(s.value) }} role={shuffles() ? 'checkbox' : 'radio'} aria-checked={on(s.value)} onClick={() => click(s.value)}>
            <PickerDrawing style={s.value} />
            <span class="pk-name">{s.label}</span>
            <span class="pk-what">{s.what}</span>
          </button>
        )}
      </For>
    </div>
  )
}
