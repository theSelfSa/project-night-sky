// A wheel as the island shows it: Cancel at the top, then the items clockwise.
import { For, Show } from 'solid-js'
import type { WheelEntry } from '../api'
import { RING_ITEMS, RING_MAX, glyph } from '../model'
import { onPress } from './ui'

type Props = {
  title: string
  items: WheelEntry[]
  selected: number | null
  onSelect: (index: number) => void
  onAdd?: () => void
  /** An App wheel: its last item, the app's dial job, keeps the spot one notch left. */
  app?: boolean
}

export default function WheelArt(props: Props) {
  // What the engine puts on the ring: past RING_MAX, the first eight, four
  // each side of Cancel, with More between them at the bottom. An App wheel
  // keeps its first seven and its last.
  const more = () => props.items.length > RING_MAX
  const onRing = (): { item: WheelEntry; index: number }[] => {
    const all = props.items.map((item, index) => ({ item, index }))
    if (!more()) return all
    return props.app ? [...all.slice(0, RING_ITEMS - 1), all[all.length - 1]] : all.slice(0, RING_ITEMS)
  }
  const behind = () => props.items.length - onRing().length
  const isBehind = (index: number) => more() && !onRing().some((r) => r.index === index)
  // Slot 0 is Cancel, which every wheel has; ring place i sits in slot i + 1,
  // or past More's slot on the left half.
  const slots = () => onRing().length + (more() ? 2 : 1)
  const moreSlot = RING_ITEMS / 2 + 1
  const slotOf = (i: number) => (more() && i >= RING_ITEMS / 2 ? i + 2 : i + 1)
  const at = (slot: number, r: number) => {
    const a = (-90 + (slot * 360) / slots()) * (Math.PI / 180)
    return { x: 210 + Math.cos(a) * r, y: 210 + Math.sin(a) * r }
  }
  const firstBehind = () => props.items.findIndex((_, i) => isBehind(i))
  return (
    <svg viewBox="0 0 420 420" role="group" aria-label={`${props.title} wheel`}>
      <circle cx="210" cy="210" r="196" fill="var(--void)" stroke="var(--line)" />
      <circle cx="210" cy="210" r="132" fill="none" stroke="var(--line)" />
      <circle cx="210" cy="210" r="62" fill="var(--raise)" />
      <text x="210" y="198" text-anchor="middle" style={{ font: '12px var(--body)', fill: 'var(--dim)', 'letter-spacing': '0.14em' }}>{props.title.toUpperCase()}</text>
      <text x="210" y="222" text-anchor="middle" style={{ font: '600 14px var(--body)', fill: 'var(--ink)' }}>
        {props.selected != null ? props.items[props.selected]?.label : `${props.items.length} items`}
      </text>
      <g class="slot cancel">
        <circle class="ring" cx="210" cy={210 - 132} r="30" />
        <text class="gl" x="210" y={210 - 132 + 1} text-anchor="middle" dominant-baseline="middle">{glyph('close')}</text>
        <text class="name" x="210" y={210 - 132 + 46} text-anchor="middle">Cancel</text>
      </g>
      <For each={onRing()}>
        {(r, i) => {
          const p = () => at(slotOf(i()), 132)
          return (
            <g class={`slot${props.selected === r.index ? ' sel' : ''}${r.item.enabled ? '' : ' off'}`} role="button" tabindex="0" aria-label={`${r.item.label}, position ${r.index + 1}`} aria-pressed={props.selected === r.index} onClick={() => props.onSelect(r.index)} onKeyDown={onPress(() => props.onSelect(r.index))}>
              <circle class="ring" cx={p().x} cy={p().y} r="30" />
              <text class="gl" x={p().x} y={p().y + 1} text-anchor="middle" dominant-baseline="middle">{glyph(r.item.icon)}</text>
              <text class="name" x={p().x} y={p().y + 46} text-anchor="middle">{r.item.label}</text>
            </g>
          )
        }}
      </For>
      <Show when={more()}>
        <g class={`slot${props.selected != null && isBehind(props.selected) ? ' sel' : ''}`} role="button" tabindex="0" aria-label={`More, ${behind()} items behind it`} onClick={() => props.onSelect(firstBehind())} onKeyDown={onPress(() => props.onSelect(firstBehind()))}>
          <circle class="ring" cx={at(moreSlot, 132).x} cy={at(moreSlot, 132).y} r="30" />
          <text class="gl" x={at(moreSlot, 132).x} y={at(moreSlot, 132).y + 1} text-anchor="middle" dominant-baseline="middle">{glyph('more')}</text>
          <text class="name" x={at(moreSlot, 132).x} y={at(moreSlot, 132).y + 46} text-anchor="middle">More</text>
        </g>
      </Show>
      <Show when={props.onAdd && props.items.length < RING_MAX}>
        <text x="210" y="408" text-anchor="middle" style={{ font: '12px var(--body)', fill: 'var(--dim)' }}>{RING_MAX - props.items.length} free slot{RING_MAX - props.items.length === 1 ? '' : 's'}</text>
      </Show>
    </svg>
  )
}
