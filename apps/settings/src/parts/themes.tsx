// Themes and what goes with them: which one, its colours and light, parts from
// other themes, and the same colours in other apps.
import { For, Show, createResource, createSignal, untrack } from 'solid-js'
import { api, type LookPatch, type ThemeEntry } from '../api'
import { Choice } from '../components/fields'
import { Mark } from '../components/Mark'
import { MiniDesk } from '../heroes/scene'
import { themeName } from '../components/SettingRow'
import { FileButton, Select, Toggle, follows, say, sayPath, undoable, useWords } from '../components/ui'
import { go, goUp, place } from '../go'
import { shownLook, tryLook } from '../look'
import { nameOf } from '../list'
import { CLOCK_STYLES, START_STYLES, SWITCHER_STYLES, styleName } from '../model'
import { largeText, setLargeText } from '../prefs'
import { change, get, model, refreshStatus, status, takeModel } from '../store'
import type { PartProps } from './index'
import { StudioEditor } from './studio'

const fail = (e: unknown) => say(String(e), true)
const look = () => shownLook(model())
const attempt = (name: string, patch: LookPatch, said: string) => tryLook(name, patch, takeModel, said)

// The themes, read once and again when one is added, changed or set aside.
// Each is drawn light or dark as it would be now, so when that turns they're read again.
const [list, { refetch: reread }] = createResource(() => `${!!model()?.appearance?.light}`, () => api.themeList().catch((e) => { fail(e); return null }))
const [aside, { refetch: rereadAside }] = createResource(() => api.themeAside().then((a) => a ?? []).catch(() => []))
const refresh = () => Promise.all([reread(), rereadAside()])
const themes = () => list()?.themes ?? []
const themeCalled = (id: string) => themes().find((t) => t.id === id)?.name ?? id
const wear = (t: ThemeEntry) => attempt(t.name, { theme: t.id }, `Theme: ${t.name}`)

const edit = (id: string) => go({ page: 'themes/studio', which: id })
const copyOf = async (t: { id: string; name: string }) => {
  try {
    const id = await api.themeCreate(t.id, `${t.name} copy`)
    await refresh()
    await edit(id)
  } catch (e) {
    fail(e)
  }
}
const bringIn = async (file: File) => {
  try {
    const id = await api.themeImport(await file.text())
    await refresh()
    say(`${themeCalled(id)} is added`)
  } catch (e) {
    fail(e)
  }
}

/** What it is, in its first sentence; the rest is there to point at. */
const about = (t: ThemeEntry) => (t.broken ? t.problems[0]?.message : /^.*?[.!?](?=\s|$)/.exec(t.description ?? '')?.[0] ?? t.description) || (t.builtin ? '' : `Made from ${themeCalled(t.extends ?? 'graphite')}.`)
const notes = (t: ThemeEntry) => [!t.builtin && 'Yours', t.accent === 'cover' && 'follows covers', t.accent === 'wallpaper' && 'follows the wallpaper', t.unread > 0 && `${t.unread} hard to read`].filter((n): n is string => !!n).map((n, i) => (i ? n : n.charAt(0).toUpperCase() + n.slice(1))).join(', ')
const LIGHTS = { light: 'Light', dark: 'Dark', both: 'Light and dark' }
const lightOf = (t: ThemeEntry) => (t.modes.length > 1 ? 'both' : t.modes[0] === 'light' ? 'light' : 'dark')
/** Light, dark, or both, as a small mark. */
const Lit = (props: { t: ThemeEntry }) => <Show when={!props.t.broken}><span class="lit" role="img" aria-label={LIGHTS[lightOf(props.t)]} title={LIGHTS[lightOf(props.t)]}><Mark name={lightOf(props.t)} size={15} /></span></Show>

export function Themes() {
  const now = () => look().theme || 'graphite'
  return (
    <div class="themes">
      <div class="bar">
        <button class="btn" onClick={() => copyOf(themes().find((t) => t.id === now()) ?? { id: now(), name: themeName() })}>Copy and change it</button>
        <FileButton class="btn quiet" accept=".nightsky-theme,.json" onFile={bringIn}>Add from a file</FileButton>
        <button class="btn quiet" onClick={() => api.open('themes')}>Your themes folder</button>
      </div>
      <div class="cards" role="group" aria-label="Themes">
        <For each={themes()}>
          {(t) => (
            <button class="card" classList={{ on: t.id === now() }} aria-pressed={t.id === now()} disabled={t.broken} title={t.description} onClick={() => t.id !== now() && void wear(t)}>
              <span class="shot"><MiniDesk values={t.values} /><Show when={t.id === now()}><span class="ticked"><Mark name="tick" size={14} weight={2.6} /></span></Show></span>
              <span class="called"><span class="cut">{t.name}</span><Lit t={t} /></span>
              <span class="under">{about(t)}</span>
              <Show when={notes(t)}><span class="under notes">{notes(t)}</span></Show>
            </button>
          )}
        </For>
      </div>
    </div>
  )
}

export function SavedLooks() {
  const open = async (file: File) => {
    try {
      const { name, patch } = await api.vibeOpen(await file.text())
      void refresh()
      await attempt(name, patch, `Your look: ${name}`)
    } catch (e) {
      fail(e)
    }
  }
  const keep = async () => {
    try {
      const path = await api.vibeSave()
      if (path) sayPath('Your look is saved', path)
    } catch (e) {
      fail(e)
    }
  }
  return (
    <>
      <FileButton class="btn quiet" accept=".nightsky-vibe" onFile={open}>Open one</FileButton>
      <button class="btn" onClick={keep}>Save this look</button>
    </>
  )
}

export function LookBefore() {
  const back = async () => {
    try {
      takeModel(await api.lookUndo())
      say('Your look before this one is back')
    } catch (e) {
      fail(e)
    }
  }
  return <button class="btn" disabled={!model().appearance?.undo} onClick={back}>Go back to it</button>
}

export function Plain() {
  const set = async (on: boolean) => {
    try {
      await api.ipc({ op: 'look', do: 'plain', on })
      takeModel(await api.model())
    } catch (e) {
      fail(e)
    }
  }
  return <Toggle on={!!model().appearance?.plain} onChange={set} />
}

export function Aside() {
  const back = async (folder: string, name: string) => {
    try {
      await api.themeRestore(folder)
      await refresh()
      say(`${name} is back`)
    } catch (e) {
      fail(e)
    }
  }
  return (
    <span class="chips">
      <For each={aside() ?? []} fallback={<span class="quiet-word">None</span>}>
        {(a) => <button class="btn small" onClick={() => back(a.folder, a.name)}>Bring back {a.name}</button>}
      </For>
    </span>
  )
}

export function ThemePrompt() {
  const [mood, setMood] = createSignal('')
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(await api.themePrompt(mood()))
      say('Copied. Paste it into any assistant')
    } catch (e) {
      fail(e)
    }
  }
  return (
    <>
      <input class="field" placeholder="Rain on neon, 1988" aria-label="The mood you want" value={mood()} onInput={(e) => setMood(e.currentTarget.value)} />
      <button class="btn" onClick={copy}>Copy a prompt</button>
    </>
  )
}

const SOURCES = [['theme', 'The theme'], ['wallpaper', 'The wallpaper'], ['cover', "What's playing"], ['windows', "Windows' accent colour"], ['picked', 'A colour you pick']]
export function ColoursFrom() {
  const picked = () => (look().colour?.startsWith('#') ? look().colour! : null)
  const from = () => (picked() ? 'picked' : look().colour || 'theme')
  const set = (v: string) => attempt('these colours', { colour: v === 'theme' ? null : v === 'picked' ? (look().values.signal ?? '#2F6FD8').slice(0, 7) : v, ...(v === 'theme' ? { colour_all: null } : {}) }, `Colours from: ${SOURCES.find(([s]) => s === v)![1].toLowerCase()}`)
  return (
    <span class="colour">
      <Show when={picked()}>{(c) => <input ref={follows(() => c().toLowerCase())} type="color" aria-label="The colour" value={c().toLowerCase()} onChange={(e) => attempt('this colour', { colour: e.currentTarget.value.toUpperCase() }, `Colours from: ${e.currentTarget.value.toUpperCase()}`)} />}</Show>
      <Select class="field pick" value={from()} onChange={set}>
        <For each={SOURCES}>{([v, words]) => <option value={v}>{words}</option>}</For>
      </Select>
    </span>
  )
}

/** The whole desktop in each wallpaper's colours, light or dark with it. */
export function MatchWallpaper() {
  const on = () => look().colour === 'wallpaper' && !!look().colour_all && look().mode === 'wallpaper'
  const set = (v: boolean) => attempt(v ? 'the wallpaper’s colours' : 'your theme’s own colours', v ? { colour: 'wallpaper', colour_all: true, mode: 'wallpaper' } : { colour: null, colour_all: null, mode: null }, `Match the wallpaper: ${v ? 'on' : 'off'}`)
  return <Toggle on={on()} onChange={set} />
}

/** One part of the look, from another theme. */
export function Layer(props: PartProps) {
  const part = props.s.id.split('.').pop()!
  const set = (theme: string) => {
    const { [part]: _, ...rest } = look().layers ?? {}
    void attempt('this mix', { layers: theme ? { ...rest, [part]: theme } : rest }, `${nameOf(props.s)}: ${theme ? themeCalled(theme) : "the theme's"}`)
  }
  return (
    <Select class="field pick" value={(themes(), look().layers?.[part])} onChange={set}>
      <option value="">The theme's</option>
      <For each={themes().filter((t) => !t.broken)}>{(t) => <option value={t.id}>{t.name}</option>}</For>
    </Select>
  )
}

/** What a theme draws, or one of the others: Start, the clock and Alt+Tab each have such a choice. */
function Styled(props: { value: string; styles: [string, string][]; onChange: (v: string) => void }) {
  return <Choice options={[['', "The theme's"], ...props.styles]} value={props.value} onChange={props.onChange} />
}
const styled = (styles: [string, string][], v: string) => styles.find(([s]) => s === v)?.[1] ?? "the theme's"
export const StartStyle = () => (
  <Styled value={look().start ?? ''} styles={START_STYLES} onChange={(v) => attempt("Start's style", { start: v || null }, `Start's style: ${styled(START_STYLES, v)}`)} />
)
export const SwitcherStyle = () => <Styled value={look().switcher ?? ''} styles={SWITCHER_STYLES.map((s) => [s, styleName(s)])} onChange={(v) => attempt('this Alt+Tab', { switcher: v || null }, `Alt+Tab, style: ${v ? styleName(v) : "the theme's"}`)} />
export const ClockStyle = (props: PartProps) => <Styled value={get(props.s.id) ?? ''} styles={CLOCK_STYLES.map((c) => [c.id, c.name])} onChange={(v) => void change(props.s.id, v)} />

/** The same colours in another app, and how that went. */
export function Export(props: PartProps) {
  const how = () => {
    const said = status()?.look?.exports?.[props.s.id.split('.')[1]]
    return said && said !== 'on' ? said : ''
  }
  const set = async (on: boolean) => {
    await change(props.s.id, on)
    setTimeout(refreshStatus, 3500)
  }
  return (
    <>
      <Show when={how()}><span class="quiet-word">{how()}</span></Show>
      <Toggle on={!!get(props.s.id)} onChange={set} />
    </>
  )
}

export const LargeText = () => <Toggle on={largeText()} onChange={setLargeText} />

/** Your own themes, or the one being changed. */
export function Studio() {
  const now = () => look().theme || 'graphite'
  const entry = () => (place().which ? themes().find((t) => t.id === place().which) : undefined)
  const mine = () => themes().filter((t) => !t.builtin)
  const use = (t: ThemeEntry) => t.id !== now() && void wear(t)
  return (
    <Show
      // By name, so a save that reads the list again keeps the editor open as it is.
      when={entry()?.id}
      fallback={
        <>
          <p class="lead">Start from any theme and change its colours, shapes, lettering and motion. The one you copied stays as it is.</p>
          <Show when={mine().length}>
            <h2>Yours</h2>
            <div class="box">
              <For each={mine()}>
                {(t) => (
                  <div class="set">
                    <div class="says"><div class="name">{t.name}</div><div class="help">{about(t)}</div></div>
                    <Lit t={t} />
                    <Show when={t.id === now()}><span class="from">In use</span></Show>
                    <button class="btn" data-to={`themes/studio/one/${t.id}`} onClick={() => edit(t.id)}>Change it</button>
                  </div>
                )}
              </For>
            </div>
          </Show>
          <h2>Start from</h2>
          <div class="cards small">
            <For each={themes().filter((t) => !t.broken)}>
              {(t) => (
                <button class="card" onClick={() => copyOf(t)}>
                  <span class="shot"><MiniDesk values={t.values} /></span>
                  <span class="called">{t.name}</span>
                </button>
              )}
            </For>
          </div>
        </>
      }
      keyed
    >
      {(_id) => {
        const t = untrack(entry)!
        return <StudioEditor
          entry={t}
          // The wallpaper's transition and the picker's style have their own page.
          tokens={list()!.tokens.filter((k) => k.kind !== 'walltransition' && k.kind !== 'wallpicker')}
          windowsMode={list()!.mode}
          active={t.id === now()}
          onClose={goUp}
          onSaved={async () => {
            await refresh()
            if (t.id === now()) takeModel(await api.model())
          }}
          onUse={() => use(t)}
          onRemoved={async (folder) => {
            const wasOn = t.id === now()
            if (wasOn) takeModel(await api.setValues([[['appearance', 'theme'], 'graphite']], 'Theme: Graphite'))
            await go({ page: 'themes/studio' })
            await refresh()
            if (!folder) return say('Set aside. Nothing was deleted')
            undoable('Set aside. Nothing was deleted', async () => {
              const id = await api.themeRestore(folder)
              if (wasOn) takeModel(await api.setValues([[['appearance', 'theme'], id]], `Theme: ${t.name}`))
              await refresh()
            })
          }}
        />
      }}
    </Show>
  )
}
