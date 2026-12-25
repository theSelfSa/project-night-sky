// Waits for a key or a mouse button. Left click stays out of it, so Cancel always
// works and nobody can map away the click they'd need to put things back.
import { Show, createSignal, onCleanup, onMount } from 'solid-js'
import { api } from '../api'
import { appUse, comboFromEvent, mappingProblem, triggerCaps } from '../model'
import { Sheet } from './Sheet'
import { Icon } from './ui'

type Props = {
  title: string
  /** Keys that only work while something's open: any key will do, and no mouse. */
  open?: boolean
  /** The same keys as anywhere, but no mouse button will do. */
  keysOnly?: boolean
  /** Says why this one won't do, or nothing if it will. */
  check?: (trigger: string) => Promise<string | null>
  onDone: (trigger: string) => void
  onClose: () => void
}

const BUTTONS: Record<number, string> = { 1: 'mouse3', 3: 'mouse4', 4: 'mouse5' }

export default function Capture(props: Props) {
  const [problem, setProblem] = createSignal('')
  const [last, setLast] = createSignal('')
  /** A key an app uses, pressed once: a second press takes it. */
  const [asked, setAsked] = createSignal('')

  const offer = async (trigger: string) => {
    setLast(trigger)
    const reason = props.open ? null : mappingProblem(trigger)
    if (reason) return setProblem(reason)
    const taken = await props.check?.(trigger)
    if (taken) return setProblem(taken)
    // A key that types on one of your layouts (Ctrl+Alt is AltGr on many), or
    // an app's own key, can still be had, but only on a second press.
    const types = props.open || trigger.startsWith('mouse') ? null : await api.shortcutTypes(trigger).catch(() => null)
    const use = types ? `On ${types.layout} this types ${types.text}, and while Project Night Sky has it, it won't` : props.open ? null : appUse(trigger)
    if (use && asked() !== trigger) {
      setAsked(trigger)
      return setProblem(`${use}. Press it again to take it anyway, or press another.`)
    }
    props.onDone(trigger)
  }

  const key = (e: KeyboardEvent) => {
    e.preventDefault()
    e.stopPropagation()
    if (e.key === 'Escape' && !props.open) return props.onClose()
    const combo = comboFromEvent(e)
    if (combo) offer(combo)
  }
  const press = (e: MouseEvent) => {
    if ((e.target as HTMLElement).closest('button')) return
    e.preventDefault()
    e.stopPropagation()
    if (props.open || props.keysOnly) return setProblem('Only keys work here')
    const button = BUTTONS[e.button]
    if (button) return void offer(button)
    setProblem(e.button === 0 ? "Left click stays yours: it can't be mapped" : "Right click stays yours: it can't be mapped")
  }
  // A side button must not take Settings back a page, or open a menu.
  const hush = (e: Event) => e.preventDefault()

  onMount(() => {
    window.addEventListener('keydown', key, true)
    window.addEventListener('mousedown', press, true)
    window.addEventListener('mouseup', hush, true)
    window.addEventListener('auxclick', hush, true)
    window.addEventListener('contextmenu', hush, true)
  })
  onCleanup(() => {
    window.removeEventListener('keydown', key, true)
    window.removeEventListener('mousedown', press, true)
    window.removeEventListener('mouseup', hush, true)
    window.removeEventListener('auxclick', hush, true)
    window.removeEventListener('contextmenu', hush, true)
  })

  return (
    <Sheet label={props.title} onClose={props.onClose}>
      <header>
        <div class="t">{props.title}</div>
        <div class="s">{props.open ? 'Press the key' : props.keysOnly ? 'Press the keys together' : 'Press the keys together, or the mouse button you want'}</div>
      </header>
      <div class="keys" role="status" aria-live="polite">
        <Show when={last()} fallback={<span class="muted">Waiting…</span>}>
          {triggerCaps(last()).map((k) => <span class="kcap">{k}</span>)}
        </Show>
      </div>
      <Show when={problem()}><p class="capture-problem"><Icon name="warning" />{problem()}</p></Show>
      <footer>
        <span style={{ flex: 1 }} />
        <button class="btn quiet" data-first onClick={props.onClose}>Cancel</button>
      </footer>
    </Sheet>
  )
}
