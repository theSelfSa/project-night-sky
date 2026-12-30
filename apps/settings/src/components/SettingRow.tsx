// One setting as a row: its name, what it does, whether you've changed it,
// why it can't do anything now, and its control. Every page and the search
// draw the same one.
import { Dynamic } from 'solid-js/web'
import { For, Match, Show, Switch, createMemo, createSignal, createUniqueId, type JSX } from 'solid-js'
import { saidOf } from '../history'
import { nameOf, pageOf, round, setting, valueWords, type Setting } from '../list'
import { saveLook } from '../look'
import { nameOfTheme, ownOf, partOfStyle, themeOf } from '../own'
import { partOf } from '../parts'
import { change, get, hasDial, heldBy, isChanged, keysOf, model, offWith, putBack, setBuiltin, takeModel, usual, waiting, type Waiting } from '../store'
import { AimField, AppsField, Caps, Choice, ColourField, FoldersField, NumberField, SecretBox, Slider } from './fields'
import { RowWords, TextBox, Toggle, say } from './ui'

/** The theme's name, for what comes from it. */
export const themeName = () => {
  const id = model().appearance?.theme ?? 'graphite'
  return id.split('-').map((w) => w.charAt(0).toUpperCase() + w.slice(1)).join(' ')
}

/** Why a row does nothing now: what it waits for, or all of its page being off. */
function useWaiting(s: Setting, alone?: boolean) {
  return createMemo((): Waiting | null => {
    const held = s.builtin ? heldBy(s.builtin) : []
    if (held.length) return { why: `Windhawk's ${held.join(' and ')} does this now, so Project Night Sky's waits` }
    const need = waiting(s)
    if (need) return need
    const main = offWith(s)
    if (!main) return null
    // The page says it once, above its rows.
    return { why: alone ? `${main.title} is off` : '', fix: alone ? { label: 'Turn on', run: () => turnOn(main) } : undefined }
  })
}

export const turnOn = (main: Setting) => (main.id.startsWith('builtin.') ? setBuiltin(main, true) : change(main.id, true))

/** How a control reads in the file, by its kind. */
export function Control(props: { s: Setting }): JSX.Element {
  const s = props.s
  const value = () => get(s.id)
  const set = (v: unknown) => {
    if (s.look) {
      const key = s.id.split('.').pop()!
      void saveLook(saidOf(s, v), { [key]: v === '' ? null : v } as any, takeModel).catch((e) => say(String(e), true))
    } else void change(s.id, v)
  }
  const scale = s.scale ?? 1
  const words = (n: number) => valueWords(s, n * scale)
  return (
    <Switch>
      <Match when={s.ui}><Dynamic component={partOf(s.ui!)} s={s} /></Match>
      <Match when={s.kind === 'toggle'}><Toggle on={!!value()} onChange={set} /></Match>
      <Match when={s.kind === 'choice'}><Choice options={s.options!} value={value()} onChange={set} /></Match>
      <Match when={s.kind === 'number' && s.slider}><Slider min={s.min!} max={s.max!} step={s.step} value={round((value() ?? s.min!) / scale)} words={words} onSave={(n) => set(round(n * scale))} /></Match>
      <Match when={s.kind === 'number'}><NumberField min={s.min!} max={s.max!} step={s.step} unit={s.unit} scale={s.scale} value={value()} onSave={set} onEmpty={s.empty ? () => set(null) : undefined} /></Match>
      <Match when={s.kind === 'text' && s.secret}><SecretBox value={value() ?? ''} placeholder={s.placeholder} onSave={(t) => set(t.trim())} /></Match>
      <Match when={s.kind === 'text'}><TextBox value={value() ?? ''} placeholder={s.placeholder} onSave={(t) => set(t.trim())} /></Match>
      <Match when={s.kind === 'time'}><TextBox type="time" value={value() || s.usual || ''} onSave={set} /></Match>
      <Match when={s.kind === 'colour'}><ColourField value={value()} words={s.none ? [['leave', "The app's own"], ['none', 'None']] : [['leave', "The app's own"]]} onChange={set} /></Match>
      <Match when={s.kind === 'apps'}><AppsField value={value() ?? []} onChange={set} /></Match>
      <Match when={s.kind === 'folders'}><FoldersField value={value() ?? []} onChange={set} /></Match>
      <Match when={s.kind === 'aim'}><AimField part={s.part ?? 'Usual place'} value={{ at: get(`${s.id}.at`) ?? 'part', shift: get(`${s.id}.shift`) ?? 0 }} onChange={(v) => { if (v.at !== get(`${s.id}.at`)) void change(`${s.id}.at`, v.at); else void change(`${s.id}.shift`, v.shift) }} /></Match>
    </Switch>
  )
}

/** The dot on a row you've changed: what it usually is, and back to it. */
function Changed(props: { s: Setting }) {
  const [open, setOpen] = createSignal(false)
  const id = createUniqueId()
  const usually = () => keysOf(props.s).map((k) => valueWords(props.s, usual(k))).join(', ')
  return (
    <Show when={isChanged(props.s)}>
      <button class="dot" aria-label={`You changed this. Usually ${usually()}`} title="You changed this" aria-expanded={open()} aria-controls={id} onClick={() => setOpen(!open())} />
      <Show when={open()}>
        <span class="usually" id={id}>
          Usually {usually()}
          <button class="link" onClick={() => { setOpen(false); void putBack(props.s) }}>Put it back</button>
        </span>
      </Show>
    </Show>
  )
}

/** `alone`: away from its page, as in search, so it says itself what's off. */
export function SettingRow(props: { s: Setting; alone?: boolean; children?: JSX.Element }) {
  const s = props.s
  const id = createUniqueId()
  const why = useWaiting(s, props.alone)
  const words = { title: `${id}-t`, get sub() { return why()?.why || s.about ? `${id}-s` : undefined } }
  // One of Windows' own keys, left to Windows, says what it does there.
  const help = () => (s.windows && !get(s.id) ? s.windows : s.about)
  const mine = () => s.theme && !!get(s.id)
  const part = partOfStyle(s.id)
  const Body = () => (
    <RowWords.Provider value={words}>
      <fieldset class="ctl-box" disabled={!!why()}>{props.children ?? <Control s={s} />}</fieldset>
    </RowWords.Provider>
  )
  return (
    <div class="set" classList={{ big: s.big, waits: !!why(), stack: s.kind === 'apps' || s.kind === 'folders' || s.id === 'wallpaper.effect' }} data-id={s.id}>
      <div class="says">
        <div class="name"><span id={words.title}>{s.title}</span><Changed s={s} /></div>
        <Show when={help()}><div class="help" id={why()?.why ? undefined : words.sub}>{help()}</div></Show>
        <Show when={why()?.why}>
          <div class="why" id={words.sub}>
            {why()!.why}
            <Show when={why()!.fix}><button class="link" onClick={() => why()!.fix!.run()}>{why()!.fix!.label}</button></Show>
          </div>
        </Show>
      </div>
      <Show when={s.theme}><span class="from">{mine() ? 'Your choice' : `From ${part && ownOf(part) ? nameOfTheme(themeOf(part)) : themeName()}`}</span></Show>
      <Show when={s.caps && s.ui !== 'BuiltIn'}><Caps keys={s.caps!} /></Show>
      <Body />
    </div>
  )
}

export function Rows(props: { list: Setting[]; alone?: boolean }) {
  return <For each={props.list.filter((s) => hasDial() || !s.dial)}>{(s) => <SettingRow s={s} alone={props.alone} />}</For>
}

/** A switch on its own, for a page's corner and for Home. */
export function Switched(props: { id: string; label?: string }) {
  const s = setting(props.id)!
  return (
    <Show when={s.ui} fallback={<Toggle label={props.label ?? s.title} on={!!get(s.id)} onChange={(v) => void change(s.id, v)} />}>
      <Dynamic component={partOf(s.ui!)} s={s} main />
    </Show>
  )
}

/** What turns a page on, in its corner. */
export const MainSwitch = (props: { id: string }) => (
  <span class="main-switch" data-id={props.id}>
    <span aria-hidden="true">{get(props.id) ? 'On' : 'Off'}</span>
    <Switched id={props.id} />
  </span>
)
