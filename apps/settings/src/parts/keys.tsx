// Keys and mouse: every key and button, the keys while a wheel is open, and
// the helper for windows running as administrator.
import { For, Show, createResource, createSignal } from 'solid-js'
import { api } from '../api'
import Capture from '../components/Capture'
import { Toggle, say } from '../components/ui'
import { Sheet } from '../components/Sheet'
import { go } from '../go'
import { placeCap, triggerCaps, typingKey, valueText } from '../model'
import { change, get, model, save, setBuiltin } from '../store'
import type { PartProps } from './index'
import { KeyList } from './mappings'

export const Mappings = () => <KeyList />

/** One of Project Night Sky's own pieces that is several settings at once. */
export const BuiltIn = (props: PartProps) => <Toggle label={props.main ? props.s.title : undefined} on={!!get(props.s.id)} onChange={(v) => void setBuiltin(props.s, v)} />

/** A key that's only taken while a wheel, slider or panel is up. */
export function OpenKey(props: PartProps) {
  const [asking, setAsking] = createSignal(false)
  return (
    <>
      <button class="keybutton" aria-label={`Change ${props.s.title}`} onClick={() => setAsking(true)}>
        <span class="caps"><For each={get(props.s.id) as string[]}>{(k) => <kbd>{triggerCaps(k).join('+')}</kbd>}</For></span>
      </button>
      <Show when={asking()}>
        <Capture title={props.s.title} open onDone={(key) => { setAsking(false); void change(props.s.id, [key]) }} onClose={() => setAsking(false)} />
      </Show>
    </>
  )
}

/** The key that opens something now, and where to change it. */
const DOES: Record<string, string> = { 'clipboard.key': 'nightsky:clipboard', 'sheet.key': 'nightsky:keys', 'awake.key': 'awake:toggle', 'menu.key': 'menu:context' }
export function ItsKey(props: PartProps) {
  const key = () => {
    const map = { ...model().controls.builtin, ...model().controls.mine }
    return Object.keys(map).find((k) => !k.startsWith('mouse') && valueText(map[k]) === DOES[props.s.id])
  }
  return (
    <button class="keybutton" aria-label={`${props.s.alone ?? props.s.title}, change it`} onClick={() => go({ page: 'keys', id: 'controls.map' })}>
      <Show when={key()} fallback={<span class="quiet-word">No key</span>}>{(k) => <span class="caps"><For each={triggerCaps(k())}>{(c) => <kbd>{c}</kbd>}</For></span>}</Show>
    </button>
  )
}

/** One key by where it is, not by what it types: held with Alt it goes round
 * the front app's windows. */
export function SameAppKey(props: PartProps) {
  const [asking, setAsking] = createSignal(false)
  const [wrong, setWrong] = createSignal('')
  const [layout] = createResource(async () => {
    try {
      return (await (navigator as unknown as { keyboard?: { getLayoutMap(): Promise<Map<string, string>> } }).keyboard?.getLayoutMap()) ?? null
    } catch {
      return null
    }
  })
  const key = () => placeCap((get(props.s.id) as string) || 'Backquote', layout() ?? undefined)
  const press = (e: KeyboardEvent) => {
    if (e.key === 'Escape' || (e.key === 'Tab' && !e.altKey) || ((e.key === 'Enter' || e.key === ' ') && (e.target as HTMLElement).closest('button'))) return false
    e.preventDefault()
    if (/^(Alt|Shift|Control|Meta)/.test(e.code)) return true
    if (!typingKey(e.code)) {
      setWrong('Only a letter, a number or a sign works here')
      return true
    }
    setAsking(false)
    void save([[props.s.id.split('.'), e.code]], `One app's windows: Alt and ${placeCap(e.code, layout() ?? undefined)}`)
    return true
  }
  return (
    <>
      <button class="keybutton" aria-label={`Change ${props.s.alone ?? props.s.title}, now Alt and ${key()}`} onClick={() => { setWrong(''); setAsking(true) }}>
        <span class="caps"><kbd>Alt</kbd><kbd>{key()}</kbd></span>
      </button>
      <Show when={asking()}>
        <Sheet label="The key to hold Alt with" onClose={() => setAsking(false)} onKey={press}>
          <header>
            <div class="t">The key to hold Alt with</div>
            <div class="s" role="status">{wrong() || 'Press it now. Its place is what counts, not what it types.'}</div>
          </header>
          <footer>
            <span style={{ flex: 1 }} />
            <button class="btn quiet" onClick={() => setAsking(false)}>Cancel</button>
          </footer>
        </Sheet>
      </Show>
    </>
  )
}

export function AdminKeys() {
  const [state, { mutate }] = createResource(() => api.keysState().catch(() => 'off'))
  const set = async (on: boolean) => {
    say('Windows will ask for permission')
    try {
      mutate(await api.keysSet(on))
      say(on ? 'Your shortcuts work there too' : 'Off')
    } catch (e) {
      say(String(e), true)
    }
  }
  const trouble = () => state() === 'update' || state() === 'stopped'
  return (
    <Show when={trouble()} fallback={<Toggle on={state() === 'on'} onChange={set} />}>
      <span class="quiet-word">{state() === 'update' ? 'Needs an update' : 'It stopped'}</span>
      <button class="btn" onClick={() => set(true)}>{state() === 'update' ? 'Update it' : 'Start it'}</button>
      <button class="btn quiet" onClick={() => set(false)}>Turn off</button>
    </Show>
  )
}
