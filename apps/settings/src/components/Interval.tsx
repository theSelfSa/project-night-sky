// How long between changes: Off, a choice from 30 seconds to a day, or your
// own number of seconds, minutes or hours.
import { Show, createSignal } from 'solid-js'
import { EVERY, LONGEST, SHORTEST, UNITS, asOwn, ownSeconds, type Unit } from '../interval'
import { NumberBox, Select } from './ui'

const OWN = 'own'

export function Interval(props: { seconds: number; off?: boolean; label: string; onChange: (seconds: number) => void }) {
  const listed = () => EVERY.some((e) => e.value === props.seconds)
  const [own, setOwn] = createSignal(false)
  const picked = () => (props.off && props.seconds <= 0 ? '0' : own() || !listed() ? OWN : String(props.seconds))
  const mine = () => asOwn(props.seconds > 0 ? props.seconds : 600)
  return (
    <span style={{ display: 'flex', 'flex-wrap': 'wrap', 'justify-content': 'flex-end', gap: '8px', 'align-items': 'center' }}>
      <Select
        style={{ width: '150px' }}
        label={props.label}
        value={picked()}
        onChange={(v) => {
          if (v === OWN) {
            setOwn(true)
            if (props.seconds <= 0) props.onChange(mine().n * UNITS[mine().unit])
            return
          }
          setOwn(false)
          props.onChange(Number(v))
        }}
      >
        <Show when={props.off}>
          <option value="0">Off</option>
        </Show>
        {EVERY.map((e) => (
          <option value={String(e.value)}>{e.label}</option>
        ))}
        <option value={OWN}>Your own…</option>
      </Select>
      <Show when={picked() === OWN}>
        <NumberBox label={`${props.label}: how many`} style={{ width: '72px' }} value={mine().n} min={1} max={LONGEST} onSave={(n) => props.onChange(ownSeconds(n, mine().unit))} />
        <Select style={{ width: '110px' }} label={`${props.label}: in`} value={mine().unit} onChange={(unit) => props.onChange(ownSeconds(mine().n, unit as Unit))}>
          <option value="seconds">seconds</option>
          <option value="minutes">minutes</option>
          <option value="hours">hours</option>
        </Select>
      </Show>
    </span>
  )
}

export { SHORTEST }
