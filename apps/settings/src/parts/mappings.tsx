// Every key and mouse button Project Night Sky listens to, and what each does: everywhere,
// for a kind of app, or for one app. Changes work at once, and each can be undone.
import { For, Show, createEffect, createMemo, createSignal } from 'solid-js'
import { api, type Value } from '../api'
import { go as goTo } from '../go'
import { make, model, save, status } from '../store'
import Capture from '../components/Capture'
import Picker from '../components/Picker'
import { Icon, Seg } from '../components/ui'
import { CONTEXT_ICONS, MAPPING_CHOICES, appUse, mappingName, triggerCaps } from '../model'
import { plain } from '../copy'

type Asking =
  | { kind: 'new' }
  | { kind: 'key'; trigger: string }
  | { kind: 'action'; trigger: string; from?: string }

const OFF = 'none'
/** Asked for by the button beside the page's name. */
const [adding, setAdding] = createSignal(false)
export const AddShortcut = () => <button class="btn primary" onClick={() => setAdding(true)}>Add a shortcut</button>

const isOff = (v: Value | undefined) => v === OFF

/** `only`: one app's keys and buttons, on that app's page. */
export function KeyList(props: { only?: string }) {
  const [scope, setScope] = createSignal(props.only ? `app:${props.only}` : '')
  const [asking, setAsking] = createSignal<Asking | null>(null)
  const [clash, setClash] = createSignal<{ trigger: string; was: Value; from?: string } | null>(null)
  const c = () => model().controls
  if (!props.only) createEffect(() => { if (adding()) { setAdding(false); setAsking({ kind: 'new' }) } })

  /** What each trigger does where we're looking. */
  const here = createMemo<Record<string, Value>>(() => (scope() ? c().scoped[scope()] ?? {} : { ...c().builtin, ...c().mine }))
  const rows = createMemo(() =>
    Object.keys(here()).sort((a, b) => Number(a.startsWith('mouse')) - Number(b.startsWith('mouse')) || a.localeCompare(b)),
  )
  const yours = (trigger: string) => (scope() ? true : trigger in c().mine)
  const built = (trigger: string) => !scope() && trigger in c().builtin

  const where = () => (props.only ? ` in ${props.only}` : scope() ? ` in ${contextScopes().find((x) => x.value === scope())?.label}` : '')
  const put = (changes: [string, Value | null][], trigger: string, to: string) =>
    make((what) => api.setMapping(scope(), changes, what), `${triggerCaps(trigger).join('+')}${where()}: ${to}`)

  /** Why this can't be used, once it's clear it isn't one of ours. */
  const check = async (trigger: string) => {
    const ours = trigger in { ...c().builtin, ...c().mine }
    if (ours || (await api.shortcutFree(trigger))) return null
    return 'Another app has this shortcut. Try another, or change it there.'
  }

  /** A key was recorded: on to what it does, or moving a mapping to it. */
  const recorded = (trigger: string) => {
    const was = here()[trigger]
    const ask = asking()
    const from = ask?.kind === 'key' ? ask.trigger : undefined
    setAsking(null)
    if (was !== undefined && !isOff(was) && trigger !== from) return setClash({ trigger, was, from })
    go(trigger, from)
  }
  const go = (trigger: string, from?: string) => {
    if (from) move(from, trigger)
    else setAsking({ kind: 'action', trigger })
  }
  const move = async (from: string, to: string) => {
    if (from === to) return
    const value = plain(here()[from])
    await put([[to, value], [from, built(from) ? OFF : null]], from, `now ${triggerCaps(to).join('+')}`)
  }
  const reset = (trigger: string) => put([[trigger, null]], trigger, built(trigger) ? 'back to built in' : 'removed')
  const turnOff = (trigger: string) => put([[trigger, OFF]], trigger, 'off')
  const resetAll = () => save([[['controls', 'map'], null]], 'Keys and buttons: all back to built in')
  const picked = async (value: Value) => {
    const ask = asking()
    setAsking(null)
    if (ask?.kind === 'action') await put([[ask.trigger, value]], ask.trigger, mappingName(value))
  }
  const taken = () => status()?.shortcuts_taken ?? []
  /** Built-in keys left to the keyboard: they type a character on one of your layouts. */
  const typing = () => status()?.shortcuts_typing ?? []
  const typed = (trigger: string) => (scope() ? undefined : typing().find((t) => t.key === trigger))
  const appScopes = () => model().apps.map((a) => ({ value: `app:${a.name}`, label: a.name }))
  const contextScopes = () => model().contexts.map((x) => ({ value: `context:${x.key}`, label: x.name, icon: CONTEXT_ICONS[x.key] }))

  return (
    <div class="keylist">
      <Show when={!props.only}>
      <Show when={taken().length}>
        <p class="capture-problem">
          <Icon name="warning" />Another app has {taken().map((t) => triggerCaps(t).join('+')).join(', ')}. Click it below to pick a different one.
        </p>
      </Show>
      <Show when={typing().length}>
        <p class="capture-problem">
          <Icon name="warning" />On your keyboard layout, Ctrl+Alt is AltGr, so {typing().map((t) => triggerCaps(t.key ?? '').join('+')).join(', ')} {typing().length === 1 ? 'types a character' : 'type characters'}. Project Night Sky leaves {typing().length === 1 ? 'it' : 'them'} to your keyboard. Click one below to pick a different key.
        </p>
      </Show>

      <div class="bar">
        <Seg items={[{ value: '', label: 'Everywhere', icon: 'apps' }, ...contextScopes()]} value={scope()} onChange={setScope} />
        <select class="field pick" aria-label="One app" value="" onChange={(e) => { const app = e.currentTarget.value; e.currentTarget.value = ''; if (app) void goTo({ page: 'apps', which: app.slice(4) }) }}>
          <option value="">One app…</option>
          <For each={appScopes()}>{(a) => <option value={a.value}>{a.label}</option>}</For>
        </select>
      </div>
      <Show when={scope()}>
        <p class="muted">These win only while that kind of app is in front. Everything else stays as it is under Everywhere.</p>
      </Show>
      </Show>
      <Show when={props.only}>
        <p class="muted">These win only while {props.only} is in front. Everything else stays as it is.</p>
      </Show>

      <div class="lines">
        <For each={rows()} fallback={<p class="empty-line">Nothing different here yet.</p>}>
          {(trigger) => (
            <div class="line">
              <div class="says">
                <button class="keys keybutton" aria-label={`Change ${triggerCaps(trigger).join(' ')}`} onClick={() => setAsking({ kind: 'key', trigger })}>
                  <For each={triggerCaps(trigger)}>{(k) => <span class={`cap${taken().includes(trigger) || typed(trigger) ? ' taken' : ''}`}>{k}</span>}</For>
                </button>
                <Show when={!isOff(here()[trigger]) && typed(trigger)}>
                  {(t) => <div class="help">Types {t().text} on {t().layout}, so Project Night Sky leaves it to your keyboard. Click the keys to pick another.</div>}
                </Show>
                <Show when={!isOff(here()[trigger]) && !typed(trigger) && appUse(trigger)}>
                  <div class="help">{appUse(trigger)}. While Project Night Sky has it, the app doesn't get it.</div>
                </Show>
              </div>
              <button class="btn quiet" onClick={() => setAsking({ kind: 'action', trigger })}><Icon name="edit" />{isOff(here()[trigger]) ? 'Off' : mappingName(here()[trigger])}</button>
              <span class={`badge${yours(trigger) ? ' mine' : ''}`}>{yours(trigger) ? 'Yours' : 'Built in'}</span>
              <Show when={!isOff(here()[trigger]) && built(trigger)}>
                <button class="btn quiet" aria-label={`Turn off ${triggerCaps(trigger).join(' ')}`} onClick={() => turnOff(trigger)}><Icon name="x" /></button>
              </Show>
              <Show when={yours(trigger)}>
                <button class="btn quiet" aria-label={`Reset ${triggerCaps(trigger).join(' ')}`} onClick={() => reset(trigger)}><Icon name="reset" /></button>
              </Show>
            </div>
          )}
        </For>
      </div>
      <Show when={props.only || (!scope() && Object.keys(c().mine).length)}>
        <div class="bar after">
          <Show when={props.only} fallback={<button class="btn quiet" onClick={resetAll}>Put everything back</button>}><button class="btn" onClick={() => setAsking({ kind: 'new' })}>Add a shortcut</button></Show>
        </div>
      </Show>

      <Show when={asking()?.kind === 'new' || asking()?.kind === 'key'}>
        <Capture title={asking()?.kind === 'new' ? 'Add a shortcut' : 'Pick a different one'} check={check} onDone={recorded} onClose={() => setAsking(null)} />
      </Show>
      <Show when={asking()?.kind === 'action'}>
        <Picker
          title={`What ${triggerCaps((asking() as { trigger: string }).trigger).join('+')} does`}
          subtitle="Anything Project Night Sky can do"
          turn={false}
          extra={MAPPING_CHOICES}
          current={here()[(asking() as { trigger: string }).trigger] ?? null}
          onPick={picked}
          onClose={() => setAsking(null)}
        />
      </Show>
      <Show when={clash()}>
        <div class="capture-clash" role="alertdialog" aria-label="Already in use">
          <p><b>{triggerCaps(clash()!.trigger).join('+')}</b> already does {mappingName(clash()!.was)}.</p>
          <button class="btn" onClick={() => { const c = clash()!; setClash(null); go(c.trigger, c.from) }}>Replace it</button>
          <button class="btn quiet" onClick={() => { const c = clash()!; setClash(null); setAsking(c.from ? { kind: 'key', trigger: c.from } : { kind: 'new' }) }}>Pick another</button>
        </div>
      </Show>
    </div>
  )
}
