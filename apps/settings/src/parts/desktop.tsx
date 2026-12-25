// What's on the desktop: the dock's size, where panels open, widgets, and the
// virtual desktops.
import { For, Show, createSignal, onCleanup } from 'solid-js'
import { api } from '../api'
import { Caps, Choice, type Option } from '../components/fields'
import { Mark } from '../components/Mark'
import { TextBox, Toggle, say } from '../components/ui'
import { whileInFront } from '../front'
import { go } from '../go'
import { setting, settingsOn } from '../list'
import { deskKeys } from '../model'
import { change, get, model, refreshStatus, save, status, tell, usual } from '../store'

// ---- the dock

/** The three that make the dock's size, together. */
const SIZES: [string, number, number, number][] = [['Small', 48, 24, 38], ['Medium', 0, 0, 0], ['Large', 64, 36, 56]]
export function DockSize() {
  const of = (i: number): [number, number, number] => (SIZES[i][1] ? [SIZES[i][1], SIZES[i][2], SIZES[i][3]] : [usual('dock.height'), usual('dock.icon'), usual('dock.cell')])
  const now = () => SIZES.findIndex((_, i) => of(i)[0] === get('dock.height') && of(i)[1] === get('dock.icon') && of(i)[2] === get('dock.cell'))
  const set = (i: number) => {
    const values = of(i)
    void save((['height', 'icon', 'cell'] as const).map((k, n) => [['dock', k], values[n] === usual(`dock.${k}`) ? null : values[n]]), `Dock size: ${SIZES[i][0]}`)
  }
  const options = (): Option[] => [...SIZES.map((s, i): Option => [i, s[0]]), ...(now() < 0 ? [[-1, 'Your own'] as Option] : [])]
  return <Choice options={options()} value={now()} onChange={(i) => i >= 0 && set(i)} />
}

/** All the panels at once; each has its own place under More options. */
const PANELS = () => settingsOn('dock/panels').filter((s) => s.kind === 'aim')
export function PanelsAt() {
  const at = () => {
    const all = PANELS().map((s) => get(`${s.id}.at`) ?? 'part')
    return all.every((a) => a === all[0]) ? all[0] : 'own'
  }
  const options = (): Option[] => [['part', 'Over what you clicked'], ['left', 'Left'], ['centre', 'Middle'], ['right', 'Right'], ...(at() === 'own' ? [['own', 'Each its own'] as Option] : [])]
  const set = (v: string) => v !== 'own' && void save(PANELS().map((s) => [[...s.id.split('.'), 'at'], v === 'part' ? null : v]), `Panels open: ${options().find((o) => o[0] === v)![1].toLowerCase()}`)
  return <Choice options={options()} value={at()} onChange={set} />
}

/** Where quick lookup can look words up. */
const LOOKUPS: Option[] = [
  ['https://www.merriam-webster.com/dictionary/%s', 'Merriam-Webster'],
  ['https://en.wiktionary.org/wiki/%s', 'Wiktionary'],
  ['https://en.wikipedia.org/wiki/Special:Search?search=%s', 'Wikipedia'],
  ['https://www.bing.com/search?q=%s', 'Bing'],
  ['https://duckduckgo.com/?q=%s', 'DuckDuckGo'],
]
export function LookupAddress() {
  const [typing, setTyping] = createSignal(false)
  const known = () => LOOKUPS.some(([a]) => a === get('island.lookup_address'))
  return (
    <span class="row-line">
      <Show when={typing() || !known()}><TextBox label="Your own address, with %s for the word" value={known() ? '' : get('island.lookup_address')} placeholder="https://…/%s" onSave={(t) => { setTyping(false); void change('island.lookup_address', t.trim()) }} /></Show>
      <Choice options={[...LOOKUPS, ['own', 'Your own address']]} value={typing() || !known() ? 'own' : get('island.lookup_address')} onChange={(v) => (v === 'own' ? setTyping(true) : (setTyping(false), void change('island.lookup_address', v)))} />
    </span>
  )
}

export const OpenFiles = () => <button class="btn" onClick={() => api.open('files').catch((e) => say(String(e), true))}>Open it</button>

/** A button that asks for a second click before it's done. */
export function Twice(props: { label: string; sure: string; class?: string; onDo: () => void }) {
  const [asked, setAsked] = createSignal(false)
  let timer: number | undefined
  onCleanup(() => clearTimeout(timer))
  const click = () => {
    clearTimeout(timer)
    if (asked()) {
      setAsked(false)
      return props.onDo()
    }
    setAsked(true)
    timer = window.setTimeout(() => setAsked(false), 4000)
  }
  return <button class={asked() ? 'btn danger' : `btn ${props.class ?? ''}`} onClick={click}>{asked() ? props.sure : props.label}</button>
}

export function Cutouts() {
  const cut = () => status()?.cutout ?? null
  const ask = async (screen: string, path: string | null) => {
    if (!(await tell(path ? { op: 'cutout', do: 'choose', screen, path } : { op: 'cutout', do: 'forget', screen }))) return
    if (path) say('Keeping it…')
    // Project Night Sky scales it in the background; the status says how it went.
    for (const ms of [400, 800, 1600, 3200]) {
      await new Promise((r) => setTimeout(r, ms))
      await refreshStatus()
      if (!cut()?.working) break
    }
    const error = cut()?.last?.error
    if (error) say(error, true)
    else say(path ? 'Kept for this wallpaper' : 'Forgotten')
  }
  const choose = async (screen: string) => {
    const path = await api.pickPath(false).catch(() => null)
    if (path && !/\.png$/i.test(path)) return say('Pick a PNG: the subject alone, the rest transparent', true)
    if (path) void ask(screen, path)
  }
  return (
    <span class="chips">
      <For each={cut()?.screens ?? []} fallback={<span class="quiet-word">While Project Night Sky runs</span>}>
        {(sc, i) => (
          <>
            <button class="btn small" title={sc.name} onClick={() => choose(sc.screen)}>{sc.has ? 'Choose another' : 'Choose a PNG'}{cut()!.screens.length > 1 ? `, screen ${i() + 1}` : ''}</button>
            <Show when={sc.has}><button class="btn small quiet" onClick={() => ask(sc.screen, null)}>Forget it</button></Show>
          </>
        )}
      </For>
    </span>
  )
}

// ---- virtual desktops

type Desk = { id: string; name: string; named: boolean; windows: number; apps: string[] }
type Desks = { list: Desk[]; current: number; full: boolean }

export function Desktops() {
  const [desks, setDesks] = createSignal<Desks | null>(null)
  // Each by its id: one closed or added meanwhile can't turn a click into one on another.
  const [naming, setNaming] = createSignal<string | null>(null)
  // Not read again while a name is being typed, so the box keeps what's in it.
  const read = () => { if (naming() === null) void api.ipc({ op: 'desktops' }).then((d) => { if (d && d.list) setDesks(d) }).catch(() => setDesks(null)) }
  whileInFront(read, 3000)
  const desk = async (message: Record<string, unknown>, said?: string) => {
    await tell({ op: 'desktop', ...message }, said)
    setTimeout(read, 250)
  }
  const wallpaper = async (id: string) => {
    const path = await api.pickPath(false).catch(() => null)
    if (!path) return
    if (!/\.(jpe?g|png|bmp|gif|tiff?|webp|jfif|heic)$/i.test(path)) return say('Pick a picture: JPG, PNG, BMP, GIF, TIFF or WebP', true)
    void desk({ do: 'wallpaper', id, path }, 'Set for this desktop')
  }
  const ids = () => desks()?.list.map((d) => d.id) ?? []
  return (
    <Show when={desks()} fallback={<p class="empty-line">They show here while Project Night Sky runs.</p>}>
      {(d) => (
        <div class="lines">
          <For each={ids()}>
            {(id) => {
              const at = () => ids().indexOf(id)
              const it = () => d().list[at()]
              const here = () => at() === d().current
              // Its windows go to the one before it, or after it for the first.
              const heir = () => d().list[at() === 0 ? 1 : at() - 1]?.name ?? ''
              const close = () => void desk({ do: 'close', id }, 'Closed')
              return (
                <Show when={it()}>
                  <div class="line">
                    <div class="says">
                      <Show when={naming() === id} fallback={<div class="name">{it().name}</div>}>
                        <TextBox label="Its name" placeholder={`Desktop ${at() + 1}`} value={it().named ? it().name : ''} onSave={(t) => { setNaming(null); void desk({ do: 'rename', id, name: t }, 'Renamed') }} />
                      </Show>
                      <div class="help">{here() ? 'You are here · ' : ''}{it().windows === 0 ? 'Empty' : it().windows === 1 ? '1 window' : `${it().windows} windows`}</div>
                    </div>
                    <Show when={!here()}><button class="btn small" onClick={() => desk({ do: 'go', id })}>Go</button></Show>
                    <Show when={d().full}>
                      <button class="btn small quiet" onClick={() => setNaming(naming() === id ? null : id)}>Rename</button>
                      <button class="btn small quiet" onClick={() => wallpaper(id)}>Wallpaper</button>
                      <button class="btn small quiet" disabled={at() === 0} aria-label={`Move ${it().name} up`} onClick={() => desk({ do: 'reorder', id, to: at() - 1 })}><Mark name="down" size={14} class="flip" /></button>
                      <button class="btn small quiet" disabled={at() === d().list.length - 1} aria-label={`Move ${it().name} down`} onClick={() => desk({ do: 'reorder', id, to: at() + 1 })}><Mark name="down" size={14} /></button>
                    </Show>
                    <Show when={d().list.length > 1 && (d().full || here())}>
                      <Show when={it().windows > 0} fallback={<button class="btn small quiet" onClick={close}>Close</button>}>
                        <Twice class="small quiet" label="Close" sure={`Again: its windows go to ${heir()}`} onDo={close} />
                      </Show>
                    </Show>
                  </div>
                </Show>
              )
            }}
          </For>
          <div class="bar after"><button class="btn" onClick={() => desk({ do: 'new' }, 'Desktop made')}>New desktop</button></div>
          <Show when={!d().full}><p class="after-note">This version of Windows doesn't let Project Night Sky rename or reorder desktops, or close one you're not on.</p></Show>
        </div>
      )}
    </Show>
  )
}

/** Windows' own: Project Night Sky never takes them, and the island follows them. */
const WINDOWS_KEYS = [
  { caps: 'win+ctrl+left', words: 'The one before, or with → the next' },
  { caps: 'win+ctrl+d', words: 'New desktop' },
  { caps: 'win+ctrl+f4', words: 'Close this one' },
  { caps: 'win+tab', words: 'Every desktop at once' },
]
export function DesktopKeys() {
  const ours = () => deskKeys({ ...model().controls.builtin, ...model().controls.mine })
  return (
    <div class="lines">
      <For each={WINDOWS_KEYS.filter((k) => k.caps !== 'win+tab' || !(get('island.switcher') && get('switcher.win_tab')))}>{(k) => <div class="line"><span class="says">{k.words}</span><span class="from">Windows’ own</span><Caps keys={k.caps} /></div>}</For>
      <For each={ours()}>{(k) => <div class="line"><span class="says">{k.words}</span><span class="caps"><For each={k.caps}>{(c) => <kbd>{c}</kbd>}</For></span></div>}</For>
      <div class="bar after"><button class="btn" onClick={() => go({ page: 'keys', id: 'controls.map' })}>Change a key</button><Show when={!get('controls.keyboard')}><span class="quiet-word">{setting('controls.keyboard')!.title} are off</span></Show></div>
    </div>
  )
}
