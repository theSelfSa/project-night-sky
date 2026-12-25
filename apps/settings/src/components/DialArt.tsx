// The D100H drawn in its real shape, every control labelled with what it does
// in the chosen context. Pressing a key on the real dial pulses it here.
import { For, Show } from 'solid-js'
import type { Control } from '../api'
import { CONTROL_NAMES, glyph } from '../model'
import { onPress } from './ui'

type Props = {
  controls: Control[]
  selected: string
  flash: { control: string; at: number } | null
  onSelect: (control: string) => void
}

type Spot = {
  id: string
  key: { x: number; y: number; w: number; h: number }
  at: { x: number; y: number; anchor: 'start' | 'middle' | 'end' }
  leader?: string
}

const SPOTS: Spot[] = [
  { id: 'top_left', key: { x: 318, y: 116, w: 60, h: 26 }, at: { x: 300, y: 84, anchor: 'end' }, leader: 'M348 116V92H306' },
  { id: 'top_middle', key: { x: 380, y: 116, w: 60, h: 26 }, at: { x: 410, y: 56, anchor: 'middle' }, leader: 'M410 116V78' },
  { id: 'top_right', key: { x: 442, y: 116, w: 60, h: 26 }, at: { x: 520, y: 84, anchor: 'start' }, leader: 'M472 116V92H514' },
  { id: 'side_left_upper', key: { x: 294, y: 176, w: 13, h: 58 }, at: { x: 282, y: 202, anchor: 'end' } },
  { id: 'side_left_lower', key: { x: 294, y: 250, w: 13, h: 58 }, at: { x: 282, y: 276, anchor: 'end' } },
  { id: 'side_right_upper', key: { x: 513, y: 176, w: 13, h: 58 }, at: { x: 538, y: 202, anchor: 'start' } },
  { id: 'side_right_lower', key: { x: 513, y: 250, w: 13, h: 58 }, at: { x: 538, y: 276, anchor: 'start' } },
]

const KNOB = [
  { id: 'knob_turn', name: 'Turn', y: 392 },
  { id: 'knob_press_turn', name: 'Press + turn', y: 428 },
  { id: 'knob_click', name: 'Click', y: 464 },
]

export default function DialArt(props: Props) {
  const control = (id: string) => props.controls.find((c) => c.control === id)
  const cls = (id: string) => `ctl${props.selected === id ? ' sel' : ''}`
  const pulse = (id: string) => (props.flash?.control === id ? ` go` : '')
  const nameOf = (id: string) => {
    const c = control(id)
    return `${CONTROL_NAMES[id]}: ${c?.label || 'nothing'}${c?.custom ? ', yours' : ''}`
  }

  // Icon and words in one line; the icon always sits on the dial's side.
  const label = (spot: Spot) => {
    const c = control(spot.id)
    const icon = <tspan class="gl">{glyph(c?.icon || 'dial')}</tspan>
    const words = <tspan class="lbl" dx={spot.at.anchor === 'end' ? 0 : 8}>{c?.label || 'Nothing'}</tspan>
    return (
      <>
        <text x={spot.at.x} y={spot.at.y} text-anchor={spot.at.anchor} dominant-baseline="middle">
          {spot.at.anchor === 'end' ? <>{words}<tspan dx="8" class="gl">{glyph(c?.icon || 'dial')}</tspan></> : <>{icon}{words}</>}
        </text>
        <text class="sub" x={spot.at.x} y={spot.at.y + 18} text-anchor={spot.at.anchor} dominant-baseline="middle">
          {CONTROL_NAMES[spot.id]}{c?.custom ? '  ·  yours' : ''}
        </text>
      </>
    )
  }

  return (
    <svg viewBox="120 26 580 470" role="group" aria-label="Your dial">
      <rect x="306" y="142" width="208" height="208" rx="26" fill="var(--panel)" stroke="var(--line-2)" stroke-width="1.2" />
      <For each={SPOTS}>
        {(spot) => (
          <g class={cls(spot.id)} role="button" tabindex="0" aria-label={nameOf(spot.id)} aria-pressed={props.selected === spot.id} onClick={() => props.onSelect(spot.id)} onKeyDown={onPress(() => props.onSelect(spot.id))}>
            <Show when={spot.leader}><path d={spot.leader} fill="none" stroke="var(--line-2)" stroke-width="1" /></Show>
            <rect class="keycap" x={spot.key.x} y={spot.key.y} width={spot.key.w} height={spot.key.h} rx="6" />
            <Show when={props.flash?.control === spot.id} keyed>
              <rect class={`pulse${pulse(spot.id)}`} x={spot.key.x} y={spot.key.y} width={spot.key.w} height={spot.key.h} rx="6" />
            </Show>
            {/* A wide invisible target so the label is clickable too; it also draws the keyboard's focus. */}
            <rect class="hit" rx="8" x={spot.at.anchor === 'end' ? spot.at.x - 210 : spot.at.anchor === 'middle' ? spot.at.x - 110 : spot.at.x} y={spot.at.y - 14} width={spot.at.anchor === 'middle' ? 220 : 210} height="40" fill="transparent" />
            {label(spot)}
          </g>
        )}
      </For>
      <g class={`ctl${props.selected.startsWith('knob') ? ' sel' : ''}`} role="button" tabindex="0" aria-label="The knob" onClick={() => props.onSelect('knob_turn')} onKeyDown={onPress(() => props.onSelect('knob_turn'))}>
        <circle class="keycap" cx="410" cy="246" r="70" />
        <circle cx="410" cy="246" r="52" fill="none" stroke="var(--line)" stroke-dasharray="2 6" />
        <circle class="pip" cx="436" cy="210" r="4" />
        <Show when={props.flash?.control.startsWith('knob')} keyed>
          <circle class="pulse go" cx="410" cy="246" r="70" />
        </Show>
      </g>
      <For each={KNOB}>
        {(row) => {
          const c = () => control(row.id)
          return (
            <g class={`${cls(row.id)} knobrow`} role="button" tabindex="0" aria-label={nameOf(row.id)} aria-pressed={props.selected === row.id} onClick={() => props.onSelect(row.id)} onKeyDown={onPress(() => props.onSelect(row.id))}>
              <rect class="keycap" x="250" y={row.y - 15} width="320" height="30" rx="15" />
              <text class="sub" x="290" y={row.y} dominant-baseline="middle">{row.name.toUpperCase()}</text>
              <text x="530" y={row.y} text-anchor="end" dominant-baseline="middle">
                <tspan class="gl">{glyph(c()?.icon || 'dial')}</tspan>
                <tspan class="lbl" dx="8">{c()?.label || 'Nothing'}</tspan>
              </text>
            </g>
          )
        }}
      </For>
    </svg>
  )
}
