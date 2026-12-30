// Your desktop as a picture: click a part to see what it's doing and change
// it. Under it, switches for the rest, the last changes, and what needs a look.
import { For, Show, createSignal, type JSX } from 'solid-js'
import { Switched } from '../components/SettingRow'
import { say } from '../components/ui'
import { whileInFront } from '../front'
import { go } from '../go'
import { Backdrop, MiniDock, MiniIsland, MiniStart, MiniWidgets, MiniWindow } from '../heroes/scene'
import { MiniMenu } from '../heroes/menu'
import { changeWords, pageName, whenWords } from '../history'
import { pageOf, setting, valueWords } from '../list'
import { styleCalled, styleNow, tryMenu } from '../menu'
import { lookForProblems, problems } from '../problems'
import { changes, get, undoNamed, usual } from '../store'
import { chooseWallpaper, readWallpaper, shown } from '../wallnow'
import { here } from '../widgets/live'

const word = (id: string) => valueWords(setting(id), get(id))
const up = (t: string) => t.charAt(0).toUpperCase() + t.slice(1)
const every = () => {
  const s = get('launch.wallpaper_seconds') || (get('launch.wallpaper_minutes') ?? 0) * 60
  return !s ? 'When you change it' : s % 3600 === 0 ? (s === 3600 ? 'Every hour' : `Every ${s / 3600} hours`) : s % 60 === 0 ? `Every ${s / 60} minutes` : `Every ${s} seconds`
}

type Part = { id: string; about: string; facts: () => [string, string][]; extra?: () => JSX.Element }
const PARTS: Part[] = [
  { id: 'wallpaper', about: 'The picture behind everything, and how it changes.', facts: () => [['Up now', shown()[0]?.name ?? 'As Windows has it'], ['Changes', every()]], extra: () => <button class="btn" onClick={chooseWallpaper}>Open the picker</button> },
  { id: 'island', about: 'The pill at the top: music, calls, timers and what you just changed.', facts: () => [['Size', up(word('island.size'))], ['Live activities', up(word('island.activities'))]] },
  { id: 'widgets', about: 'Clocks, weather, music and more, on your wallpaper.', facts: () => { const n = here()?.widgets.length ?? 0; return [['On your desktop', !here() ? 'Off' : `${n} ${n === 1 ? 'widget' : 'widgets'}`]] } },
  { id: 'windows', about: 'How windows open, move, snap and show in Alt+Tab.', facts: () => [["Project Night Sky's Alt+Tab", up(word('island.switcher'))], ['Snapping', up(word('builtin.snapping'))]] },
  { id: 'start', about: 'Finds apps, files and settings as you type.', facts: () => [['Windows key opens it', up(word('start.win_key'))], ['Space shows a preview', up(word('quick_look.on'))]] },
  { id: 'menu', about: 'What you can do with a file or the desktop, round the pointer.', facts: () => [['Opens with', up(word('controls.menu_by_holding'))], ['Style', styleCalled(styleNow())]], extra: () => <button class="btn" onClick={() => void tryMenu()}>Try it</button> },
  { id: 'dock', about: 'Your apps along the bottom, in place of the taskbar.', facts: () => [['Height', word('dock.height')], ['Hides', up(word('dock.hide'))]] },
]

/** Everything with a switch that isn't in the picture. */
const REST: [string, string, string][] = [
  ['Alt+Tab', 'island.switcher', 'windows/alt-tab'],
  ['Lock screen', 'lock.on', 'lock'],
  ["When you're away", 'desk.idle', 'lock/away'],
  ['Window effects', 'builtin.effects', 'windows/effects'],
  ['Glass', 'glass.on', 'windows/glass'],
  ['Quick Look', 'quick_look.on', 'start/files'],
  ['Mouse buttons', 'controls.mouse', 'keys'],
  ['Windows key', 'start.win_key', 'keys/windows'],
]

// The part last looked at stays while the window is open.
const [part, setPart] = createSignal('dock')

export default function Home() {
  whileInFront(() => { void lookForProblems(); void readWallpaper() })
  const on = (id: string) => { const main = pageOf(id)?.main; return !main || !!get(main) }
  const Piece = (props: { id: string; class: string; children: JSX.Element }) => (
    <button class={`piece ${props.class}`} classList={{ sel: part() === props.id, off: !on(props.id) }} aria-pressed={part() === props.id} aria-label={pageOf(props.id)!.label} onClick={() => setPart(props.id)}>{props.children}</button>
  )
  const now = () => PARTS.find((p) => p.id === part())!
  const page = () => pageOf(part())!
  const first = () => problems()[0]
  return (
    <main class="page home" data-page="home">
      <header class="head"><div class="titles"><h1>Your desktop</h1></div><div class="tools"><span class="quiet-word">Click a part to change it</span></div></header>
      <Show when={first()}>
        <div class="box needs" role="status">
          <i class="dot-mark" />
          <span class="says"><b>{problems().length === 1 ? 'One thing needs a look.' : `${problems().length} things need a look.`}</b> {first()!.title}. {problems().length === 1 ? first()!.why : ''}</span>
          <Show when={first()!.fix && problems().length === 1} fallback={<button class="btn" onClick={() => go({ page: 'nightsky/help' })}>Show me</button>}><button class="btn" onClick={() => void first()!.fix!.run()}>{first()!.fix!.label}</button></Show>
        </div>
      </Show>
      <div class="desk">
        <div class="map" role="group" aria-label="Parts of your desktop">
          <Piece id="wallpaper" class="p-wall"><Backdrop /></Piece>
          <Piece id="island" class="p-island"><MiniIsland /></Piece>
          <Piece id="widgets" class="p-widgets"><MiniWidgets /></Piece>
          <Piece id="windows" class="p-windows"><MiniWindow /></Piece>
          <Piece id="menu" class="p-menu"><MiniMenu /></Piece>
          <Piece id="start" class="p-start"><MiniStart /></Piece>
          <Piece id="dock" class="p-dock"><MiniDock scale={0.62} /></Piece>
        </div>
        <section class="box about" aria-live="polite">
          <div class="title"><h2>{page().label}</h2><Show when={page().main} keyed>{(main) => <Switched id={main} />}</Show></div>
          <p>{now().about}</p>
          <dl><For each={now().facts()}>{([k, v]) => <div><dt>{k}</dt><dd class="cut">{v}</dd></div>}</For></dl>
          <span class="gap" />
          {now().extra?.()}
          <button class="btn wide" onClick={() => go({ page: part() })}>All {/start/i.test(page().label) ? 'Start and files' : page().label.toLowerCase()} settings</button>
        </section>
      </div>
      <div class="desk">
        <section class="box rest">
          <h2>Everything else</h2>
          <div class="two"><For each={REST}>{([name, id, to]) => <div class="switch-line"><button class="link-row" onClick={() => go({ page: to })}>{name}</button><Switched id={id} label={name} /></div>}</For></div>
        </section>
        <section class="box last">
          <h2>Last changes</h2>
          <For each={changes().slice(0, 3)} fallback={<p class="quiet-word">Nothing yet. What you change shows here, with a way back.</p>}>
            {(c) => {
              const w = changeWords(c, usual)
              return <div class="switch-line"><span class="cut" title={[pageName(w.page), whenWords(c.at)].filter(Boolean).join(', ')}>{w.title}{w.to ? `: ${w.to}` : ''}</span><small>{whenWords(c.at)}</small><Show when={c.undo !== false} fallback={<small>No undo</small>}><button class="link" aria-label={`Undo ${w.title}`} onClick={() => undoNamed(c.id, w.title)}>Undo</button></Show></div>
            }}
          </For>
          <button class="link-row all" onClick={() => go({ page: 'nightsky/changes' })}>Everything you've changed</button>
        </section>
      </div>
    </main>
  )
}
